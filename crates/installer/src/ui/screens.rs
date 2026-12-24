//! Les écrans d'installation et de versions (maquettes « Installeur SimpleEngine — propositions », choix B + C + D) :
//! **Braise**, **Atelier** et **Hub**, plus les options avancées et les confirmations.
//!
//! Mode immédiat : chaque image redessine tout ; un bouton renvoie son action s'il vient
//! d'être cliqué. Les zones cliquables de l'image sont gardées dans [`Frame::hits`].

use tiny_skia::{Color, PathBuilder, Pixmap};

use super::fx::{Fx, ease};
use super::home::{forged_logo, forged_wordmark, molten, spinner};
use super::model::{Action, Fetch, Model, RowState, Screen, SysToggle, UpdateStatus};
use super::paint::{Painter, R, Weight};
use super::theme::*;
use super::{HEIGHT, WIDTH};
use crate::state::{Channel, human_size};

/// Images de la vitrine (rendus réels du moteur), recadrées en 340×560 @2x.
pub struct Slides {
    pub images: Vec<(Pixmap, &'static str)>,
}

impl Slides {
    /// Décode les images embarquées.
    pub fn load() -> crate::Result<Self> {
        let raw: [(&[u8], &'static str); 4] = [
            (
                include_bytes!("../../assets/course_montagne.jpg"),
                "Des voitures simulées roue par roue.",
            ),
            (
                include_bytes!("../../assets/mer_sillage.jpg"),
                "Une mer qui garde le sillage des bateaux.",
            ),
            (
                include_bytes!("../../assets/course_nuit.jpg"),
                "La nuit, éclairée par de vraies lampes.",
            ),
            (
                include_bytes!("../../assets/orbite_station.jpg"),
                "Décoller, se mettre en orbite, s'amarrer.",
            ),
        ];
        let mut images = Vec::new();
        for (bytes, caption) in raw {
            images.push((super::paint::decode_image(bytes)?, caption));
        }
        Ok(Self { images })
    }
}

/// Entrées de la souris pour une image.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pointer {
    pub pos: Option<(f32, f32)>,
    /// Bouton relâché pendant cette image.
    pub clicked: bool,
}

/// Une image en cours de dessin.
pub struct Frame<'p, 'f> {
    pub p: &'p mut Painter<'f>,
    pub pointer: Pointer,
    pub actions: Vec<Action>,
    /// Zones interactives dessinées (la barre de titre ne glisse pas dessus).
    pub hits: Vec<R>,
    pub fx: Fx,
    /// Une boîte modale est ouverte : seuls ses boutons répondent.
    modal_depth: u32,
    modal_open: bool,
}

/// Style de bouton.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

impl<'p, 'f> Frame<'p, 'f> {
    /// Image sans animation : tout est à sa place.
    pub fn new(p: &'p mut Painter<'f>, pointer: Pointer) -> Self {
        Self::animated(p, pointer, Fx::still())
    }

    pub fn animated(p: &'p mut Painter<'f>, pointer: Pointer, fx: Fx) -> Self {
        Self {
            p,
            pointer,
            actions: Vec::new(),
            hits: Vec::new(),
            fx,
            modal_depth: 0,
            modal_open: false,
        }
    }

    /// Décor de la forge et braises (`rate` par seconde).
    pub(super) fn scenery(&mut self, rate: f32) {
        self.fx.forge(self.p);
        self.fx.embers(rate);
        self.fx.draw_sparks(self.p, true);
    }

    /// Dessine un groupe qui monte à sa place à l'arrivée de l'écran, après les `order` précédents.
    pub(super) fn rise(&mut self, order: f32, draw: impl FnOnce(&mut Self)) {
        let t = self.fx.enter(order);
        self.shift(t, 18.0, draw);
    }

    /// Dessine un groupe qui monte à sa place quand `name` apparaît, même en cours d'écran.
    pub(super) fn appear(&mut self, name: &str, draw: impl FnOnce(&mut Self)) {
        let t = ease(self.fx.since(name, 0.45));
        self.shift(t, 22.0, draw);
    }

    /// Les zones cliquables sont déjà à leur place finale : un clic pendant l'entrée compte.
    fn shift(&mut self, t: f32, by: f32, draw: impl FnOnce(&mut Self)) {
        let before = (self.p.alpha, self.p.offset);
        self.p.alpha *= t;
        self.p.offset.1 += (1.0 - t) * by;
        draw(self);
        (self.p.alpha, self.p.offset) = before;
    }

    fn active(&self) -> bool {
        !self.modal_open || self.modal_depth > 0
    }

    /// Vrai si la souris survole `r` (et qu'aucune boîte modale ne bloque).
    pub fn hover(&self, r: R) -> bool {
        self.active() && self.pointer.pos.is_some_and(|p| r.contains(p))
    }

    /// Zone cliquable sans dessin : pousse l'action si elle vient d'être cliquée.
    pub fn hit(&mut self, r: R, action: Action) -> bool {
        if !self.active() {
            return false;
        }
        self.hits.push(r);
        if self.pointer.clicked && self.hover(r) {
            self.actions.push(action);
            true
        } else {
            false
        }
    }

    /// Bouton texte.
    pub fn button(&mut self, r: R, label: &str, kind: Kind, enabled: bool, action: Action) {
        self.any_button(r, None, label, kind, enabled, action);
    }

    /// Grand bouton principal, avec une icône.
    pub(super) fn big_button(
        &mut self,
        r: R,
        icon: Icon,
        label: &str,
        enabled: bool,
        action: Action,
    ) {
        self.any_button(r, Some(icon), label, Kind::Primary, enabled, action);
    }

    fn any_button(
        &mut self,
        r: R,
        icon: Option<Icon>,
        label: &str,
        kind: Kind,
        enabled: bool,
        action: Action,
    ) {
        let on = enabled && self.hover(r);
        let t = self.fx.hover(r, on);
        let (fill, line, fg, weight) = match kind {
            Kind::Primary => {
                let c = mix(accent(), accent_hover(), t);
                (c, c, on_accent(), Weight::Bold)
            }
            Kind::Secondary => (
                mix(panel_header(), rgb(0x34363c), t),
                mix(border(), border_strong(), t),
                text(),
                Weight::SemiBold,
            ),
            Kind::Ghost => (
                with_alpha(rgb(0x2a2b30), t),
                rgba(0, 0.0),
                mix(muted(), text(), t),
                Weight::SemiBold,
            ),
            Kind::Danger => (
                mix(error(), rgb(0xff958e), t),
                error(),
                on_accent(),
                Weight::Bold,
            ),
        };
        let big = r.h >= 50.0;
        // Enfoncé sous le doigt, sinon un peu soulevé au survol.
        let press = on && self.fx.down && self.fx.motion();
        let lift = if press { 1.5 } else { -1.5 * t };
        let before = self.p.offset;
        if self.fx.motion() {
            self.p.offset.1 += lift;
        }
        let rad = if big { 14.0 } else { 8.0 };
        let (fill, line, fg) = if enabled {
            (fill, line, fg)
        } else if kind == Kind::Primary {
            (rgb(0x6b4a30), rgb(0x6b4a30), with_alpha(fg, 0.6))
        } else {
            (fill, line, with_alpha(fg, 0.45))
        };
        if enabled && kind == Kind::Primary {
            let idle = if big {
                0.16 + 0.08 * self.fx.breath(3.0)
            } else {
                0.04
            };
            self.p.light(
                (r.cx(), r.cy() + 4.0),
                (r.w * 0.68, r.h * 1.35),
                [1.0, 0.48, 0.18],
                idle + 0.26 * t,
            );
        }
        self.p.fill_rrect(r, rad, line);
        self.p.fill_rrect(r.inset(1.0), rad - 1.0, fill);
        if enabled && big {
            let at = self.fx.sweep(4.5, 0.9);
            self.p.sheen(r, rad, at, 0.38);
        }
        let size = if big { 18.0 } else { 14.0 };
        let weight = if big { Weight::ExtraBold } else { weight };
        let y = r.cy() - size * 0.625;
        if let Some(icon) = icon {
            let (side, gap) = if big { (20.0, 32.0) } else { (14.0, 20.0) };
            let w = self.p.measure(label, weight, size) + gap;
            let x = r.cx() - w / 2.0;
            draw_icon(self.p, icon, x + side / 2.0, r.cy(), side, fg);
            self.p.text(x + gap, y, label, weight, size, fg);
        } else {
            self.p.text_centered(r.cx(), y, label, weight, size, fg);
        }
        self.p.offset = before;
        if enabled && self.hit(r, action) && kind == Kind::Primary {
            let at = self.pointer.pos.unwrap_or((r.cx(), r.cy()));
            self.fx.burst(at, 34, 240.0);
        }
    }

    /// Lien texte (souligné au survol). Renvoie sa largeur.
    pub fn link(
        &mut self,
        x: f32,
        y: f32,
        label: &str,
        size: f32,
        color: Color,
        action: Action,
    ) -> f32 {
        let w = self.p.measure(label, Weight::SemiBold, size);
        let r = R::new(x - 2.0, y - 2.0, w + 4.0, size * 1.25 + 4.0);
        let hov = self.hover(r);
        let c = if hov { text() } else { color };
        self.p.text(x, y, label, Weight::SemiBold, size, c);
        if hov {
            self.p.fill_rect(R::new(x, y + size * 1.2, w, 1.0), c);
        }
        self.hit(r, action);
        w
    }

    /// Case à cocher avec libellé. `locked` = cochée et grisée (obligatoire).
    pub fn checkbox(
        &mut self,
        x: f32,
        y: f32,
        label: &str,
        on: bool,
        locked: bool,
        action: Action,
    ) -> f32 {
        let lw = self.p.measure(label, Weight::Medium, 14.0);
        let r = R::new(x, y, 18.0 + 10.0 + lw, 22.0);
        let hov = !locked && self.hover(r);
        draw_check(self.p, x, y + 2.0, on, locked, hov);
        self.p
            .text(x + 28.0, y + 2.0, label, Weight::Medium, 14.0, text());
        if !locked {
            self.hit(r, action);
        }
        r.w
    }

    /// Bouton icône de la barre de titre.
    fn title_button(&mut self, r: R, icon: Icon, action: Action) {
        let hov = self.hover(r);
        if hov {
            let bg = if icon == Icon::Close {
                rgb(0xc4473f)
            } else {
                panel_header()
            };
            self.p.fill_rrect(r, 6.0, bg);
        }
        let c = if hov { text() } else { muted() };
        draw_icon(self.p, icon, r.cx(), r.cy(), 14.0, c);
        self.hit(r, action);
    }

    /// Boutons réduire / fermer en haut à droite.
    pub fn window_buttons(&mut self) {
        self.title_button(
            R::new(WIDTH - 80.0, 6.0, 36.0, 28.0),
            Icon::Minimize,
            Action::Minimize,
        );
        self.title_button(
            R::new(WIDTH - 44.0, 6.0, 36.0, 28.0),
            Icon::Close,
            Action::Close,
        );
    }

    fn begin_modal(&mut self) {
        self.modal_open = true;
        self.modal_depth += 1;
    }

    fn end_modal(&mut self) {
        self.modal_depth = self.modal_depth.saturating_sub(1);
    }
}

/// Couleur entre `a` et `b`.
pub(super) fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let m = |a: f32, b: f32| a + (b - a) * t;
    Color::from_rgba(
        m(a.red(), b.red()),
        m(a.green(), b.green()),
        m(a.blue(), b.blue()),
        m(a.alpha(), b.alpha()),
    )
    .unwrap_or(b)
}

fn with_alpha(mut c: Color, a: f32) -> Color {
    c.set_alpha(c.alpha() * a);
    c
}

/// Icônes au trait (style des maquettes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Minimize,
    Close,
    Download,
    Sliders,
    Check,
    Play,
    ArrowUp,
}

/// Dessine une icône centrée en `(cx, cy)`, de taille `s` (grille 24×24 des maquettes).
pub fn draw_icon(p: &mut Painter<'_>, icon: Icon, cx: f32, cy: f32, s: f32, c: Color) {
    let k = s / 24.0;
    let pt = |x: f32, y: f32| (cx + (x - 12.0) * k, cy + (y - 12.0) * k);
    let w = 2.0 * k.max(0.6);
    match icon {
        Icon::Minimize => p.polyline(&[pt(5.0, 12.0), pt(19.0, 12.0)], w, c),
        Icon::Close => {
            p.polyline(&[pt(6.0, 6.0), pt(18.0, 18.0)], w, c);
            p.polyline(&[pt(18.0, 6.0), pt(6.0, 18.0)], w, c);
        }
        Icon::Download => {
            let w = 2.6 * k;
            p.polyline(&[pt(12.0, 4.0), pt(12.0, 16.0)], w, c);
            p.polyline(&[pt(6.0, 11.0), pt(12.0, 17.0), pt(18.0, 11.0)], w, c);
            p.polyline(&[pt(5.0, 20.0), pt(19.0, 20.0)], w, c);
        }
        Icon::Sliders => {
            p.polyline(&[pt(4.0, 7.0), pt(14.0, 7.0)], w, c);
            p.polyline(&[pt(18.0, 7.0), pt(20.0, 7.0)], w, c);
            p.polyline(&[pt(4.0, 17.0), pt(8.0, 17.0)], w, c);
            p.polyline(&[pt(12.0, 17.0), pt(20.0, 17.0)], w, c);
            let (x, y) = pt(16.0, 7.0);
            p.stroke_circle(x, y, 2.0 * k, w, c);
            let (x, y) = pt(10.0, 17.0);
            p.stroke_circle(x, y, 2.0 * k, w, c);
        }
        Icon::Check => p.polyline(&[pt(5.0, 12.0), pt(10.0, 17.0), pt(19.0, 7.0)], 3.0 * k, c),
        Icon::Play => {
            let mut pb = PathBuilder::new();
            let (a, b, d) = (pt(7.0, 5.0), pt(19.0, 12.0), pt(7.0, 19.0));
            pb.move_to(a.0, a.1);
            pb.line_to(b.0, b.1);
            pb.line_to(d.0, d.1);
            pb.close();
            if let Some(path) = pb.finish() {
                p.fill_path(&path, c);
            }
        }
        Icon::ArrowUp => {
            let w = 2.2 * k;
            p.polyline(&[pt(12.0, 19.0), pt(12.0, 5.0)], w, c);
            p.polyline(&[pt(5.0, 12.0), pt(12.0, 5.0), pt(19.0, 12.0)], w, c);
        }
    }
}

/// L'icône officielle SimpleEngine (tuile SE du kit `assets/branding/`, `size` = côté).
pub fn draw_logo(p: &mut Painter<'_>, x: f32, y: f32, size: f32) {
    p.logo(x, y, size);
}

/// Le logo texte : « Simple » en clair, « Engine » en orange (Chakra Petch Bold).
/// Renvoie la largeur.
pub fn draw_wordmark(p: &mut Painter<'_>, x: f32, y: f32, size: f32) -> f32 {
    let w = p.text(x, y, "Simple", Weight::Brand, size, text());
    w + p.text(x + w, y, "Engine", Weight::Brand, size, accent())
}

/// Largeur du logo texte à la taille `size`.
pub fn wordmark_width(p: &Painter<'_>, size: f32) -> f32 {
    p.measure("SimpleEngine", Weight::Brand, size)
}

fn draw_check(p: &mut Painter<'_>, x: f32, y: f32, on: bool, locked: bool, hov: bool) {
    let r = R::new(x, y, 18.0, 18.0);
    if on {
        let fill = if locked { rgb(0x6b6d75) } else { accent() };
        p.fill_rrect(r, 4.0, fill);
        draw_icon(p, Icon::Check, r.cx(), r.cy(), 14.0, on_accent());
    } else {
        p.fill_rrect(r, 4.0, if hov { accent() } else { border_strong() });
        p.fill_rrect(r.inset(1.5), 3.0, bg());
    }
}

pub(super) fn section_label(p: &mut Painter<'_>, x: f32, y: f32, text: &str) {
    p.text(x, y, &text.to_uppercase(), Weight::SemiBold, 11.0, muted());
}

pub(super) fn made_by(p: &mut Painter<'_>, x: f32, y: f32) {
    let w = p.text(x, y, "made by ", Weight::Regular, 12.0, muted());
    p.text(x + w, y, crate::PUBLISHER, Weight::Bold, 12.0, text());
}

fn target_label(t: &str) -> String {
    let (os, arch) = t.split_once('-').unwrap_or((t, ""));
    let os = match os {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        other => other,
    };
    format!("{os} {arch}")
}

/// Dessine l'écran courant et renvoie les actions de l'image.
pub fn draw(f: &mut Frame<'_, '_>, m: &Model, slides: &Slides) {
    f.modal_open = m.confirm.is_some() || (m.screen == Screen::Braise && m.show_options);
    if let Some(what) = &m.opening {
        return super::home::opening(f, what);
    }
    match m.screen {
        Screen::Home => super::home::home(f, m),
        Screen::Braise => braise(f, m),
        Screen::Atelier => atelier(f, m, slides),
        Screen::Hub => hub(f, m),
        Screen::Projects => super::projects::projects(f, m),
    }
    if m.screen == Screen::Braise && m.show_options {
        options_sheet(f, m);
    }
    if let Some(c) = &m.confirm {
        confirm_dialog(f, c);
    }
}

/// Dessine l'image suivante d'une fenêtre animée : fondu si l'écran a changé, puis étincelles par
/// dessus. Renvoie les actions demandées et les zones cliquables ; l'image est dans [`Fx::shown`].
///
/// # Errors
/// Image impossible à créer (taille nulle).
pub fn animate(
    fx: &mut Fx,
    m: &Model,
    fonts: &super::paint::Fonts,
    slides: &Slides,
    scale: f32,
    pointer: Pointer,
) -> crate::Result<(Vec<Action>, Vec<R>)> {
    fx.set_motion(m.motion());
    let status = std::mem::discriminant(&m.update_status());
    let confirm = m.confirm.as_ref().map(|c| &c.title);
    let screen = (m.screen, &m.opening);
    let failed = m.work.error.is_some();
    fx.begin(
        m.time,
        screen,
        (screen, confirm, m.show_options, failed, status, &m.notice),
    );
    let size = |v: f32| (v * scale).round().max(1.0) as u32;
    let (w, h) = (size(WIDTH), size(HEIGHT));
    let image = fx
        .blank(w, h)
        .ok_or_else(|| crate::SetupError::System(format!("image {w}×{h} impossible à créer")))?;
    let mut p = Painter::on(image, scale, fonts);
    let mut f = Frame::animated(&mut p, pointer, std::mem::take(fx));
    draw(&mut f, m, slides);
    let out = (std::mem::take(&mut f.actions), std::mem::take(&mut f.hits));
    *fx = f.fx;
    fx.cross_fade(&mut p);
    fx.draw_sparks(&mut p, false);
    fx.keep(p.pixmap);
    Ok(out)
}

/// Vrai si un appui en `pos` doit déplacer la fenêtre (barre de titre hors boutons).
pub fn is_drag_zone(hits: &[R], pos: (f32, f32)) -> bool {
    pos.1 < 40.0 && !hits.iter().any(|h| h.contains(pos))
}

// ---------------------------------------------------------------- Braise

fn braise(f: &mut Frame<'_, '_>, m: &Model) {
    f.scenery(9.0);
    f.window_buttons();
    let Some(payload) = &m.payload else {
        return;
    };
    let cx = WIDTH / 2.0;
    let mut y = 70.0;
    forged_logo(f, cx - 42.0, y, 84.0);
    y += 84.0 + 22.0;
    let ww = wordmark_width(f.p, 44.0);
    forged_wordmark(f, cx - ww / 2.0, y, 44.0);
    y += 58.0;
    f.rise(5.0, |f| braise_details(f, m, payload, y));
}

fn braise_details(
    f: &mut Frame<'_, '_>,
    m: &Model,
    payload: &crate::payload::PayloadManifest,
    mut y: f32,
) {
    let cx = WIDTH / 2.0;
    f.p.text_centered(
        cx,
        y,
        "Le moteur de jeu piloté par l'IA",
        Weight::Regular,
        16.0,
        muted(),
    );
    y += 34.0;

    // Pastilles : version, cible, taille.
    let pills = [
        format!("v{}", payload.engine_version),
        target_label(&payload.target),
        human_size(m.selected_size()),
    ];
    let widths: Vec<f32> = pills
        .iter()
        .map(|t| f.p.measure(t, Weight::Mono, 12.0) + 22.0)
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 8.0 * (pills.len() as f32 - 1.0);
    let mut x = cx - total / 2.0;
    for (t, w) in pills.iter().zip(&widths) {
        let r = R::new(x, y, *w, 24.0);
        f.p.panel(r, 12.0, rgb(0x1c1d20), border());
        f.p.text_centered(r.cx(), y + 4.5, t, Weight::Mono, 12.0, muted());
        x += w + 8.0;
    }
    y += 24.0 + 30.0;

    // Gros bouton Installer.
    let btn = R::new(cx - 140.0, y, 280.0, 56.0);
    f.big_button(
        btn,
        Icon::Download,
        "Installer",
        m.license_ok,
        Action::Install,
    );
    y += 56.0 + 16.0;

    // Dossier + Modifier.
    let path = f.p.ellipsize(&m.root_text, Weight::Mono, 12.0, 520.0);
    let pw = f.p.measure(&path, Weight::Mono, 12.0);
    let sep = "  ·  ";
    let sw = f.p.measure(sep, Weight::Mono, 12.0);
    let mw = f.p.measure("Modifier", Weight::SemiBold, 12.0);
    let x0 = cx - (pw + sw + mw) / 2.0;
    f.p.text(x0, y, &path, Weight::Mono, 12.0, muted());
    f.p.text(x0 + pw, y, sep, Weight::Mono, 12.0, muted());
    f.link(
        x0 + pw + sw,
        y,
        "Modifier",
        12.0,
        accent(),
        Action::ToggleOptions,
    );
    y += 34.0;

    // Licence.
    let a = "J'accepte la ";
    let b = "licence GPL v3 + exception « Jeux libres »";
    let aw = f.p.measure(a, Weight::Medium, 13.0);
    let bw = f.p.measure(b, Weight::SemiBold, 13.0);
    let x0 = cx - (26.0 + aw + bw) / 2.0;
    let boxr = R::new(x0, y, 26.0 + aw, 18.0);
    let hov = f.hover(boxr);
    draw_check(f.p, x0, y, m.license_ok, false, hov);
    f.p.text(x0 + 26.0, y + 0.5, a, Weight::Medium, 13.0, muted());
    f.hit(boxr, Action::ToggleLicense);
    f.link(
        x0 + 26.0 + aw,
        y + 0.5,
        b,
        13.0,
        accent(),
        Action::OpenUrl(format!(
            "https://github.com/{}/blob/main/LICENSE",
            crate::GITHUB_REPO
        )),
    );

    // Pied : made by + options avancées.
    f.p.fill_rect(R::new(0.0, HEIGHT - 52.0, WIDTH, 1.0), panel());
    made_by(f.p, 24.0, HEIGHT - 34.0);
    let label = "Options avancées";
    let lw = f.p.measure(label, Weight::Medium, 13.0);
    let r = R::new(WIDTH - 24.0 - lw - 22.0, HEIGHT - 40.0, lw + 22.0, 28.0);
    let hov = f.hover(r);
    let c = if hov { text() } else { muted() };
    draw_icon(f.p, Icon::Sliders, r.x + 7.0, r.cy(), 14.0, c);
    f.p.text(r.x + 22.0, HEIGHT - 34.5, label, Weight::Medium, 13.0, c);
    f.hit(r, Action::ToggleOptions);
}

fn options_sheet(f: &mut Frame<'_, '_>, m: &Model) {
    f.p.fill_rect(R::new(0.0, 0.0, WIDTH, HEIGHT), rgba(0x0c0d0f, 0.62));
    f.begin_modal();
    f.appear("options", |f| options_box(f, m));
    f.end_modal();
}

fn options_box(f: &mut Frame<'_, '_>, m: &Model) {
    let s = R::new(140.0, 70.0, 600.0, 420.0);
    f.p.shadow(s, 14.0, 24.0, rgba(0, 0.35));
    f.p.panel(s, 14.0, panel(), border());
    let x = s.x + 28.0;
    f.p.text(
        x,
        s.y + 24.0,
        "Options avancées",
        Weight::ExtraBold,
        20.0,
        text(),
    );

    section_label(f.p, x, s.y + 70.0, "Dossier d'installation");
    let field = R::new(x, s.y + 90.0, s.w - 56.0 - 120.0, 40.0);
    let field_border = if m.path_focused { accent() } else { border() };
    f.p.panel(field, 8.0, bg(), field_border);
    let shown =
        f.p.ellipsize(&m.root_text, Weight::Mono, 13.0, field.w - 24.0);
    let tw = f.p.text(
        field.x + 12.0,
        field.y + 11.5,
        &shown,
        Weight::Mono,
        13.0,
        text(),
    );
    if m.path_focused && (m.time * 2.0) as i64 % 2 == 0 {
        f.p.fill_rect(
            R::new(field.x + 13.0 + tw, field.y + 11.0, 1.5, 18.0),
            accent(),
        );
    }
    f.hit(field, Action::FocusPath);
    f.button(
        R::new(field.right() + 8.0, field.y, 112.0, 40.0),
        "Parcourir…",
        Kind::Secondary,
        true,
        Action::BrowseFolder,
    );
    let req = format!("Requis : {}", human_size(m.selected_size()));
    f.p.text(x, field.bottom() + 8.0, &req, Weight::Mono, 12.0, muted());
    f.p.text_right(
        s.right() - 28.0,
        field.bottom() + 8.0,
        "Aucun droit administrateur nécessaire",
        Weight::Regular,
        12.0,
        muted(),
    );

    section_label(f.p, x, s.y + 172.0, "Composants");
    let comps = m.components();
    let payload = m.payload.as_ref();
    for (i, c) in comps.iter().enumerate() {
        let col = (i % 2) as f32;
        let row = (i / 2) as f32;
        let r = R::new(x + col * 276.0, s.y + 192.0 + row * 52.0, 268.0, 44.0);
        let on = c.required || m.selected.contains(&c.id);
        let hov = !c.required && f.hover(r);
        f.p.panel(r, 8.0, if hov { rgb(0x2a2b30) } else { bg() }, border());
        draw_check(f.p, r.x + 14.0, r.y + 13.0, on, c.required, hov);
        f.p.text(
            r.x + 42.0,
            r.y + 12.5,
            &c.name,
            Weight::Medium,
            14.0,
            text(),
        );
        let size = payload
            .map(|p| human_size(p.size_of(std::slice::from_ref(&c.id))))
            .unwrap_or_default();
        f.p.text_right(
            r.right() - 14.0,
            r.y + 14.5,
            &size,
            Weight::Mono,
            11.0,
            muted(),
        );
        if !c.required {
            f.hit(r, Action::ToggleComponent(c.id.clone()));
        }
    }
    let rows = comps.len().div_ceil(2) as f32;
    let y = s.y + 192.0 + rows * 52.0 + 14.0;
    let mut cx = x;
    cx += f.checkbox(
        cx,
        y,
        "Raccourci bureau",
        m.system.desktop_shortcut,
        false,
        Action::ToggleSys(SysToggle::Desktop),
    ) + 24.0;
    cx += f.checkbox(
        cx,
        y,
        "Menu Démarrer",
        m.system.start_menu,
        false,
        Action::ToggleSys(SysToggle::StartMenu),
    ) + 24.0;
    f.checkbox(
        cx,
        y,
        "Ouvrir les .seproj",
        m.system.file_association,
        false,
        Action::ToggleSys(SysToggle::FileAssociation),
    );

    f.button(
        R::new(
            s.right() - 28.0 - 120.0,
            s.bottom() - 28.0 - 40.0,
            120.0,
            40.0,
        ),
        "Terminé",
        Kind::Primary,
        true,
        Action::ToggleOptions,
    );
}

// ---------------------------------------------------------------- Atelier

fn atelier(f: &mut Frame<'_, '_>, m: &Model, slides: &Slides) {
    f.p.clear(bg());
    // Vitrine à gauche : diaporama en fondu.
    let left = R::new(0.0, 0.0, 340.0, HEIGHT);
    let n = slides.images.len().max(1);
    let period = 6.0;
    let idx = ((m.time / period) as usize) % n;
    let t = (m.time % period) / period;
    // Lent travelling, dans un sens différent pour chaque image.
    let travel = |f: &mut Frame<'_, '_>, i: usize, age: f32, opacity: f32| {
        if let Some((img, _)) = slides.images.get(i) {
            let k = if f.fx.motion() {
                age / (period * 1.12)
            } else {
                0.0
            };
            let x = if i.is_multiple_of(2) { k } else { 1.0 - k };
            f.p.cover(img, left, 1.04 + 0.10 * k, (x, 0.5), opacity);
        }
    };
    let age = m.time % period;
    let fade = ((t - 0.88) / 0.12).clamp(0.0, 1.0);
    // L'image arrivée pendant le fondu continue sur sa lancée.
    let before = 0.12 * period;
    travel(
        f,
        idx,
        if m.time < period { age } else { age + before },
        1.0,
    );
    if fade > 0.0 {
        travel(f, (idx + 1) % n, age - 0.88 * period, fade);
    }
    f.p.fill_rect(left, rgba(0x15161a, 0.22));
    f.p.vgradient(
        R::new(0.0, HEIGHT - 280.0, 340.0, 280.0),
        rgba(0x15161a, 0.0),
        rgba(0x15161a, 0.96),
    );
    f.p.vgradient(
        R::new(0.0, 0.0, 340.0, 110.0),
        rgba(0x15161a, 0.55),
        rgba(0x15161a, 0.0),
    );
    draw_logo(f.p, 28.0, 26.0, 30.0);
    draw_wordmark(f.p, 66.0, 28.5, 22.0);
    let lines = ["Crée ton jeu.", "Vends-le.", "Sans redevance."];
    for (i, l) in lines.iter().enumerate() {
        f.p.text(
            28.0,
            HEIGHT - 176.0 + i as f32 * 30.0,
            l,
            Weight::ExtraBold,
            24.0,
            white(),
        );
    }
    let caption = slides
        .images
        .get(if fade > 0.5 { (idx + 1) % n } else { idx })
        .map(|(_, c)| *c)
        .unwrap_or("");
    f.p.text(
        28.0,
        HEIGHT - 76.0,
        caption,
        Weight::Regular,
        13.0,
        rgb(0xd4d5d9),
    );
    for i in 0..n {
        let active = i == idx;
        let x = 28.0 + i as f32 * 14.0 + if i > idx { 14.0 } else { 0.0 };
        let w = if active { 22.0 } else { 8.0 };
        let c = if active {
            accent()
        } else {
            rgba(0xffffff, 0.35)
        };
        f.p.fill_rrect(R::new(x, HEIGHT - 44.0, w, 4.0), 2.0, c);
    }

    // Colonne de droite.
    let x = 372.0;
    let right = WIDTH - 32.0;
    let head = if m.work.version.is_empty() {
        "Installation".to_string()
    } else if m.work.title.contains(&m.work.version) {
        m.work.title.clone()
    } else {
        format!("{} · v{}", m.work.title, m.work.version)
    };
    f.p.text(364.0, 13.0, &head, Weight::Regular, 12.0, muted());
    f.window_buttons();
    let w = &m.work;
    if let Some(err) = &w.error {
        f.p.text(
            x,
            60.0,
            "L'opération n'a pas abouti",
            Weight::ExtraBold,
            22.0,
            text(),
        );
        let lines = wrap(f.p, err, Weight::Mono, 12.0, right - x - 28.0);
        let n = lines.len().min(12);
        let box_r = R::new(x, 104.0, right - x, 28.0 + 18.0 * n as f32);
        f.p.panel(box_r, 10.0, rgb(0x2a1d1c), rgb(0x6b3a36));
        let mut yy = box_r.y + 14.0;
        for line in lines.iter().take(n) {
            f.p.text(box_r.x + 14.0, yy, line, Weight::Mono, 12.0, rgb(0xffb4ad));
            yy += 18.0;
        }
        f.p.text(
            x,
            box_r.bottom() + 16.0,
            "Rien n'a été modifié dans ton dossier d'installation.",
            Weight::Regular,
            13.0,
            muted(),
        );
        made_by(f.p, x, HEIGHT - 40.0);
        f.button(
            R::new(right - 120.0, HEIGHT - 52.0, 120.0, 40.0),
            "Retour",
            Kind::Primary,
            true,
            Action::Back,
        );
        return;
    }

    f.p.text(x, 54.0, &w.title, Weight::ExtraBold, 22.0, text());
    f.p.text(x, 84.0, &w.remaining_text(), Weight::Regular, 13.0, muted());
    // La barre glisse d'une valeur à l'autre ; une nouvelle étape repart de zéro.
    let shown = f.fx.glide(("avancement", &w.title), w.fraction(), 9.0);
    let pct = (shown * 100.0 + 0.01).floor() as u32;
    let pct_t = format!("{pct}");
    let sw = f.p.measure("%", Weight::ExtraBold, 24.0);
    let nw = f.p.measure(&pct_t, Weight::ExtraBold, 48.0);
    f.p.text(
        right - sw - nw,
        44.0,
        &pct_t,
        Weight::ExtraBold,
        48.0,
        accent(),
    );
    f.p.text(right - sw, 64.0, "%", Weight::ExtraBold, 24.0, accent());

    let bar = R::new(x, 122.0, right - x, 8.0);
    f.p.fill_rrect(bar, 4.0, panel_header());
    if shown > 0.0 {
        let run = R::new(bar.x, bar.y, (bar.w * shown).max(8.0), 8.0);
        molten(f, run, bar);
        f.fx.trickle((run.right(), run.cy()), 26.0, 130.0);
    }

    let list = R::new(
        x,
        150.0,
        right - x,
        12.0 + 40.0 * w.rows.len().max(1) as f32,
    );
    f.p.panel(list, 10.0, panel(), border());
    for (i, row) in w.rows.iter().enumerate() {
        let r = R::new(
            list.x + 6.0,
            list.y + 6.0 + i as f32 * 40.0,
            list.w - 12.0,
            38.0,
        );
        let cy = r.cy();
        match row.state {
            RowState::Verified => {
                let t = f.fx.since(("vérifié", &row.id), 0.45);
                let s = super::fx::spring(t);
                f.p.fill_rrect(r, 8.0, rgba(0x7bd88f, 0.16 * (1.0 - t)));
                f.p.fill_circle(r.x + 19.0, cy, 9.0 * s, ok());
                draw_icon(f.p, Icon::Check, r.x + 19.0, cy, 11.0 * s, on_accent());
                f.p.text(
                    r.x + 40.0,
                    cy - 9.0,
                    &row.name,
                    Weight::Medium,
                    14.0,
                    text(),
                );
                f.p.text_right(
                    r.right() - 10.0,
                    cy - 7.5,
                    "vérifié",
                    Weight::Mono,
                    12.0,
                    ok(),
                );
            }
            RowState::Running => {
                f.p.fill_rrect(r, 8.0, rgba(0xf08a3c, 0.12));
                spinner(f, m, r.x + 19.0, cy);
                f.p.text(r.x + 40.0, cy - 9.0, &row.name, Weight::Bold, 14.0, text());
                let frac = if row.total > 0 {
                    (row.done as f64 / row.total as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                let pb = R::new(r.right() - 146.0, cy - 2.0, 90.0, 4.0);
                f.p.fill_rrect(pb, 2.0, border());
                f.p.fill_rrect(R::new(pb.x, pb.y, pb.w * frac, 4.0), 2.0, accent());
                f.p.text_right(
                    r.right() - 10.0,
                    cy - 7.5,
                    &format!("{} %", (frac * 100.0) as u32),
                    Weight::Mono,
                    12.0,
                    text(),
                );
            }
            RowState::Waiting => {
                f.p.stroke_circle(r.x + 19.0, cy, 8.5, 1.0, border_strong());
                f.p.text(
                    r.x + 40.0,
                    cy - 9.0,
                    &row.name,
                    Weight::Medium,
                    14.0,
                    muted(),
                );
                f.p.text_right(
                    r.right() - 10.0,
                    cy - 7.5,
                    "en attente",
                    Weight::Mono,
                    12.0,
                    muted(),
                );
            }
        }
    }

    let log = R::new(x, list.bottom() + 16.0, right - x, 22.0 + 20.0 * 3.0);
    f.p.panel(log, 10.0, bg_deep(), panel_header());
    for (i, line) in w.log.iter().enumerate() {
        let shown = f.p.ellipsize(line, Weight::Mono, 12.0, log.w - 28.0);
        let is_ok = shown.ends_with(" ok");
        let base = if is_ok {
            shown.trim_end_matches(" ok").to_string()
        } else {
            shown.clone()
        };
        let tw = f.p.text(
            log.x + 14.0,
            log.y + 11.0 + i as f32 * 20.0,
            &base,
            Weight::Mono,
            12.0,
            muted(),
        );
        if is_ok {
            f.p.text(
                log.x + 14.0 + tw,
                log.y + 11.0 + i as f32 * 20.0,
                " ok",
                Weight::Mono,
                12.0,
                ok(),
            );
        }
    }

    made_by(f.p, x, HEIGHT - 40.0);
    let label = if w.cancelling {
        "Annulation…"
    } else {
        "Annuler"
    };
    f.button(
        R::new(right - 110.0, HEIGHT - 52.0, 110.0, 40.0),
        label,
        Kind::Secondary,
        !w.cancelling,
        Action::CancelWork,
    );
}

/// Découpe un texte en lignes de largeur maximale `max_w`.
pub fn wrap(p: &Painter<'_>, text: &str, weight: Weight, size: f32, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.lines() {
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if p.measure(&candidate, weight, size) > max_w && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        lines.push(line);
    }
    lines
}

// ---------------------------------------------------------------- Hub

pub(super) fn current_installed(m: &Model) -> bool {
    m.state
        .as_ref()
        .is_some_and(|s| s.current_version().is_some())
}

fn hub(f: &mut Frame<'_, '_>, m: &Model) {
    f.p.clear(bg());
    // Barre de titre.
    draw_logo(f.p, 18.0, 12.0, 24.0);
    let ww = draw_wordmark(f.p, 52.0, 14.0, 16.0);
    f.p.text(
        52.0 + ww + 6.0,
        14.0,
        "Versions",
        Weight::SemiBold,
        15.0,
        muted(),
    );
    f.p.fill_rect(R::new(0.0, 47.0, WIDTH, 1.0), panel_header());
    if current_installed(m) {
        f.button(
            R::new(WIDTH - 96.0 - 160.0 - 10.0 - 92.0, 9.0, 92.0, 32.0),
            "Accueil",
            Kind::Secondary,
            true,
            Action::ShowHome,
        );
    }
    // Canal Stable / Préversion.
    let seg = R::new(WIDTH - 96.0 - 160.0, 9.0, 160.0, 32.0);
    f.p.panel(seg, 8.0, panel(), border());
    let half = (seg.w - 6.0) / 2.0;
    for (i, (label, ch)) in [
        ("Stable", Channel::Stable),
        ("Préversion", Channel::Preview),
    ]
    .into_iter()
    .enumerate()
    {
        let r = R::new(seg.x + 3.0 + i as f32 * half, seg.y + 3.0, half, 26.0);
        let on = m.channel == ch;
        if on {
            f.p.fill_rrect(r, 6.0, accent());
        } else if f.hover(r) {
            f.p.fill_rrect(r, 6.0, panel_header());
        }
        let (c, wt) = if on {
            (on_accent(), Weight::Bold)
        } else {
            (muted(), Weight::SemiBold)
        };
        f.p.text_centered(r.cx(), r.y + 5.5, label, wt, 12.0, c);
        if !on {
            f.hit(r, Action::SetChannel(ch));
        }
    }
    f.title_button(
        R::new(WIDTH - 80.0, 10.0, 36.0, 28.0),
        Icon::Minimize,
        Action::Minimize,
    );
    f.title_button(
        R::new(WIDTH - 44.0, 10.0, 36.0, 28.0),
        Icon::Close,
        Action::Close,
    );

    let x = 18.0;
    let right = WIDTH - 18.0;
    let mut y = 64.0;
    let current = m.state.as_ref().and_then(|s| s.current.clone());
    let releases = match &m.releases {
        Fetch::Ready(list) => crate::releases::for_channel(list, m.channel),
        _ => Vec::new(),
    };

    // Bandeau de mise à jour.
    let status = m.update_status();
    if let UpdateStatus::Available(up) = &status {
        let b = R::new(x, y, right - x, 74.0);
        f.p.panel(b, 12.0, rgb(0x2a2016), rgb(0x6b4426));
        f.p.fill_rrect(
            R::new(b.x + 18.0, b.y + 17.0, 40.0, 40.0),
            10.0,
            rgba(0xf08a3c, 0.18),
        );
        draw_icon(f.p, Icon::ArrowUp, b.x + 38.0, b.y + 37.0, 20.0, accent());
        f.p.text(
            b.x + 74.0,
            b.y + 17.0,
            &format!("SimpleEngine {} est disponible", up.version()),
            Weight::Bold,
            15.0,
            text(),
        );
        let mut sub = up.summary();
        let size = up
            .asset(&up.portable_name(crate::current_target()))
            .map(|a| human_size(a.size))
            .ok();
        if let Some(sz) = size {
            if !sub.is_empty() {
                sub.push_str(" · ");
            }
            sub.push_str(&format!("{sz} à télécharger"));
        }
        let sub = f.p.ellipsize(&sub, Weight::Regular, 13.0, 420.0);
        f.p.text(
            b.x + 74.0,
            b.y + 39.0,
            &sub,
            Weight::Regular,
            13.0,
            rgb(0xc9b8a8),
        );
        let bw = 130.0;
        f.button(
            R::new(b.right() - 18.0 - bw, b.y + 19.0, bw, 36.0),
            "Mettre à jour",
            Kind::Primary,
            true,
            Action::Update(up.version()),
        );
        let nw = f.p.measure("Notes de version", Weight::SemiBold, 13.0);
        f.link(
            b.right() - 18.0 - bw - 18.0 - nw,
            b.y + 28.0,
            "Notes de version",
            13.0,
            accent(),
            Action::OpenUrl(up.html_url.clone()),
        );
        y += 74.0 + 18.0;
    }

    // Version installée.
    section_label(f.p, x, y, "Installée");
    if m.shortcuts_missing && m.state.is_some() {
        let label = "Ajouter les raccourcis (bureau et menu Démarrer)";
        let lw = f.p.measure(label, Weight::SemiBold, 13.0);
        f.link(
            right - lw,
            y - 1.0,
            label,
            13.0,
            accent(),
            Action::CreateShortcuts,
        );
    }
    y += 22.0;
    let card = R::new(x, y, right - x, 78.0);
    f.p.panel(card, 12.0, panel(), border());
    if let Some(v) = m.state.as_ref().and_then(|s| s.current_version()) {
        let vw = f.p.text(
            card.x + 18.0,
            card.y + 16.0,
            &v.version,
            Weight::ExtraBold,
            18.0,
            text(),
        );
        let tag = R::new(card.x + 18.0 + vw + 10.0, card.y + 19.0, 66.0, 20.0);
        f.p.fill_rrect(tag, 10.0, rgba(0x7bd88f, 0.14));
        f.p.text_centered(
            tag.cx(),
            tag.y + 2.5,
            "Actuelle",
            Weight::SemiBold,
            11.0,
            ok(),
        );
        let info = format!("{} · {}", m.root.display(), human_size(v.size));
        let info = f.p.ellipsize(&info, Weight::Mono, 12.0, 390.0);
        f.p.text(
            card.x + 18.0,
            card.y + 46.0,
            &info,
            Weight::Mono,
            12.0,
            muted(),
        );
        let by = card.y + 21.0;
        let mut bx = card.right() - 18.0;
        bx -= 104.0;
        let lr = R::new(bx, by, 104.0, 36.0);
        f.any_button(
            lr,
            Some(Icon::Play),
            "Lancer",
            Kind::Primary,
            true,
            Action::Launch,
        );
        bx -= 10.0 + 92.0;
        f.button(
            R::new(bx, by, 92.0, 36.0),
            "Réparer",
            Kind::Secondary,
            true,
            Action::Repair,
        );
        bx -= 6.0 + 116.0;
        f.button(
            R::new(bx, by, 116.0, 36.0),
            "Désinstaller",
            Kind::Ghost,
            true,
            Action::AskUninstall,
        );
        bx -= 6.0 + 96.0;
        f.button(
            R::new(bx, by, 96.0, 36.0),
            "Projets",
            Kind::Secondary,
            true,
            Action::ShowProjects,
        );
    } else {
        f.p.text(
            card.x + 18.0,
            card.y + 18.0,
            "SimpleEngine n'est pas installé",
            Weight::Bold,
            16.0,
            text(),
        );
        f.p.text(
            card.x + 18.0,
            card.y + 44.0,
            "Choisis une version ci-dessous pour l'installer.",
            Weight::Regular,
            13.0,
            muted(),
        );
    }
    y += 78.0 + 18.0;

    // Toutes les versions.
    section_label(f.p, x, y, "Toutes les versions (GitHub Releases)");
    y += 22.0;
    let bottom = HEIGHT - 36.0 - 16.0;
    let list = R::new(x, y, right - x, bottom - y);
    f.p.panel(list, 12.0, panel(), border());
    let row_h = 48.0;
    match &m.releases {
        Fetch::Loading => {
            spinner(f, m, list.x + 30.0, list.y + 24.0);
            f.p.text(
                list.x + 50.0,
                list.y + 15.0,
                "Recherche des versions sur GitHub…",
                Weight::Medium,
                14.0,
                muted(),
            );
        }
        Fetch::Failed(err) => {
            f.p.text(
                list.x + 18.0,
                list.y + 14.0,
                "Impossible de joindre GitHub.",
                Weight::Bold,
                14.0,
                text(),
            );
            let e = f.p.ellipsize(err, Weight::Mono, 11.0, list.w - 160.0);
            f.p.text(
                list.x + 18.0,
                list.y + 36.0,
                &e,
                Weight::Mono,
                11.0,
                muted(),
            );
            f.button(
                R::new(list.right() - 18.0 - 110.0, list.y + 14.0, 110.0, 32.0),
                "Réessayer",
                Kind::Secondary,
                true,
                Action::RetryFetch,
            );
        }
        Fetch::Ready(_) if releases.is_empty() => {
            f.p.text(
                list.x + 18.0,
                list.y + 15.0,
                "Aucune version publiée sur ce canal pour l'instant.",
                Weight::Medium,
                14.0,
                muted(),
            );
        }
        Fetch::Ready(_) => {
            let max_rows = ((list.h - 4.0) / row_h).floor().max(1.0) as usize;
            for (i, r) in releases.iter().take(max_rows).enumerate() {
                let ry = list.y + 2.0 + i as f32 * row_h;
                if i + 1 < max_rows.min(releases.len()) {
                    f.p.fill_rect(
                        R::new(list.x + 1.0, ry + row_h - 1.0, list.w - 2.0, 1.0),
                        border_soft(),
                    );
                }
                let v = r.version();
                let installed = m.state.as_ref().and_then(|s| s.find(&v).ok()).is_some();
                let is_current = current.as_deref() == Some(v.as_str());
                let ty = ry + row_h / 2.0 - 9.0;
                f.p.text(list.x + 18.0, ty, &v, Weight::Bold, 14.0, text());
                let mut desc = r.date_fr();
                let sum = r.summary();
                if !sum.is_empty() {
                    if !desc.is_empty() {
                        desc.push_str(" · ");
                    }
                    desc.push_str(&sum);
                }
                if r.prerelease {
                    desc.push_str(" · préversion");
                }
                let desc = f.p.ellipsize(&desc, Weight::Regular, 14.0, 420.0);
                f.p.text(list.x + 120.0, ty, &desc, Weight::Regular, 14.0, muted());
                let slot = R::new(list.right() - 18.0 - 118.0, ry + 9.0, 118.0, 30.0);
                if is_current {
                    f.p.text_centered(
                        slot.cx(),
                        slot.y + 7.0,
                        "Installée",
                        Weight::SemiBold,
                        12.0,
                        ok(),
                    );
                } else if installed {
                    f.button(
                        slot,
                        "Utiliser",
                        Kind::Secondary,
                        true,
                        Action::UseVersion(v.clone()),
                    );
                } else {
                    f.button(
                        slot,
                        "Installer à côté",
                        Kind::Secondary,
                        true,
                        Action::InstallSide(v.clone()),
                    );
                }
                let sw = f.p.measure("Sources .zip", Weight::SemiBold, 13.0);
                f.link(
                    slot.x - 18.0 - sw,
                    ty + 1.0,
                    "Sources .zip",
                    13.0,
                    muted(),
                    Action::OpenUrl(r.sources_url()),
                );
                if installed && !is_current {
                    let rw = f.p.measure("Retirer", Weight::SemiBold, 13.0);
                    f.link(
                        slot.x - 18.0 - sw - 16.0 - rw,
                        ty + 1.0,
                        "Retirer",
                        13.0,
                        error(),
                        Action::RemoveVersion(v.clone()),
                    );
                }
            }
        }
    }

    // Pied.
    f.p.fill_rect(R::new(0.0, HEIGHT - 36.0, WIDTH, 1.0), panel_header());
    made_by(f.p, 18.0, HEIGHT - 26.0);
    let right_text = m
        .notice
        .clone()
        .unwrap_or_else(|| "Empreintes SHA-256 vérifiées".into());
    let c = if m.notice.is_some() {
        accent()
    } else {
        muted()
    };
    let shown = f.p.ellipsize(&right_text, Weight::Mono, 12.0, 600.0);
    f.p.text_right(WIDTH - 18.0, HEIGHT - 26.0, &shown, Weight::Mono, 12.0, c);
}

fn confirm_dialog(f: &mut Frame<'_, '_>, c: &super::model::Confirm) {
    f.p.fill_rect(R::new(0.0, 0.0, WIDTH, HEIGHT), rgba(0x0c0d0f, 0.62));
    f.begin_modal();
    f.appear(&c.title, |f| confirm_box(f, c));
    f.end_modal();
}

fn confirm_box(f: &mut Frame<'_, '_>, c: &super::model::Confirm) {
    let lines = wrap(f.p, &c.body, Weight::Regular, 14.0, 440.0 - 48.0);
    let shown = lines.len().clamp(3, 14);
    let h = 137.0 + shown as f32 * 21.0;
    let d = R::new(WIDTH / 2.0 - 220.0, (HEIGHT - h) / 2.0, 440.0, h);
    f.p.shadow(d, 14.0, 24.0, rgba(0, 0.35));
    f.p.panel(d, 14.0, panel(), border());
    f.p.text(
        d.x + 24.0,
        d.y + 22.0,
        &c.title,
        Weight::ExtraBold,
        18.0,
        text(),
    );
    let mut y = d.y + 60.0;
    for line in lines.iter().take(shown) {
        // Un chemin sans espace ne se coupe pas : mieux vaut « … » que déborder.
        let line = f.p.ellipsize(line, Weight::Regular, 14.0, d.w - 48.0);
        f.p.text(d.x + 24.0, y, &line, Weight::Regular, 14.0, muted());
        y += 21.0;
    }
    let by = d.bottom() - 24.0 - 40.0;
    if c.confirm_label.is_empty() {
        f.button(
            R::new(d.right() - 24.0 - 120.0, by, 120.0, 40.0),
            "Compris",
            Kind::Primary,
            true,
            Action::CancelConfirm,
        );
        return;
    }
    let cw = f.p.measure(&c.confirm_label, Weight::Bold, 14.0) + 40.0;
    f.button(
        R::new(d.right() - 24.0 - cw, by, cw, 40.0),
        &c.confirm_label,
        Kind::Danger,
        true,
        Action::ConfirmUninstall,
    );
    f.button(
        R::new(d.right() - 24.0 - cw - 10.0 - 100.0, by, 100.0, 40.0),
        "Annuler",
        Kind::Secondary,
        true,
        Action::CancelConfirm,
    );
}

/// Rend un écran du modèle en image RGBA (tests, captures `--screenshot`).
pub fn render_rgba(
    m: &Model,
    fonts: &super::paint::Fonts,
    slides: &Slides,
    scale: f32,
    pointer: Pointer,
) -> crate::Result<(u32, u32, Vec<u8>)> {
    let mut p = Painter::new(WIDTH, HEIGHT, scale, fonts)?;
    {
        let mut f = Frame::new(&mut p, pointer);
        draw(&mut f, m, slides);
    }
    Ok((p.pixmap.width(), p.pixmap.height(), p.to_rgba()))
}
