use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use std::{
    io::{self, Read},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const MAX_ENTRIES: usize = 48;
const MAX_INPUT_BYTES: usize = 120_000;
const MAX_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;
const MERMAID: &[u8] = include_bytes!("../../../../vendor/markdown/mermaid.min.js");
const MATHJAX: &[u8] = include_bytes!("../../../../vendor/markdown/tex-svg.js");
const MATH_CONFIG: &[u8] = include_bytes!("../../../../vendor/markdown/math-config.js");
const RENDER: &[u8] = include_bytes!("../../../../vendor/markdown/render.js");

#[derive(Clone, Copy, PartialEq, Serialize)]
pub(super) enum Kind {
    Mermaid,
    InlineMath,
    DisplayMath,
}

#[derive(Clone, Serialize)]
pub(super) struct Entry {
    pub kind: Kind,
    pub text: SharedString,
}

#[derive(Default)]
pub(super) struct Batch {
    entries: Mutex<Vec<Entry>>,
    variants: Mutex<[Option<Progress>; 2]>,
}

type Graphic = (Arc<gpui::Image>, f32, f32);
enum Progress {
    Loading,
    Complete(Vec<Option<Graphic>>),
}

impl Batch {
    pub fn add(&self, kind: Kind, source: &str) -> Option<usize> {
        if source.len() > 12_000 {
            return None;
        }
        let mut entries = self.entries.lock().ok()?;
        if entries.len() >= MAX_ENTRIES
            || entries.iter().map(|entry| entry.text.len()).sum::<usize>() + source.len()
                > MAX_INPUT_BYTES
        {
            return None;
        }
        if let Some(index) = entries
            .iter()
            .position(|entry| entry.kind == kind && entry.text.as_ref() == source)
        {
            return Some(index);
        }
        let index = entries.len();
        entries.push(Entry {
            kind,
            text: source.to_owned().into(),
        });
        Some(index)
    }

    pub fn render(
        self: &Arc<Self>,
        index: usize,
        kind: Kind,
        source: &SharedString,
        view: &Workbench,
        width: f32,
        cx: &Context<Workbench>,
    ) -> Div {
        let theme = view.theme;
        let dark = !theme.is_light();
        let slot = usize::from(dark);
        let Ok(mut variants) = self.variants.lock() else {
            return div().child(source.clone());
        };
        let state = &mut variants[slot];
        if state.is_none() {
            *state = Some(Progress::Loading);
            if let Ok(entries) = self.entries.lock() {
                let entries = entries.clone();
                let color = theme.text;
                let foreground = format!(
                    "#{:02x}{:02x}{:02x}",
                    (color.r * 255.).round() as u8,
                    (color.g * 255.).round() as u8,
                    (color.b * 255.).round() as u8
                );
                let weak = Arc::downgrade(self);
                let job =
                    cx.background_spawn(async move { render_batch(&entries, dark, &foreground) });
                cx.spawn(async move |view, cx| {
                    let graphics = job.await.unwrap_or_default();
                    if let Some(batch) = weak.upgrade() {
                        if let Ok(mut variants) = batch.variants.lock() {
                            variants[slot] = Some(Progress::Complete(graphics));
                        }
                        let _ = view.update(cx, |_, cx| cx.notify());
                    }
                })
                .detach();
            }
        }
        match state {
            Some(Progress::Complete(graphics)) => {
                match graphics.get(index).and_then(Option::as_ref) {
                    Some((image, w, h)) => {
                        let scale = (width.max(1.) / w).min(1.);
                        div().child(img(image.clone()).w(px(w * scale)).h(px(h * scale)))
                    }
                    None => div()
                        .child(source.clone())
                        .when(kind != Kind::InlineMath, |d| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.muted)
                                    .child(view.t("mdRenderUnavailable")),
                            )
                        }),
                }
            }
            _ => div().child(source.clone()),
        }
    }
}

fn edge() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|dir| PathBuf::from(dir).join("Microsoft/Edge/Application/msedge.exe"))
        .find(|path| path.is_file())
}

fn render_batch(
    entries: &[Entry],
    dark: bool,
    foreground: &str,
) -> io::Result<Vec<Option<Graphic>>> {
    static PROCESS: Mutex<()> = Mutex::new(());
    let _guard = PROCESS
        .lock()
        .map_err(|_| io::Error::other("Markdown renderer locked"))?;
    let executable = edge().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Edge"))?;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let page = root.join("index.html");
    let nonce = STANDARD.encode(root.as_os_str().to_string_lossy().as_bytes());
    let mut html = format!("<!doctype html><meta charset=utf-8><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline'; img-src data:; connect-src 'none'; base-uri 'none'; form-action 'none'\"><div id=stage></div><pre id=\"result\"></pre>");
    let json = serde_json::json!({"dark":dark,"foreground":foreground,"entries":entries})
        .to_string()
        .replace('<', "\\u003c");
    html.push_str(&format!(
        "<script id=\"source\" type=\"application/json\">{json}</script>"
    ));
    let has_diagram = entries.iter().any(|entry| entry.kind == Kind::Mermaid);
    let has_math = entries.iter().any(|entry| entry.kind != Kind::Mermaid);
    for (enabled, name, bytes) in [
        (has_math, "math-config.js", MATH_CONFIG),
        (has_math, "tex-svg.js", MATHJAX),
        (has_diagram, "mermaid.min.js", MERMAID),
        (true, "render.js", RENDER),
    ] {
        if enabled {
            std::fs::write(root.join(name), bytes)?;
            html.push_str(&format!(
                "<script nonce=\"{nonce}\" src=\"{name}\"></script>"
            ));
        }
    }
    std::fs::write(&page, html)?;
    let url =
        url::Url::from_file_path(&page).map_err(|_| io::Error::other("Markdown renderer URL"))?;
    let output = root.join("output.html");
    let mut child = Command::new(executable)
        .args([
            "--headless",
            "--no-first-run",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-extensions",
            "--disable-sync",
            "--disable-features=msEdgeSidebarV2,msEdgeFirstRunExperience",
            "--no-proxy-server",
            "--host-resolver-rules=MAP * ~NOTFOUND",
            "--virtual-time-budget=6000",
            "--window-size=1280,800",
            "--dump-dom",
        ])
        .arg(format!(
            "--user-data-dir={}",
            root.join("profile").display()
        ))
        .arg(url.as_str())
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&output)?)
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(io::Error::other("Markdown renderer exited"));
            }
            break;
        }
        if Instant::now() >= deadline
            || std::fs::metadata(&output).is_ok_and(|meta| meta.len() > MAX_OUTPUT_BYTES)
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("Markdown rendering limit"));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let mut markup = String::new();
    std::fs::File::open(output)?
        .take(MAX_OUTPUT_BYTES)
        .read_to_string(&mut markup)?;
    let result = markup
        .split_once("<pre id=\"result\" data-ready=\"true\">")
        .and_then(|(_, rest)| rest.split_once("</pre>"))
        .map(|(json, _)| json)
        .ok_or_else(|| io::Error::other("Markdown renderer returned no result"))?;
    let values: Vec<Option<String>> = serde_json::from_str(result)?;
    Ok(values
        .into_iter()
        .map(|value| value.and_then(|base64| rasterize(&base64)))
        .collect())
}

fn rasterize(value: &str) -> Option<Graphic> {
    use resvg::{tiny_skia, usvg};
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let bytes = STANDARD.decode(value).ok()?;
    let mut options = usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
    options.fontdb = FONTS
        .get_or_init(|| {
            let mut database = usvg::fontdb::Database::new();
            database.load_system_fonts();
            Arc::new(database)
        })
        .clone();
    let tree = usvg::Tree::from_data(&bytes, &options).ok()?;
    let size = tree.size();
    let scale = (1400. / size.width().max(size.height())).min(2.);
    let mut pixmap = tiny_skia::Pixmap::new(
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    )?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let png = pixmap.encode_png().ok()?;
    Some((
        Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png)),
        size.width(),
        size.height(),
    ))
}

#[test]
#[ignore = "requires the Windows Edge installation"]
fn offline_renderer_handles_diagrams_math_and_invalid_source() {
    let entries = [
        Entry {
            kind: Kind::Mermaid,
            text: "flowchart LR\nA[开始] --> B[通过]".into(),
        },
        Entry {
            kind: Kind::InlineMath,
            text: "\\frac{1}{2}".into(),
        },
        Entry {
            kind: Kind::Mermaid,
            text: "invalid diagram text".into(),
        },
    ];
    let graphics = render_batch(&entries, false, "#242832").expect("offline renderer");
    assert_eq!(graphics.len(), 3);
    assert!(graphics[0].is_some() && graphics[1].is_some() && graphics[2].is_none());
}
