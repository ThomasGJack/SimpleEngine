//! **Accueil** : la première page de SimpleEngine. Le raccourci du moteur l'ouvre ; elle cherche une
//! mise à jour, la propose, et mène à l'éditeur ou à un projet récent. Rien n'oblige à attendre la
//! réponse de GitHub : on peut ouvrir le moteur tout de suite, connecté ou non.
//!
//! Le même décor (forge, logo frappé à chaud) sert à l'installation et à l'ouverture de l'éditeur :
//! une seule fenêtre, du premier lancement au dernier.

use tiny_skia::Color;

use super::fx::ease;
use super::model::{Action, Model, UpdateStatus};
use super::paint::{R, Weight};
use super::screens::{
    Frame, Icon, Kind, draw_icon, made_by, mix, section_label, wordmark_width, wrap,
};
use super::theme::*;
use super::{HEIGHT, WIDTH};
use crate::releases::Release;
use crate::state::human_size;

/// Marge de la colonne de gauche.
const X: f32 = 56.0;
/// Projets récents affichés.
const ROWS: usize = 5;
/// Durée de la chute du logo avant le choc, en secondes.
const FALL: f32 = 0.26;

/// Le logo frappé à chaud, son halo et l'onde du choc. `(x, y)` : coin haut gauche.
pub(super) fn forged_logo(f: &mut Frame<'_, '_>, x: f32, y: f32, size: f32) {
    let age = f.fx.strike_age();
    let (cx, cy) = (x + size / 2.0, y + size / 2.0);
    let landed = age - FALL;
    if landed >= 0.0 && f.fx.struck() {
        f.fx.burst((cx, cy + size * 0.3), 70, 330.0);
    }
    let heat = if landed < 0.0 {
        1.0
    } else {
        (1.0 - landed / 1.7).max(0.0).powi(2)
    };
    let breath = f.fx.breath(4.0);
    let halo = size * (1.75 + 0.15 * breath);
    f.p.light(
        (cx, cy + size * 0.1),
        (halo, halo),
        [1.0, 0.46, 0.16],
        0.16 + 0.07 * breath + 0.5 * heat * (landed / 0.08).clamp(0.0, 1.0),
    );
    if (0.0..0.7).contains(&landed) {
        let t = ease(landed / 0.7);
        let mut ring = rgb(0xffb070);
        ring.set_alpha(0.55 * (1.0 - t));
        f.p.stroke_circle(cx, cy, size * (0.6 + 1.7 * t), 2.5 * (1.0 - t) + 0.4, ring);
    }
    // Chute : la pièce arrive grande et transparente, s'écrase, puis reprend sa taille.
    let (scale, alpha) = if landed < 0.0 {
        let t = (age / FALL).clamp(0.0, 1.0);
        (1.0 + 0.9 * (1.0 - t * t), t)
    } else {
        (1.0 - 0.07 * (1.0 - ease(landed / 0.35)), 1.0)
    };
    let s = size * scale;
    let before = f.p.alpha;
    f.p.alpha = before * alpha;
    let sheen = f.fx.sweep(7.0, 0.9);
    f.p.forged_logo(cx - s / 2.0, cy - s / 2.0, s, heat, sheen);
    f.p.alpha = before;
}

/// « SimpleEngine », lettre par lettre après le choc du logo.
pub(super) fn forged_wordmark(f: &mut Frame<'_, '_>, x: f32, y: f32, size: f32) {
    let word = "SimpleEngine";
    let age = f.fx.strike_age() - FALL;
    let before = (f.p.alpha, f.p.offset);
    for (i, _) in word.char_indices() {
        let t = ease((age - 0.04 - i as f32 * 0.028) / 0.4);
        let at = x + f.p.measure(&word[..i], Weight::Brand, size);
        let cold = if i < 6 { text() } else { accent() };
        let ink = mix(
            rgb(0xffe2b8),
            cold,
            ease((age - 0.25 - i as f32 * 0.028) / 0.9),
        );
        f.p.alpha = before.0 * t;
        f.p.offset.1 = before.1.1 + (1.0 - t) * 14.0;
        f.p.text(at, y, &word[i..=i], Weight::Brand, size, ink);
    }
    (f.p.alpha, f.p.offset) = before;
}

/// Anneau qui tourne : une recherche en cours.
pub(super) fn spinner(f: &mut Frame<'_, '_>, m: &Model, cx: f32, cy: f32) {
    let a = m.time * 6.0;
    f.p.arc(cx, cy, 7.5, (a, a + 4.4), 2.0, accent());
}

pub(super) fn home(f: &mut Frame<'_, '_>, m: &Model) {
    f.scenery(9.0);
    f.window_buttons();
    forged_logo(f, X, 70.0, 80.0);
    forged_wordmark(f, X, 170.0, 48.0);

    match m.update_status() {
        UpdateStatus::Available(release) => {
            f.appear("mise à jour", |f| update_card(f, m, &release));
        }
        status => {
            f.rise(4.0, |f| status_line(f, m, &status));
            f.rise(5.0, |f| open_button(f, m));
        }
    }
    f.rise(3.0, |f| projects_panel(f, m));
    f.rise(8.0, |f| footer(f, m));
}

fn status_line(f: &mut Frame<'_, '_>, m: &Model, status: &UpdateStatus) {
    let (x, y) = (X, 248.0);
    let cy = y + 9.0;
    if let Some(notice) = &m.notice {
        check(f, x + 9.0, cy);
        let shown = f.p.ellipsize(notice, Weight::SemiBold, 15.0, 430.0);
        f.p.text(x + 30.0, y, &shown, Weight::SemiBold, 15.0, text());
        return;
    }
    let line = match status {
        UpdateStatus::Checking => {
            spinner(f, m, x + 9.0, cy);
            "Recherche d'une mise à jour…"
        }
        UpdateStatus::UpToDate => {
            check(f, x + 9.0, cy);
            "SimpleEngine est à jour"
        }
        UpdateStatus::Unknown => {
            f.p.stroke_circle(x + 9.0, cy, 8.0, 1.5, border_strong());
            f.p.fill_circle(x + 9.0, cy, 2.5, muted());
            "Mise à jour non vérifiée : GitHub ne répond pas"
        }
        UpdateStatus::Available(_) => return,
    };
    let w = f.p.text(x + 30.0, y, line, Weight::Medium, 15.0, text());
    if *status == UpdateStatus::Unknown {
        f.link(
            x + 30.0 + w + 14.0,
            y + 1.0,
            "Réessayer",
            13.0,
            accent(),
            Action::RetryFetch,
        );
    }
}

/// Coche verte qui éclot.
fn check(f: &mut Frame<'_, '_>, cx: f32, cy: f32) {
    let t = f.fx.since(("coche", cx as i32, cy as i32), 0.45);
    let s = super::fx::spring(t);
    f.p.light(
        (cx, cy),
        (26.0, 26.0),
        [0.3, 0.9, 0.45],
        0.35 * (1.0 - t) + 0.10,
    );
    f.p.fill_circle(cx, cy, 9.0 * s, ok());
    draw_icon(f.p, Icon::Check, cx, cy, 11.0 * s, on_accent());
}

fn current(m: &Model) -> String {
    m.state
        .as_ref()
        .and_then(|s| s.current.clone())
        .unwrap_or_default()
}

fn open_button(f: &mut Frame<'_, '_>, m: &Model) {
    let r = R::new(X, 292.0, 300.0, 58.0);
    f.big_button(r, Icon::Play, "Ouvrir SimpleEngine", true, Action::Launch);
    let line = format!("Version {}  ·  touche Entrée", current(m));
    f.p.text(X, 364.0, &line, Weight::Regular, 12.5, muted());
}

fn update_card(f: &mut Frame<'_, '_>, m: &Model, up: &Release) {
    let r = R::new(X, 244.0, 452.0, 196.0);
    let breath = f.fx.breath(2.8);
    f.p.light(
        (r.cx(), r.cy()),
        (r.w * 0.72, r.h * 0.95),
        [1.0, 0.46, 0.16],
        0.10 + 0.07 * breath,
    );
    f.p.panel(
        r,
        16.0,
        rgb(0x261e17),
        mix(rgb(0x6b4426), accent(), 0.25 + 0.35 * breath),
    );
    let badge = R::new(r.x + 20.0, r.y + 20.0, 44.0, 44.0);
    f.p.fill_rrect(badge, 12.0, rgba(0xf08a3c, 0.18));
    let hop = if f.fx.motion() { 2.5 * breath } else { 0.0 };
    draw_icon(
        f.p,
        Icon::ArrowUp,
        badge.cx(),
        badge.cy() - hop,
        22.0,
        accent(),
    );
    let x = r.x + 80.0;
    let title = format!("SimpleEngine {} est disponible", up.version());
    f.p.text(x, r.y + 20.0, &title, Weight::ExtraBold, 18.0, text());
    let size = up
        .asset(&up.portable_name(crate::current_target()))
        .map(|a| format!("{} à télécharger", human_size(a.size)))
        .ok();
    let facts: Vec<String> = [Some(up.date_fr()), size]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();
    f.p.text(
        x,
        r.y + 45.0,
        &facts.join("  ·  "),
        Weight::Regular,
        13.0,
        rgb(0xc9b8a8),
    );
    let lines = wrap(f.p, &up.summary(), Weight::Regular, 13.5, r.w - 40.0);
    for (i, line) in lines.iter().take(2).enumerate() {
        let line = f.p.ellipsize(line, Weight::Regular, 13.5, r.w - 40.0);
        let y = r.y + 78.0 + i as f32 * 19.0;
        f.p.text(r.x + 20.0, y, &line, Weight::Regular, 13.5, rgb(0xe0d4c8));
    }
    let by = r.bottom() - 62.0;
    f.button(
        R::new(r.x + 20.0, by, 150.0, 42.0),
        "Mettre à jour",
        Kind::Primary,
        true,
        Action::Update(up.version()),
    );
    f.button(
        R::new(r.x + 180.0, by, 138.0, 42.0),
        &format!("Ouvrir la {}", current(m)),
        Kind::Secondary,
        true,
        Action::Launch,
    );
    let w = f.p.measure("Nouveautés", Weight::SemiBold, 13.0);
    f.link(
        r.right() - 22.0 - w,
        by + 13.0,
        "Nouveautés",
        13.0,
        accent(),
        Action::OpenUrl(up.html_url.clone()),
    );
    f.p.text(
        X,
        r.bottom() + 12.0,
        "Tes projets ne changent pas, et l'ancienne version reste installée.",
        Weight::Regular,
        12.5,
        muted(),
    );
}

fn projects_panel(f: &mut Frame<'_, '_>, m: &Model) {
    let r = R::new(548.0, 64.0, WIDTH - 548.0 - 28.0, 424.0);
    f.p.panel(r, 16.0, rgba(0x202126, 0.92), rgba(0x383a41, 0.9));
    let (x, w) = (r.x + 16.0, r.w - 32.0);
    section_label(f.p, x + 2.0, r.y + 18.0, "Projets récents");
    if m.projects.recent.is_empty() {
        f.p.text(
            x + 2.0,
            r.y + 50.0,
            "Ton premier jeu commence ici.",
            Weight::Bold,
            15.0,
            text(),
        );
        for (i, line) in [
            "Choisis un modèle, donne-lui un nom,",
            "et joue-y une minute plus tard.",
        ]
        .iter()
        .enumerate()
        {
            let y = r.y + 76.0 + i as f32 * 19.0;
            f.p.text(x + 2.0, y, line, Weight::Regular, 13.0, muted());
        }
    }
    let mut y = r.y + 42.0;
    for (i, project) in m.projects.recent.iter().take(ROWS).enumerate() {
        let row = R::new(x, y, w, 56.0);
        f.rise(4.0 + i as f32 * 0.8, |f| project_row(f, row, project));
        y += 62.0;
    }
    f.button(
        R::new(x, r.bottom() - 56.0, w, 40.0),
        "Nouveau projet",
        Kind::Secondary,
        true,
        Action::ShowProjects,
    );
}

fn project_row(f: &mut Frame<'_, '_>, r: R, project: &se_starter::RecentProject) {
    let on = f.hover(r);
    let t = f.fx.hover(r, on);
    f.p.panel(
        r,
        10.0,
        mix(panel(), rgb(0x2e2f35), t),
        mix(border_soft(), accent(), t),
    );
    // Pastille à l'initiale du projet, d'une teinte qui lui est propre.
    let badge = R::new(r.x + 10.0, r.y + 10.0, 36.0, 36.0);
    let sum: u32 = project.name.bytes().map(u32::from).sum();
    let tint = [0xf08a3c, 0x7bd88f, 0x6fb3ff, 0xd99bff, 0xffd166, 0xff7b72][sum as usize % 6];
    f.p.fill_rrect(badge, 9.0, rgba(tint, 0.16 + 0.12 * t));
    let initial: String = project
        .name
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    f.p.text_centered(
        badge.cx(),
        badge.y + 7.5,
        &initial,
        Weight::ExtraBold,
        17.0,
        rgb(tint),
    );
    let x = r.x + 58.0 + 3.0 * t;
    let name = f.p.ellipsize(&project.name, Weight::Bold, 14.0, r.w - 92.0);
    f.p.text(x, r.y + 10.0, &name, Weight::Bold, 14.0, text());
    let path = project.path.display().to_string();
    let path = f.p.ellipsize(&path, Weight::Regular, 11.0, r.w - 92.0);
    f.p.text(x, r.y + 31.0, &path, Weight::Regular, 11.0, muted());
    let mut arrow = accent();
    arrow.set_alpha(t);
    draw_icon(
        f.p,
        Icon::Play,
        r.right() - 18.0 + 3.0 * t,
        r.cy(),
        13.0,
        arrow,
    );
    f.hit(r, Action::OpenProject(project.path.clone()));
}

fn footer(f: &mut Frame<'_, '_>, m: &Model) {
    let y = HEIGHT - 32.0;
    made_by(f.p, X, y);
    let label = "Versions et réparation";
    let w = f.p.measure(label, Weight::SemiBold, 13.0);
    let x = WIDTH - 28.0 - w;
    f.link(x, y - 1.0, label, 13.0, muted(), Action::ShowHub);
    let label = "Animations";
    let w = f.p.measure(label, Weight::Medium, 13.0);
    let sx = x - 28.0 - 30.0;
    let on = m.motion();
    let area = R::new(sx - 8.0 - w, y - 4.0, w + 8.0 + 30.0, 24.0);
    let c: Color = if f.hover(area) { text() } else { muted() };
    f.p.text(sx - 8.0 - w, y - 1.0, label, Weight::Medium, 13.0, c);
    let t = if on { 1.0 } else { 0.0 };
    let track = R::new(sx, y - 0.5, 30.0, 17.0);
    f.p.fill_rrect(track, 8.5, mix(border(), accent(), t));
    f.p.fill_circle(
        track.x + 8.5 + 13.0 * t,
        track.cy(),
        6.0,
        mix(muted(), on_accent(), t),
    );
    f.hit(area, Action::ToggleMotion);
}

/// L'éditeur démarre : la page garde le décor et dit ce qui s'ouvre, jusqu'à ce qu'il s'affiche.
pub(super) fn opening(f: &mut Frame<'_, '_>, what: &str) {
    f.scenery(26.0);
    f.window_buttons();
    let cx = WIDTH / 2.0;
    let size = 104.0;
    forged_logo(f, cx - size / 2.0, 140.0, size);
    let w = wordmark_width(f.p, 40.0);
    forged_wordmark(f, cx - w / 2.0, 268.0, 40.0);
    f.rise(4.0, |f| {
        let line = f.p.ellipsize(
            &format!("Ouverture de {what}…"),
            Weight::Medium,
            16.0,
            640.0,
        );
        f.p.text_centered(cx, 336.0, &line, Weight::Medium, 16.0, muted());
        let bar = R::new(cx - 130.0, 378.0, 260.0, 5.0);
        f.p.fill_rrect(bar, 2.5, panel_header());
        // Durée inconnue : la coulée va et vient, sans faire semblant d'avancer.
        let t = f.fx.breath(2.2);
        let run = R::new(bar.x + (bar.w - 90.0) * t, bar.y, 90.0, 5.0);
        molten(f, run, run);
    });
}

/// Coulée de métal : braise à gauche, blanc chaud à droite, avec un reflet qui la parcourt.
/// `track` est la barre entière.
pub(super) fn molten(f: &mut Frame<'_, '_>, r: R, track: R) {
    if r.w < 1.0 {
        return;
    }
    let rad = r.h / 2.0;
    f.p.light(
        (r.right(), r.cy()),
        (46.0, 30.0),
        [1.0, 0.5, 0.18],
        0.30 + 0.12 * f.fx.breath(0.9),
    );
    f.p.hgradient(
        r,
        rad,
        &[
            (0.0, rgb(0xb4491c)),
            (0.55, accent()),
            (0.94, rgb(0xffc27a)),
            (1.0, rgb(0xfff0d2)),
        ],
    );
    let at = f.fx.sweep(1.8, 1.5);
    let x = track.x + track.w * at;
    if at > 0.0 && x < r.right() {
        f.p.light((x, r.cy()), (34.0, r.h * 0.9), [1.0, 0.85, 0.6], 0.45);
    }
}
