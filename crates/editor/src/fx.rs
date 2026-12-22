//! Boutons, animations et effets de l'éditeur.
//!
//! Chaque effet dit quelque chose : ce qui est cliquable s'éclaire, ce qui vient d'arriver glisse à
//! sa place, le jeu qui tourne brille. Tout s'arrête si la personne coupe les animations
//! ([`crate::prefs::Prefs::motion`]) : egui annonce alors des durées nulles.

use std::f32::consts::TAU;

use egui::{
    Align2, Color32, CornerRadius, Id, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, Vec2, pos2, vec2,
};

use crate::icons::{self, Icon};
use crate::theme::{self, CONTROL_RADIUS, color};

/// Animations actives dans ce contexte.
#[must_use]
pub fn motion(ctx: &egui::Context) -> bool {
    ctx.global_style().animation_time > 0.0
}

/// Départ rapide, arrivée douce.
#[must_use]
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Avancement (0 à 1) d'une apparition commencée à la première image où `id` est vu, après
/// `delay` secondes et pendant `time` secondes.
pub fn appear(ctx: &egui::Context, id: Id, delay: f32, time: f32) -> f32 {
    if !motion(ctx) {
        return 1.0;
    }
    let now = ctx.input(|i| i.time);
    let id = id.with("apparition");
    let born = ctx.data_mut(|d| *d.get_temp_mut_or(id, now));
    let t = ((now - born) as f32 - delay) / time;
    if t < 1.0 {
        ctx.request_repaint();
    }
    ease(t)
}

/// Rejoue l'apparition de `id` la prochaine fois.
pub fn forget(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.remove::<f64>(id.with("apparition")));
}

/// Halo lumineux autour de `rect`.
pub fn glow(painter: &Painter, rect: Rect, radius: u8, color: Color32, strength: f32) {
    if strength <= 0.01 {
        return;
    }
    let shadow = egui::Shadow {
        offset: [0, 2],
        blur: 18,
        spread: 1,
        color: color.gamma_multiply(0.45 * strength),
    };
    painter.add(shadow.as_shape(rect, CornerRadius::same(radius)));
}

fn hovered(ui: &Ui, response: &Response) -> f32 {
    ui.ctx().animate_bool_responsive(
        response.id.with("survol"),
        response.hovered() || response.has_focus(),
    )
}

/// Un peu plus petit tant que la souris appuie.
fn pressed(ui: &Ui, response: &Response) -> f32 {
    let down = response.is_pointer_button_down_on();
    ui.ctx()
        .animate_bool_with_time(response.id.with("appui"), down, ui.style().animation_time * 0.6)
}

fn focus_ring(ui: &Ui, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(1.0),
            CONTROL_RADIUS,
            Stroke::new(2.0, color::accent()),
            StrokeKind::Outside,
        );
    }
}

fn name(ui: &Ui, response: &Response, label: &str, on: Option<bool>) {
    let enabled = ui.is_enabled();
    response.widget_info(|| match on {
        Some(on) => egui::WidgetInfo::selected(egui::Role::Button, enabled, on, label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, label),
    });
}

/// Bouton carré : une icône, son nom au survol et pour les lecteurs d'écran.
pub fn icon_button(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    square(ui, icon, label, None)
}

/// Bouton carré qui reste allumé.
pub fn icon_toggle(ui: &mut Ui, icon: Icon, label: &str, on: bool) -> Response {
    square(ui, icon, label, Some(on))
}

fn square(ui: &mut Ui, icon: Icon, label: &str, on: Option<bool>) -> Response {
    let side = ui.spacing().interact_size.y + 6.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    name(ui, &response, label, on);
    if ui.is_rect_visible(rect) {
        let hover = hovered(ui, &response);
        let lit = ui
            .ctx()
            .animate_bool_responsive(response.id.with("allumé"), on == Some(true));
        let painter = ui.painter();
        if lit > 0.0 {
            painter.rect_filled(rect, CONTROL_RADIUS, color::selection().gamma_multiply(lit));
        }
        if hover > 0.0 && lit < 1.0 {
            painter.rect_filled(rect, CONTROL_RADIUS, color::hover().gamma_multiply(hover));
        }
        let ink = color::muted()
            .lerp_to_gamma(color::text(), hover)
            .lerp_to_gamma(color::accent(), lit);
        let size = 18.0 * (1.0 + 0.06 * hover - 0.12 * pressed(ui, &response));
        icons::paint(
            painter,
            Rect::from_center_size(rect.center(), Vec2::splat(size)),
            icon,
            ink,
        );
        focus_ring(ui, &response);
    }
    response.on_hover_text(label)
}

/// Bouton avec une icône et un texte.
pub fn icon_text_button(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    wide(ui, Some(icon), label, false)
}

/// Bouton plein couleur accent : l'action principale de l'écran. Il s'illumine au survol.
pub fn primary_button(ui: &mut Ui, icon: Option<Icon>, label: &str) -> Response {
    wide(ui, icon, label, true)
}

fn wide(ui: &mut Ui, icon: Option<Icon>, label: &str, primary: bool) -> Response {
    let ink = if primary {
        color::on_accent()
    } else {
        color::text()
    };
    let font = if primary {
        theme::bold(egui::TextStyle::Button.resolve(ui.style()).size)
    } else {
        egui::TextStyle::Button.resolve(ui.style())
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let pad = if primary { 16.0 } else { 11.0 };
    let lead = if icon.is_some() { 24.0 } else { 0.0 };
    let size = vec2(
        galley.size().x + 2.0 * pad + lead,
        ui.spacing().interact_size.y + 6.0,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    name(ui, &response, label, None);
    if ui.is_rect_visible(rect) {
        let hover = hovered(ui, &response);
        let down = pressed(ui, &response);
        let painter = ui.painter();
        let body = rect.shrink(down);
        if primary {
            glow(painter, body, CONTROL_RADIUS, color::accent(), hover);
            let fill = color::accent().lerp_to_gamma(Color32::WHITE, 0.10 * hover);
            painter.rect_filled(body, CONTROL_RADIUS, fill);
        } else {
            let fill = color::panel_header().lerp_to_gamma(color::hover(), hover);
            painter.rect_filled(body, CONTROL_RADIUS, fill);
        }
        let mut x = body.left() + pad;
        if let Some(icon) = icon {
            let center = pos2(x + 8.0, body.center().y);
            icons::paint(
                painter,
                Rect::from_center_size(center, Vec2::splat(16.0)),
                icon,
                ink,
            );
            x += lead;
        }
        let y = body.center().y - galley.size().y / 2.0;
        painter.galley(pos2(x, y), galley, ink);
        focus_ring(ui, &response);
    }
    response
}

/// Choix exclusif sous forme de pastille qui glisse d'un bouton à l'autre. Rend le choix cliqué.
pub fn segments<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    current: T,
    choices: &[(T, Option<Icon>, &str, &str)],
) -> Option<T> {
    let mut chosen = None;
    let height = ui.spacing().interact_size.y + 6.0;
    let font = egui::TextStyle::Button.resolve(ui.style());
    let slot = ui.painter().add(egui::Shape::Noop);
    let back = ui.painter().add(egui::Shape::Noop);
    let mut whole = Rect::NOTHING;
    let mut selected = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (value, icon, label, hint) in choices {
            let on = *value == current;
            // Une icône seule porte quand même son nom.
            let text = if icon.is_some() { "" } else { *label };
            let galley = ui.painter().layout_no_wrap(
                text.to_owned(),
                font.clone(),
                Color32::PLACEHOLDER,
            );
            let width = if icon.is_some() {
                height
            } else {
                galley.size().x + 22.0
            };
            let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
            name(ui, &response, label, Some(on));
            whole = whole.union(rect);
            if on {
                selected = Some(rect);
            }
            let hover = hovered(ui, &response);
            let ink = if on {
                color::accent()
            } else {
                color::muted().lerp_to_gamma(color::text(), hover)
            };
            if let Some(icon) = icon {
                let size = 18.0 * (1.0 + 0.06 * hover - 0.12 * pressed(ui, &response));
                icons::paint(
                    ui.painter(),
                    Rect::from_center_size(rect.center(), Vec2::splat(size)),
                    *icon,
                    ink,
                );
            } else {
                let at = rect.center() - galley.size() / 2.0;
                ui.painter().galley(at, galley, ink);
            }
            focus_ring(ui, &response);
            if response.clicked() {
                chosen = Some(*value);
            }
            response.on_hover_text(*hint);
        }
    });
    ui.painter().set(
        slot,
        egui::Shape::rect_filled(whole, CONTROL_RADIUS, color::panel_header()),
    );
    if let Some(rect) = selected {
        let time = ui.style().animation_time * 1.4;
        let id = ui.id().with(id);
        // Place relative : la pastille ne traîne pas quand toute la barre bouge.
        let left = whole.left();
        let x = ui
            .ctx()
            .animate_value_with_time(id.with("x"), rect.left() - left, time);
        let w = ui
            .ctx()
            .animate_value_with_time(id.with("w"), rect.width(), time);
        let pill = Rect::from_min_size(pos2(left + x, rect.top()), vec2(w, rect.height()));
        ui.painter().set(
            back,
            egui::Shape::rect_filled(pill, CONTROL_RADIUS, color::selection()),
        );
    }
    chosen
}

/// Champ de recherche avec sa loupe et une croix pour l'effacer.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    let width = ui.available_width();
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .margin(egui::Margin {
                left: 30,
                right: 26,
                top: 6,
                bottom: 6,
            })
            .desired_width(width),
    );
    let icon = Rect::from_center_size(
        pos2(r.rect.left() + 16.0, r.rect.center().y),
        Vec2::splat(15.0),
    );
    icons::paint(ui.painter(), icon, Icon::Search, color::muted());
    if !text.is_empty() {
        let rect = Rect::from_center_size(
            pos2(r.rect.right() - 14.0, r.rect.center().y),
            Vec2::splat(20.0),
        );
        let clear = ui.interact(rect, r.id.with("effacer"), Sense::click());
        name(ui, &clear, "Effacer la recherche", None);
        let ink = color::muted().lerp_to_gamma(color::text(), hovered(ui, &clear));
        icons::paint(ui.painter(), rect.shrink(4.0), Icon::Close, ink);
        if clear.clicked() {
            text.clear();
        }
    }
    r
}

/// État vide : ce qu'est cet endroit, et quoi faire maintenant.
pub fn empty_state(ui: &mut Ui, icon: Icon, title: &str, text: &str) {
    let t = appear(ui.ctx(), ui.id().with(title), 0.0, 0.25);
    ui.vertical_centered(|ui| {
        ui.multiply_opacity(t);
        ui.add_space(24.0 + 8.0 * (1.0 - t));
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 26.0, color::panel_header());
        icons::paint(ui.painter(), rect.shrink(14.0), icon, color::accent());
        ui.add_space(8.0);
        ui.label(egui::RichText::new(title).font(theme::bold(15.0)));
        ui.add(
            egui::Label::new(egui::RichText::new(text).color(color::muted()))
                .wrap()
                .halign(egui::Align::Center),
        );
        ui.add_space(8.0);
    });
}

/// Nombre pseudo-aléatoire stable entre 0 et 1.
fn grain(i: u32, salt: u32) -> f32 {
    let mut h = i
        .wrapping_mul(0x9E37_79B9)
        .wrapping_add(salt.wrapping_mul(0x85EB_CA6B));
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 13;
    (h % 10_000) as f32 / 10_000.0
}

/// Braises qui montent dans `rect`. Leur place ne dépend que de l'heure : rien à garder.
pub fn embers(painter: &Painter, rect: Rect, count: u32) {
    let ctx = painter.ctx().clone();
    let moving = motion(&ctx);
    let time = if moving {
        ctx.input(|i| i.time)
    } else {
        3.0
    };
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    for i in 0..count {
        let speed = 0.035 + 0.05 * f64::from(grain(i, 1));
        let life = (time * speed + f64::from(grain(i, 2))).fract() as f32;
        let sway = (life * TAU * (1.0 + grain(i, 3)) + grain(i, 4) * TAU).sin();
        let x = rect.left() + rect.width() * grain(i, 5) + sway * 14.0;
        let y = rect.bottom() - rect.height() * 1.05 * life;
        let fade = (life * std::f32::consts::PI).sin().max(0.0);
        let size = 0.8 + 1.8 * grain(i, 6);
        let at = pos2(x, y);
        painter.circle_filled(at, size * 3.2, color::accent().gamma_multiply(0.07 * fade));
        painter.circle_filled(at, size, color::accent().gamma_multiply(0.75 * fade));
    }
    if moving {
        ctx.request_repaint();
    }
}

/// Cadre lumineux de la vue pendant que le jeu tourne. `on` : 0 à 1.
pub fn live_frame(painter: &Painter, rect: Rect, on: f32) {
    if on <= 0.0 {
        return;
    }
    let ctx = painter.ctx();
    let pulse = if motion(ctx) {
        ctx.request_repaint();
        0.75 + 0.25 * (ctx.input(|i| i.time) * 2.4).sin() as f32
    } else {
        1.0
    };
    let c = color::accent();
    for (inset, alpha) in [(4.0, 0.10), (2.5, 0.22)] {
        painter.rect_stroke(
            rect.shrink(inset),
            theme::CONTROL_RADIUS,
            Stroke::new(3.0, c.gamma_multiply(alpha * on * pulse)),
            StrokeKind::Inside,
        );
    }
    painter.rect_stroke(
        rect,
        theme::CONTROL_RADIUS,
        Stroke::new(2.0, c.gamma_multiply(on)),
        StrokeKind::Inside,
    );
}

/// Petit message qui arrive en bas à droite puis s'en va.
#[derive(Debug, Clone)]
pub struct Toast {
    /// Texte.
    pub text: String,
    /// Icône.
    pub icon: Icon,
    /// Couleur de l'icône : succès, avertissement, erreur.
    pub kind: ToastKind,
    /// Heure d'arrivée (horloge d'egui).
    pub born: f64,
}

/// Nature d'un message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    /// Réussite.
    Ok,
    /// À savoir.
    Warn,
    /// Échec.
    Error,
}

impl ToastKind {
    fn color(self) -> Color32 {
        match self {
            Self::Ok => color::ok(),
            Self::Warn => color::warn(),
            Self::Error => color::error(),
        }
    }

    /// Durée d'affichage, en secondes : une erreur reste plus longtemps.
    #[must_use]
    pub fn life(self) -> f64 {
        match self {
            Self::Ok => 2.5,
            Self::Warn => 5.0,
            Self::Error => 8.0,
        }
    }
}

/// Dessine les messages au-dessus de tout, sans bloquer la souris.
pub fn toasts(ctx: &egui::Context, list: &mut Vec<Toast>, corner: Pos2) {
    let now = ctx.input(|i| i.time);
    list.retain(|t| now - t.born < t.kind.life());
    let extra = list.len().saturating_sub(4);
    list.drain(..extra);
    if list.is_empty() {
        return;
    }
    let animated = motion(ctx);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        Id::unique("messages"),
    ));
    let mut bottom = corner.y;
    for toast in list.iter().rev() {
        let age = (now - toast.born) as f32;
        let left = toast.kind.life() as f32 - age;
        let t = if animated {
            ease(age / 0.25).min(ease(left / 0.3))
        } else {
            1.0
        };
        let galley = painter.layout(
            toast.text.clone(),
            egui::FontId::proportional(13.5),
            color::text(),
            320.0,
        );
        let size = vec2(galley.size().x + 52.0, galley.size().y + 22.0);
        let min = pos2(corner.x - size.x + 40.0 * (1.0 - t), bottom - size.y);
        let rect = Rect::from_min_size(min, size);
        let mut p = painter.clone();
        p.set_opacity(t);
        p.add(theme::shadow(16, 90).as_shape(rect, theme::PANEL_RADIUS));
        p.rect(
            rect,
            theme::PANEL_RADIUS,
            color::panel(),
            Stroke::new(1.0, color::border()),
            StrokeKind::Inside,
        );
        let mark = Rect::from_center_size(rect.left_center() + vec2(22.0, 0.0), Vec2::splat(18.0));
        icons::paint(&p, mark, toast.icon, toast.kind.color());
        p.galley(rect.min + vec2(40.0, 11.0), galley, color::text());
        bottom -= (size.y + 8.0) * t;
    }
    let next = list
        .iter()
        .map(|t| t.kind.life() - (now - t.born))
        .fold(f64::MAX, f64::min);
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(if animated {
        1.0 / 60.0
    } else {
        next.max(0.02)
    }));
}

/// Touche de clavier dessinée (« Ctrl K »).
pub fn key_cap(painter: &Painter, right_center: Pos2, text: &str) -> Rect {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        egui::FontId::monospace(11.0),
        color::muted(),
    );
    let size = galley.size() + vec2(10.0, 4.0);
    let rect = Align2::RIGHT_CENTER.anchor_size(right_center, size);
    painter.rect_filled(rect, 5.0, color::hover());
    painter.galley(rect.min + vec2(5.0, 2.0), galley, color::muted());
    rect
}
