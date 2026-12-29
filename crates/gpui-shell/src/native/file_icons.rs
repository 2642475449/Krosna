use crate::{shell::bitmap, style::Theme};
use gpui::{div, prelude::*, rgb, Div};
use std::{collections::HashMap, path::Path, sync::LazyLock};

const SOURCE: &str = include_str!("../../assets/fileIcon.tsx");
struct Artwork {
    exact: HashMap<String, (String, u32)>,
    extensions: HashMap<String, (String, u32)>,
    folders: Vec<String>,
    styles: HashMap<String, (u32, String)>,
    excluded: Vec<&'static str>,
    excluded_color: Option<u32>,
}
// 仅提取内置资源的 SVG 字面量和映射，不执行前端代码。
fn parse() -> Artwork {
    let mut result = Artwork {
        exact: HashMap::new(),
        extensions: HashMap::new(),
        folders: vec![],
        styles: HashMap::new(),
        excluded: vec![],
        excluded_color: None,
    };
    let hex = |s: &str| u32::from_str_radix(s.split_once("#")?.1.split('"').next()?, 16).ok();
    result.excluded_color = SOURCE
        .lines()
        .find(|s| s.starts_with("const EXCLUDED_FOLDER_COLOR"))
        .and_then(hex);
    if let Some((_, body)) = SOURCE.split_once("const EXCLUDED_FOLDER_NAMES = new Set([") {
        result.excluded = body
            .lines()
            .take_while(|l| !l.contains("]);"))
            .filter_map(|l| l.split('"').nth(1))
            .collect();
    }
    if let Some((_, body)) = SOURCE.split_once("const FOLDER_STYLE_MAP:") {
        for item in body.split("};").next().unwrap_or_default().split("},") {
            let Some((name, style)) = item.rsplit_once(": {") else {
                continue;
            };
            let Some(color) = hex(style) else { continue };
            let badge = style.split('`').nth(1).unwrap_or_default();
            let name = name
                .lines()
                .last()
                .unwrap_or_default()
                .trim()
                .trim_matches('"');
            result
                .styles
                .insert(name.to_owned(), (color, badge.to_owned()));
        }
    }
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
            if name.starts_with("COLOR_") || name == "DEFAULT_FILE_COLOR" {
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
pub fn excluded(path: &Path, root: &Path, folder: bool) -> bool {
    let dir = if folder {
        path
    } else {
        path.parent().unwrap_or(root)
    };
    dir.strip_prefix(root).is_ok_and(|rel| {
        rel.iter().any(|part| {
            ART.excluded
                .contains(&part.to_string_lossy().to_ascii_lowercase().as_str())
        })
    })
}
pub fn icon(path: &Path, folder: bool, open: bool, t: Theme) -> Div {
    render(path, folder, open, false, 14., false, t)
}
pub fn quick_icon(path: &Path, folder: bool, t: Theme) -> Div {
    render(path, folder, false, false, 15., t.is_light(), t)
}
pub fn tree_icon(path: &Path, folder: bool, open: bool, excluded: bool, t: Theme) -> Div {
    render(path, folder, open, excluded, 16., false, t)
}
fn dim_color(color: u32, factor: f32) -> u32 {
    let scale = |shift: u32| ((((color >> shift) & 0xff) as f32) * factor).round() as u32;
    (scale(16) << 16) | (scale(8) << 8) | scale(0)
}
fn render(
    path: &Path,
    folder: bool,
    open: bool,
    excluded: bool,
    side: f32,
    darken_light: bool,
    t: Theme,
) -> Div {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if folder {
        if let Some(svg) = ART.folders.get(usize::from(!open)) {
            let style = ART.styles.get(&name);
            let color = if excluded {
                ART.excluded_color
                    .map(|c| rgb(if darken_light { dim_color(c, 0.78) } else { c }))
                    .unwrap_or(t.yellow)
            } else {
                style.map_or(t.folder, |(c, _)| {
                    rgb(if darken_light { dim_color(*c, 0.78) } else { *c })
                })
            };
            let svg = match style {
                Some((_, badge)) if !open && !excluded && !badge.is_empty() => {
                    svg.replace("</svg>", &format!("{badge}</svg>"))
                }
                _ => svg.clone(),
            };
            return div().text_color(color).child(bitmap(svg, side));
        }
    } else if let Some((svg, tint)) = ART
        .exact
        .get(&name)
        .or_else(|| {
            let ext = name.rsplit_once('.')?.1;
            let key = if crate::documents::picture::image_name(&name) && ext != "svg" {
                "png"
            } else {
                ext
            };
            ART.extensions.get(key)
        })
    {
        let tint = if darken_light {
            dim_color(*tint, 0.78)
        } else {
            *tint
        };
        return div()
            .text_color(rgb(tint))
            .child(bitmap(svg.clone(), side));
    }
    div().text_color(t.muted).child(crate::shell::symbol(
        if folder { "files" } else { "file" },
        side,
    ))
}

#[test]
fn extracts_native_artwork() {
    assert_eq!(ART.folders.len(), 2);
    assert!(!ART.styles["src"].1.is_empty());
    assert!(ART.styles.contains_key(".github"));
    assert!(excluded(
        Path::new("a/dist/src/file.ts"),
        Path::new("a"),
        false
    ));
    assert!(!excluded(Path::new("a/build"), Path::new("a"), false));
    for ext in [
        "rs", "md", "ts", "js", "json", "tsx", "png", "doc", "docx", "ppt", "pptx", "pdf", "xls",
        "xlsx", "csv", "rb", "lua", "c", "cpp", "h", "hpp", "cc", "cs", "dart", "kt", "kts",
        "graphql", "gql", "astro", "php", "svelte", "swift", "ini", "conf", "yaml", "yml", "xml",
        "jsp", "zip", "tar", "vue", "html", "htm", "css", "scss", "less", "toml", "go", "java",
        "sh", "ps1", "bat", "svg", "log", "woff", "woff2", "ttf", "otf",
    ] {
        let (svg, tint) = &ART.extensions[ext];
        assert!(crate::icons::control_icon(svg, 21, *tint).is_some());
    }
    assert!(ART.exact.contains_key("package.json"));
    for name in [
        ".gitignore",
        ".gitattributes",
        ".gitmodules",
        ".dockerignore",
        "dockerfile",
        "pnpm-lock.yaml",
        "cargo.toml",
        "tsconfig.json",
        "jsconfig.json",
        "license",
        "copying",
    ] {
        let (svg, tint) = &ART.exact[name];
        assert!(crate::icons::control_icon(svg, 21, *tint).is_some());
    }
}

pub fn language(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "ts" | "mts" | "cts" => "TypeScript",
            "tsx" => "TypeScript JSX",
            "js" | "cjs" | "mjs" => "JavaScript",
            "jsx" => "JavaScript JSX",
            "rs" => "Rust",
            "py" => "Python",
            "html" => "HTML",
            "css" => "CSS",
            "json" | "jsonc" => "JSON",
            "yaml" | "yml" => "YAML",
            "toml" => "TOML",
            "md" | "markdown" => "Markdown",
            "go" => "Go",
            "c" => "C",
            "cpp" | "hpp" => "C++",
            "cs" => "C#",
            "java" => "Java",
            "ps1" => "PowerShell",
            "sh" => "Shell",
            "sql" => "SQL",
            "xml" => "XML",
            "vue" => "Vue",
            _ => return None,
        },
    )
}
