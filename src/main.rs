mod cli;
mod ui;
fn main() -> eframe::Result {
    if let Some(result) = cli::run(&std::env::args_os().skip(1).collect::<Vec<_>>()) {
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    eframe::run_native(
        "Zine · Photo publications",
        eframe::NativeOptions {
            vsync: !std::env::args_os().any(|a| a == "--smoke-dir"),
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1586., 992.])
                .with_icon(
                    eframe::icon_data::from_png_bytes(include_bytes!("../assets/app/zine.png"))
                        .expect("Bundled app icon must decode"),
                )
                .with_decorations(false)
                .with_min_inner_size([1200., 780.]),
            #[cfg(target_os = "linux")]
            event_loop_builder: if std::env::var_os("DISPLAY").is_some() {
                Some(Box::new(|builder| {
                    use winit::platform::x11::EventLoopBuilderExtX11;
                    builder.with_x11();
                }))
            } else {
                None
            },
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(ui::ZineApp::new(&cc.egui_ctx)))),
    )
}
