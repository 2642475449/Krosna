use super::*;

const TAB_COLUMNS: usize = 4;

// Many programming fonts substitute operators through calt rather than liga.
// Leave rlig alone: required shaping matters for non-Latin identifiers.
const CODE_FEATURES: [DWRITE_FONT_FEATURE_TAG; 5] = [
    DWRITE_FONT_FEATURE_TAG_STANDARD_LIGATURES,
    DWRITE_FONT_FEATURE_TAG_CONTEXTUAL_LIGATURES,
    DWRITE_FONT_FEATURE_TAG_CONTEXTUAL_ALTERNATES,
    DWRITE_FONT_FEATURE_TAG_DISCRETIONARY_LIGATURES,
    DWRITE_FONT_FEATURE_TAG_HISTORICAL_LIGATURES,
];

fn features(dw: &IDWriteFactory, joined: bool) -> Result<IDWriteTypography> {
    unsafe {
        let typography = dw.CreateTypography()?;
        for name in CODE_FEATURES {
            // Opting in enables ordinary programming ligatures, never historical forms.
            typography.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: name,
                parameter: u32::from(
                    joined && name != DWRITE_FONT_FEATURE_TAG_HISTORICAL_LIGATURES,
                ),
            })?;
        }
        Ok(typography)
    }
}

pub(super) struct Typography {
    // Reuse immutable OpenType configurations for all lines and completions.
    plain: IDWriteTypography,
    joined: IDWriteTypography,
    pub code: IDWriteTextFormat,
    pub numbers: IDWriteTextFormat,
    pub cell: f32,
    pub digit: f32,
    pub height: f32,
}

impl Typography {
    pub fn apply(&self, layout: &IDWriteTextLayout, units: usize, ligatures: bool) -> Result<()> {
        if units == 0 {
            return Ok(());
        }
        let range = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: units.try_into()?,
        };
        let typography = if ligatures { &self.joined } else { &self.plain };
        unsafe {
            layout.SetTypography(typography, range)?;
        }
        Ok(())
    }

    pub fn new(
        dw: &IDWriteFactory,
        face: Option<&font::CodeFont>,
        size: f32,
        scale: f32,
    ) -> Result<Self> {
        let code = View::code_font(dw, size, face)?;
        let numbers = View::code_font(dw, (size * 0.88).max(9.), face)?;
        let snap = |v: f32| (v * scale).round() / scale;
        let height = snap(size * 1.58);
        unsafe {
            // Use one measured baseline for the entire view, including fallback
            // glyphs. Otherwise adding CJK or emoji can move the Latin text.
            let measure = |format: &IDWriteTextFormat| -> Result<(f32, DWRITE_LINE_METRICS)> {
                let layout = dw.CreateTextLayout(&[b'0' as u16; 10], format, 4096., height)?;
                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics)?;
                let mut lines = [DWRITE_LINE_METRICS::default()];
                layout.GetLineMetrics(Some(&mut lines), &mut 0)?;
                Ok((metrics.width / 10., lines[0]))
            };
            let (cell, line) = measure(&code)?;
            let (digit, _) = measure(&numbers)?;
            let baseline = snap(line.baseline + (height - line.height) * 0.5);
            for format in [&code, &numbers] {
                format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, height, baseline)?;
            }
            code.SetIncrementalTabStop(cell * TAB_COLUMNS as f32)?;
            Ok(Self {
                plain: features(dw, false)?,
                joined: features(dw, true)?,
                code,
                numbers,
                cell,
                digit,
                height,
            })
        }
    }
}

// Each tab advances to a four-cell stop. Space-only blocks can use two- or
// four-space indentation. Skip hanging partial levels and limit pathological
// whitespace prefixes. The guide x positions come from DirectWrite, so mixed
// tabs, odd font sizes and fallback fonts agree with actual text hit testing.
pub(super) fn guides(layout: &IDWriteTextLayout, text: &str, step: usize) -> Result<Vec<f32>> {
    let mut positions = Vec::new();
    let mut col = 0;
    let mut begin = 0;
    for (i, b) in text.bytes().take(512).enumerate() {
        match b {
            b' ' => col += 1,
            b'\t' => col += TAB_COLUMNS - col % TAB_COLUMNS,
            _ => break,
        }
        if col % step == 0 {
            let mut x = 0.;
            unsafe {
                layout.HitTestTextPosition(
                    begin,
                    false,
                    &mut x,
                    &mut 0.,
                    &mut Default::default(),
                )?;
            }
            positions.push(x);
            begin = i as u32 + 1;
        }
    }
    Ok(positions)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn code_features_reach_last_utf16_unit_and_restore_on_toggle() -> Result<()> {
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let face = font::CodeFont::load(&dw)?;
            let style = Typography::new(&dw, Some(&face), 14., 1.)?;
            let text: Vec<_> = "中文🦀 => === != ...".encode_utf16().collect();
            let layout = dw.CreateTextLayout(&text, &style.code, 4096., style.height)?;
            for joined in [false, true, false] {
                style.apply(&layout, text.len(), joined)?;
                let mut settings = None;
                let mut range = DWRITE_TEXT_RANGE::default();
                layout.GetTypography(text.len() as u32 - 1, &mut settings, Some(&mut range))?;
                assert_eq!((range.startPosition, range.length), (0, text.len() as u32));
                let settings = settings.expect("typography assigned");
                assert_eq!(settings.GetFontFeatureCount(), CODE_FEATURES.len() as u32);
                for (i, name) in CODE_FEATURES.into_iter().enumerate() {
                    let value = settings.GetFontFeature(i as u32)?;
                    assert_eq!(value.nameTag, name);
                    assert_eq!(
                        value.parameter,
                        u32::from(joined && name != DWRITE_FONT_FEATURE_TAG_HISTORICAL_LIGATURES)
                    );
                }
            }
            Ok(())
        }
    }
    #[test]
    fn plain_ascii_source_keeps_individual_operator_clusters() -> Result<()> {
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let face = font::CodeFont::load(&dw)?;
            let style = Typography::new(&dw, Some(&face), 14., 1.)?;
            for sample in ["", "ffi fl => && -> !== === ... :: ++ <= >= ||"] {
                let units: Vec<_> = sample.encode_utf16().collect();
                let layout = dw.CreateTextLayout(&units, &style.code, 4096., style.height)?;
                style.apply(&layout, units.len(), false)?;
                let mut clusters = [DWRITE_CLUSTER_METRICS::default(); 64];
                let mut count = 0;
                layout.GetClusterMetrics(Some(&mut clusters), &mut count)?;
                assert_eq!(count as usize, units.len());
                assert!(clusters[..count as usize]
                    .iter()
                    .all(|cluster| cluster.length == 1));
            }
            Ok(())
        }
    }
    #[test]
    fn measured_stops_align_with_spaces_and_gutter_across_zoom_levels() -> Result<()> {
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let face = font::CodeFont::load(&dw)?;
            for (size, scale) in [(12., 1.), (13., 1.25), (16., 1.5), (19., 2.)] {
                let style = Typography::new(&dw, Some(&face), size, scale)?;
                let layout = |text: &str| {
                    dw.CreateTextLayout(
                        &text.encode_utf16().collect::<Vec<_>>(),
                        &style.code,
                        4096.,
                        style.height,
                    )
                };
                let tabs = "\t\tlet x = 1;";
                let mixed = "  \t    let x = 1;";
                let positions = guides(&layout(tabs)?, tabs, 4)?;
                assert_eq!(positions.len(), 2);
                assert!((positions[1] - 4. * style.cell).abs() < 0.01);
                let spaces = guides(&layout(mixed)?, mixed, 4)?;
                assert!((spaces[1] - positions[1]).abs() < 0.01);
                let two = "      const";
                assert_eq!(guides(&layout(two)?, two, 2)?.len(), 3);
                assert!((style.height * scale - (style.height * scale).round()).abs() < 0.01);
                assert!(style.digit <= style.cell);
            }
            Ok(())
        }
    }
}
