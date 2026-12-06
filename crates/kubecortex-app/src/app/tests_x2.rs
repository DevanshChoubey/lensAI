//! Wave 7 close-out fixes in the app: the safe default services, the TLS provider, text size and
//! density, Helm list order and the E7 open rows.

use super::tests::{harness_over, has_label, wait_until};
use super::*;
use crate::screens::table;
use egui_kittest::Harness;
use kubecortex_api::{FixtureBackend, KeyVault, SettingsStore};
use kubecortex_core::{Density, Settings, TextSize};

type H = Harness<'static, App>;

fn with_settings(settings: Settings) -> H {
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(kubecortex_core::SystemClock),
        Arc::new(|| {}),
        Services {
            settings: Some(Arc::new(SettingsStore::in_memory(settings))),
            ..Services::default()
        },
    );
    let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h
}

#[test]
fn default_services_never_hold_the_system_keychain() {
    // provenance: derived from docs/plans/wave-7.md close-out item 1 and rule E4 ("a test never
    // touches the real keychain of the machine it runs on"): the default vault is in memory and
    // reports no keychain, so nothing reads or writes the machine's secret store by accident.
    let services = Services::default();
    let vault = services.vault.expect("the default names a vault");
    assert!(
        matches!(vault, KeyVault::Memory(_)),
        "the default is not the OS keychain"
    );
    assert!(matches!(
        vault.probe(),
        kubecortex_core::KeychainState::Unavailable { .. }
    ));
}

#[test]
fn the_system_keychain_is_chosen_only_by_name() {
    // provenance: derived from close-out item 1: the real app binary asks for the system keychain
    // explicitly.
    let services = Services::default().with_system_keychain();
    assert!(matches!(services.vault, Some(KeyVault::Os)));
}

#[test]
fn text_size_is_applied_as_the_zoom_factor() {
    // provenance: derived from the mock (design/mock/index.html, 2026-11-29):
    // `html[data-text="small"] body{zoom:.92}`, no rule for default (1), `large` zoom 1.15.
    for (size, zoom) in [
        (TextSize::Small, 0.92_f32),
        (TextSize::Default, 1.0),
        (TextSize::Large, 1.15),
    ] {
        let h = with_settings(Settings {
            text_size: size,
            ..Settings::default()
        });
        assert_eq!(h.ctx.zoom_factor().to_bits(), zoom.to_bits(), "{size:?}");
    }
}

#[test]
fn density_sets_the_table_row_height() {
    // provenance: derived from the mock's `.t td{padding:8px 10px}` (compact) and
    // `html[data-density="comfortable"] .t td{padding:12px 10px}`: a row is 19 px of content plus
    // twice the padding plus the 1 px rule, so 38 px compact and 46 px comfortable.
    for (density, height) in [(Density::Compact, 38.0_f32), (Density::Comfortable, 46.0)] {
        let h = with_settings(Settings {
            density,
            ..Settings::default()
        });
        assert_eq!(table::row_height(&h.ctx).to_bits(), height.to_bits());
    }
}

#[test]
fn the_compact_rows_setting_draws_28_px_rows_and_off_keeps_the_density_height() {
    // provenance: derived from design/mock/NOTES.md U19 and the mock's `rowh=28` (28 px rows);
    // off, the row height is what the density says (38 px, the mock's compact default).
    let on = with_settings(Settings {
        compact_rows: true,
        ..Settings::default()
    });
    assert_eq!(table::row_height(&on.ctx).to_bits(), 28.0_f32.to_bits());
    let off = with_settings(Settings::default());
    assert_eq!(table::row_height(&off.ctx).to_bits(), 38.0_f32.to_bits());
}
