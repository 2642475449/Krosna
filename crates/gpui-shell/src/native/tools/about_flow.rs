use gpui::{canvas, px, AppContext, Context, IntoElement, RenderImage, Rgba, Styled, Window};
use std::{
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Result},
    Win32::Graphics::{
        Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0},
        Direct3D11::*,
        Dxgi::Common::*,
    },
};

const SHADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/about_flow.cso"));
const START_TIME: f32 = 8.4;
const INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 30);

// 首帧按实际尺寸绘制，后续帧移到后台。
struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    constants: ID3D11Buffer,
    textures: Option<Textures>,
}
struct Textures {
    size: [u32; 2],
    output: ID3D11Texture2D,
    staging: ID3D11Texture2D,
}

impl Renderer {
    fn new() -> Result<Self> {
        // D3D 持有绑定资源的引用。
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                Default::default(),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device.ok_or_else(Error::empty)?;
            let context = context.ok_or_else(Error::empty)?;
            let mut shader = None;
            device.CreateComputeShader(SHADER, None, Some(&mut shader))?;
            context.CSSetShader(shader.as_ref(), None);
            let mut buffer = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: std::mem::size_of::<[[f32; 4]; 7]>() as u32,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut buffer),
            )?;
            context.CSSetConstantBuffers(0, Some(std::slice::from_ref(&buffer)));
            Ok(Self {
                device,
                context,
                constants: buffer.ok_or_else(Error::empty)?,
                textures: None,
            })
        }
    }

    fn resize(&self, size: [u32; 2]) -> Result<Textures> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32,
            ..Default::default()
        };
        unsafe {
            let mut output = None;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut output))?;
            let output = output.ok_or_else(Error::empty)?;
            let mut staging = None;
            self.device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    BindFlags: 0,
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..desc
                },
                None,
                Some(&mut staging),
            )?;
            let mut view = None;
            self.device
                .CreateUnorderedAccessView(&output, None, Some(&mut view))?;
            self.context
                .CSSetUnorderedAccessViews(0, 1, Some(&view), None);
            Ok(Textures {
                size,
                output,
                staging: staging.ok_or_else(Error::empty)?,
            })
        }
    }

    fn frame(&mut self, size: [u32; 2], time: f32, colors: [Rgba; 6]) -> Result<Arc<RenderImage>> {
        let pixels = self.draw(size, time, colors)?;
        Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
    }

    fn draw(&mut self, size: [u32; 2], time: f32, colors: [Rgba; 6]) -> Result<image::RgbaImage> {
        if self.textures.as_ref().is_none_or(|tex| tex.size != size) {
            self.textures = Some(self.resize(size)?);
        }
        let tex = self.textures.as_ref().ok_or_else(Error::empty)?;
        let [w, h] = size;
        let mut data = [[0f32; 4]; 7];
        data[0] = [w as f32, h as f32, time, 0.];
        for (slot, color) in data[1..].iter_mut().zip(colors) {
            *slot = [color.r, color.g, color.b, 0.];
        }
        let mut pixels = image::RgbaImage::new(w, h);
        // 映射期间仅按实际行宽读取，跳过 D3D 为每行添加的对齐字节。
        unsafe {
            let ctx = &self.context;
            ctx.UpdateSubresource(&self.constants, 0, None, data.as_ptr().cast(), 0, 0);
            ctx.Dispatch(w.div_ceil(8), h.div_ceil(8), 1);
            ctx.CopyResource(&tex.staging, &tex.output);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&tex.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for (i, row) in pixels.chunks_exact_mut(w as usize * 4).enumerate() {
                let src = mapped.pData.cast::<u8>().add(i * mapped.RowPitch as usize);
                std::ptr::copy_nonoverlapping(src, row.as_mut_ptr(), row.len());
            }
            ctx.Unmap(&tex.staging, 0);
        }
        Ok(pixels)
    }
}

// 每个工作台在首次打开设置时后台准备设备，反复进入“关于”复用同一上下文。
#[derive(Clone, Default)]
pub(crate) struct AboutGpu(Arc<OnceLock<Result<Mutex<Renderer>>>>);

impl AboutGpu {
    fn renderer(&self) -> Result<&Mutex<Renderer>> {
        self.0
            .get_or_init(|| Renderer::new().map(Mutex::new))
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(crate) fn prepare(&self, cx: &mut Context<crate::Workbench>) {
        if self.0.get().is_none() {
            let gpu = self.clone();
            cx.background_spawn(async move {
                let _ = gpu.renderer();
            })
            .detach();
        }
    }

    fn frame(&self, size: [u32; 2], time: f32, colors: [Rgba; 6]) -> Result<Arc<RenderImage>> {
        self.renderer()?
            .lock()
            .map_err(|_| Error::empty())?
            .frame(size, time, colors)
    }
}

#[derive(Default)]
struct Flow {
    renderer: Option<AboutGpu>,
    image: Option<(usize, [u32; 2], Arc<RenderImage>)>,
    last: Option<Instant>,
    time: f32,
}

impl Flow {
    fn first(gpu: AboutGpu, size: [u32; 2], palette: usize, colors: [Rgba; 6]) -> Result<Self> {
        let image = gpu.frame(size, START_TIME, colors)?;
        Ok(Self {
            renderer: Some(gpu),
            image: Some((palette, size, image)),
            time: START_TIME,
            ..Default::default()
        })
    }

    fn request(
        &mut self,
        size: [u32; 2],
        palette: usize,
        colors: [Rgba; 6],
        cx: &mut Context<Self>,
    ) {
        let Some(gpu) = self.renderer.take() else {
            return;
        };
        let animate = crate::ui::motion_enabled();
        if !animate
            && self
                .image
                .as_ref()
                .is_some_and(|(p, s, _)| (*p, *s) == (palette, size))
        {
            self.renderer = Some(gpu);
            self.last = None;
            return;
        }
        let start = Instant::now();
        // 从首帧画完后才开始计时，初始化耗时不计入流场运动。
        let delta = self
            .last
            .map_or(INTERVAL, |last| start.duration_since(last));
        self.last = Some(start);
        if animate {
            self.time += delta.as_secs_f32().min(0.1) * 0.42;
        }
        let time = self.time;
        let task = cx.background_spawn(async move {
            let image = gpu.frame(size, time, colors)?;
            Ok::<_, Error>((gpu, image))
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let delay = INTERVAL.saturating_sub(start.elapsed());
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let _ = weak.update(cx, |state, cx| {
                match result {
                    Ok((gpu, image)) => {
                        state.renderer = Some(gpu);
                        if let Some((_, _, old)) = state.image.replace((palette, size, image)) {
                            cx.drop_image(old, None);
                        }
                    }
                    Err(e) => eprintln!("About flow: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

pub(super) fn banner(gpu: AboutGpu, palette: usize, colors: [Rgba; 6]) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window: &mut Window, cx| {
            if !bounds.intersects(&window.content_mask().bounds) {
                return;
            }
            let scale = window.scale_factor().min(1.5);
            let size = [bounds.size.width, bounds.size.height]
                .map(|v| (f32::from(v) * scale).round().max(1.) as u32);
            let state = window.use_state(cx, |_, cx: &mut Context<Flow>| {
                cx.on_release(|flow, cx| {
                    if let Some((_, _, image)) = flow.image.take() {
                        cx.drop_image(image, None);
                    }
                })
                .detach();
                Flow::first(gpu, size, palette, colors).unwrap_or_else(|e| {
                    eprintln!("About flow: {e}");
                    Flow::default()
                })
            });
            state.update(cx, |flow, cx| {
                flow.request(size, palette, colors, cx);
                if let Some((_, _, image)) = flow.image.as_ref().filter(|(p, _, _)| *p == palette) {
                    let painted =
                        window.paint_image(bounds, bounds, px(15.).into(), image.clone(), 0, false);
                    if painted.is_ok() {
                        crate::smoke::ABOUT_PAINTED
                            .store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

#[test]
#[ignore = "requires a Direct3D 11 GPU"]
fn about_shader_moves_and_resizes() -> Result<()> {
    for i in 0..crate::style::THEMES.len() {
        let colors = crate::style::Theme::load(i).about_flow;
        let size = [1200, 183];
        let prepared = AboutGpu::default();
        prepared.renderer()?;
        let start = Instant::now();
        let flow = Flow::first(prepared, size, i, colors)?;
        println!("theme {i} first frame: {:?}", start.elapsed());
        let (_, _, opening) = flow.image.expect("opening frame");
        let renderer = flow.renderer.expect("same renderer");
        let mut gpu = renderer.renderer()?.lock().expect("renderer");
        let first = gpu.draw(size, START_TIME, colors)?;
        assert_eq!(opening.as_bytes(0), Some(first.as_raw().as_slice()));
        assert!(first.pixels().all(|p| p[3] == 255));
        let next = gpu.draw(size, START_TIME + 0.42 / 30., colors)?;
        assert!(
            first
                .pixels()
                .zip(next.pixels())
                .filter(|(a, b)| a != b)
                .count()
                > 10000
        );
        let mean_change = first
            .iter()
            .zip(next.iter())
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum::<f64>()
            / first.len() as f64;
        assert!(mean_change < 5., "first step changed by {mean_change}");
        assert_eq!(gpu.draw([651, 223], 8.82, colors)?.dimensions(), (651, 223));
    }
    Ok(())
}
