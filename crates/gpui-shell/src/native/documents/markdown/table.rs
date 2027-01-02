use super::*;
use pulldown_cmark::Alignment;

// 各格共用 Block.parts，记录结束位置以保留空格、图片、链接和行内样式。
pub(super) struct Table {
    align: Vec<Alignment>,
    ends: Vec<usize>,
    preferred: Vec<f32>,
}

#[derive(Default)]
pub(super) struct HtmlTable {
    rows: Vec<Vec<usize>>,
    row: Vec<usize>,
}

impl HtmlTable {
    pub fn cell(&mut self, end: usize) {
        self.row.push(end);
    }

    pub fn finish_row(&mut self) {
        if !self.row.is_empty() {
            self.rows.push(std::mem::take(&mut self.row));
        }
    }

    pub fn finish(mut self, parts: &[Part]) -> Option<Table> {
        self.finish_row();
        let columns = self.rows.iter().map(Vec::len).max()?;
        if columns.checked_mul(self.rows.len())? > 20_000 {
            return None;
        }
        let mut table = Table::new(vec![Alignment::None; columns]);
        let mut last = 0;
        for mut row in self.rows {
            last = row.last().copied().unwrap_or(last);
            row.resize(columns, last);
            for end in row {
                table.push(&parts[..end]);
            }
        }
        Some(table)
    }
}

const ROWS_PER_PAGE: usize = 120;

impl Table {
    pub(super) fn search_pages(&self, parts: &[Part], pattern: &regex::Regex) -> Vec<usize> {
        let mut hits = Vec::new();
        let mut start = 0;
        for (index, &end) in self.ends.iter().enumerate() {
            let page = (index / self.align.len()).saturating_sub(1) / ROWS_PER_PAGE;
            for part in &parts[start..end] {
                let value = match part {
                    Part::Text(s, _)
                    | Part::Alt(s)
                    | Part::Remote(_, s)
                    | Part::RemoteImage(_, s)
                    | Part::Visual(_, _, _, s) => s.as_ref(),
                    Part::Shield(shield) => shield.text.as_ref(),
                    Part::Image(..) => continue,
                };
                hits.extend(pattern.find_iter(value).map(|_| page));
            }
            start = end;
        }
        hits
    }
    fn tsv(&self, parts: &[Part]) -> String {
        let mut begin = 0;
        let mut output = String::new();
        for (index, &end) in self.ends.iter().enumerate() {
            if index > 0 {
                output.push(if index % self.align.len() == 0 {
                    '\n'
                } else {
                    '\t'
                });
            }
            let mut value = String::new();
            for part in &parts[begin..end] {
                match part {
                    Part::Text(text, _)
                    | Part::Alt(text)
                    | Part::Remote(_, text)
                    | Part::RemoteImage(_, text)
                    | Part::Visual(_, _, _, text) => value.push_str(text),
                    Part::Shield(shield) => value.push_str(&shield.text),
                    Part::Image(..) => {}
                }
            }
            if value.contains(['"', '\t', '\n', '\r']) {
                output.push('"');
                output.push_str(&value.replace('"', "\"\""));
                output.push('"');
            } else {
                output.push_str(&value);
            }
            begin = end;
        }
        output
    }
    pub(super) fn new(align: Vec<Alignment>) -> Self {
        Self {
            preferred: vec![48.; align.len()],
            align,
            ends: vec![],
        }
    }

    pub(super) fn push(&mut self, parts: &[Part]) {
        let start = self.ends.last().copied().unwrap_or(0);
        let col = self.ends.len() % self.align.len();
        let width = parts[start..]
            .iter()
            .map(|part| {
                let text = match part {
                    Part::Text(text, _)
                    | Part::Alt(text)
                    | Part::Remote(_, text)
                    | Part::RemoteImage(_, text)
                    | Part::Visual(_, _, _, text) => text.as_ref(),
                    Part::Shield(badge) => badge.text.as_ref(),
                    Part::Image(_, width, _, _) => return *width,
                };
                text.lines()
                    .map(|line| {
                        line.chars()
                            .map(|ch| match ch {
                                '\u{fe0f}' | '\u{200d}' => 0.,
                                '⭐' | '★' => 20.,
                                _ if ch.is_ascii() => 8.,
                                _ => 15.,
                            })
                            .sum::<f32>()
                    })
                    .fold(0., f32::max)
            })
            .sum::<f32>();
        self.preferred[col] = self.preferred[col].max(width + 22.);
        self.ends.push(parts.len());
    }

    // 短列按内容收紧，剩余空间由长列平分。窗口过窄时只滚动表格。
    fn widths(&self, available: f32) -> Vec<f32> {
        let mut widths = self.preferred.clone();
        let total = widths.iter().sum::<f32>();
        if total <= available {
            // 编号、状态等短列无需平分大段空白，优先扩展正文列。
            let threshold = widths.iter().copied().fold(0., f32::max).min(140.);
            let wide = widths.iter().filter(|&&w| w >= threshold).count();
            for width in &mut widths {
                if *width >= threshold {
                    *width += (available - total) / wide as f32;
                }
            }
            return widths;
        }
        let mut order: Vec<_> = (0..widths.len()).collect();
        order.sort_unstable_by(|&a, &b| widths[a].total_cmp(&widths[b]));
        let mut left = available;
        for (n, i) in order.into_iter().enumerate() {
            let share = left / (widths.len() - n) as f32;
            widths[i] = widths[i].min(share.max(100.));
            left -= widths[i];
        }
        widths
    }
}

struct ColumnDrag {
    tab: usize,
    block: usize,
    column: usize,
}

impl Workbench {
    pub(super) fn markdown_table(
        &self,
        table: &Table,
        parts: &[Part],
        width: f32,
        idx: usize,
        map: &mut selection::TextMap,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        // 预留窗格和表格两侧的 1px 边框，避免窄窗下裁掉最右侧网格线。
        let id = map.id();
        let reading = self.tools.markdown.get(&id).map(|state| &state.reading);
        let expanded = reading.is_some_and(|reading| reading.expanded_table == Some(idx));
        let mut widths = table.widths((width - 4.).max(1.));
        if let Some(reading) = reading {
            for (c, width) in widths.iter_mut().enumerate() {
                if let Some(custom) = reading.table_widths.get(&(idx, c)) {
                    *width = *custom;
                }
            }
        }
        let overflows = widths.iter().sum::<f32>() + 4. > width;
        let line = ui::mix_color(t.panel, t.text, 0.22);
        let mut grid = col()
            .flex_none()
            .w(px(widths.iter().sum::<f32>() + 2.))
            .border_1()
            .border_color(line)
            .text_color(t.text);
        let rows = table.ends.len().div_ceil(widths.len());
        let pages = rows.saturating_sub(1).div_ceil(ROWS_PER_PAGE).max(1);
        let page = reading
            .and_then(|reading| reading.table_pages.get(&idx).copied())
            .unwrap_or(0)
            .min(pages - 1);
        let visible = 1 + page * ROWS_PER_PAGE..1 + (page + 1) * ROWS_PER_PAGE;
        let mut table_body = col().id(("md-table-body", idx)).w_full();
        for (r, ends) in table.ends.chunks(widths.len()).enumerate() {
            if r != 0 && !visible.contains(&r) {
                continue;
            }
            let mut start = if r == 0 {
                0
            } else {
                table.ends[r * widths.len() - 1]
            };
            let bg = match r {
                0 => ui::mix_color(t.panel, t.text, 0.09),
                n if n % 2 == 0 => ui::mix_color(t.panel, t.text, 0.035),
                _ => t.panel,
            };
            let mut row = ui::row()
                .id(("md-table-row", r))
                .items_stretch()
                .bg(bg)
                .when(r > 0, |d| d.hover(move |d| d.bg(t.hover)))
                .text_color(t.text)
                .when(r == 0, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                .when(r > 0, |d| d.border_t_1().border_color(line));
            for (c, &end) in ends.iter().enumerate() {
                map.cell = Some((r, c));
                let cell = col()
                    .flex_none()
                    .justify_center()
                    .w(px(widths[c]))
                    .overflow_hidden()
                    .px(px(10.))
                    .py(px(7.))
                    .when(c > 0, |d| d.border_l_1().border_color(line));
                let inner = match table.align[c] {
                    Alignment::Center => div().text_center(),
                    Alignment::Right => div().text_right(),
                    _ => div(),
                }
                .w_full()
                .min_w_0();
                let cell = cell.relative().when(r == 0, |d| {
                    d.child(
                        div()
                            .id(("md-column-handle", c))
                            .absolute()
                            .right_0()
                            .top_0()
                            .bottom_0()
                            .w(px(8.))
                            .cursor_col_resize()
                            .hover(move |d| d.bg(t.active))
                            .on_drag(
                                ColumnDrag {
                                    tab: id,
                                    block: idx,
                                    column: c,
                                },
                                |_, _, _, cx| cx.new(|_| reading::ResizePreview),
                            )
                            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                                if event.click_count() == 2 {
                                    this.tools
                                        .markdown
                                        .entry(id)
                                        .or_default()
                                        .reading
                                        .table_widths
                                        .remove(&(idx, c));
                                    cx.notify();
                                }
                            })),
                    )
                });
                row = row.child(cell.child(self.markdown_parts(
                    inner,
                    &parts[start..end],
                    widths[c],
                    idx,
                    map,
                    cx,
                )));
                start = end;
            }
            if r == 0 {
                let widths = widths.clone();
                row = row.on_drag_move(cx.listener(
                    move |this, event: &gpui::DragMoveEvent<ColumnDrag>, _, cx| {
                        let drag = event.drag(cx);
                        if drag.tab != id || drag.block != idx {
                            return;
                        }
                        let column_start = widths[..drag.column].iter().sum::<f32>();
                        let position = f32::from(event.event.position.x - event.bounds.left());
                        this.tools
                            .markdown
                            .entry(id)
                            .or_default()
                            .reading
                            .table_widths
                            .insert(
                                (idx, drag.column),
                                (position - column_start).clamp(40., 1200.),
                            );
                        cx.notify();
                    },
                ));
            }
            if r == 0 {
                grid = grid.child(row.flex_none());
            } else {
                table_body = table_body.child(row);
            }
        }
        if rows > 12 {
            table_body = table_body
                .max_h(px(if expanded { 500. } else { 360. }))
                .overflow_y_scroll();
        }
        grid = grid.child(table_body);
        map.cell = None;
        let copy = ui::button(
            t,
            ("md-table-copy", idx),
            ui::ButtonVariant::Ghost,
            ui::ControlSize::Compact,
            self.t("mdCopyTable"),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(block) = this.markdown_blocks(id).and_then(|blocks| blocks.get(idx)) {
                if let Some(table) = &block.table {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(table.tsv(&block.parts)));
                }
            }
        }));
        let expand = ui::button(
            t,
            ("md-table-expand", idx),
            ui::ButtonVariant::Ghost,
            ui::ControlSize::Compact,
            self.t(if expanded {
                "mdCollapse"
            } else {
                "mdExpandTable"
            }),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let reading = &mut this.tools.markdown.entry(id).or_default().reading;
            reading.expanded_table = (!expanded).then_some(idx);
            reading.jump(idx);
            cx.notify();
        }));
        div()
            .mb_4()
            .w_full()
            .child(
                ui::row()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .text_color(t.muted)
                            .when(overflows, |d| d.child(self.t("mdTableScroll"))),
                    )
                    .when(pages > 1, |d| {
                        d.child(format!("{}/{}", page + 1, pages)).children(
                            [
                                (page.checked_sub(1), "left"),
                                ((page + 1 < pages).then_some(page + 1), "right"),
                            ]
                            .into_iter()
                            .filter_map(|(target, icon)| {
                                let target = target?;
                                Some(
                                    ui::icon_button(
                                        t,
                                        ("md-table-page", target),
                                        ui::ControlSize::IconSm,
                                        symbol(icon, 14.),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.tools
                                                .markdown
                                                .entry(id)
                                                .or_default()
                                                .reading
                                                .table_pages
                                                .insert(idx, target);
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                        )
                    })
                    .child(expand)
                    .child(copy),
            )
            .child(
                div()
                    .id(("md-table", idx))
                    .w_full()
                    .overflow_x_scroll()
                    .child(grid),
            )
    }
}

#[test]
fn markdown_tables_keep_columns_empty_cells_alignment_and_inline_styles() {
    let root = Path::new(".");
    let blocks=markdown("前文\n\n|编号|需求|难度|主要验收条件|\n|---:|---|:---:|---|\n|1|**合同**|⭐⭐⭐⭐⭐|正文中的 `code` 和换行<br>第二行|\n|2||⭐|A\\|B|\n\n后文",root,root);
    assert_eq!(blocks.len(), 3);
    let b = &blocks[1];
    let table = b.table.as_ref().expect("table");
    assert_eq!(
        table.align,
        [
            Alignment::Right,
            Alignment::None,
            Alignment::Center,
            Alignment::None
        ]
    );
    assert_eq!(table.ends, [1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 10, 11]);
    assert!(matches!(&b.parts[5],Part::Text(_,spans) if spans[0].bold));
    assert!(
        matches!(&b.parts[7],Part::Text(text,spans) if text.contains("\n第二行")&&spans[0].code)
    );
    assert!(b.plain().ends_with("A|B"));
    assert_eq!(table.widths(980.)[0], table.preferred[0]);
    let widths = table.widths(460.);
    assert!(widths[0] < widths[2] && widths[2] < widths[3]);
    assert!((widths.iter().sum::<f32>() - 460.).abs() < 0.1);
    assert!(table.widths(210.).iter().sum::<f32>() > 210.);
}

#[test]
fn html_tables_preserve_row_boundaries_and_tsv_keeps_empty_cells() {
    let root = Path::new(".");
    let doc = markdown(
        "<table><tr><th>Name</th><th>Value</th></tr><tr><td>测试</td><td></td></tr></table>",
        root,
        root,
    );
    let block = &doc[0];
    let table = block.table.as_ref().expect("HTML table");
    assert_eq!(table.tsv(&block.parts), "Name\tValue\n测试\t");
}
