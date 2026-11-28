//! lens-oss desktop app entry point. The only crate that depends on UI crates (rule C1).
//!
//! Wave 0: a window that lists the backend's capabilities. The shell, screens and the API worker
//! follow the design mock (`design/mock/index.html`).

use eframe::egui;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let capabilities = lens_api::capabilities();
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "lens-oss",
        options,
        Box::new(move |_cc| Ok(Box::new(App { capabilities }))),
    )
    .map_err(|e| anyhow::anyhow!("could not open the window: {e}"))
}

/// The Wave 0 app: one panel.
struct App {
    capabilities: Vec<lens_api::CapabilityInfo>,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("lens-oss");
            ui.label(format!(
                "{} backend capabilities from srelens",
                self.capabilities.len()
            ));
            egui::ScrollArea::vertical().show(ui, |ui| {
                for cap in &self.capabilities {
                    ui.monospace(&cap.id);
                }
            });
        });
    }
}
