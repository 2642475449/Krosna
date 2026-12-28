use crate::{git::details::badge_colors, ui};
use gpui::{img, prelude::*, px, rgb, Div, Image, ImageFormat, SharedString};
use std::sync::Arc;

pub(super) struct Shield {
    pub text: SharedString,
    label: Option<SharedString>,
    color: u32,
    label_color: u32,
    logo: Option<Arc<Image>>,
    square: bool,
}

fn color(value: &str) -> Option<u32> {
    Some(match value {
        "blue" => 0x007ec6,
        "brightgreen" => 0x44cc11,
        "green" => 0x97ca00,
        "yellowgreen" => 0xa4a61d,
        "yellow" => 0xdfb317,
        "orange" => 0xfe7d37,
        "red" => 0xe05d44,
        "lightgrey" | "lightgray" => 0x9f9f9f,
        "grey" | "gray" => 0x555555,
        "white" => 0xffffff,
        "black" => 0,
        s if s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()) => {
            u32::from_str_radix(s, 16).ok()?
        }
        _ => return None,
    })
}

// Simple Icons 11.15.0 (CC0), https://github.com/simple-icons/simple-icons/tree/11.15.0/icons
fn logo(name: &str, tint: u32) -> Option<Arc<Image>> {
    let svg = match name {
        "tauri" => include_str!("icons/tauri.svg"),
        "react" => include_str!("icons/react.svg"),
        "rust" => include_str!("icons/rust.svg"),
        "typescript" => include_str!("icons/typescript.svg"),
        "windows" => include_str!("icons/windows.svg"),
        _ => return None,
    };
    let svg = svg.replacen("<svg ", &format!("<svg fill=\"#{tint:06x}\" "), 1);
    Some(Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        svg.into_bytes(),
    )))
}

fn decode(raw: &str) -> Option<SharedString> {
    let raw = raw
        .replace("__", "%5F")
        .replace('_', " ")
        .replace('+', "%2B")
        .replace('&', "%26")
        .replace('=', "%3D");
    let (value, _) = url::form_urlencoded::parse(raw.as_bytes()).next()?;
    (!value.is_empty() && !value.chars().any(char::is_control)).then(|| value.into_owned().into())
}

impl Shield {
    // 只解释静态徽章，不请求远程图片或加载 URL 指定的外部图标。
    pub fn parse(src: &str) -> Option<Self> {
        if src.len() > 1024 || !src.starts_with("https://img.shields.io/badge/") {
            return None;
        }
        let url = url::Url::parse(src).ok()?;
        let path = url.path().strip_prefix("/badge/")?;
        if path.contains('/') {
            return None;
        }
        let path = path.replace("--", "%2D");
        let (caption, fill) = path.rsplit_once('-')?;
        let (label, message) = match caption.split_once('-') {
            Some(("", text)) => (None, text),
            Some((prefix, text)) => (Some(decode(prefix)?), text),
            None => (None, caption),
        };
        Self::styled(&url, label, decode(message)?, color(fill))
    }

    pub(super) fn from_json(url: &url::Url, bytes: &[u8]) -> Option<Self> {
        #[derive(serde::Deserialize)]
        struct Response {
            #[serde(default)]
            label: String,
            message: String,
            #[serde(default)]
            color: String,
        }
        let data: Response = serde_json::from_slice(bytes).ok()?;
        if data.message.trim().is_empty()
            || [&data.label, &data.message]
                .iter()
                .any(|s| s.chars().count() > 128 || s.chars().any(char::is_control))
        {
            return None;
        }
        let bg = color(data.color.trim_start_matches('#')).unwrap_or(0x555555);
        Self::styled(
            url,
            (!data.label.is_empty()).then(|| data.label.into()),
            data.message.into(),
            Some(bg),
        )
    }

    fn styled(
        url: &url::Url,
        mut label: Option<SharedString>,
        text: SharedString,
        mut bg: Option<u32>,
    ) -> Option<Self> {
        let mut label_color = 0x555555;
        let mut icon = None;
        let mut tint = 0xffffff;
        let mut square = false;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "style" => square = value == "flat-square",
                "label" => label = (!value.is_empty()).then(|| value.into_owned().into()),
                "color" => bg = color(&value),
                "labelColor" => label_color = color(&value)?,
                "logo" => icon = Some(value),
                "logoColor" => tint = color(&value).unwrap_or(tint),
                _ => {}
            }
        }
        Some(Self {
            text,
            label,
            color: bg?,
            label_color,
            logo: icon.and_then(|name| logo(&name, tint)),
            square,
        })
    }

    pub fn render(&self) -> Div {
        let segment = |text: SharedString, fill, with_logo: bool| {
            let (bg, fg) = badge_colors(fill, rgb(0), rgb(0xffffff));
            ui::row()
                .h(px(20.))
                .px(px(6.))
                .gap(px(4.))
                .bg(bg)
                .text_color(fg)
                .text_size(px(12.))
                .line_height(px(20.))
                .whitespace_nowrap()
                .when_some(self.logo.clone().filter(|_| with_logo), |d, image| {
                    d.child(img(image).size(px(14.)))
                })
                .child(text)
        };
        ui::row()
            .when(!self.square, |d| d.rounded(px(3.)).overflow_hidden())
            .when_some(self.label.clone(), |d, label| {
                d.child(segment(label, self.label_color, true))
            })
            .child(segment(self.text.clone(), self.color, self.label.is_none()))
    }
}

#[test]
fn static_badge_decodes_segments_and_ignores_unknown_icons() {
    let badge = Shield::parse("https://img.shields.io/badge/build_status-passed--v2-brightgreen?logo=unknown&style=flat-square").expect("static badge");
    assert_eq!(badge.label.as_deref(), Some("build status"));
    assert_eq!(badge.text.as_ref(), "passed-v2");
    assert_eq!(badge.color, 0x44cc11);
    assert!(badge.square && badge.logo.is_none());
    assert!(Shield::parse("https://img.shields.io/github/stars/a/b").is_none());
    assert!(Shield::parse("https://example.org/badge/test-blue").is_none());
    assert!(Shield::parse("https://img.shields.io/badge/test-invalid").is_none());
}

#[test]
fn native_readme_badges_and_legacy_icons() {
    let root = std::path::Path::new(".");
    let doc = super::markdown(include_str!("../../../../../../README.md"), root, root);
    let badges: Vec<_> = doc
        .iter()
        .flat_map(|b| &b.parts)
        .filter_map(|p| match p {
            super::Part::Shield(s) => Some(s),
            _ => None,
        })
        .collect();
    assert!(badges.len() >= 2);
    assert!(badges[..2].iter().all(|s| s.square && s.logo.is_some()));
    assert_eq!(badges[0].text.as_ref(), "Rust");
    assert_eq!(badges[1].color, 0x0078d6);

    // 保留旧技术栈徽章的离线渲染覆盖，不要求当前说明文档继续使用旧徽章。
    let legacy = ["Tauri_2-24C8DB?style=flat-square&logo=tauri",
        "React_19-61DAFB?style=flat-square&logo=react",
        "TypeScript-3178C6?style=flat-square&logo=typescript"];
    for badge in legacy {
        let shield = Shield::parse(&format!("https://img.shields.io/badge/{badge}")).expect("legacy badge");
        assert!(shield.square && shield.logo.is_some());
    }
    let md = super::markdown(
        "![Version](https://img.shields.io/badge/v2.0-blue)",
        root,
        root,
    );
    assert_eq!(md[0].plain(), "v2.0");
}
