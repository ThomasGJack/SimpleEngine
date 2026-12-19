//! Thème « Forge Doux » : sombre neutre, accent orange, panneaux arrondis détachés.
//!
//! Choisi par Thomas (maquettes : artboard `ForgeDoux`). Polices Manrope (interface) et
//! JetBrains Mono (valeurs, logs, chemins), licence SIL OFL (`assets/fonts/`).

use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke,
    TextStyle, Visuals,
};

/// Couleurs du thème.
pub mod color {
    use egui::Color32;

    /// Fond de l'application.
    pub const APP_BG: Color32 = Color32::from_rgb(0x18, 0x19, 0x1c);
    /// Fond des panneaux.
    pub const PANEL: Color32 = Color32::from_rgb(0x23, 0x24, 0x28);
    /// En-tête de panneau, onglet actif.
    pub const PANEL_HEADER: Color32 = Color32::from_rgb(0x2a, 0x2b, 0x30);
    /// Bordures (1 px).
    pub const BORDER: Color32 = Color32::from_rgb(0x38, 0x3a, 0x41);
    /// Texte principal.
    pub const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe6, 0xe8);
    /// Texte secondaire.
    pub const MUTED: Color32 = Color32::from_rgb(0xa3, 0xa6, 0xae);
    /// Accent orange.
    pub const ACCENT: Color32 = Color32::from_rgb(0xf0, 0x8a, 0x3c);
    /// Texte sur l'accent.
    pub const ON_ACCENT: Color32 = Color32::from_rgb(0x1c, 0x1d, 0x20);
    /// Fond du viewport.
    pub const VIEWPORT: Color32 = Color32::from_rgb(0x15, 0x16, 0x1a);
    /// Sélection (accent à 16 %).
    pub const SELECTION: Color32 = Color32::from_rgba_premultiplied(38, 22, 10, 41);
    /// Succès.
    pub const OK: Color32 = Color32::from_rgb(0x7b, 0xd8, 0x8f);
    /// Avertissement.
    pub const WARN: Color32 = Color32::from_rgb(0xf2, 0xc1, 0x4e);
    /// Erreur.
    pub const ERROR: Color32 = Color32::from_rgb(0xff, 0x7b, 0x72);
}

/// Rayon des panneaux.
pub const PANEL_RADIUS: u8 = 10;
/// Rayon des contrôles.
pub const CONTROL_RADIUS: u8 = 6;
/// Écart entre panneaux flottants.
pub const PANEL_GAP: f32 = 6.0;

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "manrope".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Manrope-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "manrope-semibold".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Manrope-SemiBold.ttf"
        ))),
    );
    fonts.font_data.insert(
        "jetbrains-mono".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/JetBrainsMono-Regular.ttf"
        ))),
    );
    // Les polices d'egui restent en secours (symboles, émojis).
    if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
        list.insert(0, "manrope".into());
    }
    if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
        list.insert(0, "jetbrains-mono".into());
    }
    fonts.families.insert(
        FontFamily::Name("semibold".into()),
        vec!["manrope-semibold".into(), "manrope".into()],
    );
    fonts
}

/// Police des titres de section (majuscules, 12 px, demi-gras).
#[must_use]
pub fn section_font() -> FontId {
    FontId::new(11.5, FontFamily::Name("semibold".into()))
}

fn visuals() -> Visuals {
    use color::*;
    let mut v = Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.weak_text_color = Some(MUTED);
    v.panel_fill = APP_BG;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_corner_radius = CornerRadius::same(PANEL_RADIUS);
    v.menu_corner_radius = CornerRadius::same(CONTROL_RADIUS);
    v.window_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(90),
    };
    v.popup_shadow = v.window_shadow;
    v.extreme_bg_color = VIEWPORT;
    v.faint_bg_color = PANEL_HEADER;
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = WARN;
    v.error_fg_color = ERROR;
    v.selection.bg_fill = SELECTION;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.text_cursor.stroke = Stroke::new(2.0, ACCENT);

    let radius = CornerRadius::same(CONTROL_RADIUS);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = PANEL;
    w.noninteractive.weak_bg_fill = PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = radius;
    for (state, fill) in [
        (&mut w.inactive, PANEL_HEADER),
        (&mut w.hovered, Color32::from_rgb(0x33, 0x34, 0x3a)),
        (&mut w.active, Color32::from_rgb(0x3b, 0x3c, 0x43)),
        (&mut w.open, PANEL_HEADER),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.corner_radius = radius;
        state.fg_stroke = Stroke::new(1.0, TEXT);
        state.bg_stroke = Stroke::new(1.0, BORDER);
    }
    w.hovered.bg_stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.6));
    w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    v
}

/// Applique le thème Forge Doux au contexte egui.
pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals());
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(17.0, FontFamily::Name("semibold".into())),
            ),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(13.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(11.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.5, FontFamily::Monospace),
            ),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.window_margin = Margin::same(12);
        style.spacing.menu_margin = Margin::same(8);
        style.spacing.interact_size.y = 24.0;
    });
}

/// Cadre d'un panneau flottant (fond, bordure, coins arrondis).
pub fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(color::PANEL)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(PANEL_RADIUS))
        .inner_margin(Margin::same(10))
}

/// Titre de section : majuscules, petit, gris.
pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(
        egui::RichText::new(title.to_uppercase())
            .font(section_font())
            .color(color::MUTED),
    );
}

/// Pastille de statut (ex. « MCP actif »).
pub fn pill(ui: &mut egui::Ui, text: &str, dot: Color32) -> egui::Response {
    egui::Frame::new()
        .fill(color::PANEL_HEADER)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.0, dot);
                ui.label(egui::RichText::new(text).size(12.0));
            });
        })
        .response
}

/// Bouton plein couleur accent (action principale).
pub fn accent_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(text).color(color::ON_ACCENT))
            .fill(color::ACCENT)
            .corner_radius(CornerRadius::same(CONTROL_RADIUS)),
    )
}
