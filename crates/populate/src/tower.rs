//! Phase 137 : immeuble à étages où l'on marche. Dalles, escalier à volées alternées,
//! ascenseur, cloisons et portes sont de vraies boîtes : la navigation et la physique
//! lisent la même géométrie que l'œil.
//!
//! Plan (repère local, façade vers −Z) : à l'arrière, l'ascenseur à gauche puis les deux
//! volées de l'escalier ; un palier ; à l'avant, la grande pièce de chaque étage derrière
//! une cloison à deux portes. Le rez-de-chaussée est un hall ouvert.

use glam::{Quat, Vec2, Vec3};
use se_nav::{DoorMotion, NavDoor, NavElevator};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::PopulateError;

/// Épaisseur d'une dalle (m).
const SLAB: f32 = 0.2;
/// Épaisseur des murs extérieurs (m).
const WALL: f32 = 0.2;
/// Le rez-de-chaussée est surélevé d'une petite marche (m).
const GROUND_FLOOR: f32 = 0.1;
/// Largeur d'une volée d'escalier (m).
const LANE: f32 = 1.3;
/// Profondeur d'une marche (m).
const TREAD: f32 = 0.28;
/// Hauteur visée d'une marche (m).
const RISER: f32 = 0.175;
/// Côté de la gaine d'ascenseur (m).
const SHAFT: f32 = 2.2;
/// Profondeur du palier (m).
const LANDING: f32 = 2.0;

const CONCRETE: [f32; 4] = [0.78, 0.77, 0.74, 1.0];
const FACADE: [f32; 4] = [0.86, 0.8, 0.7, 1.0];
const INNER: [f32; 4] = [0.93, 0.92, 0.88, 1.0];
const STAIR: [f32; 4] = [0.62, 0.6, 0.58, 1.0];
const RAIL: [f32; 4] = [0.25, 0.27, 0.3, 1.0];
const DOOR: [f32; 4] = [0.5, 0.3, 0.16, 1.0];
const CABIN: [f32; 4] = [0.95, 0.55, 0.15, 1.0];

/// Réglages d'un immeuble.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TowerParams {
    /// Centre au sol `[x, y, z]`.
    pub position: Vec3,
    /// Lacet en degrés (façade vers −Z à 0).
    pub yaw: f32,
    /// Largeur (x) et profondeur (z) en mètres.
    pub size: Vec2,
    /// Étages au-dessus du rez-de-chaussée.
    pub floors: u32,
    /// Hauteur d'un étage, dalle comprise (m).
    pub floor_height: f32,
    /// Escalier.
    pub stairs: bool,
    /// Ascenseur.
    pub elevator: bool,
    /// Places de l'ascenseur.
    pub elevator_capacity: u32,
    /// Cloisons et portes intérieures.
    pub rooms: bool,
}

impl Default for TowerParams {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            yaw: 0.0,
            size: Vec2::new(16.0, 14.0),
            floors: 5,
            floor_height: 3.0,
            stairs: true,
            elevator: true,
            elevator_capacity: 8,
            rooms: true,
        }
    }
}

/// Ce que fait une pièce de l'immeuble.
#[derive(Debug, Clone, PartialEq)]
pub enum TowerPartKind {
    /// Solide fixe : sol, mur, marche, garde-corps.
    Solid,
    /// Porte.
    Door(NavDoor),
    /// Cabine d'ascenseur.
    Elevator(NavElevator),
}

/// Pièce d'un immeuble : une boîte.
#[derive(Debug, Clone, PartialEq)]
pub struct TowerPart {
    /// Nom de l'entité.
    pub name: String,
    /// Centre (monde).
    pub center: Vec3,
    /// Taille (m).
    pub size: Vec3,
    /// Lacet (degrés).
    pub yaw: f32,
    /// Teinte.
    pub tint: [f32; 4],
    /// Rôle.
    pub kind: TowerPartKind,
}

impl TowerPart {
    /// Composants de l'entité, affichée par le cube unité `model`.
    #[must_use]
    pub fn components(&self, model: &str) -> Map<String, Value> {
        let mut c = Map::new();
        c.insert("Name".into(), json!(self.name));
        c.insert(
            "Transform3d".into(),
            json!({
                "translation": self.center,
                "rotation": [0.0, self.yaw, 0.0],
                "scale": self.size,
            }),
        );
        c.insert("Model3d".into(), json!({"model": model, "tint": self.tint}));
        let collider = json!({"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}});
        c.insert("Collider3d".into(), collider);
        match &self.kind {
            TowerPartKind::Solid => {}
            TowerPartKind::Door(door) => {
                c.insert("RigidBody3d".into(), json!({"kind": "kinematic"}));
                c.insert("NavDoor".into(), json!(door));
            }
            TowerPartKind::Elevator(elevator) => {
                c.insert("RigidBody3d".into(), json!({"kind": "kinematic"}));
                c.insert("NavElevator".into(), json!(elevator));
            }
        }
        c
    }
}

/// Immeuble généré.
#[derive(Debug, Clone, PartialEq)]
pub struct Tower {
    /// Réglages.
    pub params: TowerParams,
    /// Pièces.
    pub parts: Vec<TowerPart>,
}

/// Rectangle local `[x0, x1] × [z0, z1]`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    min: Vec2,
    max: Vec2,
}

impl Area {
    fn new(x0: f32, z0: f32, x1: f32, z1: f32) -> Self {
        Self {
            min: Vec2::new(x0, z0),
            max: Vec2::new(x1, z1),
        }
    }

    /// Ce qui reste du rectangle une fois `hole` retiré (0 à 4 rectangles).
    fn without(self, hole: Self) -> Vec<Self> {
        let lo = self.min.max(hole.min);
        let hi = self.max.min(hole.max);
        if lo.cmpge(hi).any() {
            return vec![self];
        }
        [
            Self::new(self.min.x, self.min.y, self.max.x, lo.y),
            Self::new(self.min.x, hi.y, self.max.x, self.max.y),
            Self::new(self.min.x, lo.y, lo.x, hi.y),
            Self::new(hi.x, lo.y, self.max.x, hi.y),
        ]
        .into_iter()
        .filter(|a| (a.max - a.min).min_element() > 1e-3)
        .collect()
    }
}

struct Builder<'a> {
    params: &'a TowerParams,
    rotation: Quat,
    parts: Vec<TowerPart>,
}

impl Builder<'_> {
    fn add(&mut self, name: String, min: Vec3, max: Vec3, tint: [f32; 4], kind: TowerPartKind) {
        self.parts.push(TowerPart {
            name,
            center: self.params.position + self.rotation * ((min + max) * 0.5),
            size: max - min,
            yaw: self.params.yaw,
            tint,
            kind,
        });
    }

    fn solid(&mut self, name: String, area: Area, y: [f32; 2], tint: [f32; 4]) {
        self.add(
            name,
            Vec3::new(area.min.x, y[0], area.min.y),
            Vec3::new(area.max.x, y[1], area.max.y),
            tint,
            TowerPartKind::Solid,
        );
    }

    /// Mur le long de X percé de portes : `doors` = (centre, demi-largeur, coulissante).
    #[allow(clippy::too_many_arguments)]
    fn wall_with_doors(
        &mut self,
        name: &str,
        x: [f32; 2],
        z: [f32; 2],
        y: [f32; 2],
        doors: &[(f32, f32, DoorMotion)],
        tint: [f32; 4],
        lintel_top: f32,
    ) {
        const HEIGHT: f32 = 2.1;
        let mut from = x[0];
        for (i, &(center, half, motion)) in doors.iter().enumerate() {
            self.solid(
                format!("{name} mur {i}"),
                Area::new(from, z[0], center - half, z[1]),
                y,
                tint,
            );
            self.solid(
                format!("{name} linteau {i}"),
                Area::new(center - half, z[0], center + half, z[1]),
                [y[0] + HEIGHT, lintel_top],
                tint,
            );
            let mid = (z[0] + z[1]) * 0.5;
            let half_size = Vec3::new(half, HEIGHT * 0.5 - 0.01, 0.03);
            let at = Vec3::new(center, y[0] + HEIGHT * 0.5, mid);
            self.add(
                format!("{name} porte {i}"),
                at - half_size,
                at + half_size,
                DOOR,
                TowerPartKind::Door(NavDoor {
                    half_extents: half_size,
                    motion,
                    ..NavDoor::default()
                }),
            );
            from = center + half;
        }
        self.solid(
            format!("{name} mur"),
            Area::new(from, z[0], x[1], z[1]),
            y,
            tint,
        );
    }
}

impl Tower {
    /// Construit l'immeuble.
    ///
    /// # Errors
    /// Réglage hors limites, avec les valeurs acceptées.
    pub fn generate(params: TowerParams) -> Result<Self, PopulateError> {
        let bad = |m: String| Err(PopulateError::InvalidParam(m));
        if !(1..=60).contains(&params.floors) {
            return bad(format!(
                "floors = {} (attendu entre 1 et 60 étages)",
                params.floors
            ));
        }
        if !(2.6..=6.0).contains(&params.floor_height) {
            return bad(format!(
                "floor_height = {} (attendu entre 2,6 et 6 m)",
                params.floor_height
            ));
        }
        let steps = (params.floor_height / RISER).ceil().max(2.0) as u32;
        let flight = (steps - 1) as f32 * TREAD;
        let min_width = 5.4 + flight + 1.4;
        if !(params.size.x >= min_width
            && params.size.y >= 10.0
            && params.size.max_element() <= 80.0)
        {
            return bad(format!(
                "size = [{}, {}] (attendu au moins [{min_width:.1}, 10] et au plus 80 m pour des étages de {} m)",
                params.size.x, params.size.y, params.floor_height
            ));
        }
        if !(1..=se_nav::MAX_CABIN).contains(&params.elevator_capacity) {
            return bad(format!(
                "elevator_capacity = {} (attendu entre 1 et {})",
                params.elevator_capacity,
                se_nav::MAX_CABIN
            ));
        }
        let mut b = Builder {
            params: &params,
            rotation: Quat::from_rotation_y(params.yaw.to_radians()),
            parts: Vec::new(),
        };
        let (hx, hz) = (params.size.x * 0.5, params.size.y * 0.5);
        let (ix, iz) = (hx - WALL, hz - WALL);
        let shaft = Area::new(-ix, iz - SHAFT, -ix + SHAFT, iz);
        let x0 = -ix + SHAFT + 1.5;
        let x1 = x0 + flight;
        // Volée k : couloir du fond (k pair, vers +X) ou couloir avant (k impair, vers −X).
        let lane = |k: u32| {
            let back = iz - LANE * (k % 2) as f32;
            Area::new(x0, back - LANE, x1, back)
        };
        let strip = iz - LANE * 2.0;
        let top = |k: u32| GROUND_FLOOR + k as f32 * params.floor_height;
        for k in 0..=params.floors + 1 {
            let roof = k == params.floors + 1;
            let y = top(k);
            // Dalle, percée par l'escalier et l'ascenseur.
            let mut slab = vec![Area::new(-hx, -hz, hx, hz)];
            let mut holes = Vec::new();
            if params.elevator && !roof {
                holes.push(shaft);
            }
            if params.stairs && !roof && k > 0 {
                holes.push(lane(k - 1));
            }
            for hole in holes {
                slab = slab.into_iter().flat_map(|a| a.without(hole)).collect();
            }
            let label = if roof {
                "toit".to_owned()
            } else {
                format!("étage {k}")
            };
            for (i, a) in slab.into_iter().enumerate() {
                b.solid(format!("{label} dalle {i}"), a, [y - SLAB, y], CONCRETE);
            }
            if roof {
                continue;
            }
            let ceiling = y + params.floor_height - SLAB;
            // Façades : allège, linteau et poteaux ; le fond est plein.
            let sill = y + 0.95;
            let head = ceiling - 0.3;
            b.solid(
                format!("{label} mur du fond"),
                Area::new(-hx, iz, hx, hz),
                [y, ceiling],
                FACADE,
            );
            for (side, x) in [("gauche", -hx), ("droite", ix)] {
                let a = Area::new(x, -iz, x + WALL, iz);
                b.solid(format!("{label} allège {side}"), a, [y, sill], FACADE);
                b.solid(
                    format!("{label} linteau {side}"),
                    a,
                    [head, ceiling],
                    FACADE,
                );
            }
            let front = [-hz, -iz];
            if k == 0 {
                b.wall_with_doors(
                    &format!("{label} entrée"),
                    [-hx, hx],
                    front,
                    [y, sill],
                    &[(0.0, 0.9, DoorMotion::Slide)],
                    FACADE,
                    head,
                );
            } else {
                b.solid(
                    format!("{label} allège avant"),
                    Area::new(-hx, front[0], hx, front[1]),
                    [y, sill],
                    FACADE,
                );
            }
            b.solid(
                format!("{label} linteau avant"),
                Area::new(-hx, front[0], hx, front[1]),
                [head, ceiling],
                FACADE,
            );
            let columns = (params.size.x / 4.0).round().max(1.0) as u32;
            for i in 0..=columns {
                let x = -hx + (params.size.x - WALL) * i as f32 / columns as f32;
                if k == 0 && (x + WALL * 0.5).abs() < 1.2 {
                    continue;
                }
                b.solid(
                    format!("{label} poteau {i}"),
                    Area::new(x, front[0], x + WALL, front[1]),
                    [sill, head],
                    FACADE,
                );
            }
            // Gaine d'ascenseur : joue droite et jambages de la porte.
            if params.elevator {
                let x = shaft.max.x;
                b.solid(
                    format!("{label} gaine"),
                    Area::new(x, shaft.min.y - 0.1, x + 0.1, iz),
                    [y, ceiling],
                    INNER,
                );
                for (i, x) in [shaft.min.x, x - 0.5].into_iter().enumerate() {
                    b.solid(
                        format!("{label} jambage {i}"),
                        Area::new(x, shaft.min.y - 0.1, x + 0.5, shaft.min.y),
                        [y, ceiling],
                        INNER,
                    );
                }
            }
            // Volée vers l'étage du dessus.
            if params.stairs && k < params.floors {
                let a = lane(k);
                let rise = params.floor_height / steps as f32;
                for i in 1..steps {
                    let along = (i - 1) as f32 * TREAD;
                    let x = if k % 2 == 0 {
                        x0 + along
                    } else {
                        x1 - along - TREAD
                    };
                    let tread = y + i as f32 * rise;
                    b.solid(
                        format!("{label} marche {i}"),
                        Area::new(x, a.min.y, x + TREAD, a.max.y),
                        [(tread - rise - 0.06).max(y), tread],
                        STAIR,
                    );
                }
            }
            // Garde-corps autour de la trémie.
            if params.stairs && k > 0 {
                let a = lane(k - 1);
                let rail = [y, y + 0.95];
                let foot = if (k - 1) % 2 == 0 { x0 } else { x1 - 0.06 };
                b.solid(
                    format!("{label} garde-corps {k}"),
                    Area::new(foot, a.min.y, foot + 0.06, a.max.y),
                    rail,
                    RAIL,
                );
                let edge = if (k - 1) % 2 == 0 { a.min.y } else { strip };
                b.solid(
                    format!("{label} garde-corps long"),
                    Area::new(x0, edge - 0.06, x1, edge),
                    rail,
                    RAIL,
                );
            }
            // Cloison de la grande pièce.
            if params.rooms && k > 0 {
                let z = strip - LANDING;
                b.wall_with_doors(
                    &format!("{label} cloison"),
                    [-ix, ix],
                    [z - 0.1, z],
                    [y, ceiling],
                    &[
                        (-hx * 0.5, 0.5, DoorMotion::Swing),
                        (hx * 0.5, 0.5, DoorMotion::Swing),
                    ],
                    INNER,
                    ceiling,
                );
            }
        }
        if params.elevator {
            let c = (shaft.min + shaft.max) * 0.5;
            let half = Vec3::new(SHAFT * 0.5 - 0.06, 0.05, SHAFT * 0.5 - 0.06);
            let at = Vec3::new(c.x, GROUND_FLOOR - half.y, c.y);
            let base = params.position.y;
            let stops = (0..=params.floors).map(|k| base + top(k)).collect();
            b.add(
                "ascenseur".to_owned(),
                at - half,
                at + half,
                CABIN,
                TowerPartKind::Elevator(NavElevator {
                    stops,
                    half_extents: Vec2::new(half.x, half.z),
                    floor_offset: half.y,
                    capacity: params.elevator_capacity,
                    ..NavElevator::default()
                }),
            );
        }
        let parts = b.parts;
        Ok(Self { params, parts })
    }

    /// Hauteur du sol de l'étage `floor` (0 = rez-de-chaussée), dans le monde.
    #[must_use]
    pub fn floor_y(&self, floor: u32) -> f32 {
        self.params.position.y + GROUND_FLOOR + floor as f32 * self.params.floor_height
    }

    /// Centre de la grande pièce d'un étage.
    #[must_use]
    pub fn room(&self, floor: u32) -> Vec3 {
        let half = self.params.size * 0.5;
        let back = half.y - WALL - LANE * 2.0 - LANDING;
        self.world(Vec2::new(0.0, (back - half.y) * 0.5), floor)
    }

    /// Demi-tailles de la grande pièce (m).
    #[must_use]
    pub fn room_half(&self) -> Vec2 {
        let half = self.params.size * 0.5;
        let back = half.y - WALL - LANE * 2.0 - LANDING;
        Vec2::new(half.x - WALL - 0.6, (back + half.y - WALL) * 0.5 - 0.6)
    }

    /// Point du plan local `p` à l'étage `floor`, dans le monde.
    #[must_use]
    pub fn world(&self, p: Vec2, floor: u32) -> Vec3 {
        let r = Quat::from_rotation_y(self.params.yaw.to_radians()) * Vec3::new(p.x, 0.0, p.y);
        let c = self.params.position + r;
        Vec3::new(c.x, self.floor_y(floor), c.z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slab_minus_hole_keeps_the_area() {
        let a = Area::new(0.0, 0.0, 10.0, 10.0);
        let area =
            |v: &[Area]| -> f32 { v.iter().map(|a| (a.max - a.min).element_product()).sum() };
        assert!((area(&a.without(Area::new(2.0, 3.0, 5.0, 6.0))) - 91.0).abs() < 1e-3);
        assert!((area(&a.without(Area::new(-1.0, 8.0, 5.0, 12.0))) - 90.0).abs() < 1e-3);
        assert_eq!(a.without(Area::new(20.0, 0.0, 30.0, 5.0)), vec![a]);
    }

    #[test]
    fn invalid_params_are_explained() {
        let err = Tower::generate(TowerParams {
            size: Vec2::new(5.0, 5.0),
            ..TowerParams::default()
        })
        .unwrap_err();
        assert!(err.to_string().contains("size"), "{err}");
    }
}
