//! Allure et direction d'une personne d'après la place qu'elle a devant elle.
//!
//! La place qu'un piéton demande grandit avec sa vitesse : `d = 0,36 + 1,06 v` (Seyfried,
//! Steffen, Klingsch et Boltes, « The fundamental diagram of pedestrian movement revisited »,
//! 2005). Retournée, cette loi donne la vitesse que permet la place libre : chacun ralentit
//! quand elle manque. Le côté pris pour contourner suit le modèle à vitesse sans collision de
//! Tordeux, Chraibi et Seyfried (2015), réécrit d'après l'article.

use glam::Vec2;

/// Place demandée à l'arrêt, de centre à centre (m).
pub(crate) const STILL_M: f32 = 0.36;
/// Place demandée en plus par m/s (s).
pub(crate) const HEADWAY_S: f32 = 1.06;
/// Écart de côté (m) sous lequel quelqu'un est « devant », et au-delà duquel il ne gêne plus
/// (0,30 m : Tordeux et al., 2015). Entre les deux, les files s'emboîtent.
const BEHIND: (f32, f32) = (0.15, 0.30);
/// Force et portée (m) de l'envie de s'écarter d'un voisin.
const AWAY: (f32, f32) = (3.0, 0.1);
/// Portée (m) de l'envie de s'écarter d'un mur.
const WALL_M: f32 = 0.08;
/// Quelqu'un arrive en face ou de côté : on s'écarte dès que l'on prévoit de passer à moins de
/// `.0` mètres dans les `.1` secondes, s'il se rapproche à plus de `.2` m/s. Dans une foule qui
/// va dans le même sens, personne ne se rapproche aussi vite.
const CROSS: (f32, f32, f32) = (0.75, 1.6, 0.8);
/// Directions essayées quand la voie est prise (rad).
const TURNS: [f32; 6] = [0.45, -0.45, 0.9, -0.9, 1.4, -1.4];
/// Voisins regardés au plus.
const SEEN: usize = 16;

/// Quelqu'un que l'on voit.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Seen {
    /// De soi vers lui (m).
    pub offset: Vec2,
    /// Sa vitesse, vue de soi (m/s).
    pub drift: Vec2,
    /// Allongé : on le contourne, on ne le suit pas.
    pub lying: bool,
}

/// Caractère du moment : de la promenade à la panique.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mood {
    /// Vitesse libre (m/s).
    pub speed: f32,
    /// Part de la place habituelle qu'il accepte de perdre pour avancer (0 calme, 1 panique).
    pub hurry: f32,
}

impl Mood {
    fn still(self) -> f32 {
        // Pressé, on se colle : la place à l'arrêt devient l'épaisseur du corps.
        STILL_M - (STILL_M - 0.24) * self.hurry
    }

    /// Vitesse que permet une place libre `space` (m, de centre à centre).
    pub(crate) fn allowed(self, space: f32) -> f32 {
        let headway = HEADWAY_S * (1.0 - 0.6 * self.hurry);
        // En panique, il avance même sans place : il pousse (Helbing et al., 2000).
        let push = self.speed * (self.hurry - 0.5).max(0.0);
        ((space - self.still()) / headway).max(push).min(self.speed)
    }

    /// Distance au-delà de laquelle personne ne le ralentit.
    pub(crate) fn view(self) -> f32 {
        self.still() + HEADWAY_S * self.speed
    }
}

/// Envie de s'écarter (vers le côté, sans unité) de quelqu'un dont le chemin croise le sien.
fn dodge(dir: Vec2, s: &Seen) -> Vec2 {
    let fast = s.drift.length_squared();
    let closing = -s.offset.dot(s.drift);
    if s.lying || fast < CROSS.2 * CROSS.2 || closing <= 0.0 {
        return Vec2::ZERO;
    }
    let time = closing / fast;
    // Écart au moment où ils sont le plus près l'un de l'autre.
    let pass = s.offset + s.drift * time;
    let side = dir.perp();
    let aside = pass.dot(side);
    let miss = pass.length();
    if time > CROSS.1 || miss >= CROSS.0 {
        return Vec2::ZERO;
    }
    // Nez à nez : chacun prend sa droite.
    let away = if aside > 0.02 { -1.0 } else { 1.0 };
    side * away * (1.0 - miss / CROSS.0) * (1.0 - 0.5 * time / CROSS.1)
}

/// Vitesse possible dans la direction `dir`.
fn speed_along(mood: Mood, dir: Vec2, seen: &[Seen]) -> f32 {
    let mut best = mood.speed;
    for s in seen {
        let ahead = s.offset.dot(dir);
        if ahead <= 0.0 {
            continue;
        }
        let aside = s.offset.perp_dot(dir).abs();
        // Une personne allongée barre plus large.
        let wide = if s.lying { 0.3 } else { 0.0 };
        let clear = ((aside - BEHIND.0 - wide) / (BEHIND.1 - BEHIND.0)).clamp(0.0, 1.0);
        let v = mood.allowed(s.offset.length() - wide);
        best = best.min(v + (mood.speed - v) * clear);
    }
    best
}

/// Vitesse à prendre (m/s) pour aller vers `dir` au milieu de `seen`.
pub(crate) fn steer(
    mood: Mood,
    dir: Vec2,
    seen: &mut Nearest,
    wall: Option<(f32, Vec2)>,
    velocity: Vec2,
) -> Vec2 {
    let seen = &seen.items[..seen.len];
    let mut way = dir;
    for s in seen {
        let d = s.offset.length().max(1e-3);
        way -= s.offset / d * AWAY.0 * ((mood.still() - d) / AWAY.1).min(0.0).exp() * 0.33;
        way += dodge(dir, s);
    }
    if let Some((d, normal)) = wall {
        way += normal * ((0.24 - d) / WALL_M).min(0.0).exp();
    }
    // On ne fait pas demi-tour parce qu'on est serré.
    let back = way.dot(dir).min(0.0);
    let way = (way - dir * back).normalize_or(dir);
    let straight = speed_along(mood, way, seen);
    if straight > mood.speed * 0.7 || seen.is_empty() {
        return way * straight;
    }
    // Voie prise : la direction qui fait le plus avancer, avec un penchant pour celle qu'il
    // suit déjà.
    let mut best = (straight, way * straight);
    for t in TURNS {
        let d = Vec2::from_angle(t).rotate(way);
        if let Some((gap, normal)) = wall
            && gap < 0.35
            && d.dot(normal) < -0.1
        {
            continue;
        }
        let v = speed_along(mood, d, seen);
        let gain = v * (d.dot(way) + 0.15) + 0.1 * velocity.dot(d).max(0.0) - 0.1;
        if gain > best.0 + 0.02 {
            best = (gain, d * v);
        }
    }
    best.1
}

/// Les voisins les plus proches, sans allocation.
#[derive(Debug, Default)]
pub(crate) struct Nearest {
    items: [Seen; SEEN],
    keys: [(f32, u32); SEEN],
    len: usize,
}

impl Nearest {
    /// `id` départage deux voisins à la même distance.
    pub(crate) fn push(&mut self, id: u32, s: Seen) {
        let key = (s.offset.length_squared(), id);
        let at = self.keys[..self.len].partition_point(|k| *k < key);
        if at >= SEEN {
            return;
        }
        self.len = (self.len + 1).min(SEEN);
        self.items[at..self.len].rotate_right(1);
        self.keys[at..self.len].rotate_right(1);
        self.items[at] = s;
        self.keys[at] = key;
    }
}
