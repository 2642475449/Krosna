use super::Position;
use crate::style::{Theme, THEMES};
use vt100::Screen;
#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub fg: u32,
    pub bg: u32,
    pub accent: u32,
    pub selected: u32,
    pub basic: [u32; 16],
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
        }
    }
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
pub(super) fn link(screen: &Screen, (row, col): Position) -> Option<String> {
    let (text, offsets) = line(screen, row);
    let byte = offsets.iter().rev().find(|(_, c)| *c <= col)?.0;
    if text[byte..].starts_with(char::is_whitespace) {
        return None;
    }
    let boundary = |ch: char| ch.is_whitespace() || matches!(ch, '"' | '\'' | '<' | '>' | '\x60');
    let token = format!(
        "{}{}",
        text[..byte].rsplit(boundary).next()?,
        text[byte..].split(boundary).next()?
    );
    let token = token.trim_matches(['(', ')', '[', ']', ',', ';', '。']);
    (!token.is_empty()).then(|| token.to_owned())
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
    let (rows, _) = screen.size();
    let original = screen.scrollback();
    screen.set_scrollback(usize::MAX);
    let history = screen.scrollback();
    let start = history - original;
    let pivot = previous.map(|(a, _)| (start + a.0 as usize, a.1));
    let (mut first, mut last, mut before, mut after) = (None, None, None, None);
    let mut base = 0;
    loop {
        screen.set_scrollback(history - base);
        let count = if base == history {
            rows as usize
        } else {
            (history - base).min(rows as usize)
        };
        for (y, row) in screen.rows(0, screen.size().1).take(count).enumerate() {
            if !row.contains(query) {
                continue;
            }
            let (text, offsets) = line(screen, y as u16);
            for (byte, _) in text.match_indices(query) {
                let i = offsets.partition_point(|(b, _)| *b < byte);
                let j = offsets.partition_point(|(b, _)| *b < byte + query.len());
                let Some(&(_, x)) = offsets.get(i) else {
                    continue;
                };
                let hit = (
                    base + y,
                    x,
                    offsets
                        .get(j)
                        .map_or(screen.size().1, |v| v.1)
                        .saturating_sub(1),
                );
                first.get_or_insert(hit);
                last = Some(hit);
                if (hit.0, x) < pivot.unwrap_or((start, 0)) {
                    before = Some(hit);
                }
                if pivot.map_or(hit.0 >= start, |p| (hit.0, x) > p) {
                    after.get_or_insert(hit);
                }
            }
        }
        if base == history {
            break;
        }
        base += count;
    }
    let found = if back {
        before.or(last)
    } else {
        after.or(first)
    };
    if let Some((index, x, end)) = found {
        let top = index.saturating_sub(rows as usize / 2).min(history);
        screen.set_scrollback(history - top);
        let row = (index - top) as u16;
        Some(((row, x), (row, end)))
    } else {
        screen.set_scrollback(original);
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(link(p.screen(), (0, 7)).as_deref(), Some("src/a.rs:3:1"));
        assert_eq!(
            link(p.screen(), (0, 22)).as_deref(),
            Some("https://example.org")
        );
        assert!(link(p.screen(), (0, 4)).is_none());
    }
}
