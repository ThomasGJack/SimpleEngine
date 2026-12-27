//! Phase 137 : passages entre étages. Composants [`NavLink`] (échelle, saut), [`NavDoor`]
//! (porte qui s'ouvre devant les PNJ, ou mur quand elle est verrouillée) et [`NavElevator`]
//! (cabine, arrêts, file d'attente), solides du décor ([`NavSurface`] et colliders fixes),
//! et leurs systèmes à pas fixe.
//!
//! L'état (cabine, portes, PNJ en train de grimper) vit dans les composants : une scène
//! sauvegardée au milieu d'un trajet d'ascenseur reprend au même endroit.

use glam::{Quat, Vec2, Vec3};
use se_command::EntityId;
use se_ecs::prelude::{Component, World};
use se_ecs::{GestureKind, Transform3d};
use se_physics::{BodyKind, Climbable, Collider3d, Physics3d, RigidBody3d, WALL_SPEED};
use serde::{Deserialize, Serialize};

use crate::agent::{NavAgent, NavObstacle};
use crate::levels::NavSolid;

/// Vitesse de marche de référence : convertit une durée en mètres de marche (coût d'A*).
pub(crate) const WALK_SPEED: f32 = 1.4;
/// Pesanteur des sauts (m/s²).
const GRAVITY: f32 = 9.81;
/// Accélération d'une cabine (m/s²), confortable pour des passagers debout.
const CABIN_ACCELERATION: f32 = 1.0;
/// Course d'une porte coulissante, en demi-largeurs de battant.
const SLIDE_TRAVEL: f32 = 1.9;
/// Angle d'une porte battante ouverte (degrés).
const SWING_DEGREES: f32 = 90.0;
/// Pieds d'un nageur sous la surface (m), et sous la berge si l'on ne connaît pas l'eau.
const SWIM_DEPTH: f32 = 1.5;
const SWIM_BANK: f32 = 1.6;
/// Longueur d'une berge, où le corps entre dans l'eau (m).
const SHORE: f32 = 1.2;
/// Distance entre l'axe d'un grimpeur et la paroi (m).
const FOOTHOLD: f32 = 0.5;
/// Une paroi plus basse se franchit d'un pas (m).
const LOW_WALL: f32 = 0.45;
/// Écart entre deux voies d'une longue paroi (m), et nombre de voies par face.
const LANES: (f32, usize) = (4.0, 6);
/// Plafond de places d'une cabine.
pub const MAX_CABIN: u32 = 64;

/// Sorte de passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NavLinkKind {
    /// Échelle : montée verticale.
    #[default]
    Ladder,
    /// Saut (trajectoire balistique), vers le haut, le bas ou par-dessus un vide.
    Jump,
    /// Ascenseur (créé par [`NavElevator`]).
    Elevator,
    /// Paroi, corde, arbre ou grillage à escalader. Les objets `Climbable` en créent seuls.
    Climb,
    /// Eau à traverser à la nage, d'une berge à l'autre.
    Swim,
}

/// Passages permis à un agent (masque).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkMask(pub u8);

impl LinkMask {
    /// Tous les passages.
    pub const ALL: Self = Self(0b1_1111);
    /// Aucun passage : à pied seulement.
    pub const NONE: Self = Self(0);

    /// `true` si ce passage est permis.
    #[must_use]
    pub fn allows(self, kind: NavLinkKind) -> bool {
        self.0 & (1 << kind as u8) != 0
    }

    /// Le même masque sans ce passage.
    #[must_use]
    pub fn without(self, kind: NavLinkKind) -> Self {
        Self(self.0 & !(1 << kind as u8))
    }
}

/// Ce qu'un agent sait faire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavAbilities {
    /// Grimper aux échelles.
    pub ladders: bool,
    /// Sauter.
    pub jumps: bool,
    /// Prendre l'ascenseur.
    pub elevators: bool,
    /// Escalader les parois, les arbres, les cordes et les grillages.
    pub climbs: bool,
    /// Nager.
    pub swims: bool,
}

impl Default for NavAbilities {
    fn default() -> Self {
        Self {
            ladders: true,
            jumps: true,
            elevators: true,
            climbs: true,
            swims: true,
        }
    }
}

impl NavAbilities {
    /// Masque de passages.
    #[must_use]
    pub fn mask(self) -> LinkMask {
        let bit = |on: bool, kind: NavLinkKind| u8::from(on) << kind as u8;
        LinkMask(
            bit(self.ladders, NavLinkKind::Ladder)
                | bit(self.jumps, NavLinkKind::Jump)
                | bit(self.elevators, NavLinkKind::Elevator)
                | bit(self.climbs, NavLinkKind::Climb)
                | bit(self.swims, NavLinkKind::Swim),
        )
    }
}

/// Passage à sens unique entre deux points du navmesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavLinkDef {
    /// Entité qui porte le passage.
    pub key: u64,
    /// Sorte.
    pub kind: NavLinkKind,
    /// Départ.
    pub from: Vec3,
    /// Arrivée.
    pub to: Vec3,
    /// Coût en mètres de marche.
    pub cost: f32,
    /// Rayon maximal des agents (0 = sans limite).
    pub max_radius: f32,
    /// Vitesse le long du passage (m/s).
    pub speed: f32,
    /// Arrêts de départ et d'arrivée (ascenseur).
    pub stops: [u16; 2],
    /// Hauteur à franchir : haut de la paroi, ou pieds du nageur (m, monde).
    pub level: f32,
}

/// Échelle, saut, paroi ou nage. L'entité est au départ (pied, bord du vide, berge) ; `to` donne
/// l'arrivée dans le repère de l'entité (tourné avec son lacet).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavLink {
    /// `ladder`, `jump`, `climb` ou `swim`.
    pub kind: NavLinkKind,
    /// Arrivée, relative à l'entité (m).
    pub to: Vec3,
    /// Praticable dans les deux sens.
    pub bidirectional: bool,
    /// Vitesse sur une échelle, une paroi ou à la nage (m/s).
    pub speed: f32,
    /// Rayon maximal des agents (0 = sans limite).
    pub max_radius: f32,
    /// Paroi à franchir : hauteur au-dessus de l'entité, si elle dépasse les deux bouts (m).
    #[serde(skip_serializing_if = "is_zero")]
    pub over: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

impl Default for NavLink {
    fn default() -> Self {
        Self {
            kind: NavLinkKind::Ladder,
            to: Vec3::new(0.0, 3.0, -0.8),
            bidirectional: true,
            speed: 0.6,
            max_radius: 0.0,
            over: 0.0,
        }
    }
}

impl NavLink {
    /// Arrivée dans le monde.
    #[must_use]
    pub fn target(&self, transform: &Transform3d) -> Vec3 {
        transform.translation + yaw_quat(transform) * self.to
    }

    fn defs(
        &self,
        key: u64,
        transform: &Transform3d,
        water: Option<f32>,
        out: &mut Vec<NavLinkDef>,
    ) {
        let (a, b) = (transform.translation, self.target(transform));
        let high = a.y.max(b.y);
        let level = match self.kind {
            NavLinkKind::Climb => high.max(a.y + self.over),
            NavLinkKind::Swim => water.map_or(a.y.min(b.y) - SWIM_BANK, |w| w - SWIM_DEPTH),
            _ => high,
        };
        let mut push = |from: Vec3, to: Vec3| {
            let seconds = match self.kind {
                NavLinkKind::Jump => jump_flight(from, to).0 + 0.5,
                NavLinkKind::Swim => from.distance(to) / self.speed.max(0.05) + 1.0,
                _ => climb_length(from, to, level) / self.speed.max(0.05) + 1.0,
            };
            out.push(NavLinkDef {
                key,
                kind: self.kind,
                from,
                to,
                cost: seconds * WALK_SPEED,
                max_radius: self.max_radius,
                speed: self.speed.max(0.05),
                stops: [0, 0],
                level,
            });
        };
        push(a, b);
        if self.bidirectional {
            push(b, a);
        }
    }
}

fn yaw_quat(transform: &Transform3d) -> Quat {
    Quat::from_rotation_y(transform.rotation.y.to_radians())
}

fn flat(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

/// Saut balistique : durée du vol (s) et hauteur du sommet. L'élan dépasse de 25 cm le plus
/// haut des deux bords.
#[must_use]
pub fn jump_flight(from: Vec3, to: Vec3) -> (f32, f32) {
    let apex = from.y.max(to.y) + 0.25;
    let rise = (2.0 * (apex - from.y) / GRAVITY).sqrt();
    let fall = (2.0 * (apex - to.y) / GRAVITY).sqrt();
    (rise + fall, apex)
}

/// Position `t` secondes après le début d'un saut.
#[must_use]
pub fn jump_position(from: Vec3, to: Vec3, t: f32) -> Vec3 {
    let (duration, apex) = jump_flight(from, to);
    let t = t.clamp(0.0, duration);
    let rise = (2.0 * (apex - from.y) / GRAVITY).sqrt();
    let p = from.lerp(to, t / duration);
    let dt = t - rise;
    Vec3::new(p.x, apex - 0.5 * GRAVITY * dt * dt, p.z)
}

/// Longueur du trajet d'une échelle : montée, puis pas de côté en haut (ou l'inverse).
fn crossing_length(from: Vec3, to: Vec3) -> f32 {
    (to.y - from.y).abs() + flat(to).distance(flat(from))
}

/// Position après `distance` m sur une échelle : on grimpe du côté du bas, on enjambe en haut.
#[must_use]
pub fn ladder_position(from: Vec3, to: Vec3, distance: f32) -> Vec3 {
    let (climb, side) = ((to.y - from.y).abs(), flat(to).distance(flat(from)));
    let (first, second) = if to.y >= from.y {
        (climb, side)
    } else {
        (side, climb)
    };
    let corner = if to.y >= from.y {
        Vec3::new(from.x, to.y, from.z)
    } else {
        Vec3::new(to.x, from.y, to.z)
    };
    if distance < first {
        from.lerp(corner, distance / first.max(1e-6))
    } else {
        corner.lerp(to, ((distance - first) / second.max(1e-6)).min(1.0))
    }
}

/// Longueur d'une escalade qui passe par la hauteur `level`.
fn climb_length(from: Vec3, to: Vec3, level: f32) -> f32 {
    (level - from.y).max(0.0) + (level - to.y).max(0.0) + flat(to).distance(flat(from))
}

/// Position après `distance` m d'escalade : on monte jusqu'à `level`, on passe par-dessus, on
/// descend de l'autre côté. Second résultat : l'étape, 0 (montée), 1 (passage) ou 2 (descente).
#[must_use]
pub fn climb_position(from: Vec3, to: Vec3, level: f32, distance: f32) -> (Vec3, u8) {
    let level = level.max(from.y).max(to.y);
    let (up, side) = (level - from.y, flat(to).distance(flat(from)));
    if distance < up {
        return (from + Vec3::Y * distance, 0);
    }
    let (a, b) = (from.with_y(level), to.with_y(level));
    if distance < up + side {
        return (a.lerp(b, (distance - up) / side.max(1e-6)), 1);
    }
    let down = (distance - up - side).min(level - to.y);
    (b - Vec3::Y * down, 2)
}

/// Position après `distance` m de nage : le corps descend dans l'eau en quittant la berge et
/// remonte en touchant l'autre.
#[must_use]
pub fn swim_position(from: Vec3, to: Vec3, level: f32, distance: f32) -> Vec3 {
    let all = from.distance(to).max(1e-6);
    let t = (distance / all).clamp(0.0, 1.0);
    let bank = SHORE.min(all * 0.5);
    let wet = (t * all).min((1.0 - t) * all) / bank;
    let wet = wet.min(1.0);
    let wet = wet * wet * (3.0 - 2.0 * wet);
    let p = from.lerp(to, t);
    p.with_y(p.y + (level.min(p.y) - p.y) * wet)
}

/// Mouvement d'une porte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DoorMotion {
    /// Coulisse de côté (dans le mur).
    #[default]
    Slide,
    /// Tourne sur ses gonds (bord gauche), en s'éloignant de celui qui l'ouvre ; elle
    /// s'ouvre à la main (phase 127).
    Swing,
}

/// Porte : les PNJ l'ouvrent en arrivant et attendent qu'elle s'efface ; verrouillée, c'est
/// un mur (les chemins la contournent). L'entité est au centre de la porte fermée.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavDoor {
    /// Demi-tailles du battant : largeur, hauteur, épaisseur (m).
    pub half_extents: Vec3,
    /// Coulissante ou battante.
    pub motion: DoorMotion,
    /// Verrouillée : infranchissable.
    pub locked: bool,
    /// Durée d'ouverture (s).
    pub open_seconds: f32,
    /// Reste ouverte après le dernier passage (s).
    pub hold_seconds: f32,
    /// Demande d'ouverture (script, joueur, IA) ; remise à `false` par le moteur.
    pub request: bool,
    /// Tenue ouverte jusqu'à ce qu'on la referme (joueur, script, IA ; phase 141).
    pub latched: bool,
    /// Ouverture, 0 (fermée) à 1 (écrit par le moteur).
    pub open: f32,
    /// Temps restant avant de se refermer (écrit par le moteur).
    pub hold: f32,
    /// Position fermée `[x, y, z, lacet]` (écrit par le moteur).
    pub rest: Option<[f32; 4]>,
    /// Côté d'où elle a été ouverte : 1 (côté +Z de la porte) ou −1 ; le battant part de
    /// l'autre côté (écrit par le moteur).
    pub side: f32,
    /// Depuis combien de temps un PNJ tient la poignée d'une porte battante fermée (s, écrit
    /// par le moteur).
    pub grip: f32,
}

impl Default for NavDoor {
    fn default() -> Self {
        Self {
            half_extents: Vec3::new(0.5, 1.05, 0.04),
            motion: DoorMotion::Slide,
            locked: false,
            open_seconds: 0.6,
            hold_seconds: 1.5,
            request: false,
            latched: false,
            open: 0.0,
            hold: 0.0,
            rest: None,
            side: 1.0,
            grip: 0.0,
        }
    }
}

/// Temps de prise de la poignée avant qu'une porte battante ne parte (s).
const GRIP_SECONDS: f32 = 0.2;
/// Hauteur d'une poignée au-dessus du bas de la porte (m).
const HANDLE_HEIGHT: f32 = 1.05;

impl NavDoor {
    /// Poignée du côté `side` (signe de Z), dans le repère du battant : point à toucher et
    /// direction sortante. Une porte coulissante se pousse par son bord d'attaque.
    #[must_use]
    pub fn handle(&self, side: f32) -> (Vec3, Vec3) {
        let side = if side < 0.0 { -1.0 } else { 1.0 };
        let edge = match self.motion {
            DoorMotion::Slide => -0.8,
            DoorMotion::Swing => 0.84,
        };
        let h = self.half_extents;
        (
            Vec3::new(h.x * edge, (HANDLE_HEIGHT - h.y).min(h.y), h.z * side),
            Vec3::Z * side,
        )
    }

    /// Position fermée `[x, y, z, lacet]` : celle notée par le moteur, sinon `t`.
    #[must_use]
    pub fn rest_of(&self, t: &Transform3d) -> [f32; 4] {
        self.rest.unwrap_or([
            t.translation.x,
            t.translation.y,
            t.translation.z,
            t.rotation.y,
        ])
    }

    fn solid(&self, t: &Transform3d) -> NavSolid {
        let r = self.rest_of(t);
        NavSolid {
            center: Vec3::new(r[0], r[1], r[2]),
            half: self.half_extents,
            rotation: Quat::from_rotation_y(r[3].to_radians()),
        }
    }

    /// Demande d'ouvrir ou de fermer (phase 141) : la porte reste comme on la laisse. Un PNJ
    /// dans l'embrasure la garde ouverte tant qu'il passe.
    pub fn set_open(&mut self, open: bool) {
        self.latched = open;
        self.request = false;
        if !open {
            self.hold = 0.0;
        }
    }

    /// Sens d'ouverture d'une porte battante.
    fn swing(&self) -> f32 {
        if self.side < 0.0 { -1.0 } else { 1.0 }
    }

    /// Place le battant pour une ouverture de 0 (fermée) à 1, depuis sa position fermée.
    pub fn place(&self, transform: &mut Transform3d, rest: [f32; 4], open: f32) {
        let center = Vec3::new(rest[0], rest[1], rest[2]);
        if open <= 0.0 {
            transform.translation = center;
            transform.rotation.y = rest[3];
            return;
        }
        let yaw = Quat::from_rotation_y(rest[3].to_radians());
        match self.motion {
            DoorMotion::Slide => {
                transform.translation =
                    center + yaw * Vec3::X * (self.half_extents.x * SLIDE_TRAVEL * open);
            }
            DoorMotion::Swing => {
                let angle = SWING_DEGREES * open * self.swing();
                let arm = Vec3::X * self.half_extents.x;
                let turned = Quat::from_rotation_y((rest[3] + angle).to_radians());
                transform.translation = center - yaw * arm + turned * arm;
                transform.rotation.y = rest[3] + angle;
            }
        }
    }

    /// Ouverture (0 à 1) lue sur la position du battant : l'inverse de [`NavDoor::place`].
    #[must_use]
    pub fn openness(&self, transform: &Transform3d, rest: [f32; 4]) -> f32 {
        let open = match self.motion {
            DoorMotion::Slide => {
                let moved = transform.translation - Vec3::new(rest[0], rest[1], rest[2]);
                moved.length() / (self.half_extents.x * SLIDE_TRAVEL).max(1e-3)
            }
            DoorMotion::Swing => {
                let turned = (transform.rotation.y - rest[3] + 180.0).rem_euclid(360.0) - 180.0;
                turned * self.swing() / SWING_DEGREES
            }
        };
        open.clamp(0.0, 1.0)
    }

    /// Avance l'ouverture d'un pas ; renvoie `true` si le battant a bougé.
    pub(crate) fn step(&mut self, transform: &mut Transform3d, wanted: bool, dt: f32) -> bool {
        let rest = self.rest_of(transform);
        let mut wanted = wanted && !self.locked;
        if self.motion == DoorMotion::Swing && self.open == 0.0 && wanted {
            self.grip += dt;
            wanted = self.grip >= GRIP_SECONDS;
        } else {
            self.grip = 0.0;
        }
        let wanted = wanted || ((self.request || self.latched) && !self.locked);
        self.request = false;
        self.hold = if wanted {
            self.hold_seconds
        } else {
            (self.hold - dt).max(0.0)
        };
        let target = if self.hold > 0.0 && !self.locked {
            1.0
        } else {
            0.0
        };
        if self.open == target {
            return false;
        }
        let step = dt / self.open_seconds.max(0.01);
        self.open = if target > self.open {
            (self.open + step).min(1.0)
        } else {
            (self.open - step).max(0.0)
        };
        self.rest = Some(rest);
        self.place(transform, rest, self.open);
        true
    }
}

/// Phase d'une cabine d'ascenseur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ElevatorPhase {
    /// Portes ouvertes à l'arrêt `stop`.
    #[default]
    Open,
    /// Les portes se ferment.
    Closing,
    /// En mouvement vers `target`.
    Moving,
    /// Les portes s'ouvrent.
    Opening,
}

/// Ascenseur : l'entité est la cabine, déplacée d'arrêt en arrêt. Les PNJ attendent devant
/// (côté avant, −Z), montent par ordre d'arrivée et descendent à leur étage.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavElevator {
    /// Hauteur du sol à chaque arrêt (m, monde), de bas en haut.
    pub stops: Vec<f32>,
    /// Demi-largeur et demi-profondeur de la cabine (m).
    pub half_extents: Vec2,
    /// Écart entre l'origine de l'entité et le plancher de la cabine (m).
    pub floor_offset: f32,
    /// Vitesse maximale (m/s).
    pub speed: f32,
    /// Places (1 à 64).
    pub capacity: u32,
    /// Durée d'ouverture ou de fermeture des portes (s).
    pub door_seconds: f32,
    /// Attente portes ouvertes après la dernière montée (s).
    pub dwell_seconds: f32,
    /// Dernier arrêt desservi (écrit par le moteur).
    pub stop: u32,
    /// Prochain arrêt (écrit par le moteur).
    pub target: Option<u32>,
    /// Phase (écrit par le moteur).
    pub phase: ElevatorPhase,
    /// Chronomètre de la phase (écrit par le moteur).
    pub timer: f32,
    /// Vitesse courante (écrit par le moteur).
    pub velocity: f32,
    /// Sens de la dernière course (écrit par le moteur).
    pub going_up: bool,
    /// Passagers transportés depuis la création (écrit par le moteur).
    pub carried: u32,
}

impl Default for NavElevator {
    fn default() -> Self {
        Self {
            stops: vec![0.0, 3.0],
            half_extents: Vec2::new(1.0, 1.0),
            floor_offset: 0.0,
            speed: 1.6,
            capacity: 8,
            door_seconds: 0.8,
            dwell_seconds: 1.5,
            stop: 0,
            target: None,
            phase: ElevatorPhase::Open,
            timer: 0.0,
            velocity: 0.0,
            going_up: true,
            carried: 0,
        }
    }
}

impl NavElevator {
    /// Point d'attente devant la porte, à l'arrêt `stop`.
    #[must_use]
    pub fn landing(&self, transform: &Transform3d, stop: usize) -> Vec3 {
        let front = yaw_quat(transform) * Vec3::NEG_Z * (self.half_extents.y + 0.7);
        let y = self.stops.get(stop).copied().unwrap_or(0.0);
        Vec3::new(transform.translation.x, y, transform.translation.z) + front
    }

    /// Place `slot` dans la cabine (plan XZ, monde).
    #[must_use]
    pub fn place(&self, transform: &Transform3d, slot: u32) -> Vec2 {
        let columns = (self.capacity.clamp(1, MAX_CABIN) as f32).sqrt().ceil() as u32;
        let rows = self.capacity.clamp(1, MAX_CABIN).div_ceil(columns);
        let at = |i: u32, n: u32| (i as f32 + 0.5) / n as f32 * 2.0 - 1.0;
        let local = Vec3::new(
            at(slot % columns, columns) * self.half_extents.x * 0.8,
            0.0,
            // Le fond se remplit d'abord.
            -at(slot / columns, rows) * self.half_extents.y * 0.8,
        );
        flat(transform.translation + yaw_quat(transform) * local)
    }

    fn defs(&self, key: u64, transform: &Transform3d, out: &mut Vec<NavLinkDef>) {
        let speed = self.speed.max(0.1);
        for a in 0..self.stops.len() {
            for b in 0..self.stops.len() {
                if a == b {
                    continue;
                }
                let ride = (self.stops[a] - self.stops[b]).abs() / speed;
                out.push(NavLinkDef {
                    key,
                    kind: NavLinkKind::Elevator,
                    from: self.landing(transform, a),
                    to: self.landing(transform, b),
                    // Attente moyenne : la cabine est à mi-course, portes à rouvrir.
                    cost: (self.cycle_seconds() * 0.25 + ride + 2.0) * WALK_SPEED,
                    max_radius: self.half_extents.min_element(),
                    speed,
                    stops: [a as u16, b as u16],
                    level: 0.0,
                });
            }
        }
    }

    /// Durée d'un aller-retour complet avec une montée et une descente (s).
    #[must_use]
    pub fn cycle_seconds(&self) -> f32 {
        let height = match (self.stops.first(), self.stops.last()) {
            (Some(a), Some(b)) => (b - a).abs(),
            _ => 0.0,
        };
        let speed = self.speed.max(0.1);
        2.0 * (height / speed
            + speed / CABIN_ACCELERATION
            + 2.0 * self.door_seconds
            + self.dwell_seconds)
    }

    /// Prochain arrêt à desservir : on continue dans le même sens tant qu'il reste une
    /// demande devant, puis on repart dans l'autre.
    fn choose(&self, wanted: u128, position: f32) -> Option<u32> {
        let ahead = |up: bool| {
            (0..self.stops.len().min(128))
                .filter(|s| wanted & (1 << s) != 0)
                .filter(|s| {
                    let d = self.stops[*s] - position;
                    if up { d > 0.01 } else { d < -0.01 }
                })
                .min_by(|a, b| {
                    (self.stops[*a] - position)
                        .abs()
                        .total_cmp(&(self.stops[*b] - position).abs())
                })
                .map(|s| s as u32)
        };
        ahead(self.going_up).or_else(|| ahead(!self.going_up))
    }

    /// Un pas de l'ascenseur. `wanted` : arrêts demandés (passagers et attente) ; `busy` : des
    /// PNJ montent ou descendent.
    pub(crate) fn step(&mut self, transform: &mut Transform3d, wanted: u128, busy: bool, dt: f32) {
        if self.stops.is_empty() {
            return;
        }
        let last = self.stops.len() as u32 - 1;
        self.stop = self.stop.min(last);
        let y = transform.translation.y + self.floor_offset;
        self.timer += dt;
        match self.phase {
            ElevatorPhase::Open => {
                transform.translation.y = self.stops[self.stop as usize] - self.floor_offset;
                if busy {
                    self.timer = 0.0;
                } else if self.timer >= self.dwell_seconds
                    && let Some(target) = self.choose(wanted & !(1 << self.stop.min(127)), y)
                {
                    self.target = Some(target);
                    self.phase = ElevatorPhase::Closing;
                    self.timer = 0.0;
                }
            }
            ElevatorPhase::Closing => {
                if self.timer >= self.door_seconds {
                    self.phase = ElevatorPhase::Moving;
                    self.velocity = 0.0;
                }
            }
            ElevatorPhase::Moving => {
                let current = self.target.unwrap_or(self.stop).min(last);
                self.going_up = self.stops[current as usize] > y;
                // Un arrêt demandé en chemin est desservi si la cabine peut encore freiner.
                let target = self
                    .choose(wanted, y)
                    .filter(|t| {
                        let d = self.stops[*t as usize] - y;
                        (d > 0.0) == self.going_up
                            && d.abs() >= self.velocity * self.velocity / (2.0 * CABIN_ACCELERATION)
                            && d.abs() < (self.stops[current as usize] - y).abs()
                    })
                    .unwrap_or(current);
                self.target = Some(target);
                let left = self.stops[target as usize] - y;
                let brake = (2.0 * CABIN_ACCELERATION * left.abs()).sqrt();
                self.velocity = (self.velocity + CABIN_ACCELERATION * dt)
                    .min(self.speed.max(0.1))
                    .min(brake.max(0.05));
                let step = self.velocity * dt;
                if left.abs() <= step + 1e-3 {
                    transform.translation.y = self.stops[target as usize] - self.floor_offset;
                    self.stop = target;
                    self.target = None;
                    self.velocity = 0.0;
                    self.phase = ElevatorPhase::Opening;
                    self.timer = 0.0;
                } else {
                    transform.translation.y += step * left.signum();
                }
            }
            ElevatorPhase::Opening => {
                if self.timer >= self.door_seconds {
                    self.phase = ElevatorPhase::Open;
                    self.timer = 0.0;
                }
            }
        }
    }
}

/// Surface marchable et solide pour la navigation seule (dalle, marche, rampe, mur), sans
/// physique : boîte centrée sur l'entité, tournée et mise à l'échelle par son `Transform3d`.
/// Les boîtes `Collider3d` fixes jouent déjà ce rôle.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavSurface {
    /// Demi-tailles (m).
    pub half_extents: Vec3,
}

/// Étape de la traversée d'un passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CrossPhase {
    /// Grimpe ou saute.
    #[default]
    Cross,
    /// Attend l'ascenseur.
    Queue,
    /// S'avance jusqu'au départ du passage (pied de l'échelle, porte de la cabine).
    Board,
    /// Entre dans la cabine : jusqu'à sa place.
    Enter,
    /// Dans la cabine.
    Ride,
    /// Sort de la cabine.
    Leave,
}

/// Traversée en cours d'un passage (écrit par le moteur).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NavCrossing {
    /// Sorte de passage.
    pub kind: NavLinkKind,
    /// Entité du passage.
    pub link: u64,
    /// Départ.
    pub from: Vec3,
    /// Arrivée.
    pub to: Vec3,
    /// Arrêts (ascenseur).
    pub stops: [u16; 2],
    /// Vitesse (m/s).
    pub speed: f32,
    /// Temps depuis le début de l'étape (s).
    pub elapsed: f32,
    /// Étape.
    pub phase: CrossPhase,
    /// Place dans la cabine.
    pub slot: u32,
    /// Hauteur à franchir ([`NavLinkDef::level`]).
    #[serde(default)]
    pub level: f32,
}

impl NavCrossing {
    pub(crate) fn begin(link: &NavLinkDef) -> Self {
        Self {
            kind: link.kind,
            link: link.key,
            from: link.from,
            to: link.to,
            stops: link.stops,
            speed: link.speed,
            elapsed: 0.0,
            phase: if link.kind == NavLinkKind::Elevator {
                CrossPhase::Queue
            } else {
                CrossPhase::Board
            },
            slot: 0,
            level: link.level,
        }
    }

    /// Ce que montre le corps, et vers où il se tourne (nul : comme il avance).
    pub(crate) fn gesture(&self) -> (GestureKind, Vec3) {
        if self.phase != CrossPhase::Cross {
            return (GestureKind::None, Vec3::ZERO);
        }
        let across = (self.to - self.from).with_y(0.0).normalize_or_zero();
        let distance = self.elapsed * self.speed;
        match self.kind {
            NavLinkKind::Swim => {
                let end = distance.min(self.from.distance(self.to) - distance);
                if end < SHORE * 0.6 {
                    (GestureKind::None, across)
                } else {
                    (GestureKind::Crawl, across)
                }
            }
            NavLinkKind::Climb | NavLinkKind::Ladder => {
                let level = self.level.max(self.from.y).max(self.to.y);
                let hold = if self.kind == NavLinkKind::Climb {
                    GestureKind::ClimbWall
                } else {
                    GestureKind::ClimbLadder
                };
                match climb_position(self.from, self.to, level, distance).1 {
                    0 => (hold, across),
                    1 => (GestureKind::None, across),
                    _ => (hold, -across),
                }
            }
            _ => (GestureKind::None, Vec3::ZERO),
        }
    }

    /// Échelle ou saut : avance de `dt` ; position et fin.
    pub(crate) fn advance(&mut self, dt: f32) -> (Vec3, bool) {
        self.elapsed += dt;
        if self.kind == NavLinkKind::Jump {
            let (duration, _) = jump_flight(self.from, self.to);
            (
                jump_position(self.from, self.to, self.elapsed),
                self.elapsed >= duration,
            )
        } else if self.kind == NavLinkKind::Swim {
            let distance = self.elapsed * self.speed;
            (
                swim_position(self.from, self.to, self.level, distance),
                distance >= self.from.distance(self.to),
            )
        } else if self.kind == NavLinkKind::Climb {
            let distance = self.elapsed * self.speed;
            (
                climb_position(self.from, self.to, self.level, distance).0,
                distance >= climb_length(self.from, self.to, self.level),
            )
        } else {
            let distance = self.elapsed * self.speed;
            (
                ladder_position(self.from, self.to, distance),
                distance >= crossing_length(self.from, self.to),
            )
        }
    }
}

/// Solides du monde pour la navigation : entités [`NavSurface`], boîtes, sphères et capsules
/// `Collider3d` fixes, portes verrouillées. Une entité qui a déjà un `NavObstacle`, une
/// cabine d'ascenseur ou un PNJ n'en fait pas partie.
pub fn collect_solids(world: &mut World) -> Vec<(u64, NavSolid)> {
    type Parts<'a> = (
        &'a EntityId,
        &'a Transform3d,
        Option<&'a NavSurface>,
        Option<&'a Collider3d>,
        Option<&'a RigidBody3d>,
        Option<&'a NavDoor>,
    );
    type Others = (
        se_ecs::query::Without<NavObstacle>,
        se_ecs::query::Without<NavElevator>,
        se_ecs::query::Without<NavAgent>,
        se_ecs::query::Or<(
            se_ecs::query::With<NavSurface>,
            se_ecs::query::With<Collider3d>,
            se_ecs::query::With<NavDoor>,
        )>,
    );
    let mut query = world.query_filtered::<Parts<'_>, Others>();
    let mut out: Vec<(u64, NavSolid)> = Vec::new();
    for (id, t, surface, collider, body, door) in query.iter(world) {
        if let Some(door) = door {
            if door.locked {
                out.push((id.0, door.solid(t)));
            }
            continue;
        }
        // Un collider peut être décalé de l'origine de son entité (phase 114).
        let (half, offset) = if let Some(s) = surface {
            (s.half_extents, Vec3::ZERO)
        } else if let Some(c) = collider
            && !c.sensor
            && body.is_none_or(|b| b.kind == BodyKind::Fixed)
        {
            let (low, high) = c.shape.bounds();
            ((high - low) * 0.5, c.offset + (low + high) * 0.5)
        } else {
            continue;
        };
        out.push((
            id.0,
            NavSolid {
                center: t.translation + t.quat() * (offset * t.scale),
                half: half * t.scale.abs(),
                rotation: t.quat(),
            },
        ));
    }
    out.sort_by_key(|(k, _)| *k);
    out
}

/// Voies d'un objet `Climbable` posé droit : jusqu'au dessus s'il est assez profond pour s'y
/// tenir, sinon par-dessus (grillage, mur mince).
fn climbs(key: u64, t: &Transform3d, solid: &Collider3d, out: &mut Vec<NavLinkDef>) {
    let (low, high) = solid.shape.bounds();
    let half = (high - low) * 0.5 * t.scale.abs();
    let center = t.translation + t.quat() * ((solid.offset + (low + high) * 0.5) * t.scale);
    let upright = (t.quat() * Vec3::Y).y > 0.99;
    if !upright || half.y * 2.0 < LOW_WALL {
        return;
    }
    let mut one = |from: Vec3, to: Vec3, level: f32| {
        out.push(NavLinkDef {
            key,
            kind: NavLinkKind::Climb,
            from,
            to,
            cost: (climb_length(from, to, level) / WALL_SPEED + 1.0) * WALK_SPEED,
            max_radius: 0.0,
            speed: WALL_SPEED,
            stops: [0, 0],
            level,
        });
    };
    let (foot, top) = (center.y - half.y, center.y + half.y);
    for (out_of, along, deep, wide) in [
        (Vec3::X, Vec3::Z, half.x, half.z),
        (Vec3::Z, Vec3::X, half.z, half.x),
    ] {
        if wide < 0.3 {
            continue;
        }
        let (out_of, along) = (t.quat() * out_of, t.quat() * along);
        let lanes = ((2.0 * wide / LANES.0).ceil() as usize).clamp(1, LANES.1);
        for i in 0..lanes {
            let side = ((i as f32 + 0.5) / lanes as f32 * 2.0 - 1.0) * wide;
            let axis = (center + along * side).with_y(foot);
            let (a, b) = (
                axis + out_of * (deep + FOOTHOLD),
                axis - out_of * (deep + FOOTHOLD),
            );
            if deep > 2.0 * FOOTHOLD {
                for (from, way) in [(a, out_of), (b, -out_of)] {
                    let on = (axis + way * (deep - FOOTHOLD)).with_y(top);
                    one(from, on, top);
                    one(on, from, top);
                }
            } else {
                one(a, b, top);
                one(b, a, top);
            }
        }
    }
}

/// Passages du monde : échelles, sauts, nages, parois et trajets d'ascenseur, dans l'ordre des
/// entités.
pub fn collect_links(world: &mut World) -> Vec<NavLinkDef> {
    let mut found: Vec<(u64, Vec<NavLinkDef>)> = Vec::new();
    let mut links = world.query::<(&EntityId, &Transform3d, &NavLink)>();
    let physics = world.get_resource::<Physics3d>();
    for (id, t, link) in links.iter(world) {
        let mut defs = Vec::new();
        let water = physics
            .filter(|_| link.kind == NavLinkKind::Swim)
            .and_then(|p| {
                let middle = t.translation.lerp(link.target(t), 0.5);
                (0..=8).find_map(|i| p.water_at(middle - Vec3::Y * 0.25 * i as f32))
            })
            .map(|w| w.surface);
        link.defs(id.0, t, water, &mut defs);
        found.push((id.0, defs));
    }
    let mut walls = world.query::<(
        &EntityId,
        &Transform3d,
        &Collider3d,
        &Climbable,
        Option<&RigidBody3d>,
    )>();
    for (id, t, solid, climbable, body) in walls.iter(world) {
        if !climbable.everywhere || body.is_some_and(|b| b.kind != BodyKind::Fixed) {
            continue;
        }
        let mut defs = Vec::new();
        climbs(id.0, t, solid, &mut defs);
        found.push((id.0, defs));
    }
    let mut elevators = world.query::<(&EntityId, &Transform3d, &NavElevator)>();
    for (id, t, elevator) in elevators.iter(world) {
        let mut defs = Vec::new();
        elevator.defs(id.0, t, &mut defs);
        found.push((id.0, defs));
    }
    found.sort_by_key(|(k, _)| *k);
    found.into_iter().flat_map(|(_, defs)| defs).collect()
}

#[cfg(test)]
mod tests {
    use se_physics::ColliderShape3d;

    use super::*;

    #[test]
    fn jump_starts_and_lands_on_both_edges() {
        let (a, b) = (Vec3::new(0.0, 1.0, 0.0), Vec3::new(3.0, 0.2, 0.0));
        let (duration, apex) = jump_flight(a, b);
        assert!(jump_position(a, b, 0.0).distance(a) < 1e-4);
        assert!(jump_position(a, b, duration).distance(b) < 1e-3);
        let top = (0..=100)
            .map(|i| jump_position(a, b, duration * i as f32 / 100.0).y)
            .fold(f32::MIN, f32::max);
        assert!((top - apex).abs() < 0.01, "{top} / {apex}");
    }

    #[test]
    fn ladder_climbs_then_steps_over_and_back() {
        let (a, b) = (Vec3::ZERO, Vec3::new(0.0, 3.0, -1.0));
        assert_eq!(ladder_position(a, b, 1.5), Vec3::new(0.0, 1.5, 0.0));
        assert_eq!(ladder_position(a, b, 4.0), b);
        // Descente : on se retourne en haut, puis on descend.
        assert_eq!(ladder_position(b, a, 1.0), Vec3::new(0.0, 3.0, 0.0));
        assert_eq!(ladder_position(b, a, 4.0), a);
    }

    #[test]
    fn an_offset_collider_is_where_physics_puts_it() {
        let mut world = World::new();
        let collider = Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::ONE,
        });
        let mut at = Transform3d::from_xyz(5.0, 0.0, 0.0);
        at.rotation.y = 90.0;
        at.scale = Vec3::splat(2.0);
        world.spawn((
            EntityId(1),
            at,
            collider.at_offset(Vec3::new(1.0, 0.5, 0.0)),
        ));
        let solids = collect_solids(&mut world);
        // Un quart de tour autour de Y envoie X vers -Z.
        let expected = Vec3::new(5.0, 1.0, -2.0);
        assert!((solids[0].1.center - expected).length() < 1e-5);
    }

    #[test]
    fn elevator_serves_stops_in_order_and_brakes() {
        let mut lift = NavElevator {
            stops: vec![0.0, 3.0, 6.0, 9.0],
            ..NavElevator::default()
        };
        let mut t = Transform3d::IDENTITY;
        let mut served = Vec::new();
        let mut wanted: u128 = 0b1010;
        let mut fastest = 0.0_f32;
        for _ in 0..2000 {
            let before = t.translation.y;
            lift.step(&mut t, wanted, false, 0.05);
            fastest = fastest.max((t.translation.y - before).abs() / 0.05);
            if lift.phase == ElevatorPhase::Opening && wanted & (1 << lift.stop) != 0 {
                served.push(lift.stop);
                wanted &= !(1 << lift.stop);
            }
        }
        assert_eq!(served, vec![1, 3]);
        assert!(fastest <= lift.speed + 1e-3, "{fastest}");
        assert!((t.translation.y - 9.0).abs() < 1e-4);
    }

    #[test]
    fn door_opens_holds_closes_and_stays_shut_when_locked() {
        let mut door = NavDoor::default();
        let mut t = Transform3d::from_xyz(1.0, 1.0, 2.0);
        for _ in 0..20 {
            door.step(&mut t, true, 0.05);
        }
        assert_eq!(door.open, 1.0);
        assert!(t.translation.x > 1.9, "{}", t.translation);
        for _ in 0..60 {
            door.step(&mut t, false, 0.05);
        }
        assert_eq!(door.open, 0.0);
        assert_eq!(t.translation, Vec3::new(1.0, 1.0, 2.0));
        door.locked = true;
        for _ in 0..20 {
            door.step(&mut t, true, 0.05);
        }
        assert_eq!(door.open, 0.0);
    }

    #[test]
    fn latched_door_stays_open_until_closed_and_pose_reads_back() {
        for (motion, side) in [
            (DoorMotion::Slide, 0.0),
            (DoorMotion::Swing, 1.0),
            (DoorMotion::Swing, -1.0),
        ] {
            let mut door = NavDoor {
                motion,
                side,
                ..NavDoor::default()
            };
            let mut t = Transform3d::from_xyz(1.0, 1.0, 2.0);
            t.rotation.y = 170.0;
            door.set_open(true);
            for _ in 0..200 {
                door.step(&mut t, false, 0.05);
                let rest = door.rest_of(&t);
                assert!((door.openness(&t, rest) - door.open).abs() < 1e-3);
            }
            assert_eq!(door.open, 1.0);
            door.set_open(false);
            // 0,6 s de course, et un pas de plus pour l'arrondi.
            for _ in 0..13 {
                door.step(&mut t, false, 0.05);
            }
            assert_eq!(door.open, 0.0, "{motion:?}");
            assert_eq!(t.rotation.y, 170.0);
        }
    }
}
