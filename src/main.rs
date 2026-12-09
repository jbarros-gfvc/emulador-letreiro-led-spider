mod app;
mod clock;
mod font;
mod protocol;
mod transport;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1050.0, 760.0])
            .with_min_inner_size([780.0, 580.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Emulador de Letreiro Spider",
        options,
        Box::new(|_creation_context| Ok(Box::new(app::EmulatorApp::default()))),
    )
}
