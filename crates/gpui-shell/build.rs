fn main() -> std::io::Result<()> {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }

    // GPUI 已包含 DPI 和 Common Controls 清单，只为独立程序补齐图标与版本信息。
    const ICON: &str = "../../src-tauri/icons/icon.ico";
    println!("cargo:rerun-if-changed={ICON}");
    tauri_winres::WindowsResource::new()
        .set("FileDescription", "Krosna GPUI Preview")
        .set("ProductName", "Krosna GPUI Preview")
        .set("OriginalFilename", "Krosna-GPUI.exe")
        .set_icon(ICON)
        .compile()
}
