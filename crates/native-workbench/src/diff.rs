//! 仅读取索引与磁盘，不接触编辑缓冲区，也不提供局部写操作。
use eframe::egui::{self, text::LayoutJob, Color32, FontId, Rect, TextFormat};
use git2::{Repository, Status, StatusOptions, StatusShow};
use krosna_native_editor::native::{DiffPlan, DiffSide};
use std::path::{Path, PathBuf};

// 与现有 Git 预览共享每侧 8 MiB 上限，包括对象解压前和流式读取时的检查。
#[path = "../../../src-tauri/src/commands/git/preview.rs"]
mod preview;

fn error(e: impl ToString) -> String {
    e.to_string()
}

fn root(repo: &Repository) -> Result<&Path, String> {
    repo.workdir()
        .ok_or_else(|| "Git 工作区不存在 / No Git worktree".into())
}

pub fn changed_files(cwd: &Path) -> Result<Vec<PathBuf>, String> {
    let repo = Repository::discover(cwd).map_err(error)?;
    let dir = root(&repo)?;
    let mut options = StatusOptions::new();
    options
        .show(StatusShow::Workdir)
        .include_untracked(true)
        .recurse_untracked_dirs(true);
    let entries = repo.statuses(Some(&mut options)).map_err(error)?;
    Ok(entries
        .iter()
        .filter(|entry| {
            entry
                .status()
                .intersects(Status::WT_NEW | Status::WT_MODIFIED | Status::WT_TYPECHANGE)
                && !entry.status().is_conflicted()
        })
        .filter_map(|entry| entry.path().map(|p| dir.join(p)))
        .filter(|path| path.is_file() && !path.is_symlink())
        .collect())
}

fn decode(bytes: Vec<u8>) -> Result<String, String> {
    if bytes.contains(&0) {
        return Err("二进制文件 / Binary file".into());
    }
    String::from_utf8(bytes).map_err(error)
}

// 同一可视行同时承载两侧源行。纯增删用空槽补齐，不改变源行号。
struct Row {
    lines: [Option<usize>; 2],
    hunk: Option<usize>,
}

pub struct Diff {
    plan: DiffPlan,
    offsets: [Vec<usize>; 2],
    rows: Vec<Row>,
    jumps: Vec<usize>,
    current: usize,
    scroll_to_change: bool,
    column: usize,
    max_columns: usize,
}

impl Diff {
    pub fn open(path: &Path) -> Result<Self, String> {
        let path = std::path::absolute(path).map_err(error)?;
        if path.is_symlink() || !path.is_file() {
            return Err("需要普通文件 / Expected a regular file".into());
        }
        let repo = Repository::discover(path.parent().unwrap_or(&path)).map_err(error)?;
        let root = root(&repo)?.canonicalize().map_err(error)?;
        let path = path.canonicalize().map_err(error)?;
        let relative = path.strip_prefix(&root).map_err(error)?;
        let index = repo.index().map_err(error)?;
        if (1..=3).any(|stage| index.get_path(relative, stage).is_some()) {
            return Err("索引存在冲突 / Unresolved index conflict".into());
        }
        let original = match index.get_path(relative, 0) {
            Some(entry) => decode(preview::read_blob(&repo, entry.id)?)?,
            None => String::new(),
        };
        let modified = decode(preview::read_file(&path)?)?;
        Ok(Self::from_plan(DiffPlan::new(original, modified, true)?))
    }

    fn from_plan(plan: DiffPlan) -> Self {
        let mut max_columns = 0;
        let offsets = std::array::from_fn(|i| {
            let text = &plan.sides[i].text;
            let mut start = 0;
            let mut offsets = vec![0];
            for line in text.split_inclusive('\n') {
                max_columns = max_columns.max(line.chars().count());
                start += line.len();
                offsets.push(start);
            }
            offsets
        });
        let mut rows = Vec::new();
        let mut jumps = Vec::new();
        let (mut left, mut right) = (0, 0);
        for (hunk, &[a, removed, b, added]) in plan.ranges.iter().enumerate() {
            rows.extend((left..a).zip(right..b).map(|(l, r)| Row {
                lines: [Some(l), Some(r)],
                hunk: None,
            }));
            jumps.push(rows.len());
            rows.extend((0..removed.max(added)).map(|delta| Row {
                lines: [
                    (delta < removed).then_some(a + delta),
                    (delta < added).then_some(b + delta),
                ],
                hunk: Some(hunk),
            }));
            (left, right) = (a + removed, b + added);
        }
        rows.extend(
            (left..plan.sides[0].rows.len())
                .zip(right..plan.sides[1].rows.len())
                .map(|(l, r)| Row {
                    lines: [Some(l), Some(r)],
                    hunk: None,
                }),
        );
        Self {
            plan,
            offsets,
            rows,
            jumps,
            current: 0,
            scroll_to_change: true,
            column: 0,
            max_columns,
        }
    }

    fn source_line(&self, row: &Row) -> usize {
        let line = row.lines[1].or_else(|| {
            row.hunk
                .map(|i| self.plan.ranges[i][2] + self.plan.ranges[i][3])
        });
        (line.unwrap_or(0) + 1).min(self.plan.sides[1].rows.len().max(1))
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, active: bool, zh: bool) -> Option<usize> {
        let tr = |cn, en| if zh { cn } else { en };
        let mut jump = None;
        let n = self.jumps.len();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("+{}  −{}", self.plan.added, self.plan.removed));
            if n == 0 {
                ui.label(tr("无差异", "No changes"));
            } else {
                if ui.button(tr("上一块", "Prev")).clicked() {
                    self.current = (self.current + n - 1) % n;
                    self.scroll_to_change = true;
                }
                ui.label(format!("{} / {n}", self.current + 1));
                if ui.button(tr("下一块", "Next")).clicked() {
                    self.current = (self.current + 1) % n;
                    self.scroll_to_change = true;
                }
                if ui.button(tr("转到源文件", "Go to source")).clicked() && active {
                    jump = Some(self.source_line(&self.rows[self.jumps[self.current]]));
                }
            }
        });
        let width = ui.available_width();
        ui.columns(2, |cols| {
            cols[0].strong(tr("索引", "Index"));
            cols[1].strong(tr("工作区 · 磁盘", "Worktree · Disk"));
        });
        if self.max_columns as f32 * 10.0 + 80.0 > width / 2.0 {
            ui.add(
                egui::Slider::new(&mut self.column, 0..=self.max_columns.saturating_sub(1))
                    .text(tr("起始列偏移", "Column offset")),
            );
        } else {
            self.column = 0;
        }
        let height = ui.text_style_height(&egui::TextStyle::Monospace).max(18.0) + 4.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = egui::ScrollArea::vertical()
            .id_salt("diff-rows")
            .auto_shrink([false, false]);
        if self.scroll_to_change {
            let row = self.jumps.get(self.current).copied().unwrap_or_default();
            area = area.vertical_scroll_offset(row.saturating_sub(3) as f32 * height);
            self.scroll_to_change = false;
        }
        area.show_rows(ui, height, self.rows.len(), |ui, range| {
            for i in range {
                let row = &self.rows[i];
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), height),
                    egui::Sense::click(),
                );
                if active && response.clicked() {
                    if let Some(hunk) = row.hunk {
                        self.current = hunk;
                    }
                }
                if active && response.double_clicked() {
                    jump = Some(self.source_line(row));
                }
                let halves = rect.split_left_right_at_fraction(0.5);
                for (idx, half) in [halves.0, halves.1].into_iter().enumerate() {
                    if let Some(line) = row.lines[idx] {
                        self.paint_line(ui, half, idx, line, row.hunk);
                    }
                }
                ui.painter().vline(
                    rect.center().x,
                    rect.y_range(),
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
            }
        });
        jump
    }

    fn paint_line(&self, ui: &egui::Ui, rect: Rect, idx: usize, line: usize, hunk: Option<usize>) {
        let painter = ui.painter_at(rect);
        let v = ui.visuals();
        let color = if idx == 0 {
            v.error_fg_color
        } else {
            v.hyperlink_color
        };
        let side: &DiffSide = &self.plan.sides[idx];
        let row = &side.rows[line];
        if hunk.is_some() {
            painter.rect_filled(
                rect,
                0.0,
                color.gamma_multiply(if hunk == Some(self.current) {
                    0.19
                } else {
                    0.10
                }),
            );
        }
        let font = FontId::monospace(13.0);
        let mark = match (hunk, idx) {
            (None, _) => " ",
            (_, 0) => "−",
            _ => "+",
        };
        painter.text(
            rect.left_center() + egui::vec2(4.0, 0.0),
            egui::Align2::LEFT_CENTER,
            format!("{:>6} {mark}", row.number),
            font.clone(),
            if hunk.is_some() {
                color
            } else {
                v.weak_text_color()
            },
        );
        let offsets = &self.offsets[idx];
        let raw = &side.text[offsets[line]..offsets[line + 1]];
        // 只排版视口附近的字符，避免单行数 MiB 时生成巨型字形缓存。
        let mut chars = raw.trim_end_matches('\n').chars();
        if self.column > 0 {
            chars.nth(self.column - 1);
        }
        let start = raw.trim_end_matches('\n').len() - chars.as_str().len();
        let visible = chars.as_str();
        let end = start
            + visible
                .char_indices()
                .nth((rect.width() / 4.0) as usize + 8)
                .map_or(visible.len(), |(i, _)| i);
        let mut job = LayoutJob::default();
        let mut append = |s: &str, highlight: bool| {
            if !s.is_empty() {
                job.append(
                    &s.replace('\t', "    "),
                    0.0,
                    TextFormat {
                        font_id: font.clone(),
                        color: v.text_color(),
                        background: if highlight {
                            color.gamma_multiply(0.30)
                        } else {
                            Color32::TRANSPARENT
                        },
                        ..Default::default()
                    },
                );
            }
        };
        let mut at = start;
        for span in &row.spans {
            let (a, b) = (span.start.max(start), span.end.min(end));
            if a < b {
                append(&raw[at..a], false);
                append(&raw[a..b], true);
                at = b;
            }
        }
        append(&raw[at..end], false);
        if !raw.ends_with('\n') && end == raw.len() {
            append("  ∅", true);
        }
        let galley = painter.layout_job(job);
        painter.galley(
            rect.left_center() + egui::vec2(76.0, -galley.size().y / 2.0),
            galley,
            v.text_color(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn index_and_disk_are_independent_snapshots() -> Result<(), String> {
        let tmp = tempfile::tempdir().map_err(error)?;
        let repo = Repository::init(tmp.path()).map_err(error)?;
        let file = tmp.path().join("中文 file.txt");
        fs::write(&file, "首行\r\n旧\r\n保持\r\n删除\r\n尾行").map_err(error)?;
        let mut index = repo.index().map_err(error)?;
        index.add_path(Path::new("中文 file.txt")).map_err(error)?;
        index.write().map_err(error)?;
        assert!(changed_files(tmp.path())?.is_empty());
        fs::write(&file, "首行\r\n新🦀\r\n保持\r\n尾行").map_err(error)?;
        let files = changed_files(tmp.path())?;
        assert_eq!(files.len(), 1);
        let diff = Diff::open(&files[0])?;
        assert_eq!(diff.plan.ranges, [[1, 1, 1, 1], [3, 1, 3, 0]]);
        assert_eq!(diff.jumps, [1, 3]);
        assert_eq!(diff.rows[3].lines, [Some(3), None]);
        assert_eq!(diff.source_line(&diff.rows[3]), 4);
        assert_eq!(diff.source_line(&diff.rows[4]), 4);
        assert_eq!(diff.plan.sides[1].text, "首行\n新🦀\n保持\n尾行");
        fs::write(&file, "").map_err(error)?;
        let empty = Diff::open(&file)?;
        assert_eq!(empty.plan.ranges, [[0, 5, 0, 0]]);
        assert_eq!(empty.source_line(&empty.rows[4]), 1);
        assert_eq!(diff.plan.sides[1].rows.len(), 4);
        Ok(())
    }

    #[test]
    fn untracked_addition_binary_and_oversize() -> Result<(), String> {
        let tmp = tempfile::tempdir().map_err(error)?;
        let _repo = Repository::init(tmp.path()).map_err(error)?;
        let file = tmp.path().join("new.txt");
        fs::write(&file, "A\nB\n").map_err(error)?;
        assert_eq!(changed_files(tmp.path())?.len(), 1);
        let added = Diff::open(&file)?;
        assert_eq!(added.plan.ranges, [[0, 0, 0, 2]]);
        assert_eq!(added.rows[1].lines, [None, Some(1)]);
        assert_eq!(added.source_line(&added.rows[1]), 2);
        fs::write(&file, [0, 1, 2]).map_err(error)?;
        assert!(Diff::open(&file).is_err());
        fs::File::create(&file)
            .map_err(error)?
            .set_len(8 * 1024 * 1024 + 1)
            .map_err(error)?;
        assert!(matches!(Diff::open(&file), Err(e) if e.starts_with("FILE_PREVIEW_TOO_LARGE")));
        Ok(())
    }

    #[test]
    fn large_rewrite_renders_only_viewport_and_maps_remaining_lines() -> Result<(), String> {
        let old = "old\n".repeat(12_000) + "tail\n";
        let new = "新✨\n".repeat(15_000) + "tail\n";
        let mut diff = Diff::from_plan(DiffPlan::new(old, new, true)?);
        assert_eq!(diff.plan.ranges, [[0, 12_000, 0, 15_000]]);
        assert_eq!(diff.rows[15_000].lines, [Some(12_000), Some(15_000)]);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(720.0, 420.0),
            )),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(diff.ui(ui, true, true).is_none());
            });
        });
        assert!((20..1000).contains(&out.shapes.len()));
        Ok(())
    }
}
