//! Office Open XML 共用的压缩包内资源读取。所有目标都在包内解析。
use super::picture::Picture;
use gpui::Rgba;
use roxmltree::{Document as Xml, Node, ParsingOptions};
use std::{collections::HashMap, fs::File, io::Read};
pub(super) type Archive = zip::ZipArchive<File>;

pub(super) fn xml(source: &str) -> Option<Xml<'_>> {
    Xml::parse_with_options(
        source,
        ParsingOptions {
            nodes_limit: 120_000,
            ..Default::default()
        },
    )
    .ok()
}

pub(super) fn part(archive: &mut Archive, path: &str, budget: &mut u64) -> Option<String> {
    let mut data = String::new();
    archive
        .by_name(path)
        .ok()?
        .take(*budget + 1)
        .read_to_string(&mut data)
        .ok()?;
    *budget = budget.checked_sub(data.len() as u64)?;
    Some(data)
}

pub(super) fn attr<'a>(n: Node<'a, '_>, key: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == key).map(|a| a.value())
}

pub(super) fn child<'a, 'b>(n: Node<'a, 'b>, tag: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|c| c.tag_name().name() == tag)
}

pub(super) fn value<'a>(n: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    attr(child(n, tag)?, "val")
}

pub(super) fn enabled(n: Node<'_, '_>) -> bool {
    !matches!(attr(n, "val"), Some("0" | "false" | "off"))
}

pub(super) fn number(n: Node<'_, '_>, key: &str) -> Option<f32> {
    Some(attr(n, key)?.parse::<u32>().ok()? as f32)
}

pub(super) fn color(s: &str) -> Option<Rgba> {
    (s.len() == 6).then(|| u32::from_str_radix(s, 16).ok().map(gpui::rgb))?
}

pub(super) fn relationships(source: &str, base: &str) -> HashMap<String, String> {
    let Some(tree) = xml(source) else {
        return HashMap::new();
    };
    tree.root_element()
        .children()
        .filter_map(|n| {
            if attr(n, "TargetMode") == Some("External") {
                return None;
            }
            let target = attr(n, "Target")?;
            if target.contains([':', '\\']) || target.len() > 2048 || target.starts_with("//") {
                return None;
            }
            let mut path: Vec<_> = if target.starts_with('/') {
                Vec::new()
            } else {
                base.split('/').collect()
            };
            for part in target.trim_start_matches('/').split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        path.pop()?;
                    }
                    _ => path.push(part),
                }
            }
            Some((attr(n, "Id")?.to_owned(), path.join("/")))
        })
        .collect()
}

pub(super) fn links(
    archive: &mut Archive,
    file: &str,
    budget: &mut u64,
) -> HashMap<String, String> {
    let Some((base, name)) = file.rsplit_once('/') else {
        return HashMap::new();
    };
    let path = format!("{base}/_rels/{name}.rels");
    relationships(&part(archive, &path, budget).unwrap_or_default(), base)
}

pub(super) struct Media {
    images: HashMap<String, Picture>,
    bytes: u64,
    pixels: f32,
    attempts: usize,
}
impl Media {
    pub(super) fn new() -> Self {
        Self {
            images: HashMap::new(),
            bytes: 16 * 1024 * 1024,
            pixels: 24_000_000.,
            attempts: 64,
        }
    }
    pub(super) fn load(&mut self, archive: &mut Archive, path: &str) -> Option<Picture> {
        if let Some(pic) = self.images.get(path) {
            return Some(pic.clone());
        }
        if self.pixels <= 0. || self.attempts == 0 {
            return None;
        }
        self.attempts -= 1;
        let file = archive.by_name(path).ok()?;
        let size = file.size();
        self.bytes = self.bytes.checked_sub(size)?;
        let pic = Picture::decode(file, false, size).ok()?;
        self.pixels -= pic.natural[0] * pic.natural[1];
        if self.pixels < 0. {
            return None;
        }
        self.images.insert(path.to_owned(), pic.clone());
        Some(pic)
    }
}
