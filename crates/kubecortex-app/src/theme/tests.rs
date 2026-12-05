use super::*;

// provenance: derived from design/mock/index.html :root (the design contract, rule F5)
#[test]
fn light_tokens_match_the_mock() {
    let p = Palette::light();
    assert_eq!(p.chrome, Color32::from_rgb(0xF5, 0xF6, 0xF8));
    assert_eq!(p.ink, Color32::from_rgb(0x0F, 0x14, 0x19));
    assert_eq!(p.accent, Color32::from_rgb(0xB0, 0x23, 0x6C));
    assert_eq!(p.ok, Color32::from_rgb(0x14, 0x7A, 0x4E));
    assert_eq!(p.bad_soft, Color32::from_rgb(0xFC, 0xE8, 0xE6));
}

// provenance: derived from design/mock/index.html :root[data-theme="dark"] (rule F5)
#[test]
fn dark_tokens_match_the_mock() {
    let p = Palette::dark();
    assert!(p.dark);
    assert_eq!(p.sheet, Color32::from_rgb(0x12, 0x15, 0x19));
    assert_eq!(p.accent, Color32::from_rgb(0xF2, 0x7A, 0xB9));
    assert_eq!(p.accent_line, Color32::from_rgb(0x5A, 0x2A, 0x45));
    assert_eq!(p.info, Color32::from_rgb(0x7D, 0xB2, 0xEC));
}

// provenance: derived from design/mock/index.html, Wave 19 block (U4): the dark `--bad` is
// #EF8A6B with `--bad-soft` #341A10; the light ones are unchanged.
#[test]
fn dark_bad_moves_off_the_accent_and_light_bad_stays() {
    assert_eq!(Palette::dark().bad, Color32::from_rgb(0xEF, 0x8A, 0x6B));
    assert_eq!(
        Palette::dark().bad_soft,
        Color32::from_rgb(0x34, 0x1A, 0x10)
    );
    assert_eq!(Palette::light().bad, Color32::from_rgb(0xC0, 0x35, 0x2B));
}

// provenance: derived from the mock's `--c19-0..7` (light, then dark) and the selected row rule
// `background:var(--sheet-3)` with `inset 3px 0 0 var(--accent)`.
#[test]
fn selection_and_series_tokens_match_the_mock() {
    let (l, d) = (Palette::light(), Palette::dark());
    assert_eq!(l.selected_fill(), l.sheet_3);
    assert_eq!(d.selected_bar(), d.accent);
    assert!((SELECTED_BAR_WIDTH - 3.0).abs() < f32::EPSILON);
    assert_eq!(l.series_color(0), Color32::from_rgb(0x25, 0x63, 0xA6));
    assert_eq!(l.series_color(7), Color32::from_rgb(0x7A, 0x6A, 0x55));
    assert_eq!(d.series_color(2), Color32::from_rgb(0xA9, 0x94, 0xF0));
    assert_eq!(d.series_color(7), Color32::from_rgb(0xC2, 0xB3, 0x9C));
    assert_eq!(
        l.series_color(8),
        l.series_color(0),
        "the ninth series starts again"
    );
    assert!(!series_dashed(0) && series_dashed(1) && !series_dashed(2));
}

// provenance: derived from the brief for U4: a categorical palette with no red or pink. A hue
// is red or pink when red clearly leads both other channels (r > g + 60 and r > b + 60; the brown #8A5A00 leads by 48) or
// red and blue both lead green by 60 (magenta); each mock colour is checked by that hand rule.
#[test]
fn no_series_colour_is_red_or_pink() {
    for p in [Palette::light(), Palette::dark()] {
        for c in p.series() {
            let (r, g, b) = (i32::from(c.r()), i32::from(c.g()), i32::from(c.b()));
            assert!(!(r > g + 60 && r > b + 60), "{c:?} is red");
            assert!(!(r > g + 60 && b > g + 60), "{c:?} is pink");
        }
    }
}

// provenance: derived from the CONTEXTS array and :root radii/shadows in design/mock/index.html
#[test]
fn context_colours_radii_and_shadows_match_the_mock() {
    assert_eq!(CONTEXT_COLORS[2], Color32::from_rgb(0xA3, 0x16, 0x6F));
    assert_eq!(
        Radii::mock(),
        Radii {
            s: 6,
            m: 8,
            l: 12,
            xl: 16,
            pill: 255
        }
    );
    // --sh-1 light: rgba(15,20,25,.05) -> alpha 0.05 * 255 = 12.75 -> 13
    let sh = Shadows::light().sh_1;
    assert_eq!((sh.offset, sh.blur, sh.color.a()), ([0, 1], 2, 13));
}

use egui_kittest::kittest::Queryable;

fn pointer_harness(add: impl FnMut(&mut egui::Ui) + 'static) -> egui_kittest::Harness<'static, ()> {
    let mut add = add;
    let mut harness = egui_kittest::Harness::builder()
        .with_size(Vec2::new(300.0, 120.0))
        .build_ui(move |ui| {
            add(ui);
            hand_over_clickables(ui.ctx());
        });
    install(&harness.ctx);
    harness.run();
    harness
}

fn cursor_over(harness: &mut egui_kittest::Harness<'_, ()>, at: egui::Pos2) -> CursorIcon {
    harness.hover_at(at);
    harness.run();
    harness.output().platform_output.cursor_icon
}

// provenance: derived from Wave 22 Y7 (design/mock/NOTES.md): "a hand pointer on everything
// that acts, the arrow on disabled controls and plain text, the text cursor in fields".
#[test]
fn the_pointer_is_a_hand_on_a_button_and_an_arrow_on_text_and_disabled_controls() {
    let mut text = String::new();
    let mut harness = pointer_harness(move |ui| {
        ui.horizontal(|ui| {
            let _ = ui.button("Act");
            ui.add_enabled(false, egui::Button::new("Off"));
            ui.add(egui::Label::new("Plain words").selectable(false));
            ui.label("Copy me");
            ui.text_edit_singleline(&mut text);
        });
    });
    let centre = |harness: &egui_kittest::Harness<'_, ()>, label: &str| {
        harness.get_by_label(label).rect().center()
    };
    let act = centre(&harness, "Act");
    let off = centre(&harness, "Off");
    let plain = centre(&harness, "Plain words");
    assert_eq!(cursor_over(&mut harness, act), CursorIcon::PointingHand);
    assert_eq!(cursor_over(&mut harness, off), CursorIcon::Default);
    assert_eq!(cursor_over(&mut harness, plain), CursorIcon::Default);
    // A selectable label (egui's default, so a pod name can be copied) shows the text cursor.
    let copy = centre(&harness, "Copy me");
    assert_eq!(cursor_over(&mut harness, copy), CursorIcon::Text);
    let in_field = harness
        .get_by_role(egui::accesskit::Role::TextInput)
        .rect()
        .center();
    assert_eq!(cursor_over(&mut harness, in_field), CursorIcon::Text);
}

// provenance: derived from Wave 22 Y7: a row drawn by hand with `Sense::click()` acts, so it
// gets the hand (egui's own interact_cursor reaches only its Button); a handle that only
// drags, or a region marked `keep_arrow`, keeps the arrow.
#[test]
fn a_hand_drawn_clickable_gets_the_hand_and_a_marked_region_keeps_the_arrow() {
    let mut harness = pointer_harness(|ui| {
        let (_, row) = ui.allocate_exact_size(Vec2::new(100.0, 30.0), egui::Sense::click());
        let _ = row;
        let (_, bar) =
            ui.allocate_exact_size(Vec2::new(100.0, 30.0), egui::Sense::click_and_drag());
        keep_arrow(ui.ctx(), bar.id);
        ui.allocate_exact_size(Vec2::new(100.0, 30.0), egui::Sense::drag());
    });
    let row = egui::pos2(20.0, 15.0);
    let bar = egui::pos2(20.0, 15.0 + 30.0 + 8.0 + 15.0);
    let handle = egui::pos2(20.0, 15.0 + 2.0 * 38.0 + 8.0);
    assert_eq!(cursor_over(&mut harness, row), CursorIcon::PointingHand);
    assert_eq!(cursor_over(&mut harness, bar), CursorIcon::Default);
    assert_eq!(cursor_over(&mut harness, handle), CursorIcon::Default);
}

// provenance: derived from Wave 22 Y5 (design/mock/NOTES.md, "corners larger throughout"):
// the mock's small, medium, large and extra-large radii, and a pill that clamps to half the side.
#[test]
fn the_pill_is_the_largest_radius_and_applies_to_the_widget_corners() {
    let r = Radii::mock();
    assert_eq!((r.s, r.m, r.l, r.xl), (6, 8, 12, 16));
    assert!(r.pill > r.xl);
    let ctx = Context::default();
    install(&ctx);
    let style = ctx.style_of(egui::Theme::Dark);
    assert_eq!(style.visuals.window_corner_radius, CornerRadius::same(12));
    assert_eq!(style.visuals.menu_corner_radius, CornerRadius::same(8));
    assert_eq!(
        style.visuals.interact_cursor,
        Some(CursorIcon::PointingHand)
    );
}

#[test]
fn apply_sets_the_surfaces_from_the_palette() {
    let ctx = Context::default();
    install(&ctx);
    let dark = ctx.style_of(egui::Theme::Dark);
    assert_eq!(dark.visuals.panel_fill, Palette::dark().chrome);
    assert_eq!(dark.visuals.selection.bg_fill, Palette::dark().accent);
    let light = ctx.style_of(egui::Theme::Light);
    assert_eq!(light.visuals.window_fill, Palette::light().sheet);
    assert_eq!(light.text_styles[&TextStyle::Body].size, 13.0);
}

#[test]
fn fonts_put_geist_first_and_keep_the_egui_fallback() {
    let fonts = font_definitions();
    let prop = &fonts.families[&FontFamily::Proportional];
    assert_eq!(prop.first().map(String::as_str), Some("geist"));
    assert!(prop.len() > 2, "egui default fonts stay as fallback");
    let mono = &fonts.families[&FontFamily::Monospace];
    assert_eq!(mono.first().map(String::as_str), Some("geist-mono"));
    assert!(
        fonts
            .families
            .contains_key(&FontFamily::Name(PHOSPHOR_FILL.into()))
    );
}

#[test]
fn medium_is_its_own_family_with_the_fallback_behind_it() {
    // provenance: observed: design/mock/index.html, `.set-row` names and `.btn` are
    // `font-weight:500`; docs/plans/decisions.md "Geist Medium" row adds the weight.
    let fonts = font_definitions();
    let medium = &fonts.families[&FontFamily::Name(MEDIUM.into())];
    assert_eq!(medium.first().map(String::as_str), Some(MEDIUM));
    assert!(medium.iter().any(|name| name == "geist"));
    assert_eq!(medium_font(13.0).family, FontFamily::Name(MEDIUM.into()));
    assert_ne!(GEIST_MEDIUM, GEIST_REGULAR);
    assert!(
        GEIST_MEDIUM.len() > 1000,
        "the embedded file is a real font"
    );
}

#[test]
fn the_weighted_families_draw_phosphor_icons_like_the_regular_one() {
    // derived: a button label such as "<pencil>  Edit" in Geist Medium showed a missing-glyph box,
    // because the medium and semi-bold families were copied from Proportional before Phosphor
    // was added to it. Every icon Proportional can draw, they draw too.
    let fonts = font_definitions();
    let prop = &fonts.families[&FontFamily::Proportional];
    for weight in [MEDIUM, SEMIBOLD] {
        let family = &fonts.families[&FontFamily::Name(weight.into())];
        for name in prop {
            assert!(family.contains(name), "{weight} lacks {name}");
        }
    }
}
