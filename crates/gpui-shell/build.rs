fn main() -> std::io::Result<()> {
    println!("cargo:rustc-check-cfg=cfg(krosna_gpui)");
    println!("cargo:rustc-cfg=krosna_gpui");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }

    #[cfg(windows)]
    compile_about_flow()?;

    // GPUI 已包含 DPI 和 Common Controls 清单，只为独立程序补齐图标与版本信息。
    const ICON: &str = "assets/icons/icon.ico";
    println!("cargo:rerun-if-changed={ICON}");
    tauri_winres::WindowsResource::new()
        .set("FileDescription", "Krosna")
        .set("ProductName", "Krosna")
        .set("OriginalFilename", "Krosna.exe")
        // GPUI 在注册 Windows 窗口类时按资源 ID 1 加载图标。
        .set_icon_with_id(ICON, "1")
        .compile()
}

// 预编译流场程序，首次打开“关于”时只需按横幅尺寸绘制。
#[cfg(windows)]
fn compile_about_flow() -> std::io::Result<()> {
    use windows::{core::s, Win32::Graphics::Direct3D::Fxc::D3DCompile};
    const SHADER: &str = include_str!("src/native/tools/about_flow.hlsl");
    println!("cargo:rerun-if-changed=src/native/tools/about_flow.hlsl");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    // 输入源码为静态字节，输出在持有 blob 的作用域内写入。
    unsafe {
        let mut blob = None;
        let mut errors = None;
        D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            None,
            None,
            None,
            s!("main"),
            s!("cs_5_0"),
            0,
            0,
            &mut blob,
            Some(&mut errors),
        )
        .inspect_err(|_| {
            if let Some(log) = errors {
                let bytes = std::slice::from_raw_parts(
                    log.GetBufferPointer().cast::<u8>(),
                    log.GetBufferSize(),
                );
                eprintln!("{}", String::from_utf8_lossy(bytes));
            }
        })
        .map_err(std::io::Error::other)?;
        let blob = blob.ok_or_else(|| std::io::Error::other("No About shader bytecode"))?;
        let bytes =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        std::fs::write(out.join("about_flow.cso"), bytes)
    }
}
