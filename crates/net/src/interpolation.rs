//! Interpolation des entités distantes : on affiche le passé récent (2 ticks et plus) en
//! mélangeant les deux instantanés qui l'encadrent, d'où un mouvement fluide malgré la
//! latence, la gigue et les pertes.
//!
//! Phase 140 : le retard suit la connexion ([`ServerClock`]) ; si les instantanés manquent
//! quand même, le mouvement est prolongé un court instant, puis l'écart avec la vraie
//! position se résorbe sans saut ([`InterpolationBuffer`]).

use std::collections::VecDeque;

use se_ecs::{Transform, Transform3d};
use serde::{Deserialize, Serialize};

use crate::movement::{from_plane, plane_of};
use crate::protocol::POSITION_STEP;

/// Nombre d'échantillons gardés par entité (≈ 1,6 s à 20 Hz).
const MAX_SAMPLES: usize = 32;
/// Écart (ticks) au-delà duquel l'entité est considérée immobile entre deux échantillons :
/// le serveur n'envoie que les changements (delta), et au loin un tick sur deux.
const MAX_GAP_TICKS: f64 = 3.0;
/// Écart (ticks) entre deux échantillons au-delà duquel on n'en tire plus de vitesse.
const MAX_MOVING_GAP: f64 = 6.0;
/// Silence (ticks) pendant lequel une entité vue en mouvement est supposée continuer : le
/// serveur, à court de budget, l'envoie moins souvent. Au-delà, elle est tenue pour arrêtée.
const MAX_STARVED_GAP: f64 = 20.0;
/// Prolongement par défaut d'un mouvement sans nouvelles (ticks).
const DEFAULT_REACH_TICKS: f64 = 5.0;
/// Part du prolongement faite à pleine vitesse ; le reste ralentit jusqu'à l'arrêt.
const FULL_SPEED_REACH: f64 = 0.4;
/// Durée (ticks) pour résorber l'écart entre le mouvement prolongé et le vrai.
const BLEND_TICKS: f64 = 5.0;
/// Écart (m) au-delà duquel l'entité est replacée d'un coup : elle a été téléportée.
const TELEPORT_DISTANCE: f32 = 8.0;

/// Réglages de la fluidité sur mauvaise connexion : section `[smoothing]` d'un `.seserver`,
/// envoyée à chaque client à son arrivée.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SmoothingSettings {
    /// Retard d'affichage des autres entités sur une bonne connexion (ms).
    pub min_delay_ms: f32,
    /// Retard maximal quand la gigue et les pertes augmentent (ms). Égal au minimum : retard
    /// fixe.
    pub max_delay_ms: f32,
    /// Durée pendant laquelle un mouvement est prolongé faute de nouvelles (ms ; 0 : jamais).
    pub extend_ms: f32,
}

impl Default for SmoothingSettings {
    fn default() -> Self {
        Self {
            min_delay_ms: 100.0,
            max_delay_ms: 200.0,
            extend_ms: 250.0,
        }
    }
}

impl SmoothingSettings {
    /// Plus grande valeur acceptée pour chaque réglage (ms).
    pub const MAX_MS: f32 = 1000.0;

    /// Retard d'affichage fixe, sans adaptation.
    #[must_use]
    pub fn fixed(delay_ms: f32) -> Self {
        Self {
            min_delay_ms: delay_ms,
            max_delay_ms: delay_ms,
            ..Self::default()
        }
    }

    /// `true` si la section a ses valeurs par défaut.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Vérifie les bornes.
    ///
    /// # Errors
    /// Phrase qui dit quelle valeur est fausse et ce qui est attendu.
    pub fn check(&self) -> Result<(), String> {
        let max = Self::MAX_MS;
        for (name, value) in [
            ("min_delay_ms", self.min_delay_ms),
            ("max_delay_ms", self.max_delay_ms),
            ("extend_ms", self.extend_ms),
        ] {
            if !(0.0..=max).contains(&value) {
                return Err(format!("{name} = {value} hors limites (0 à {max} ms)"));
            }
        }
        if self.max_delay_ms < self.min_delay_ms {
            return Err(format!(
                "max_delay_ms = {} plus petit que min_delay_ms = {}",
                self.max_delay_ms, self.min_delay_ms
            ));
        }
        Ok(())
    }

    /// Durée du mouvement prolongé, en ticks.
    #[must_use]
    pub fn reach_ticks(&self, tick_rate: f64) -> f64 {
        f64::from(self.extend_ms) * tick_rate / 1000.0
    }
}

/// État réseau d'une entité : `Transform` du plan (2D, ou projection au sol en 3D) et
/// hauteur (Y en 3D, 0 en 2D).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NetPose {
    /// Position et rotation dans le plan.
    pub transform: Transform,
    /// Hauteur (m).
    pub height: f32,
    /// Reste perdu par l'arrondi de la position (plan, puis hauteur) loin du centre du monde
    /// (phase 113) ; nul près du centre et en 2D. Voir [`Self::exact`].
    pub fine: glam::Vec3,
}

impl NetPose {
    /// Pose 2D (hauteur nulle).
    #[must_use]
    pub fn flat(transform: Transform) -> Self {
        Self {
            transform,
            ..Self::default()
        }
    }

    /// Pose d'une entité 3D, projetée au sol ([`plane_of`]) sans perdre de précision.
    #[must_use]
    pub fn from_3d(t: &Transform3d) -> Self {
        let (transform, height) = plane_of(t);
        Self {
            transform,
            height,
            fine: glam::Vec3::new(t.fine.x, -t.fine.z, t.fine.y),
        }
    }

    /// Inverse de [`Self::from_3d`] : pose appliquée à `base` ([`from_plane`]).
    #[must_use]
    pub fn on_3d(&self, base: &Transform3d) -> Transform3d {
        let mut out = from_plane(base, &self.transform, self.height);
        out.fine = glam::Vec3::new(self.fine.x, self.fine.z, -self.fine.y);
        out
    }

    /// Position exacte en un vecteur : plan, puis hauteur.
    #[must_use]
    pub fn exact(&self) -> glam::DVec3 {
        se_ecs::join_position(self.point(), self.fine)
    }

    /// Place la pose (plan, puis hauteur) sans perdre de précision.
    pub fn set_exact(&mut self, at: glam::DVec3) {
        let (point, fine) = se_ecs::split_position(at);
        self.transform.translation = point.truncate();
        self.height = point.z;
        self.fine = fine;
    }

    /// Position exacte des pieds dans le monde 3D (Y vers le haut).
    #[must_use]
    pub fn feet(&self) -> glam::DVec3 {
        let p = self.exact();
        glam::DVec3::new(p.x, p.z, -p.y)
    }

    /// Place les pieds dans le monde 3D (Y vers le haut).
    pub fn set_feet(&mut self, feet: glam::DVec3) {
        self.set_exact(glam::DVec3::new(feet.x, -feet.z, feet.y));
    }

    /// Écart de position depuis `other` : plan, puis hauteur.
    #[must_use]
    pub fn since(&self, other: &Self) -> glam::Vec3 {
        (self.exact() - other.exact()).as_vec3()
    }

    /// Position en un vecteur : plan, puis hauteur.
    #[must_use]
    pub fn point(&self) -> glam::Vec3 {
        self.transform.translation.extend(self.height)
    }

    /// Déplace la pose de `by` (plan, puis hauteur).
    pub fn shift(&mut self, by: glam::Vec3) {
        self.set_exact(self.exact() + by.as_dvec3());
    }

    /// Rend la pose exacte `rest` si `self` n'en est que la version arrondie d'un instantané :
    /// un obstacle immobile est alors au même endroit, au bit près, chez le client et au
    /// serveur, et la marche prédite contre lui n'est jamais corrigée.
    #[must_use]
    pub fn settled(self, rest: Option<&Self>) -> Self {
        // Un arrondi vaut un demi-pas ; la marge couvre l'imprécision du calcul.
        const MARGIN: f32 = 0.6;
        let Some(rest) = rest else {
            return self;
        };
        let gap = self.since(rest).abs().max_element();
        // Très loin du centre, l'instantané lui-même est arrondi à la précision d'un `f32`.
        let step = POSITION_STEP.max(self.point().abs().max_element() * f32::EPSILON);
        let turn = self.transform.rotation - rest.transform.rotation;
        let turn = turn.sin().atan2(turn.cos()).abs();
        if gap <= MARGIN * step && turn <= MARGIN * std::f32::consts::TAU / 256.0 {
            *rest
        } else {
            // La taille d'un objet 2D ne voyage qu'avec sa pose exacte.
            let mut moving = self;
            moving.transform.scale = rest.transform.scale;
            moving
        }
    }

    /// Mélange linéaire (rotation par le plus court chemin, comme `Transform::lerp`).
    #[must_use]
    pub fn lerp(&self, next: &Self, alpha: f32) -> Self {
        let mut out = Self {
            transform: self.transform.lerp(&next.transform, alpha),
            height: self.height + (next.height - self.height) * alpha,
            fine: glam::Vec3::ZERO,
        };
        // Loin du centre, l'arrondi d'un `f32` se verrait d'une image à l'autre.
        if out.point().abs().max_element() >= se_ecs::FINE_FROM {
            out.set_exact(self.exact().lerp(next.exact(), f64::from(alpha)));
        }
        out
    }
}

/// Angle ramené entre −π et π.
fn wrap_angle(angle: f32) -> f32 {
    angle.sin().atan2(angle.cos())
}

/// Écart entre l'affichage et les échantillons, en cours de résorption.
#[derive(Debug, Clone, Copy)]
struct Blend {
    offset: glam::Vec3,
    turn: f32,
    since: f64,
}

impl Blend {
    /// Ce qu'il reste de l'écart au tick `tick`.
    fn at(&self, tick: f64) -> (glam::Vec3, f32) {
        let t = ((tick - self.since) / BLEND_TICKS).clamp(0.0, 1.0) as f32;
        let left = 1.0 - t * t * (3.0 - 2.0 * t);
        (self.offset * left, self.turn * left)
    }
}

/// Vitesse (m par tick) et rotation (radians par tick).
pub(crate) type Speed = (glam::Vec3, f32);

/// Positions reçues d'une entité, indexées par tick serveur.
#[derive(Debug, Clone)]
pub struct InterpolationBuffer {
    samples: VecDeque<(f64, NetPose)>,
    /// Durée (ticks) pendant laquelle un mouvement est prolongé sans nouvelles.
    reach: f64,
    blend: Option<Blend>,
}

impl Default for InterpolationBuffer {
    fn default() -> Self {
        Self::with_reach(DEFAULT_REACH_TICKS)
    }
}

impl InterpolationBuffer {
    /// Tampon vide qui prolonge un mouvement `ticks` ticks au plus quand les instantanés
    /// manquent (0 : l'entité s'arrête sur sa dernière position connue).
    #[must_use]
    pub fn with_reach(ticks: f64) -> Self {
        Self {
            samples: VecDeque::new(),
            reach: ticks.max(0.0),
            blend: None,
        }
    }

    /// Change la durée du prolongement (ticks).
    pub fn set_reach(&mut self, ticks: f64) {
        self.reach = ticks.max(0.0);
    }

    /// Ajoute l'état au tick `tick` (ignoré s'il est plus ancien que le dernier reçu).
    pub fn push(&mut self, tick: f64, transform: Transform) {
        self.push_pose_after(tick, NetPose::flat(transform), None, None);
    }

    /// Comme [`InterpolationBuffer::push`], avec la hauteur (3D).
    pub fn push_pose(&mut self, tick: f64, pose: NetPose) {
        self.push_pose_after(tick, pose, None, None);
    }

    /// [`InterpolationBuffer::push_pose_after`] pour une pose 2D.
    pub fn push_after(
        &mut self,
        tick: f64,
        transform: Transform,
        seen_without: Option<f64>,
        shown: Option<f64>,
    ) {
        self.push_pose_after(tick, NetPose::flat(transform), seen_without, shown);
    }

    /// Ajoute une pose pour un serveur qui n'envoie que les
    /// changements (delta) : une entité immobile ne reçoit plus d'échantillon, puis repart.
    ///
    /// - `shown` : tick affiché à l'écran juste avant. S'il a dépassé le dernier
    ///   échantillon, une entité immobile repart de là ; une entité en mouvement, prolongée
    ///   entre-temps, rejoint sa vraie position en quelques images. Aucun saut.
    /// - `seen_without` : tick du dernier instantané reçu (sans cette entité). Après un long
    ///   silence (> `MAX_GAP_TICKS`), elle était immobile jusque-là ; sans ce point,
    ///   l'interpolation étalerait le nouveau mouvement sur toute la durée d'immobilité. Si
    ///   des paquets ont été perdus entre-temps, ce tick est ancien et la vitesse est gardée.
    ///   Le serveur répète la position d'une entité qui s'arrête : deux derniers échantillons
    ///   différents veulent donc dire qu'elle bougeait encore, et que le serveur, à court de
    ///   budget, ne l'a pas envoyée. Son mouvement est alors étalé sur le silence.
    pub fn push_pose_after(
        &mut self,
        tick: f64,
        transform: NetPose,
        seen_without: Option<f64>,
        shown: Option<f64>,
    ) {
        let Some(&(last_tick, last)) = self.samples.back() else {
            self.samples.push_back((tick, transform));
            return;
        };
        if last_tick >= tick {
            return;
        }
        let before = shown.and_then(|t| self.path(t));
        // Une entité rapide peut parcourir plus que `TELEPORT_DISTANCE` pendant un silence.
        let plausible = (self.last_step() * (tick - last_tick) as f32 * 1.5).max(TELEPORT_DISTANCE);
        // Immobile à l'écran, avec assez de temps pour rejoindre l'échantillon reçu.
        let moving = tick - last_tick <= MAX_STARVED_GAP && self.was_moving();
        let mut hold = shown
            .filter(|&t| t > last_tick && t <= tick - 1.0)
            .filter(|_| !moving && self.velocity().is_none());
        if let Some(seen) = seen_without
            && !moving
            && tick - last_tick > MAX_GAP_TICKS
            && seen > last_tick.max(hold.unwrap_or(last_tick))
            && seen < tick
        {
            hold = Some(seen);
        }
        if let Some(hold) = hold {
            self.samples.push_back((hold, last));
        }
        self.samples.push_back((tick, transform));
        while self.samples.len() > MAX_SAMPLES {
            self.samples.pop_front();
        }
        if let (Some(shown), Some(before)) = (shown, before) {
            self.absorb(shown, &before, plausible);
        }
    }

    /// Les échantillons ont changé alors que le tick `shown` montrait `before` : l'écart
    /// s'ajoute à celui qui se résorbe déjà ; au-delà de `plausible` mètres, l'entité a été
    /// téléportée et l'affichage suit d'un coup.
    fn absorb(&mut self, shown: f64, before: &NetPose, plausible: f32) {
        let Some(after) = self.path(shown) else {
            return;
        };
        let gap = before.since(&after);
        let turn = wrap_angle(before.transform.rotation - after.transform.rotation);
        if gap.length() > plausible {
            self.blend = None;
            return;
        }
        if gap.length() < 1e-4 && turn.abs() < 1e-4 {
            return;
        }
        let (offset, rest) = self.blend.map_or((glam::Vec3::ZERO, 0.0), |b| b.at(shown));
        self.blend = Some(Blend {
            offset: offset + gap,
            turn: wrap_angle(rest + turn),
            since: shown,
        });
    }

    /// État à afficher au tick (fractionnaire) `render_tick`.
    ///
    /// Avant le premier échantillon : le premier ; après le dernier : le mouvement est
    /// prolongé un court instant ([`Self::with_reach`]) puis s'arrête en douceur.
    #[must_use]
    pub fn sample(&self, render_tick: f64) -> Option<Transform> {
        self.sample_pose(render_tick).map(|p| p.transform)
    }

    /// Comme [`InterpolationBuffer::sample`], avec la hauteur.
    #[must_use]
    pub fn sample_pose(&self, render_tick: f64) -> Option<NetPose> {
        let mut pose = self.path(render_tick)?;
        if let Some(blend) = &self.blend {
            let (offset, turn) = blend.at(render_tick);
            pose.shift(offset);
            pose.transform.rotation += turn;
        }
        Some(pose)
    }

    /// Le mouvement affiché au tick `render_tick` est-il prolongé, faute de nouvelles ?
    #[must_use]
    pub fn is_extended(&self, render_tick: f64) -> bool {
        self.latest_tick().is_some_and(|last| render_tick > last)
            && self.reach > 0.0
            && self.velocity().is_some()
    }

    /// Position d'après les seuls échantillons, prolongée après le dernier.
    fn path(&self, render_tick: f64) -> Option<NetPose> {
        let (first_tick, first) = self.samples.front()?;
        if render_tick <= *first_tick {
            return Some(*first);
        }
        for pair in self.samples.iter().zip(self.samples.iter().skip(1)) {
            let ((t0, a), (t1, b)) = pair;
            if render_tick <= *t1 {
                let alpha = ((render_tick - t0) / (t1 - t0)) as f32;
                return Some(a.lerp(b, alpha));
            }
        }
        let (last_tick, last) = self.samples.back()?;
        let mut pose = *last;
        if let Some((speed, spin)) = self.velocity() {
            let ahead = self.ahead(render_tick - last_tick);
            pose.shift(speed * ahead);
            pose.transform.rotation += spin * ahead;
        }
        Some(pose)
    }

    /// Ticks de mouvement parcourus `ticks` après le dernier échantillon : pleine vitesse,
    /// puis ralentissement régulier jusqu'à l'arrêt au bout de `reach`.
    fn ahead(&self, ticks: f64) -> f32 {
        let full = self.reach * FULL_SPEED_REACH;
        let ticks = ticks.clamp(0.0, self.reach);
        if ticks <= full {
            return ticks as f32;
        }
        let slowing = ticks - full;
        (ticks - slowing * slowing / (2.0 * (self.reach - full))) as f32
    }

    /// Les deux derniers échantillons diffèrent : l'entité ne s'était pas arrêtée.
    fn was_moving(&self) -> bool {
        let mut recent = self.samples.iter().rev();
        let (Some((_, b)), Some((_, a))) = (recent.next(), recent.next()) else {
            return false;
        };
        a.since(b).length() > 1e-4
            || wrap_angle(b.transform.rotation - a.transform.rotation).abs() > 1e-4
    }

    /// Déplacement par tick entre les deux derniers échantillons (0 après une téléportation).
    fn last_step(&self) -> f32 {
        let mut recent = self.samples.iter().rev();
        let (Some((t1, b)), Some((t0, a))) = (recent.next(), recent.next()) else {
            return 0.0;
        };
        let step = a.since(b).length() / (t1 - t0) as f32;
        if step > TELEPORT_DISTANCE { 0.0 } else { step }
    }

    /// Vitesse (m et radians par tick) au dernier échantillon, si l'entité avait un mouvement
    /// établi : un départ, un arrêt ou un objet déplacé d'un coup ne se prolongent pas.
    fn velocity(&self) -> Option<Speed> {
        let mut recent = self.samples.iter().rev();
        let (&(t2, c), &(t1, b), &(t0, a)) = (recent.next()?, recent.next()?, recent.next()?);
        if t2 - t1 > MAX_MOVING_GAP || t1 - t0 > MAX_MOVING_GAP {
            return None;
        }
        let (newer, older) = ((t2 - t1) as f32, (t1 - t0) as f32);
        let speed = c.since(&b) / newer;
        let previous = b.since(&a) / older;
        let spin = wrap_angle(c.transform.rotation - b.transform.rotation) / newer;
        let previous_spin = wrap_angle(b.transform.rotation - a.transform.rotation) / older;
        // Déplacée d'un coup : la suite est inconnue.
        if self.last_step() == 0.0 && c.since(&b).length() > TELEPORT_DISTANCE {
            return None;
        }
        // Au plus la vitesse du pas le plus lent : une entité qui accélère ou freine continue
        // sans se figer ni dépasser son trajet. Un départ ou un arrêt (un pas quatre fois plus
        // court que l'autre) ne donne rien.
        let share = |new: f32, old: f32| {
            let (low, high) = (new.min(old), new.max(old).max(1e-6));
            let steady = (4.0 * low / high - 1.0).clamp(0.0, 1.0);
            steady * low / new.max(1e-6)
        };
        let speed = speed * share(speed.length(), previous.length());
        let spin = spin * share(spin.abs(), previous_spin.abs());
        (speed.length() > 1e-4 || spin.abs() > 1e-4).then_some((speed, spin))
    }

    /// Dernier échantillon et vitesse (m et radians par tick) depuis le précédent. Contrairement
    /// à [`Self::velocity`], un départ compte tout de suite : une voiture vient d'être heurtée.
    #[cfg(feature = "native")]
    pub(crate) fn latest_motion(&self) -> Option<(f64, NetPose, Option<Speed>)> {
        let mut recent = self.samples.iter().rev();
        let &(tick, pose) = recent.next()?;
        let motion = recent.next().and_then(|&(before, old)| {
            let gap = (tick - before) as f32;
            let speed = pose.since(&old) / gap;
            let spin = wrap_angle(pose.transform.rotation - old.transform.rotation) / gap;
            let known = tick - before <= MAX_MOVING_GAP && speed.length() <= TELEPORT_DISTANCE;
            (known && (speed.length() > 1e-4 || spin.abs() > 1e-4)).then_some((speed, spin))
        });
        Some((tick, pose, motion))
    }

    /// Dernier tick reçu.
    #[must_use]
    pub fn latest_tick(&self) -> Option<f64> {
        self.samples.back().map(|(t, _)| *t)
    }

    /// Nombre d'échantillons.
    #[must_use]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// `true` si aucun échantillon.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// Arrivées gardées pour mesurer la connexion (≈ 3 s à 20 Hz).
const CLOCK_WINDOW: usize = 60;
/// Arrivées les plus défavorables ignorées dans la fenêtre : le mouvement prolongé suffit à
/// ces cas rares, et le retard reste court pour tous les autres instants.
const IGNORED_ARRIVALS: usize = 2;
/// Marge (ticks) entre l'échantillon attendu et son affichage : une image et demie environ.
const DELAY_MARGIN: f64 = 0.5;

/// Arrivée d'un instantané, sur l'horloge locale (ticks).
#[derive(Debug, Clone, Copy)]
struct Arrival {
    /// Avance du tick reçu sur l'horloge locale.
    lead: f64,
    /// Avance du tick reçu juste avant : ce qu'on avait encore à montrer.
    covered: f64,
}

/// Horloge du serveur vue du client : tick courant ([`Self::now`]) et tick à afficher
/// ([`Self::render`]).
///
/// Le retard d'affichage suit la connexion (phase 140) : il couvre l'attente mesurée entre
/// deux instantanés, gigue et pertes comprises, entre un minimum et un maximum. Les deux
/// horloges ne sautent pas et ne reculent pas : elles accélèrent ou ralentissent de quelques
/// pour cent.
#[derive(Debug, Clone)]
pub struct ServerClock {
    local: f64,
    arrivals: VecDeque<Arrival>,
    last_tick: Option<f64>,
    now: Option<f64>,
    render: Option<f64>,
    /// Instantanés de suite très en retard sur l'horloge.
    late: u32,
    min_delay: f64,
    max_delay: f64,
}

impl Default for ServerClock {
    fn default() -> Self {
        Self::with_delay(2.0, 4.0)
    }
}

/// Instantanés récents qui disent où en est le serveur à l'instant.
const RECENT_ARRIVALS: usize = 4;

/// Instantanés de suite en retard avant d'admettre que le serveur ou la route a ralenti.
const BEHIND_ARRIVALS: usize = 10;
/// Retard (ticks) de ces instantanés sur les anciens : au-delà de la gigue ordinaire.
const BEHIND_TICKS: f64 = 2.0;

impl ServerClock {
    /// Écart (ticks) au-delà duquel l'horloge est recalée d'un coup.
    const SNAP_TICKS: f64 = 10.0;
    /// Instantanés de suite aussi en retard avant de reculer : un seul peut être un accident.
    const SNAP_AFTER: u32 = 3;
    /// Accélération ou ralentissement maximal, invisible à l'œil.
    const SLEW: f64 = 0.1;
    /// Ralentissement quand l'écran a dépassé tout ce qui est reçu : il ne montre plus que des
    /// mouvements prolongés, autant attendre vite.
    const CATCH_BACK: f64 = 0.5;
    /// Accélération quand la connexion s'améliore : rien ne presse.
    const RELAX: f64 = 0.03;
    /// Accélération quand l'écran est plus en retard que le maximum réglé (deux gels de suite) :
    /// tant que ça dure, le serveur refuse les tirs du joueur, qui vise un passé trop ancien.
    const CATCH_UP: f64 = 0.5;

    /// Horloge dont le retard d'affichage reste entre `min` et `max` (ticks).
    #[must_use]
    pub fn with_delay(min: f64, max: f64) -> Self {
        let mut clock = Self {
            local: 0.0,
            arrivals: VecDeque::new(),
            last_tick: None,
            now: None,
            render: None,
            late: 0,
            min_delay: 0.0,
            max_delay: 0.0,
        };
        clock.set_delay(min, max);
        clock
    }

    /// Change les bornes du retard d'affichage (ticks).
    pub fn set_delay(&mut self, min: f64, max: f64) {
        self.min_delay = min.max(0.0);
        self.max_delay = max.max(self.min_delay);
    }

    /// Applique les réglages du serveur, à sa fréquence `tick_rate` (Hz).
    pub fn configure(&mut self, settings: &SmoothingSettings, tick_rate: f64) {
        let ticks = |ms: f32| f64::from(ms) * tick_rate / 1000.0;
        self.set_delay(ticks(settings.min_delay_ms), ticks(settings.max_delay_ms));
    }

    /// Variation mesurée du temps d'arrivée des instantanés (± ticks).
    #[must_use]
    pub fn jitter(&self) -> f64 {
        let lowest = self.arrivals.iter().map(|a| a.lead).reduce(f64::min);
        match (self.best_lead(), lowest) {
            (Some(best), Some(lowest)) => (best - lowest) * 0.5,
            _ => 0.0,
        }
    }

    /// Fait avancer l'horloge de `ticks` (temps réel écoulé × fréquence).
    pub fn advance(&mut self, ticks: f64) {
        self.local += ticks;
        let Some(target) = self.best_lead().map(|lead| self.local + lead) else {
            return;
        };
        let target_render = target - self.wanted_delay();
        if let Some(now) = &mut self.now {
            *now += ticks;
            *now += (target - *now).clamp(-Self::SLEW * ticks, Self::SLEW * ticks);
        }
        if let Some(render) = &mut self.render {
            let guessing = self.last_tick.is_some_and(|last| *render > last);
            let slowdown = if guessing {
                Self::CATCH_BACK
            } else {
                Self::SLEW
            };
            let speedup = if target - *render > self.max_delay + 1.0 {
                Self::CATCH_UP
            } else {
                Self::RELAX
            };
            *render += ticks;
            *render += (target_render - *render).clamp(-slowdown * ticks, speedup * ticks);
        }
    }

    /// Un instantané du tick `tick` vient d'arriver.
    pub fn observe(&mut self, tick: f64) {
        let lead = tick - self.local;
        match self.now {
            None => self.reset_at(tick),
            Some(now) if tick - now >= Self::SNAP_TICKS => self.reset_at(tick),
            Some(now) if now - tick >= Self::SNAP_TICKS => {
                self.late += 1;
                if self.late >= Self::SNAP_AFTER {
                    self.reset_at(tick);
                }
            }
            Some(_) => {
                self.late = 0;
                let covered = self.last_tick.map_or(lead - 1.0, |last| last - self.local);
                self.arrivals.push_back(Arrival { lead, covered });
                while self.arrivals.len() > CLOCK_WINDOW {
                    self.arrivals.pop_front();
                }
                self.forget_faster_times();
            }
        }
        self.last_tick = Some(tick);
    }

    /// Après un gel du serveur, tous ses instantanés arrivent plus tard qu'avant : garder les
    /// anciennes arrivées ferait montrer pendant trois secondes un instant pas encore joué.
    fn forget_faster_times(&mut self) {
        let old = self.arrivals.len().saturating_sub(BEHIND_ARRIVALS);
        let best = |arrivals: &mut dyn Iterator<Item = &Arrival>| {
            arrivals.map(|a| a.lead).reduce(f64::max)
        };
        let before = best(&mut self.arrivals.iter().take(old));
        let recent = best(&mut self.arrivals.iter().skip(old));
        if let (Some(before), Some(recent)) = (before, recent)
            && before - recent >= BEHIND_TICKS
        {
            self.arrivals.drain(..old);
        }
    }

    fn reset_at(&mut self, tick: f64) {
        let lead = tick - self.local;
        self.arrivals.clear();
        self.arrivals.push_back(Arrival {
            lead,
            covered: lead - 1.0,
        });
        self.late = 0;
        self.now = Some(tick);
        self.render = Some(tick - self.min_delay);
    }

    /// Avance de l'instantané le plus direct : la gigue ne fait que retarder les autres.
    fn best_lead(&self) -> Option<f64> {
        self.arrivals.iter().map(|a| a.lead).reduce(f64::max)
    }

    /// Retard d'affichage (ticks) qu'il faut à cette connexion, dans les bornes réglées.
    #[must_use]
    pub fn wanted_delay(&self) -> f64 {
        let Some(best) = self.best_lead() else {
            return self.min_delay;
        };
        let mut lowest = [f64::INFINITY; IGNORED_ARRIVALS + 1];
        for arrival in &self.arrivals {
            if let Some(slot) = lowest.iter().position(|v| arrival.covered < *v) {
                lowest[slot..].rotate_right(1);
                lowest[slot] = arrival.covered;
            }
        }
        let covered = lowest
            .into_iter()
            .rev()
            .find(|v| v.is_finite())
            .unwrap_or(best);
        (best - covered + DELAY_MARGIN).clamp(self.min_delay, self.max_delay)
    }

    /// Tick serveur estimé, `None` avant le premier instantané.
    #[must_use]
    pub fn now(&self) -> Option<f64> {
        self.now
    }

    /// Âge (ticks) d'un message parti au tick `tick`, d'après les tout derniers instantanés :
    /// quand le serveur vient de prendre du retard (tick trop long), [`Self::now`] le croit
    /// encore à l'heure un moment.
    #[must_use]
    pub fn age_of(&self, tick: f64) -> f64 {
        let recent = self.arrivals.iter().rev().take(RECENT_ARRIVALS);
        recent
            .map(|a| a.lead)
            .reduce(f64::max)
            .map_or(0.0, |lead| (self.local + lead - tick).max(0.0))
    }

    /// Tick (fractionnaire) à afficher pour les autres entités, `None` avant le premier
    /// instantané. Il avance toujours.
    #[must_use]
    pub fn render(&self) -> Option<f64> {
        self.render
    }

    /// Retard d'affichage actuel (ticks).
    #[must_use]
    pub fn delay(&self) -> f64 {
        match (self.now, self.render) {
            (Some(now), Some(render)) => now - render,
            _ => self.min_delay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'horloge se recale sur des instantanés en retard, retenus par un gel ; les suivants
    /// arrivent à l'heure. L'écran revient vite sous le retard maximal, sans saut.
    #[test]
    fn the_screen_catches_up_after_a_reset_on_late_snapshots() {
        let mut clock = ServerClock::default();
        for tick in 0..60 {
            clock.advance(1.0);
            clock.observe(f64::from(tick));
        }
        // Gel de 14 ticks : trois instantanés d'avant le gel arrivent seulement maintenant, et le serveur
        // y a perdu 4 ticks.
        clock.advance(14.0);
        for tick in 60..63 {
            clock.observe(f64::from(tick));
        }
        let mut late = Vec::new();
        for tick in 70..100 {
            let before = clock.render().unwrap();
            clock.advance(1.0);
            clock.observe(f64::from(tick));
            let step = clock.render().unwrap() - before;
            assert!((0.0..=1.6).contains(&step), "saut de {step} ticks");
            late.push(f64::from(tick) - clock.render().unwrap());
        }
        assert!(late[0] > 7.0, "scène sans retard : {late:?}");
        assert!(late[20..].iter().all(|l| *l <= 5.1), "{late:?}");
    }

    /// Le serveur se fige 350 ms puis reprend où il en était.
    #[test]
    fn the_screen_waits_for_a_server_that_froze() {
        let mut clock = ServerClock::default();
        let mut tick = 100.0;
        clock.observe(tick);
        let mut play = |clock: &mut ServerClock, ticks: u32| {
            for _ in 0..ticks {
                for _ in 0..3 {
                    clock.advance(1.0 / 3.0);
                }
                tick += 1.0;
                clock.observe(tick);
            }
            clock.render().unwrap() - tick
        };
        assert!(play(&mut clock, 60) < -1.0);
        clock.advance(7.0);
        assert!(play(&mut clock, 1) > 2.0);
        let ahead = play(&mut clock, 20);
        assert!(ahead < 0.0, "écran en avance de {ahead} ticks après 1 s");
    }

    #[test]
    fn samples_between_ticks() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(10.0, Transform::from_xy(0.0, 0.0));
        buffer.push(11.0, Transform::from_xy(1.0, 0.0));
        buffer.push(10.5, Transform::from_xy(9.0, 9.0)); // en retard : ignoré
        let mid = buffer.sample(10.25).unwrap();
        assert!((mid.translation.x - 0.25).abs() < 1e-5);
        assert_eq!(buffer.sample(5.0).unwrap().translation.x, 0.0);
        assert_eq!(buffer.sample(50.0).unwrap().translation.x, 1.0);
        assert_eq!(buffer.len(), 2);
    }

    #[test]
    fn a_late_server_does_not_make_messages_look_old() {
        let mut clock = ServerClock::default();
        for tick in 0..60 {
            clock.advance(1.0);
            clock.observe(f64::from(tick));
        }
        // Le serveur perd trois ticks d'un coup, puis reprend son rythme.
        clock.advance(3.0);
        for tick in 60..70 {
            clock.advance(1.0);
            clock.observe(f64::from(tick));
        }
        let ahead = clock.now().unwrap() - 69.0;
        assert!(ahead > 1.0, "l'horloge se recale en douceur : {ahead}");
        assert!(clock.age_of(69.0) < 1e-6, "{}", clock.age_of(69.0));
        assert!((clock.age_of(67.0) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn long_gap_means_the_entity_was_still() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(10.0, Transform::from_xy(0.0, 0.0));
        // Instantané du tick 29 reçu sans l'entité : immobile jusqu'au tick 29.
        buffer.push_after(30.0, Transform::from_xy(1.0, 0.0), Some(29.0), Some(27.0));
        assert_eq!(buffer.sample(20.0).unwrap().translation.x, 0.0);
        assert!((buffer.sample(29.5).unwrap().translation.x - 0.5).abs() < 1e-5);
    }

    #[test]
    fn an_entity_sent_less_often_keeps_moving() {
        let mut buffer = InterpolationBuffer::default();
        // 1 m par tick, envoyée un tick sur cinq faute de budget ; l'écran a 3 ticks de retard.
        let mut last = 0.0;
        for tick in 1..=100u32 {
            let shown = f64::from(tick) - 3.0;
            if tick % 5 == 0 {
                let pose = Transform::from_xy(tick as f32, 0.0);
                buffer.push_after(
                    f64::from(tick),
                    pose,
                    Some(f64::from(tick) - 1.0),
                    Some(shown),
                );
            }
            if tick > 40 {
                let x = buffer.sample(shown).unwrap().translation.x;
                assert!((x - last - 1.0).abs() < 0.05 || tick == 41, "{last} → {x}");
                last = x;
            }
        }
        // Arrêtée (le serveur répète sa position), puis repartie : pas de glissade entre-temps.
        buffer.push_after(
            101.0,
            Transform::from_xy(100.0, 0.0),
            Some(100.0),
            Some(98.0),
        );
        buffer.push_after(
            110.0,
            Transform::from_xy(101.0, 0.0),
            Some(109.0),
            Some(107.0),
        );
        assert!((buffer.sample(109.0).unwrap().translation.x - 100.0).abs() < 1e-3);
    }

    #[test]
    fn lost_packets_keep_the_speed() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(10.0, Transform::from_xy(0.0, 0.0));
        // Ticks 11 à 14 perdus : le dernier instantané vu est celui du tick 10.
        buffer.push_after(15.0, Transform::from_xy(5.0, 0.0), Some(10.0), Some(8.0));
        assert!((buffer.sample(12.5).unwrap().translation.x - 2.5).abs() < 1e-5);
    }

    #[test]
    fn restart_after_stop_has_no_jump() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(14.0, Transform::from_xy(0.0, 0.0));
        // L'écran montre le tick 15.5 (immobile en 0) quand arrive le tick 17.
        buffer.push_after(17.0, Transform::from_xy(1.5, 0.0), Some(16.0), Some(15.5));
        assert_eq!(buffer.sample(15.5).unwrap().translation.x, 0.0);
        assert!((buffer.sample(16.25).unwrap().translation.x - 0.75).abs() < 1e-5);
    }

    #[test]
    fn clock_snaps_then_smooths() {
        let mut clock = ServerClock::default();
        assert!(clock.now().is_none());
        clock.observe(100.0);
        clock.advance(1.0);
        clock.observe(101.5);
        assert_eq!(clock.now().unwrap(), 101.0, "aucun saut");
        clock.advance(1.0);
        let now = clock.now().unwrap();
        assert!(now > 102.0 && now < 102.5, "{now}");
        clock.observe(500.0);
        assert_eq!(clock.now().unwrap(), 500.0);
    }

    /// Générateur pseudo-aléatoire reproductible, entre 0 et 1.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (self.0 >> 40) as f64 / (1u64 << 24) as f64
        }
    }

    /// Ce que voit un joueur d'un marcheur qui tourne en carré, à 60 images par seconde.
    #[derive(Debug)]
    struct Watch {
        /// Vitesse apparente la plus forte et la plus faible, vitesse réelle = 1.
        fastest: f64,
        slowest: f64,
        /// Plus grand écart avec la vraie position au même tick (m).
        error: f32,
        /// Retard d'affichage à la fin (ticks).
        delay: f64,
    }

    /// Marcheur à 0,2 m par tick (4 m/s) qui prend un virage à angle droit toutes les 2 s.
    fn walker(tick: f64) -> glam::Vec2 {
        let side = tick.rem_euclid(160.0) / 40.0;
        let along = (side.fract() * 8.0) as f32;
        match side as u32 {
            0 => glam::Vec2::new(along, 0.0),
            1 => glam::Vec2::new(8.0, along),
            2 => glam::Vec2::new(8.0 - along, 8.0),
            _ => glam::Vec2::new(0.0, 8.0 - along),
        }
    }

    fn watch(seed: u64, jitter: f64, loss: f64, mut clock: ServerClock, reach: f64) -> Watch {
        let mut rng = Rng(seed);
        let mut arrivals: Vec<(f64, f64)> = (0..1200)
            .map(f64::from)
            .filter_map(|tick| {
                let late = 1.0 + jitter * (rng.next() * 2.0 - 1.0);
                (rng.next() >= loss).then_some((tick + late, tick))
            })
            .collect();
        arrivals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut arrivals = arrivals.into_iter().peekable();
        let mut buffer = InterpolationBuffer::with_reach(reach);
        let mut seen = Watch {
            fastest: 0.0,
            slowest: f64::INFINITY,
            error: 0.0,
            delay: 0.0,
        };
        let (frame, mut last, mut last_tick) = (0.32, None::<glam::Vec2>, 0.0);
        for i in 0..3600 {
            let time = f64::from(i) * frame;
            while let Some((_, tick)) = arrivals.next_if(|a| a.0 <= time) {
                if clock.now().is_some() && tick <= last_tick {
                    continue;
                }
                let shown = clock.render();
                clock.observe(tick);
                let at = Transform {
                    translation: walker(tick),
                    ..Transform::IDENTITY
                };
                buffer.push_after(tick, at, (last_tick > 0.0).then_some(last_tick), shown);
                last_tick = tick;
            }
            clock.advance(frame);
            let Some(shown) = clock.render().and_then(|t| buffer.sample(t)) else {
                continue;
            };
            // Les 3 premières secondes servent à mesurer la connexion.
            if let Some(last) = last.replace(shown.translation)
                && i > 190
            {
                let speed = f64::from(shown.translation.distance(last)) / (0.2 * frame);
                seen.fastest = seen.fastest.max(speed);
                seen.slowest = seen.slowest.min(speed);
                let truth = walker(clock.render().unwrap_or_default());
                seen.error = seen.error.max(shown.translation.distance(truth));
            }
        }
        seen.delay = clock.delay();
        seen
    }

    #[test]
    fn bad_connection_stays_smooth() {
        // 50 ms de variation (1 tick) et 5 % de pertes, sur 40 tirages d'une minute.
        for seed in 1..=40 {
            let seen = watch(seed, 1.0, 0.05, ServerClock::default(), 5.0);
            // Un angle droit coupé en diagonale va à 0,7 de la vitesse du marcheur.
            assert!(
                seen.fastest < 1.6 && seen.slowest > 0.5 && seen.error < 0.5,
                "tirage {seed} : {seen:?}"
            );
            assert!(seen.delay > 2.5 && seen.delay <= 4.05, "{seen:?}");
        }
        // Sans la phase 140 : retard fixe et arrêt net à chaque trou.
        let old = watch(1, 1.0, 0.05, ServerClock::with_delay(2.0, 2.0), 0.0);
        assert!(old.fastest > 1.9 && old.slowest < 0.01, "{old:?}");
    }

    #[test]
    fn good_connection_keeps_the_short_delay() {
        let seen = watch(1, 0.05, 0.0, ServerClock::default(), 5.0);
        assert!((seen.delay - 2.0).abs() < 1e-6, "{seen:?}");
        assert!(seen.fastest < 1.05 && seen.error < 0.1, "{seen:?}");
    }

    #[test]
    fn lost_news_extend_the_motion_then_stop() {
        let mut buffer = InterpolationBuffer::default();
        for tick in 0..=10 {
            buffer.push(f64::from(tick), Transform::from_xy(tick as f32, 0.0));
        }
        let x = |b: &InterpolationBuffer, t: f64| b.sample(t).unwrap().translation.x;
        assert!((x(&buffer, 11.5) - 11.5).abs() < 1e-4, "pleine vitesse");
        assert!(buffer.is_extended(11.5) && !buffer.is_extended(9.5));
        // Puis ralentit et s'arrête : 2 ticks pleins et 3 en freinage.
        assert!((x(&buffer, 15.0) - 13.5).abs() < 1e-4);
        assert_eq!(x(&buffer, 15.0), x(&buffer, 60.0));
        // L'entité s'était arrêtée au tick 11 : elle y revient sans saut.
        buffer.push_after(13.0, Transform::from_xy(11.0, 0.0), Some(12.0), Some(12.0));
        assert!((x(&buffer, 12.0) - 12.0).abs() < 1e-4, "aucun saut");
        assert!(x(&buffer, 14.0) < 12.0);
        buffer.push_after(14.0, Transform::from_xy(11.0, 0.0), Some(13.0), Some(12.5));
        buffer.push_after(18.0, Transform::from_xy(11.0, 0.0), Some(17.0), Some(16.0));
        assert!((x(&buffer, 18.0) - 11.0).abs() < 1e-4);
    }

    #[test]
    fn a_moved_object_is_not_extended() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(1.0, Transform::from_xy(0.0, 0.0));
        buffer.push(2.0, Transform::from_xy(0.0, 0.0));
        buffer.push(3.0, Transform::from_xy(5.0, 0.0));
        assert_eq!(buffer.sample(4.0).unwrap().translation.x, 5.0);
        // Téléportée pendant un trou : replacée d'un coup, sans glisser à travers la carte.
        buffer.push_after(4.0, Transform::from_xy(500.0, 0.0), Some(3.0), Some(4.5));
        assert_eq!(buffer.sample(4.5).unwrap().translation.x, 500.0);
    }

    #[test]
    fn settings_are_checked() {
        assert!(SmoothingSettings::default().check().is_ok());
        let wrong = SmoothingSettings {
            max_delay_ms: 50.0,
            ..SmoothingSettings::default()
        };
        assert!(wrong.check().unwrap_err().contains("min_delay_ms"));
        assert!(SmoothingSettings::fixed(f32::NAN).check().is_err());
    }
}
