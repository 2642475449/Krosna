use crate::{shell::bitmap, style::Theme};
use gpui::{div, prelude::*, rgb, Div};
use std::{collections::HashMap, path::Path, sync::LazyLock};

const SOURCE: &str = include_str!("../../../../src/lib/fileIcon.tsx");
struct Artwork {
    exact: HashMap<String, (String, u32)>,
    extensions: HashMap<String, (String, u32)>,
    folders: Vec<String>,
}
// 仅提取内置资源的 SVG 字面量和映射，不执行前端代码。
fn parse() -> Artwork {
    let mut result = Artwork {
        exact: HashMap::new(),
        extensions: HashMap::new(),
        folders: vec![],
    };
    for folder in SOURCE
        .split("function createFolderSvg")
        .nth(1)
        .unwrap_or_default()
        .split("return `")
        .skip(1)
        .take(2)
    {
        if let Some((svg, _)) = folder.split_once('`') {
            result.folders.push(
                svg.replace("${badge}", "")
                    .replace("<svg ", r#"<svg xmlns="http://www.w3.org/2000/svg" "#),
            );
        }
    }
    let mut icons = HashMap::new();
    for item in SOURCE.split("const SVG_").skip(1) {
        if let Some((name, rest)) = item.split_once(" = iconSvg(") {
            if let Some(svg) = rest.split('`').nth(1) {
                icons.insert(name,format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none">{svg}</svg>"#));
            }
        }
    }
    let mut colors = HashMap::new();
    for line in SOURCE.lines() {
        if let Some((name, value)) = line
            .strip_prefix("const ")
            .and_then(|s| s.split_once(" = "))
        {
            if name.starts_with("COLOR_") {
                colors.insert(name, value.trim_end_matches(';'));
            }
        }
    }
    for (key, map) in [
        ("const EXACT_FILE_MAP", &mut result.exact),
        ("const EXTENSION_MAP", &mut result.extensions),
    ] {
        let Some(body) = SOURCE.split(key).nth(1).and_then(|s| s.split("};").next()) else {
            continue;
        };
        for line in body.lines() {
            let Some((name, rest)) = line.trim().split_once(": { svg: SVG_") else {
                continue;
            };
            let Some((icon, color)) = rest.split_once(", color: ") else {
                continue;
            };
            let color = color.split([',', ' ']).next().unwrap_or_default();
            let color = colors
                .get(color)
                .copied()
                .unwrap_or(color)
                .trim_matches('"')
                .trim_start_matches('#');
            if let (Some(svg), Ok(tint)) = (icons.get(icon), u32::from_str_radix(color, 16)) {
                map.insert(name.trim_matches('"').to_lowercase(), (svg.clone(), tint));
            }
        }
    }
    result
}
static ART: LazyLock<Artwork> = LazyLock::new(parse);
pub fn icon(path: &Path, folder: bool, open: bool, t: Theme) -> Div {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if folder {
        if let Some(svg) = ART.folders.get(usize::from(!open)) {
            let color = match name.as_str() {
                "node_modules" | "dist" | "target" | "build" => t.yellow,
                "src" | ".vscode" => t.accent,
                "public" => t.green,
                _ => t.muted,
            };
            return div().text_color(color).child(bitmap(svg.clone(), 14.));
        }
    } else if let Some((svg, tint)) = ART
        .exact
        .get(&name)
        .or_else(|| ART.extensions.get(name.rsplit_once('.')?.1))
    {
        return div().text_color(rgb(*tint)).child(bitmap(svg.clone(), 14.));
    }
    div().text_color(t.muted).child(crate::shell::symbol(
        if folder { "files" } else { "file" },
        14.,
    ))
}

#[test]
fn extracts_native_artwork() {
    assert_eq!(ART.folders.len(), 2);
    for ext in ["rs", "md", "ts", "json", "tsx", "png"] {
        let (svg, tint) = &ART.extensions[ext];
        assert!(crate::icons::control_icon(svg, 21, *tint).is_some());
    }
    assert!(ART.exact.contains_key("package.json"));
}
