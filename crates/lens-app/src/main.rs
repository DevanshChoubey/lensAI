//! lens-oss desktop app entry point. The only crate that depends on UI crates (rule C1).
//!
//! Wave 0: a window that lists the backend's capabilities. The shell, screens and the API worker
//! follow the design mock (`design/mock/index.html`).

use eframe::egui;

#[allow(
    unreachable_pub,
    dead_code,
    reason = "the theme is public API for the shell and screens (Wave 1 tasks E and F); the bin has no caller for most of it yet"
)]
mod theme;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let capabilities = lens_api::capabilities();
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "lens-oss",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(App { capabilities }))
        }),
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
