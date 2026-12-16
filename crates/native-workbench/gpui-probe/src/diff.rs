//! 只读快照。两侧共用虚拟列表，空槽只参与对齐，不递增源行号。
use git2::Repository;
use gpui::{
    div, prelude::*, px, rgb, uniform_list, App, Context, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, ScrollStrategy, UniformListScrollHandle, Window,
};
use krosna_native_editor::native::DiffPlan;
use std::path::Path;

#[path = "../../../../src-tauri/src/commands/git/preview.rs"]
mod preview;

pub struct Jump(pub usize);

struct Row {
    lines: [Option<usize>; 2],
    hunk: Option<usize>,
}

struct Snapshot {
    plan: DiffPlan,
    offsets: [Vec<usize>; 2],
    rows: Vec<Row>,
    jumps: Vec<usize>,
    max_column: usize,
}

fn err(e: impl ToString) -> String {
    e.to_string()
}

fn decode(bytes: Vec<u8>) -> Result<String, String> {
    if bytes.contains(&0) {
        return Err("Binary file".into());
    }
    String::from_utf8(bytes).map_err(err)
}

impl Snapshot {
    fn open(path: &Path) -> Result<Self, String> {
        let path = std::path::absolute(path).map_err(err)?;
        if path.is_symlink() || !path.is_file() {
            return Err("Expected a regular file".into());
        }
        let repo = Repository::discover(path.parent().ok_or("Missing parent")?).map_err(err)?;
        let root = repo
            .workdir()
            .ok_or("No worktree")?
            .canonicalize()
            .map_err(err)?;
        let path = path.canonicalize().map_err(err)?;
        let relative = path.strip_prefix(&root).map_err(err)?;
        let index = repo.index().map_err(err)?;
        if (1..=3).any(|stage| index.get_path(relative, stage).is_some()) {
            return Err("Unresolved index conflict".into());
        }
        let original = match index.get_path(relative, 0) {
            Some(entry) => decode(preview::read_blob(&repo, entry.id)?)?,
            None => String::new(),
        };
        let modified = decode(preview::read_file(&path)?)?;
        let plan = DiffPlan::new(original, modified, true)?;
        let mut max_column = 0;
        let offsets = std::array::from_fn(|i| {
            let mut offsets = vec![0];
            let mut end = 0;
            for line in plan.sides[i].text.split_inclusive('\n') {
                max_column = max_column.max(
                    line.trim_end_matches('\n')
                        .chars()
                        .count()
                        .saturating_sub(1),
                );
                end += line.len();
                offsets.push(end);
            }
            offsets
        });
        let mut rows = Vec::new();
        let mut jumps = Vec::new();
        let (mut left, mut right) = (0, 0);
        let unchanged = |(l, r)| Row {
            lines: [Some(l), Some(r)],
            hunk: None,
        };
        for (hunk, &[a, removed, b, added]) in plan.ranges.iter().enumerate() {
            rows.extend((left..a).zip(right..b).map(unchanged));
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
                .map(unchanged),
        );
        Ok(Self {
            plan,
            offsets,
            rows,
            jumps,
            max_column,
        })
    }

    fn source_line(&self, row: usize) -> usize {
        let row = &self.rows[row];
        let target = row.lines[1].or_else(|| {
            row.hunk.map(|i| {
                let [_, _, start, count] = self.plan.ranges[i];
                start + count
            })
        });
        (target.unwrap_or(0) + 1).min(self.plan.sides[1].rows.len().max(1))
    }

    fn line(&self, side: usize, index: usize, column: usize) -> String {
        let offsets = &self.offsets[side];
        let s = &self.plan.sides[side].text[offsets[index]..offsets[index + 1]];
        // 单行可能长达 8 MiB，只给排版引擎传递当前列附近的字符。
        let mut chars = s.trim_end_matches('\n').chars().skip(column);
        let mut text = chars
            .by_ref()
            .take(512)
            .collect::<String>()
            .replace('\t', "    ");
        if !text.is_empty() && chars.next().is_none() && !s.ends_with('\n') {
            text.push_str("  ∅");
        }
        text
    }
}

pub struct Diff {
    snapshot: Snapshot,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    current: usize,
    column: usize,
}

impl EventEmitter<Jump> for Diff {}

impl Focusable for Diff {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Diff {
    pub fn open(path: &Path, cx: &App) -> Result<Self, String> {
        let snapshot = Snapshot::open(path)?;
        let scroll = UniformListScrollHandle::new();
        if let Some(&first) = snapshot.jumps.first() {
            scroll.scroll_to_item(first, ScrollStrategy::Center);
        }
        Ok(Self {
            snapshot,
            focus: cx.focus_handle(),
            scroll,
            current: 0,
            column: 0,
        })
    }

    fn step(&mut self, next: bool, cx: &mut Context<Self>) {
        let n = self.snapshot.jumps.len();
        if n == 0 {
            return;
        }
        self.current = (self.current + if next { 1 } else { n - 1 }) % n;
        self.scroll
            .scroll_to_item_strict(self.snapshot.jumps[self.current], ScrollStrategy::Center);
        cx.notify();
    }

    fn jump(&mut self, cx: &mut Context<Self>) {
        if let Some(&row) = self.snapshot.jumps.get(self.current) {
            cx.emit(Jump(self.snapshot.source_line(row)));
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "f7" => self.step(!event.keystroke.modifiers.shift, cx),
            "enter" => self.jump(cx),
            "left" => self.column = self.column.saturating_sub(8),
            "right" => self.column = (self.column + 8).min(self.snapshot.max_column),
            "home" => self.column = 0,
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn cell(&self, row: &Row, side: usize) -> impl IntoElement + use<> {
        let cell = div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .overflow_hidden()
            .border_r_1()
            .border_color(rgb(0x35404e));
        let Some(line) = row.lines[side] else {
            return cell.bg(rgb(0x11161e));
        };
        let (base, selected, ink, mark) = match (row.hunk, side) {
            (None, _) => (0x151b24, 0x151b24, 0x99a9bd, " "),
            (_, 0) => (0x38232d, 0x502934, 0xffadb5, "−"),
            _ => (0x14342c, 0x164739, 0x85edc0, "+"),
        };
        cell.bg(rgb(if row.hunk == Some(self.current) {
            selected
        } else {
            base
        }))
        .child(
            div()
                .w(px(74.))
                .flex_none()
                .text_right()
                .pr_2()
                .text_color(rgb(ink))
                .child(format!("{} {mark}", line + 1)),
        )
        .child(self.snapshot.line(side, line, self.column))
    }
}

fn button(id: &'static str, label: &'static str) -> impl StatefulInteractiveElement + IntoElement {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .bg(rgb(0x293746))
        .hover(|s| s.bg(rgb(0x394c63)))
        .child(label)
}

impl Render for Diff {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let n = self.snapshot.jumps.len();
        let plan = &self.snapshot.plan;
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .p_2()
            .bg(rgb(0x1b2430))
            .child(
                div()
                    .text_color(rgb(0x85edc0))
                    .child(format!("+{}", plan.added)),
            )
            .child(
                div()
                    .text_color(rgb(0xffadb5))
                    .child(format!("−{}", plan.removed)),
            )
            .when(n > 0, |bar| {
                bar.child(
                    button("diff-previous", "Prev")
                        .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
                )
                .child(format!("{} / {n}", self.current + 1))
                .child(
                    button("diff-next", "Next")
                        .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
                )
                .child(
                    button("diff-source", "Source")
                        .on_click(cx.listener(|this, _, _, cx| this.jump(cx))),
                )
            })
            .when(n == 0, |bar| bar.child("No changes"))
            .when(self.column > 0, |bar| {
                bar.child(format!("Col +{}", self.column))
            });
        let header = div()
            .flex()
            .bg(rgb(0x202c3a))
            .child(div().flex_1().px_3().py_1().child("INDEX"))
            .child(div().flex_1().px_3().py_1().child("WORKTREE · DISK"));
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus.focus(window, cx)),
            )
            .bg(rgb(0x151b24))
            .text_color(rgb(0xe0e7f1))
            .text_size(px(13.))
            .child(toolbar)
            .child(header)
            .child(
                uniform_list(
                    "diff-rows",
                    self.snapshot.rows.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let row = &this.snapshot.rows[i];
                                div()
                                    .id(i)
                                    .flex()
                                    .w_full()
                                    .h(px(23.))
                                    .font_family("Consolas")
                                    .whitespace_nowrap()
                                    .child(this.cell(row, 0))
                                    .child(this.cell(row, 1))
                                    .on_click(cx.listener(
                                        move |this, event: &gpui::ClickEvent, _, cx| {
                                            if let Some(hunk) = this.snapshot.rows[i].hunk {
                                                this.current = hunk;
                                                cx.notify();
                                            }
                                            if event.click_count() == 2 {
                                                cx.emit(Jump(this.snapshot.source_line(i)));
                                            }
                                        },
                                    ))
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0()
                .w_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligned_rows_use_disk_line_numbers() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(err)?;
        let repo = Repository::init(dir.path()).map_err(err)?;
        let file = dir.path().join("文件.txt");
        std::fs::write(&file, "A\r\n删除\r\nB\r\nC").map_err(err)?;
        let mut index = repo.index().map_err(err)?;
        index.add_path(Path::new("文件.txt")).map_err(err)?;
        index.write().map_err(err)?;
        std::fs::write(&file, "A\r\nB\r\nC\r\n新🙂").map_err(err)?;
        let s = Snapshot::open(&file)?;
        assert_eq!(s.jumps, [1, 3]);
        assert_eq!(s.rows[1].lines, [Some(1), None]);
        assert_eq!(s.source_line(1), 2);
        assert_eq!(s.source_line(4), 4);
        assert_eq!(s.line(1, 3, 0), "新🙂  ∅");
        assert_eq!(s.line(1, 3, 1), "🙂  ∅");
        std::fs::write(&file, "").map_err(err)?;
        let deleted = Snapshot::open(&file)?;
        assert_eq!(deleted.source_line(3), 1);
        assert_eq!(deleted.plan.ranges, [[0, 4, 0, 0]]);
        Ok(())
    }

    #[test]
    fn untracked_and_oversize() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(err)?;
        let _repo = Repository::init(dir.path()).map_err(err)?;
        let file = dir.path().join("added.txt");
        std::fs::write(&file, "A\nB\n").map_err(err)?;
        let s = Snapshot::open(&file)?;
        assert_eq!(s.rows[1].lines, [None, Some(1)]);
        assert_eq!(s.source_line(1), 2);
        std::fs::File::create(&file)
            .map_err(err)?
            .set_len(8 * 1024 * 1024 + 1)
            .map_err(err)?;
        assert!(matches!(Snapshot::open(&file), Err(e) if e.starts_with("FILE_PREVIEW_TOO_LARGE")));
        Ok(())
    }
}
