//! 方块按单元格的八分之一定位，避免字形侧边距和行距切断图案。
use gpui::{fill, point, px, rgb, size, Bounds, Pixels, Point, Window};

fn blocks(ch: char, mut rect: impl FnMut(u8, u8, u8, u8)) -> bool {
    match ch {
        '▀' => rect(0, 0, 8, 4),
        '▁'..='█' => rect(0, ('█' as u32 - ch as u32) as u8, 8, 8),
        '▉'..='▏' => rect(0, 0, ('▏' as u32 - ch as u32 + 1) as u8, 8),
        '▐' => rect(4, 0, 8, 8),
        '▔' => rect(0, 0, 8, 1),
        '▕' => rect(7, 0, 8, 8),
        '▖'..='▟' => {
            // 从左上到右下，按行编码四个象限。
            let mask = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][ch as usize - '▖' as usize];
            for i in 0..4 {
                if mask & (1 << i) != 0 {
                    let x = i % 2 * 4;
                    let y = i / 2 * 4;
                    rect(x, y, x + 4, y + 4);
                }
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn paint(
    text: &str,
    pos: Point<Pixels>,
    w: Pixels,
    h: Pixels,
    fg: u32,
    window: &mut Window,
) -> bool {
    if text.len() != 3 {
        return false;
    }
    let Some(ch) = text.chars().next().filter(|c| c.len_utf8() == 3) else {
        return false;
    };
    let scale = window.scale_factor();
    let snap = |p: Pixels| px((f32::from(p) * scale).round() / scale);
    let x = |i: u8| snap(pos.x + w * (i as f32 / 8.));
    let y = |i: u8| snap(pos.y + h * (i as f32 / 8.));
    let mut color = rgb(fg);
    if matches!(ch, '░'..='▓') {
        color.a = (ch as u32 - '░' as u32 + 1) as f32 / 4.;
        window.paint_quad(fill(Bounds::new(pos, size(w, h)), color));
        return true;
    }
    let mut quad =
        |l, t, r, b| window.paint_quad(fill(Bounds::new(point(l, t), size(r - l, b - t)), color));
    if blocks(ch, |l, t, r, b| quad(x(l), y(t), x(r), y(b))) {
        return true;
    }
    // 轻线框的四向连接，笔画在相邻单元格边缘相接。
    let arms = match ch {
        '─' => 3,
        '│' => 12,
        '┌' => 10,
        '┐' => 9,
        '└' => 6,
        '┘' => 5,
        '├' => 14,
        '┤' => 13,
        '┬' => 11,
        '┴' => 7,
        '┼' => 15,
        _ => return false,
    };
    let stroke = px((scale * f32::from(h) / 16.).round().max(1.) / scale);
    let l = snap(pos.x + (w - stroke) / 2.);
    let t = snap(pos.y + (h - stroke) / 2.);
    if arms & 3 != 0 {
        quad(
            if arms & 1 != 0 { x(0) } else { l },
            t,
            if arms & 2 != 0 { x(8) } else { l + stroke },
            t + stroke,
        );
    }
    if arms & 12 != 0 {
        quad(
            l,
            if arms & 4 != 0 { y(0) } else { t },
            l + stroke,
            if arms & 8 != 0 { y(8) } else { t + stroke },
        );
    }
    true
}

#[test]
fn block_coverage() {
    for (c, area) in [
        ('█', 64),
        ('▐', 32),
        ('▛', 48),
        ('▜', 48),
        ('▝', 16),
        ('▚', 32),
        ('▏', 8),
        ('▇', 56),
    ] {
        let mut pixels = 0;
        assert!(blocks(c, |l, t, r, b| pixels += (r - l) * (b - t)));
        assert_eq!(pixels, area);
    }
    assert!(!blocks('中', |_, _, _, _| panic!()));
}
