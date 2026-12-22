use super::Position;
use crate::style::{Theme, THEMES};
use vt100::Screen;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Palette {
    pub fg: u32,
    pub bg: u32,
    pub accent: u32,
    pub selected: u32,
    pub basic: [u32; 16],
    pub light: bool,
}
impl Palette {
    pub fn new(index: usize) -> Self {
        let t = Theme::load(index);
        let json: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../src/lib/terminalAnsi.json"))
                .expect("terminal palette");
        let names = [
            "black",
            "red",
            "green",
            "yellow",
            "blue",
            "magenta",
            "cyan",
            "white",
            "brightBlack",
            "brightRed",
            "brightGreen",
            "brightYellow",
            "brightBlue",
            "brightMagenta",
            "brightCyan",
            "brightWhite",
        ];
        let basic = names.map(|name| {
            u32::from_str_radix(
                json[THEMES[index]][name]
                    .as_str()
                    .expect("ansi")
                    .trim_start_matches('#'),
                16,
            )
            .expect("hex")
        });
        let rgb = |c| u32::from(c) >> 8;
        let mix = |a: f32, b: f32| ((a * 0.7 + b * 0.3) * 255.) as u8;
        let selected = super::packed(
            mix(t.panel.r, t.accent.r),
            mix(t.panel.g, t.accent.g),
            mix(t.panel.b, t.accent.b),
        );
        Self {
            fg: rgb(t.text),
            bg: rgb(t.panel),
            accent: rgb(t.accent),
            selected,
            basic,
            light: THEMES[index].starts_with("light"),
        }
    }
}

fn luminance(rgb: u32) -> f32 {
    static LINEAR: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| {
            let c = i as f32 / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let [_, r, g, b] = rgb.to_be_bytes();
    0.2126 * LINEAR[r as usize] + 0.7152 * LINEAR[g as usize] + 0.0722 * LINEAR[b as usize]
}

// 浅色终端按实际底色计算 4.5:1 的亮度上限，等比例降低 RGB，保留色相。
pub(super) fn readable_on_light(fg: u32, bg: u32) -> u32 {
    let limit = (luminance(bg) + 0.05) / 4.5 - 0.05;
    if luminance(fg) <= limit {
        return fg;
    }
    let [_, r, g, b] = fg.to_be_bytes();
    let scale = |factor: u32| {
        let channel = |c: u8| (u32::from(c) * factor / 256) as u8;
        super::packed(channel(r), channel(g), channel(b))
    };
    let (mut low, mut high) = (0, 256);
    while high - low > 1 {
        let mid = (low + high) / 2;
        if luminance(scale(mid)) <= limit {
            low = mid;
        } else {
            high = mid;
        }
    }
    scale(low)
}

#[test]
fn light_terminal_contrast() {
    for (index, name) in THEMES.iter().enumerate() {
        if !name.starts_with("light") {
            continue;
        }
        let palette = Palette::new(index);
        for fg in palette.basic.into_iter().chain([0xffdfaf, 0x87ff87, 0xff87af, palette.fg]) {
            let adjusted = readable_on_light(fg, palette.bg);
            let contrast = |c| (luminance(palette.bg) + 0.05) / (luminance(c) + 0.05);
            assert!(contrast(adjusted) >= 4.5, "{name} {fg:x}");
            if contrast(fg) >= 4.5 {
                assert_eq!(adjusted, fg);
            }
        }
    }
}

// 与 terminalTextSelection.ts 一致，只绘制每行首尾可见字符间的选区。
// 端点按 VT 单元格计数，宽字符的后半格归到同一个字形。
pub(super) fn selected_columns(
    screen: &Screen,
    row: u16,
    (a, b): (Position, Position),
) -> Option<std::ops::RangeInclusive<u16>> {
    let ((top, left), (bottom, right)) = (a.min(b), a.max(b));
    if !(top..=bottom).contains(&row) {
        return None;
    }
    let last = screen.size().1.checked_sub(1)?;
    let start = if row == top {
        glyph_start(screen, row, left)
    } else {
        0
    };
    let end = if row == bottom { right.min(last) } else { last };
    let visible = |&col: &u16| {
        screen
            .cell(row, col)
            .is_some_and(|c| c.has_contents() && !c.contents().trim().is_empty())
    };
    let first = (start..=end).find(visible)?;
    let last = (first..=end).rfind(visible)?;
    Some(first..=last)
}

fn glyph_start(screen: &Screen, row: u16, col: u16) -> u16 {
    if screen
        .cell(row, col)
        .is_some_and(|c| c.is_wide_continuation())
    {
        col.saturating_sub(1)
    } else {
        col
    }
}

pub(super) fn selection_text(screen: &Screen, (a, b): (Position, Position)) -> Option<String> {
    let ((row, col), (end, last)) = (a.min(b), a.max(b));
    let start = glyph_start(screen, row, col);
    let cols = screen.size().1;
    let text = screen.contents_between(row, start.min(cols), end, last.saturating_add(1).min(cols));
    (!text.trim().is_empty()).then_some(text)
}

// 字节与网格列双向映射，跳过宽字符的续格。
fn line(screen: &Screen, row: u16) -> (String, Vec<(usize, u16)>) {
    let mut text = String::new();
    let mut offsets = Vec::new();
    for col in 0..screen.size().1 {
        let Some(cell) = screen.cell(row, col) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        offsets.push((text.len(), col));
        text.push_str(if cell.has_contents() {
            cell.contents()
        } else {
            " "
        });
    }
    (text, offsets)
}
pub(super) fn word(screen: &Screen, (r, c): Position) -> Option<(Position, Position)> {
    let visible = |col| {
        screen
            .cell(r, col)
            .is_some_and(|v| v.is_wide_continuation() || !v.contents().trim().is_empty())
    };
    if !visible(c) {
        return None;
    }
    let (mut a, mut b) = (c, c);
    while a > 0 && visible(a - 1) {
        a -= 1
    }
    while b + 1 < screen.size().1 && visible(b + 1) {
        b += 1
    }
    Some(((r, a), (r, b)))
}
pub(super) fn find(
    screen: &mut Screen,
    query: &str,
    previous: Option<(Position, Position)>,
    back: bool,
) -> Option<(Position, Position)> {
    if query.is_empty() {
        return None;
    }
    let (rows, cols) = screen.size();
    let original = screen.scrollback();
    let history = screen.history_len();
    let start = history - original;
    let total = history + rows as usize;
    let anchor = previous
        .map_or(start, |(a, _)| start + a.0 as usize)
        .min(total - 1);
    // 首行在回绕后再检查一次。冷页直接匹配 UTF-8，命中才解码可见行。
    for step in 0..=total {
        let index = (anchor + if back { total - step } else { step }) % total;
        if !screen.history_candidate(index, query) {
            continue;
        }
        screen.set_scrollback(history.saturating_sub(index));
        let y = index.saturating_sub(history) as u16;
        if !screen
            .rows(0, cols)
            .nth(y as usize)
            .is_some_and(|row| row.contains(query))
        {
            continue;
        }
        let (text, offsets) = line(screen, y);
        let mut found = None;
        for (byte, _) in text.match_indices(query) {
            let i = offsets.partition_point(|(b, _)| *b <= byte) - 1;
            let x = offsets[i].1;
            if step == 0
                && if back {
                    x >= previous.map_or(0, |(a, _)| a.1)
                } else {
                    previous.is_some_and(|(a, _)| x <= a.1)
                }
            {
                continue;
            }
            let j = offsets.partition_point(|(b, _)| *b < byte + query.len());
            found = Some((x, offsets.get(j).map_or(cols, |v| v.1).saturating_sub(1)));
            if !back {
                break;
            }
        }
        if let Some((x, end)) = found {
            let top = index.saturating_sub(rows as usize / 2).min(history);
            screen.set_scrollback(history - top);
            let row = (index - top) as u16;
            return Some(((row, x), (row, end)));
        }
    }
    screen.set_scrollback(original);
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_preserves_indentation_and_internal_newlines() {
        let mut p = vt100::Parser::new(5, 32, 0);
        p.process("  first line\r\n\r\n  中文".as_bytes());
        let s = p.screen();
        assert_eq!(selection_text(s, ((1, 1), (1, 20))), None);
        assert_eq!(
            selection_text(s, ((2, 5), (0, 0))).as_deref(),
            Some("  first line\n\n  中文")
        );
        assert_eq!(selection_text(s, ((2, 3), (2, 5))).as_deref(), Some("中文"));
    }
    #[test]
    fn history_search_wraps_and_respects_wide_cells() {
        let mut p = vt100::Parser::new(3, 52, 50);
        p.process("中文 key key\r\nabc\r\nxyz\r\nend".as_bytes());
        let s = p.screen_mut();
        let first = find(s, "key", None, false);
        assert_eq!(first, Some(((0, 5), (0, 7))));
        let second = find(s, "key", first, false);
        assert_eq!(second, Some(((0, 9), (0, 11))));
        assert_eq!(find(s, "key", second, true), first);
        assert!(find(s, "absent", None, false).is_none());
        assert_eq!(s.scrollback(), 1);
    }
    #[test]
    fn paths_and_urls_use_cell_positions() {
        let mut p = vt100::Parser::new(2, 80, 0);
        p.process("中文 src/a.rs:3:1 https://example.org".as_bytes());
        let hit = |pos| super::super::links::hit(p.screen(), pos, &Default::default(), 0);
        let file = hit((0, 7)).expect("file");
        assert_eq!(file.target, "src/a.rs");
        assert_eq!(file.location, Some((3, 1)));
        assert_eq!(hit((0, 22)).expect("web").target, "https://example.org");
        assert!(hit((0, 4)).is_none());
    }
}
