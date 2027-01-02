use super::{Shield, Workbench};
use crate::network_proxy::{https_client_builder, NetworkProxySettings};
use gpui::{prelude::*, Context};
use std::{
    collections::HashMap,
    io::Read,
    sync::{Arc, Mutex},
    time::Duration,
};
use url::Url;

const MAX_BADGES: usize = 8;
const MAX_BYTES: u64 = 16 * 1024;

// 文档持有缓存，关闭或重新解析后，迟到的响应不能覆盖新文档。
#[derive(Default)]
pub(super) struct Badges(HashMap<Url, Arc<Badge>>);

impl Badges {
    pub fn get(&mut self, src: &str) -> Option<Arc<Badge>> {
        if src.len() > 2048 || !src.starts_with("https://img.shields.io/") {
            return None;
        }
        let mut url = Url::parse(src).ok()?;
        if url.path().ends_with('/')
            || url.path().starts_with("/badge/") && !url.path().starts_with("/badge/dynamic/")
        {
            return None;
        }
        url.set_fragment(None);
        let path = url
            .path()
            .trim_end_matches(".svg")
            .trim_end_matches(".png")
            .trim_end_matches(".json");
        url.set_path(&format!("{path}.json"));
        if let Some(badge) = self.0.get(&url) {
            return Some(badge.clone());
        }
        if self.0.len() >= MAX_BADGES {
            return None;
        }
        let badge = Arc::new(Badge {
            url: url.clone(),
            state: Default::default(),
        });
        self.0.insert(url, badge.clone());
        Some(badge)
    }
}

pub(super) struct Badge {
    url: Url,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    active: bool,
    value: Option<Arc<Shield>>,
}

fn fetch(url: &Url, proxy: &NetworkProxySettings) -> Option<Shield> {
    let client = https_client_builder(proxy, Duration::from_secs(8))
        .ok()?
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let response = client.get(url.clone()).send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut bytes = Vec::new();
    response.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > MAX_BYTES as usize {
        return None;
    }
    Shield::from_json(url, &bytes)
}

impl Badge {
    pub fn load(
        self: &Arc<Self>,
        proxy: &NetworkProxySettings,
        cx: &Context<Workbench>,
    ) -> Option<Arc<Shield>> {
        let mut state = self.state.lock().ok()?;
        if !state.active {
            state.active = true;
            let weak = Arc::downgrade(self);
            let url = self.url.clone();
            let proxy = proxy.clone();
            let job = cx.background_spawn(async move { fetch(&url, &proxy) });
            cx.spawn(async move |view, cx| {
                let result = job.await;
                let delay = if result.is_some() { 300 } else { 60 };
                {
                    let Some(badge) = weak.upgrade() else { return };
                    if let Some(value) = result {
                        if let Ok(mut state) = badge.state.lock() {
                            state.value = Some(Arc::new(value));
                        }
                    } else {
                        eprintln!("Markdown badge unavailable (img.shields.io)");
                    }
                }
                if view.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
                // 到期只通知重绘。隐藏标签不会主动发起下一轮请求。
                cx.background_executor()
                    .timer(Duration::from_secs(delay))
                    .await;
                if let Some(badge) = weak.upgrade() {
                    if let Ok(mut state) = badge.state.lock() {
                        state.active = false;
                    }
                    let _ = view.update(cx, |_, cx| cx.notify());
                }
            })
            .detach();
        }
        state.value.clone()
    }
}

#[test]
fn dynamic_urls_are_confined_bounded_and_deduplicated() {
    let mut badges = Badges::default();
    for bad in [
        "https://img.shields.io.evil.test/github/stars/a/b",
        "http://img.shields.io/foo",
        "https://img.shields.io@localhost/x",
        "https://img.shields.io/badge/version-blue",
    ] {
        assert!(badges.get(bad).is_none());
    }
    let a = badges
        .get("https://img.shields.io/github/stars/a/b.svg?style=flat-square")
        .expect("badge");
    assert_eq!(
        a.url.as_str(),
        "https://img.shields.io/github/stars/a/b.json?style=flat-square"
    );
    assert!(Arc::ptr_eq(
        &a,
        &badges
            .get("https://img.shields.io/github/stars/a/b?style=flat-square")
            .expect("same badge")
    ));
    assert_eq!(
        Shield::from_json(
            &a.url,
            br##"{"label":"stars","message":"123","color":"#007ec6"}"##
        )
        .expect("json")
        .text
        .as_ref(),
        "123"
    );
    assert!(Shield::from_json(&a.url, b"<svg/>").is_none());
    for i in 1..MAX_BADGES {
        assert!(badges
            .get(&format!("https://img.shields.io/npm/v/pkg{i}"))
            .is_some());
    }
    assert!(badges
        .get("https://img.shields.io/npm/v/overflow")
        .is_none());
}

#[test]
#[ignore = "requires live Shields.io"]
fn live_badge() {
    let badge = Badges::default()
        .get("https://img.shields.io/github/stars/rust-lang/rust")
        .expect("badge");
    let result = fetch(&badge.url, &NetworkProxySettings::default()).expect("live badge");
    assert!(!result.text.is_empty());
}

#[derive(Default)]
pub(super) struct Pictures(HashMap<Url, Arc<Picture>>);

impl Pictures {
    pub fn get(&mut self, src: &str) -> Option<Arc<Picture>> {
        if src.len() > 2048 {
            return None;
        }
        let mut url = Url::parse(src).ok()?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        url.set_fragment(None);
        if let Some(picture) = self.0.get(&url) {
            return Some(picture.clone());
        }
        if self.0.len() >= 32 {
            return None;
        }
        let picture = Arc::new(Picture {
            url: url.clone(),
            state: Mutex::new(PictureState::Ready),
        });
        self.0.insert(url, picture.clone());
        Some(picture)
    }
}

pub(super) struct Picture {
    url: Url,
    state: Mutex<PictureState>,
}

#[derive(Clone)]
enum PictureState {
    Ready,
    Loading,
    Failed,
    Loaded(Arc<gpui::Image>, f32),
}

fn fetch_picture(url: &Url, proxy: &NetworkProxySettings) -> Option<(Arc<gpui::Image>, f32)> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let client = https_client_builder(proxy, Duration::from_secs(10))
        .ok()?
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let response = client
        .get(url.clone())
        .send()
        .ok()?
        .error_for_status()
        .ok()?;
    let mut bytes = Vec::new();
    response.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    let (format, kind) = match image::guess_format(&bytes).ok()? {
        image::ImageFormat::Png => (image::ImageFormat::Png, gpui::ImageFormat::Png),
        image::ImageFormat::Jpeg => (image::ImageFormat::Jpeg, gpui::ImageFormat::Jpeg),
        image::ImageFormat::WebP => (image::ImageFormat::WebP, gpui::ImageFormat::Webp),
        _ => return None,
    };
    let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format)
        .into_dimensions()
        .ok()?;
    if w == 0 || h == 0 || w.checked_mul(h)? > 8_000_000 {
        return None;
    }
    Some((
        Arc::new(gpui::Image::from_bytes(kind, bytes)),
        h as f32 / w as f32,
    ))
}

impl Picture {
    fn request(self: &Arc<Self>, proxy: NetworkProxySettings, cx: &mut Context<Workbench>) {
        if let Ok(mut state) = self.state.lock() {
            if !matches!(*state, PictureState::Ready | PictureState::Failed) {
                return;
            }
            *state = PictureState::Loading;
        } else {
            return;
        }
        let url = self.url.clone();
        let weak = Arc::downgrade(self);
        let task = cx.background_spawn(async move { fetch_picture(&url, &proxy) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Some(image) = weak.upgrade() {
                if let Ok(mut state) = image.state.lock() {
                    *state = match result {
                        Some((image, ratio)) => PictureState::Loaded(image, ratio),
                        None => PictureState::Failed,
                    };
                }
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
        cx.notify();
    }

    pub fn render(
        self: &Arc<Self>,
        view: &Workbench,
        id: usize,
        alt: &gpui::SharedString,
        width: f32,
        cx: &Context<Workbench>,
    ) -> gpui::Div {
        use crate::ui::{self, ButtonVariant, ControlSize};
        use gpui::{div, img, px};
        let state = self
            .state
            .lock()
            .ok()
            .map(|state| state.clone())
            .unwrap_or(PictureState::Failed);
        if let PictureState::Loaded(image, ratio) = state {
            let width = width.clamp(1., 440.).min(440. / ratio);
            return div().child(img(image).w(px(width)).h(px(width * ratio)));
        }
        let label = view.t(match state {
            PictureState::Loading => "loading",
            PictureState::Failed => "mdRetryImage",
            _ => "mdLoadImage",
        });
        let image = self.clone();
        let host = self.url.host_str().unwrap_or_default().to_owned();
        let button = ui::button_state(
            view.theme,
            ("md-remote-image", id),
            ButtonVariant::Ghost,
            ControlSize::Compact,
            matches!(state, PictureState::Loading),
            label,
        )
        .tooltip(crate::shell::tip(host, view.theme))
        .on_click(cx.listener(move |view, _, _, cx| {
            image.request(view.project.preferences.network_proxy.clone(), cx)
        }));
        ui::row_gap()
            .when(!alt.is_empty(), |d| d.child(alt.clone()))
            .child(button)
    }
}
