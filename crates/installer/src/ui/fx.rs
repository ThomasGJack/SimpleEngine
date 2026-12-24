//! Animations : ce qui bouge à l'écran et depuis quand. Le dessin reste dans [`super::screens`] et
//! [`super::home`] ; ici, seulement des avancements entre 0 et 1, et les étincelles de la forge.
//!
//! [`Fx::still`] coupe tout : chaque élément est à sa place, sans étincelle. C'est l'état des
//! tests et des captures, et celui de quelqu'un qui a coupé les animations.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use tiny_skia::Pixmap;

use super::paint::{Painter, R};
use super::{HEIGHT, WIDTH};

/// Durée du fondu entre deux états de l'écran, en secondes.
const FADE: f32 = 0.24;
/// Étincelles affichées en même temps, au plus.
const MAX_SPARKS: usize = 260;

/// Une étincelle ou une braise.
#[derive(Debug, Clone, Copy)]
struct Spark {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    age: f32,
    life: f32,
    size: f32,
    /// Balancement propre à chaque braise.
    sway: f32,
    /// Braise qui monte (derrière le contenu) ou étincelle projetée (devant).
    ember: bool,
}

/// État des animations, gardé d'une image à l'autre.
#[derive(Default)]
pub struct Fx {
    motion: bool,
    now: f32,
    dt: f32,
    /// Écran affiché et l'heure de son arrivée.
    screen: u64,
    since: f32,
    /// État précis (écran, boîte ouverte, étape) et l'heure du dernier changement.
    scene: u64,
    changed: f32,
    values: HashMap<u64, f32>,
    born: HashMap<u64, f32>,
    sparks: Vec<Spark>,
    seed: u32,
    owed: f32,
    moving: bool,
    /// Heure du dernier coup de marteau sur le logo, et s'il reste à jeter ses étincelles.
    strike: Option<f32>,
    sparkling: bool,
    /// Bouton de la souris enfoncé.
    pub down: bool,
    /// Dernière image affichée, et celle que le fondu fait disparaître.
    last: Option<Pixmap>,
    leaving: Option<Pixmap>,
    spare: Option<Pixmap>,
    backdrop: Option<Pixmap>,
}

/// Départ rapide, arrivée douce.
#[must_use]
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Dépasse un peu sa cible avant d'y revenir.
#[must_use]
pub fn spring(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.4 * t * t * t + 1.4 * t * t
}

fn key(name: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    name.hash(&mut h);
    h.finish()
}

impl Fx {
    /// Rien ne bouge.
    #[must_use]
    pub fn still() -> Self {
        Self::default()
    }

    /// Animations actives.
    #[must_use]
    pub fn moving() -> Self {
        Self {
            motion: true,
            seed: 0x2f6e_2b1d,
            ..Self::default()
        }
    }

    /// Coupe ou remet les animations.
    pub fn set_motion(&mut self, on: bool) {
        self.motion = on;
        if on && self.seed == 0 {
            self.seed = 0x2f6e_2b1d;
        }
        if !on {
            self.sparks.clear();
            self.leaving = None;
        }
    }

    #[must_use]
    pub fn motion(&self) -> bool {
        self.motion
    }

    /// Secondes depuis l'arrivée de l'écran.
    #[must_use]
    pub fn age(&self) -> f32 {
        if self.motion {
            self.now - self.since
        } else {
            f32::MAX
        }
    }

    /// Vrai tant qu'un mouvement court est en cours : il lui faut toutes les images. Les braises
    /// de fond se contentent de moins.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.motion
            && (self.moving
                || self.age() < 1.6
                || self.now - self.changed < 0.8
                || self.sparks.iter().any(|s| !s.ember))
    }

    /// Commence une image. `screen` change : les entrées sont rejouées. `scene` change : fondu.
    pub(super) fn begin(&mut self, now: f32, screen: impl Hash, scene: impl Hash) {
        self.dt = (now - self.now).clamp(0.0, 0.05);
        self.now = now;
        self.moving = false;
        let (screen, scene) = (key(screen), key(scene));
        if screen != self.screen {
            self.screen = screen;
            self.since = now;
            self.values.clear();
            self.born.clear();
        }
        if scene != self.scene {
            self.scene = scene;
            self.changed = now;
            self.leaving = if self.motion { self.last.take() } else { None };
        }
        self.step();
    }

    /// Ce qu'il reste de l'écran précédent.
    pub(super) fn cross_fade(&mut self, p: &mut Painter<'_>) {
        let left = 1.0 - (self.now - self.changed) / FADE;
        match &self.leaving {
            Some(old) if left > 0.0 => p.veil(old, left * left),
            _ => self.leaving = None,
        }
    }

    /// Une image à remplir de la taille voulue : l'avant-dernière si possible, pour ne pas en
    /// réserver une à chaque fois. Son contenu est quelconque, l'écran la recouvre entièrement.
    pub(super) fn blank(&mut self, w: u32, h: u32) -> Option<Pixmap> {
        self.spare
            .take()
            .filter(|p| (p.width(), p.height()) == (w, h))
            .or_else(|| Pixmap::new(w, h))
    }

    /// Garde l'image qui vient d'être dessinée.
    pub(super) fn keep(&mut self, shown: Pixmap) {
        self.spare = self.last.replace(shown);
    }

    /// Dernière image affichée.
    #[must_use]
    pub fn shown(&self) -> Option<&Pixmap> {
        self.last.as_ref()
    }

    /// Frappe le logo à nouveau à la prochaine image : une installation vient de finir.
    pub fn strike(&mut self) {
        self.strike = None;
    }

    /// Secondes depuis que le logo est tombé sur l'enclume.
    pub(super) fn strike_age(&mut self) -> f32 {
        if !self.motion {
            return f32::MAX;
        }
        let now = self.now;
        if self.strike.is_none() {
            self.sparkling = true;
        }
        let age = now - *self.strike.get_or_insert(now);
        self.moving |= age < 2.2;
        age
    }

    /// Vrai une seule fois par frappe.
    pub(super) fn struck(&mut self) -> bool {
        std::mem::take(&mut self.sparkling)
    }

    /// Avancement adouci (0 à 1) de l'entrée de l'élément numéro `order` de l'écran.
    #[must_use]
    pub fn enter(&self, order: f32) -> f32 {
        if !self.motion {
            return 1.0;
        }
        ease((self.age() - order * 0.07) / 0.5)
    }

    /// Avancement brut (0 à 1) depuis que `name` est apparu sur cet écran.
    pub fn since(&mut self, name: impl Hash, time: f32) -> f32 {
        if !self.motion {
            return 1.0;
        }
        let now = self.now;
        let born = *self.born.entry(key(name)).or_insert(now);
        let t = ((now - born) / time).clamp(0.0, 1.0);
        self.moving |= t < 1.0;
        t
    }

    /// Vrai une seule fois par écran pour `name`.
    pub fn once(&mut self, name: impl Hash) -> bool {
        self.motion && self.born.insert(key(name), self.now).is_none()
    }

    /// Rejoint `target` sans à-coup, à la vitesse `speed` (par seconde), en partant de 0.
    pub fn glide(&mut self, name: impl Hash, target: f32, speed: f32) -> f32 {
        if !self.motion {
            return target;
        }
        let k = 1.0 - (-speed * self.dt).exp();
        let v = self.values.entry(key(name)).or_insert(0.0);
        *v += (target - *v) * k;
        if (target - *v).abs() < 0.002 {
            *v = target;
        } else {
            self.moving = true;
        }
        *v
    }

    /// Aller-retour lent entre 0 et 1.
    #[must_use]
    pub fn breath(&self, period: f32) -> f32 {
        if self.motion {
            0.5 - 0.5 * (self.now * std::f32::consts::TAU / period).cos()
        } else {
            0.5
        }
    }

    /// Avancement d'un passage de `time` secondes répété toutes les `period` secondes ; hors de
    /// 0..1 entre deux passages.
    #[must_use]
    pub fn sweep(&self, period: f32, time: f32) -> f32 {
        if self.motion {
            (self.age() % period - (period - time)) / time
        } else {
            -1.0
        }
    }

    fn rand(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed >> 8) as f32 / 16_777_216.0
    }

    /// Gerbe de `n` étincelles depuis un point.
    pub fn burst(&mut self, (x, y): (f32, f32), n: usize, power: f32) {
        if !self.motion {
            return;
        }
        for _ in 0..n {
            if self.sparks.len() >= MAX_SPARKS {
                break;
            }
            let a = self.rand() * std::f32::consts::TAU;
            let v = power * (0.25 + 0.75 * self.rand());
            let life = 0.45 + 0.75 * self.rand();
            let size = 0.8 + 1.3 * self.rand();
            self.sparks.push(Spark {
                x,
                y,
                vx: a.cos() * v,
                vy: a.sin() * v - 0.35 * power,
                age: 0.0,
                life,
                size,
                sway: 0.0,
                ember: false,
            });
        }
    }

    /// Filet d'étincelles : `rate` par seconde en moyenne.
    pub fn trickle(&mut self, at: (f32, f32), rate: f32, power: f32) {
        if self.motion && self.rand() < rate * self.dt {
            self.burst(at, 1, power);
        }
    }

    /// Braises qui montent du bas de la fenêtre, `rate` par seconde.
    pub fn embers(&mut self, rate: f32) {
        if !self.motion {
            return;
        }
        self.owed += rate * self.dt;
        while self.owed >= 1.0 {
            self.owed -= 1.0;
            let x = self.rand() * WIDTH;
            self.ember(x, HEIGHT + 6.0);
        }
        // À l'arrivée de l'écran, l'air est déjà chargé de braises.
        if self.once("premières braises") {
            for _ in 0..(rate * 3.0) as usize {
                let (x, y) = (self.rand() * WIDTH, self.rand());
                self.ember(x, HEIGHT * (1.0 - 0.8 * y * y));
            }
        }
    }

    fn ember(&mut self, x: f32, y: f32) {
        if self.sparks.len() >= MAX_SPARKS {
            return;
        }
        let near = self.rand();
        let (vx, vy) = (14.0 * (self.rand() - 0.5), -22.0 - 46.0 * near);
        let life = 4.0 + 5.0 * self.rand();
        let sway = self.rand() * 6.3;
        self.sparks.push(Spark {
            x,
            y,
            vx,
            vy,
            age: 0.0,
            life,
            size: 0.5 + 1.2 * near * near,
            sway,
            ember: true,
        });
    }

    fn step(&mut self) {
        let dt = self.dt;
        for s in &mut self.sparks {
            s.age += dt;
            if s.ember {
                s.x += (s.vx + 16.0 * (s.age * 0.9 + s.sway).sin()) * dt;
            } else {
                s.vy += 420.0 * dt;
                s.vx *= 1.0 - 1.6 * dt;
                s.x += s.vx * dt;
            }
            s.y += s.vy * dt;
        }
        self.sparks
            .retain(|s| s.age < s.life && s.y > -20.0 && s.y < HEIGHT + 30.0);
    }

    /// Dessine les braises (derrière le contenu) ou les étincelles projetées (devant).
    pub(super) fn draw_sparks(&self, p: &mut Painter<'_>, embers: bool) {
        for s in self.sparks.iter().filter(|s| s.ember == embers) {
            let t = s.age / s.life;
            // Une braise naît doucement et scintille ; une étincelle refroidit d'un coup.
            let power = if embers {
                (t * 8.0).min(1.0) * (1.0 - t) * (0.75 + 0.25 * (s.age * 9.0 + s.sway).sin())
            } else {
                1.0 - t * t
            };
            let hot = if embers { 0.45 * (1.0 - t) } else { 1.0 - t };
            let ink = [1.0, 0.36 + 0.5 * hot, 0.1 + 0.5 * hot * hot];
            let r = s.size;
            p.light((s.x, s.y), (r * 6.0, r * 6.0), ink, 0.22 * power);
            if embers {
                p.light((s.x, s.y), (r * 1.9, r * 1.9), ink, 1.3 * power);
            } else {
                let mut c = super::theme::rgb(0xffffff);
                c.set_red(ink[0]);
                c.set_green(ink[1]);
                c.set_blue(ink[2]);
                c.set_alpha(power.clamp(0.0, 1.0));
                let tail = 0.022;
                p.polyline(&[(s.x, s.y), (s.x - s.vx * tail, s.y - s.vy * tail)], r, c);
            }
        }
    }

    /// Fond de la forge : sombre en haut, foyer rougeoyant sous la fenêtre. Calculé une fois par
    /// taille de fenêtre ; seule la respiration du foyer est refaite à chaque image.
    pub(super) fn forge(&mut self, p: &mut Painter<'_>) {
        let size = (p.pixmap.width(), p.pixmap.height());
        let ready = self
            .backdrop
            .as_ref()
            .is_some_and(|b| (b.width(), b.height()) == size);
        if ready && let Some(b) = &self.backdrop {
            p.pixmap.data_mut().copy_from_slice(b.data());
        } else {
            p.clear(super::theme::bg_deep());
            let warm = [0.94, 0.42, 0.14];
            p.light(
                (WIDTH * 0.5, HEIGHT * 1.12),
                (WIDTH * 0.8, 330.0),
                warm,
                0.20,
            );
            p.light((WIDTH * 0.12, HEIGHT * 1.05), (300.0, 210.0), warm, 0.10);
            p.light(
                (WIDTH * 0.9, -30.0),
                (420.0, 260.0),
                [0.35, 0.42, 0.6],
                0.07,
            );
            self.backdrop = Some(p.pixmap.clone());
        }
        let b = self.breath(5.2);
        p.light(
            (WIDTH * 0.5, HEIGHT * 1.02),
            (WIDTH * 0.62, 120.0 + 26.0 * b),
            [1.0, 0.4, 0.12],
            0.10 + 0.10 * b,
        );
    }

    /// Survol adouci d'un bouton (0 à 1).
    pub(super) fn hover(&mut self, r: R, on: bool) -> f32 {
        let id = (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        self.glide(("survol", id), if on { 1.0 } else { 0.0 }, 16.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movements_reach_their_target_then_rest() {
        let mut fx = Fx::moving();
        fx.begin(0.0, "a", "a");
        assert_eq!(fx.enter(0.0), 0.0);
        let mut v = 0.0;
        for i in 1..=180 {
            fx.begin(i as f32 / 60.0, "a", "a");
            v = fx.glide("x", 1.0, 12.0);
        }
        assert_eq!(v, 1.0);
        assert_eq!(fx.enter(3.0), 1.0);
        assert!(!fx.busy(), "tout est arrivé");
    }

    #[test]
    fn sparks_die_and_never_pile_up() {
        let mut fx = Fx::moving();
        for i in 0..1200 {
            fx.begin(i as f32 / 60.0, "a", "a");
            fx.embers(20.0);
            if i < 600 {
                fx.burst((400.0, 300.0), 40, 200.0);
            }
            assert!(fx.sparks.len() <= MAX_SPARKS);
        }
        assert!(fx.sparks.iter().all(|s| s.ember));
    }

    #[test]
    fn without_motion_everything_is_in_place() {
        let mut fx = Fx::still();
        fx.begin(0.0, "a", "a");
        fx.embers(500.0);
        fx.burst((0.0, 0.0), 50, 100.0);
        assert!(fx.sparks.is_empty());
        assert_eq!((fx.enter(9.0), fx.glide("x", 0.7, 1.0)), (1.0, 0.7));
        assert!(!fx.busy());
    }
}
