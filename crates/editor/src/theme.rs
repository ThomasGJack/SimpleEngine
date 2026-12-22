//! Style de l'éditeur : palettes sombre et claire, polices, espacements, boutons et cadres.
//!
//! Le sombre est le thème « Forge Doux » choisi par Thomas (gris neutre, accent orange, panneaux
//! arrondis détachés) ; le clair en garde l'accent, assombri pour rester lisible. Polices Manrope
//! (interface) et JetBrains Mono (valeurs, logs, chemins), licence SIL OFL (`assets/fonts/`).
//!
//! Aucun panneau n'écrit de couleur en dur : tout passe par [`color`], qui suit le thème courant
//! et le fondu de l'un à l'autre.

use std::cell::Cell;
use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke,
    TextStyle, Visuals,
};

use crate::prefs::Prefs;

/// Couleurs d'un thème.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    app_bg: Color32,
    panel: Color32,
    raised: Color32,
    hover: Color32,
    press: Color32,
    border: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    on_accent: Color32,
    viewport: Color32,
    selection: Color32,
    ok: Color32,
    warn: Color32,
    error: Color32,
    axis_x: Color32,
    axis_y: Color32,
    axis_z: Color32,
    info: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Thème sombre.
pub const DARK: Palette = Palette {
    app_bg: rgb(0x14_15_18),
    panel: rgb(0x1f_20_24),
    raised: rgb(0x29_2b_30),
    hover: rgb(0x34_36_3c),
    press: rgb(0x3e_40_47),
    border: rgb(0x35_37_3e),
    text: rgb(0xec_ec_ee),
    muted: rgb(0xa9_ac_b5),
    accent: rgb(0xf0_8a_3c),
    on_accent: rgb(0x1c_12_06),
    viewport: rgb(0x15_16_1a),
    selection: rgb(0x4a_33_23),
    ok: rgb(0x7b_d8_8f),
    warn: rgb(0xf2_c1_4e),
    error: rgb(0xff_7b_72),
    axis_x: rgb(0xff_7b_72),
    axis_y: rgb(0x7b_d8_8f),
    axis_z: rgb(0x7a_b4_ff),
    info: rgb(0x8e_c5_ff),
};

/// Thème clair.
pub const LIGHT: Palette = Palette {
    app_bg: rgb(0xe7_e8_ec),
    panel: rgb(0xfa_fa_fb),
    raised: rgb(0xec_ed_f0),
    hover: rgb(0xe0_e1_e6),
    press: rgb(0xd2_d3_da),
    border: rgb(0xcd_ce_d5),
    text: rgb(0x1d_1e_22),
    muted: rgb(0x55_58_62),
    accent: rgb(0xb4_4c_06),
    on_accent: rgb(0xff_ff_ff),
    viewport: rgb(0xf3_f3_f5),
    selection: rgb(0xfb_dd_c6),
    ok: rgb(0x1b_72_36),
    warn: rgb(0x80_5a_00),
    error: rgb(0xb3_26_1e),
    axis_x: rgb(0xc4_36_2d),
    axis_y: rgb(0x27_80_3f),
    axis_z: rgb(0x23_60_bd),
    info: rgb(0x1f_5f_a8),
};

impl Palette {
    fn mix(self, other: Self, t: f32) -> Self {
        let m = |a: Color32, b: Color32| a.lerp_to_gamma(b, t);
        Self {
            app_bg: m(self.app_bg, other.app_bg),
            panel: m(self.panel, other.panel),
            raised: m(self.raised, other.raised),
            hover: m(self.hover, other.hover),
            press: m(self.press, other.press),
            border: m(self.border, other.border),
            text: m(self.text, other.text),
            muted: m(self.muted, other.muted),
            accent: m(self.accent, other.accent),
            on_accent: m(self.on_accent, other.on_accent),
            viewport: m(self.viewport, other.viewport),
            selection: m(self.selection, other.selection),
            ok: m(self.ok, other.ok),
            warn: m(self.warn, other.warn),
            error: m(self.error, other.error),
            axis_x: m(self.axis_x, other.axis_x),
            axis_y: m(self.axis_y, other.axis_y),
            axis_z: m(self.axis_z, other.axis_z),
            info: m(self.info, other.info),
        }
    }
}

/// Style posé sur un contexte egui : part du clair (0 à 1), affichage simple, animations.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Applied {
    light: f32,
    simple: bool,
    motion: bool,
}

thread_local! {
    // egui dessine sur un seul fil : chaque fil (chaque test) a son thème courant.
    static PALETTE: Cell<Palette> = const { Cell::new(DARK) };
}

/// Couleurs du thème courant.
pub mod color {
    use super::{Color32, PALETTE};

    macro_rules! colors {
        ($($(#[$doc:meta])* $name:ident => $field:ident),* $(,)?) => {
            $($(#[$doc])* #[must_use] pub fn $name() -> Color32 { PALETTE.get().$field })*
        };
    }
    colors! {
        /// Fond de l'application.
        app_bg => app_bg,
        /// Fond des panneaux.
        panel => panel,
        /// Fond d'un élément posé sur un panneau : bouton, champ, onglet actif.
        panel_header => raised,
        /// Élément survolé.
        hover => hover,
        /// Élément enfoncé.
        press => press,
        /// Bordures (1 px).
        border => border,
        /// Texte principal.
        text => text,
        /// Texte secondaire.
        muted => muted,
        /// Accent orange.
        accent => accent,
        /// Texte sur l'accent.
        on_accent => on_accent,
        /// Fond du viewport et des champs de texte.
        viewport => viewport,
        /// Sélection.
        selection => selection,
        /// Succès.
        ok => ok,
        /// Avertissement.
        warn => warn,
        /// Erreur.
        error => error,
        /// Axe X.
        axis_x => axis_x,
        /// Axe Y.
        axis_y => axis_y,
        /// Axe Z.
        axis_z => axis_z,
        /// Information, noms de fonctions du moteur.
        info => info,
    }
}

/// Rayon des panneaux.
pub const PANEL_RADIUS: u8 = 12;
/// Rayon des contrôles.
pub const CONTROL_RADIUS: u8 = 8;
/// Écart entre panneaux flottants.
pub const PANEL_GAP: f32 = 8.0;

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
    let mut semibold = vec!["manrope-semibold".to_owned()];
    if let Some(list) = fonts.families.get(&FontFamily::Proportional) {
        semibold.extend(list.iter().cloned());
    }
    fonts
        .families
        .insert(FontFamily::Name("semibold".into()), semibold);
    fonts
}

/// Police demi-grasse de `size` points.
#[must_use]
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

/// Ombre portée d'un élément qui flotte.
#[must_use]
pub fn shadow(blur: u8, alpha: u8) -> Shadow {
    Shadow {
        offset: [0, (blur / 3) as i8],
        blur,
        spread: 0,
        color: Color32::from_black_alpha(alpha),
    }
}

fn visuals(light: bool, motion: bool) -> Visuals {
    use color::*;
    let mut v = if light {
        Visuals::light()
    } else {
        Visuals::dark()
    };
    v.override_text_color = Some(text());
    v.weak_text_color = Some(muted());
    v.panel_fill = app_bg();
    v.window_fill = panel();
    v.window_stroke = Stroke::new(1.0, border());
    v.window_corner_radius = CornerRadius::same(PANEL_RADIUS);
    v.menu_corner_radius = CornerRadius::same(PANEL_RADIUS - 2);
    v.window_shadow = shadow(28, if light { 50 } else { 120 });
    v.popup_shadow = shadow(18, if light { 40 } else { 100 });
    v.extreme_bg_color = viewport();
    v.faint_bg_color = panel_header();
    v.hyperlink_color = accent();
    v.warn_fg_color = warn();
    v.error_fg_color = error();
    v.selection.bg_fill = selection();
    v.selection.stroke = Stroke::new(1.0, if light { text() } else { accent() });
    v.text_cursor.stroke = Stroke::new(2.0, accent());

    let radius = CornerRadius::same(CONTROL_RADIUS);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = panel();
    w.noninteractive.weak_bg_fill = panel();
    w.noninteractive.bg_stroke = Stroke::new(1.0, border());
    w.noninteractive.fg_stroke = Stroke::new(1.0, text());
    w.noninteractive.corner_radius = radius;
    for (state, fill) in [
        (&mut w.inactive, panel_header()),
        (&mut w.hovered, hover()),
        (&mut w.active, press()),
        (&mut w.open, hover()),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.corner_radius = radius;
        state.fg_stroke = Stroke::new(1.0, text());
        state.bg_stroke = Stroke::new(1.0, border());
        state.expansion = 0.0;
    }
    w.hovered.bg_stroke = Stroke::new(1.0, border());
    w.active.bg_stroke = Stroke::new(1.0, accent());
    if motion {
        w.hovered.expansion = 0.5;
        w.active.expansion = -0.5;
    }
    v
}

/// Pose les polices et le style de départ (sombre, affichage complet) sur un contexte egui.
pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Dark);
    restyle(
        ctx,
        Applied {
            light: 0.0,
            simple: false,
            motion: true,
        },
    );
}

/// Suit les préférences ; le passage du sombre au clair est un fondu. À appeler à chaque image.
pub fn follow(ctx: &egui::Context, prefs: &Prefs) {
    let target = if prefs.light(ctx) { 1.0 } else { 0.0 };
    let id = egui::Id::unique("theme_fondu");
    let time = if prefs.motion { 0.3 } else { 0.0 };
    let wanted = Applied {
        light: ctx.animate_value_with_time(id, target, time),
        simple: prefs.simple,
        motion: prefs.motion,
    };
    if ctx.data(|d| d.get_temp::<Applied>(egui::Id::unique("theme_pose"))) != Some(wanted) {
        restyle(ctx, wanted);
    } else {
        // Plusieurs contextes (panneaux détachés) sur un même fil.
        PALETTE.set(DARK.mix(LIGHT, wanted.light));
    }
}

fn restyle(ctx: &egui::Context, wanted: Applied) {
    PALETTE.set(DARK.mix(LIGHT, wanted.light));
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("theme_pose"), wanted));
    ctx.set_visuals_of(
        egui::Theme::Dark,
        visuals(wanted.light > 0.5, wanted.motion),
    );
    // Affichage simple : textes et cibles plus grands. Complet : la densité d'avant.
    let (body, height, gap) = if wanted.simple {
        (14.5, 28.0, 8.0)
    } else {
        (13.5, 24.0, 6.0)
    };
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.text_styles = [
            (TextStyle::Heading, bold(body + 3.5)),
            (TextStyle::Body, FontId::new(body, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(body, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(body - 2.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(body - 1.0, FontFamily::Monospace),
            ),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, gap);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.window_margin = Margin::same(14);
        style.spacing.menu_margin = Margin::same(8);
        style.spacing.interact_size.y = height;
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        style.animation_time = if wanted.motion { 0.12 } else { 0.0 };
    });
}

/// Cadre d'un panneau flottant (fond, coins arrondis).
pub fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(color::panel())
        .corner_radius(CornerRadius::same(PANEL_RADIUS))
        .inner_margin(Margin::same(12))
}

/// Titre d'une section de réglages.
pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .font(bold(13.5))
            .color(color::text()),
    );
}

/// Pastille de statut (ex. « IA connectée »).
pub fn pill(ui: &mut egui::Ui, text: &str, dot: Color32) -> egui::Response {
    egui::Frame::new()
        .fill(color::panel_header())
        .corner_radius(CornerRadius::same(CONTROL_RADIUS))
        .inner_margin(Margin::symmetric(10, 1))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let point = |ui: &mut egui::Ui| {
                    let size = egui::Vec2::splat(8.0);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.0, dot);
                };
                let text = egui::RichText::new(text).size(12.5);
                // Le point reste à gauche du texte, même dans une barre remplie par la droite.
                if ui.layout().prefer_right_to_left() {
                    ui.label(text);
                    point(ui);
                } else {
                    point(ui);
                    ui.label(text);
                }
            });
        })
        .response
}

/// Bouton plein couleur accent (action principale).
pub fn accent_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    crate::fx::primary_button(ui, None, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f32 {
        let l = egui::Rgba::from(c);
        0.2126 * l.r() + 0.7152 * l.g() + 0.0722 * l.b()
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Chaque texte se lit sur chaque fond, dans les deux thèmes (WCAG AA : 4,5).
    #[test]
    fn every_text_is_readable_in_both_themes() {
        for (name, p) in [("sombre", DARK), ("clair", LIGHT)] {
            let texts = [p.text, p.muted, p.ok, p.warn, p.error, p.info, p.accent];
            for (t, text) in texts.into_iter().enumerate() {
                for (b, back) in [p.app_bg, p.panel, p.raised, p.viewport]
                    .into_iter()
                    .enumerate()
                {
                    // Le gris du fond d'application ne porte que du texte gris ou noir.
                    if b == 0 && t > 1 {
                        continue;
                    }
                    let c = contrast(text, back);
                    assert!(c >= 4.5, "{name} : texte {t} sur fond {b} : {c:.2}");
                }
            }
            assert!(contrast(p.on_accent, p.accent) >= 4.5, "{name} : bouton");
            assert!(contrast(p.text, p.selection) >= 4.5, "{name} : sélection");
        }
    }
}
