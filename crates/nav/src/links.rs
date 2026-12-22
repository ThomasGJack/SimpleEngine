//! Phase 137 : passages entre étages. Composants [`NavLink`] (échelle, saut), [`NavDoor`]
//! (porte qui s'ouvre devant les PNJ, ou mur quand elle est verrouillée) et [`NavElevator`]
//! (cabine, arrêts, file d'attente), solides du décor ([`NavSurface`] et colliders fixes),
//! et leurs systèmes à pas fixe.
//!
//! L'état (cabine, portes, PNJ en train de grimper) vit dans les composants : une scène
//! sauvegardée au milieu d'un trajet d'ascenseur reprend au même endroit.

use bevy_ecs::prelude::{Component, World};
use glam::{Quat, Vec2, Vec3};
use se_command::EntityId;
use se_ecs::Transform3d;
use se_physics::{BodyKind, Collider3d, ColliderShape3d, RigidBody3d};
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
}

/// Passages permis à un agent (masque).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkMask(pub u8);

impl LinkMask {
    /// Tous les passages.
    pub const ALL: Self = Self(0b111);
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
}

impl Default for NavAbilities {
    fn default() -> Self {
        Self {
            ladders: true,
            jumps: true,
            elevators: true,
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
                | bit(self.elevators, NavLinkKind::Elevator),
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
}

/// Échelle ou saut. L'entité est au départ (bas de l'échelle, bord du vide) ; `to` donne
/// l'arrivée dans le repère de l'entité (tourné avec son lacet).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavLink {
    /// `ladder` ou `jump`.
    pub kind: NavLinkKind,
    /// Arrivée, relative à l'entité (m).
    pub to: Vec3,
    /// Praticable dans les deux sens.
    pub bidirectional: bool,
    /// Vitesse de montée d'une échelle (m/s).
    pub speed: f32,
    /// Rayon maximal des agents (0 = sans limite).
    pub max_radius: f32,
}

impl Default for NavLink {
    fn default() -> Self {
        Self {
            kind: NavLinkKind::Ladder,
            to: Vec3::new(0.0, 3.0, -0.8),
            bidirectional: true,
            speed: 0.6,
            max_radius: 0.0,
        }
    }
}

impl NavLink {
    /// Arrivée dans le monde.
    #[must_use]
    pub fn target(&self, transform: &Transform3d) -> Vec3 {
        transform.translation + yaw_quat(transform) * self.to
    }

    fn defs(&self, key: u64, transform: &Transform3d, out: &mut Vec<NavLinkDef>) {
        let (a, b) = (transform.translation, self.target(transform));
        let mut push = |from: Vec3, to: Vec3| {
            let seconds = match self.kind {
                NavLinkKind::Jump => jump_flight(from, to).0 + 0.5,
                _ => crossing_length(from, to) / self.speed.max(0.05) + 1.0,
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
        bevy_ecs::query::Without<NavObstacle>,
        bevy_ecs::query::Without<NavElevator>,
        bevy_ecs::query::Without<NavAgent>,
        bevy_ecs::query::Or<(
            bevy_ecs::query::With<NavSurface>,
            bevy_ecs::query::With<Collider3d>,
            bevy_ecs::query::With<NavDoor>,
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
            let half = match c.shape {
                ColliderShape3d::Box { half_extents } => half_extents,
                ColliderShape3d::Sphere { radius } => Vec3::splat(radius),
                ColliderShape3d::Capsule {
                    half_height,
                    radius,
                } => Vec3::new(radius, half_height + radius, radius),
            };
            (half, c.offset)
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

/// Passages du monde : échelles, sauts et trajets d'ascenseur, dans l'ordre des entités.
pub fn collect_links(world: &mut World) -> Vec<NavLinkDef> {
    let mut found: Vec<(u64, Vec<NavLinkDef>)> = Vec::new();
    let mut links = world.query::<(&EntityId, &Transform3d, &NavLink)>();
    for (id, t, link) in links.iter(world) {
        let mut defs = Vec::new();
        link.defs(id.0, t, &mut defs);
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
