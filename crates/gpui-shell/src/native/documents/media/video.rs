//! 系统播放器负责音画同步。只取最新一帧，后台按 GPUI 的 BGRA 顺序读回。
use gpui::RenderImage;
use std::sync::Arc;
use windows::{
    core::{Error, Interface, Result},
    Graphics::DirectX::Direct3D11::IDirect3DSurface,
    Media::Playback::MediaPlayer,
    Win32::{
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            Dxgi::{Common::*, IDXGISurface},
        },
        System::WinRT::Direct3D11::CreateDirect3D11SurfaceFromDXGISurface,
    },
};

pub(super) struct Video {
    context: ID3D11DeviceContext,
    output: ID3D11Texture2D,
    surface: IDirect3DSurface,
    staging: ID3D11Texture2D,
    size: [u32; 2],
}
fn scaled(width: u32, height: u32) -> [u32; 2] {
    let scale = (1280. / width as f64).min(720. / height as f64).min(1.);
    [width, height].map(|v| (v as f64 * scale).round().max(1.) as u32)
}
impl Video {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        let size = scaled(width, height);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        // 设备、纹理和即时上下文只在此预览的工作线程上使用。
        unsafe {
            let (mut device, mut context) = (None, None);
            let mut create = |driver| {
                D3D11CreateDevice(
                    None,
                    driver,
                    None,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            };
            create(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| create(D3D_DRIVER_TYPE_WARP))?;
            let device = device.ok_or_else(Error::empty)?;
            let context = context.ok_or_else(Error::empty)?;
            let mut output = None;
            device.CreateTexture2D(&desc, None, Some(&mut output))?;
            let output = output.ok_or_else(Error::empty)?;
            let surface =
                CreateDirect3D11SurfaceFromDXGISurface(&output.cast::<IDXGISurface>()?)?.cast()?;
            let mut staging = None;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    BindFlags: 0,
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..desc
                },
                None,
                Some(&mut staging),
            )?;
            Ok(Self {
                context,
                output,
                surface,
                staging: staging.ok_or_else(Error::empty)?,
                size,
            })
        }
    }
    pub fn frame(&self, player: &MediaPlayer) -> Result<Arc<RenderImage>> {
        player.CopyFrameToVideoSurface(&self.surface)?;
        let [w, h] = self.size;
        let mut pixels = image::RgbaImage::new(w, h);
        // 映射的纹理每行可能有填充，对应的行宽由 RowPitch 给出。
        unsafe {
            self.context.CopyResource(&self.staging, &self.output);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for (i, row) in pixels.chunks_exact_mut(w as usize * 4).enumerate() {
                let start = map.pData.cast::<u8>().add(i * map.RowPitch as usize);
                std::ptr::copy_nonoverlapping(start, row.as_mut_ptr(), row.len());
            }
            self.context.Unmap(&self.staging, 0);
        }
        Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
    }
}

#[test]
fn preview_size_preserves_aspect_and_caps_readback() {
    assert_eq!(scaled(3840, 2160), [1280, 720]);
    assert_eq!(scaled(1080, 1920), [405, 720]);
    assert_eq!(scaled(400, 300), [400, 300]);
}
