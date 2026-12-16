#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod diff;
mod editor;
mod preview;
mod shell;
mod terminal;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;

fn configure(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let root = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()))
        .join("Fonts");
    let cjk = if root.join("msyh.ttc").exists() {
        "msyh.ttc"
    } else {
        "simhei.ttf"
    };
    for name in [cjk, "seguiemj.ttf", "seguisym.ttf"] {
        if let Ok(bytes) = std::fs::read(root.join(name)) {
            fonts
                .font_data
                .insert(name.into(), FontData::from_owned(bytes).into());
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.entry(family).or_default().push(name.into());
            }
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals(egui::Visuals::dark());
    ctx.style_mut(|s| {
        s.spacing.interact_size.y = 27.;
        s.visuals.panel_fill = egui::Color32::from_rgb(25, 29, 35);
        s.visuals.window_fill = egui::Color32::from_rgb(36, 42, 50);
        s.visuals.widgets.noninteractive.fg_stroke.color = egui::Color32::from_rgb(200, 209, 220);
        s.visuals.widgets.inactive.fg_stroke.color = egui::Color32::from_rgb(215, 223, 234);
        s.visuals.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(47, 55, 65);
        s.spacing.button_padding = egui::vec2(10., 5.);
        s.spacing.item_spacing = egui::vec2(6., 6.);
        s.visuals.selection.bg_fill = egui::Color32::from_rgb(25, 85, 80);
        s.visuals.selection.stroke.color = egui::Color32::from_rgb(175, 248, 223);
    });
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1250., 800.])
            .with_min_inner_size([840., 490.]),
        ..Default::default()
    };
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| ".".into());
    let path = if path.as_os_str() == "--preview" {
        preview::sample().unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        })
    } else {
        std::path::absolute(&path).unwrap_or(path)
    };
    eframe::run_native(
        "Krosna  /  Native Workbench",
        options,
        Box::new(move |cc| {
            configure(&cc.egui_ctx);
            Ok(Box::new(shell::Workbench::new(path)))
        }),
    )
}
