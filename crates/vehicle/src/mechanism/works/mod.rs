//! Mécanique calculée d'une voiture : moteur, boîte, pont, roulements et échappement construits
//! d'après ses réglages, sans modèle à fournir.
//!
//! [`plan`] choisit les dents et l'ordre d'allumage, [`build`] dessine les pièces, et
//! [`super::Mechanism`] les pose à chaque image. Les noms sont ceux des modèles de Blender
//! (`engine.piston_1`) : une pièce du modèle de la voiture remplace donc celle d'ici.

pub(super) mod build;
pub mod gas;
pub mod plan;
pub mod solid;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

pub use build::Place;
pub use gas::Gas;
pub use plan::{EnginePlan, GearPlan, Stroke};
pub use solid::{Finish, Solid};

use super::names::Part;
use super::rig::Rig;

/// Groupe de pièces qu'une vue peut montrer seul.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// Moteur.
    Engine,
    /// Boîte de vitesses.
    Gearbox,
    /// Pont, arbres de transmission.
    Differential,
    /// Échappement.
    Exhaust,
    /// Roulements de roue.
    Bearings,
}

impl Group {
    /// Tous les groupes.
    pub const ALL: [Self; 5] = [
        Self::Engine,
        Self::Gearbox,
        Self::Differential,
        Self::Exhaust,
        Self::Bearings,
    ];
}

/// Une pièce : sa forme et sa place. Son rang est celui de [`Rig::items`].
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// Rang de sa forme dans [`Works::shapes`].
    pub shape: usize,
    /// De la forme à la voiture, au repos.
    pub rest: Mat4,
    /// Déplacement en vue éclatée complète (m).
    pub apart: Vec3,
    /// Son groupe.
    pub group: Group,
    /// Côté que couvre un demi-carter ; `None` : pièce entière.
    pub half: Option<Vec3>,
    /// Cylindre dont elle prend la couleur, au ralenti.
    pub cylinder: Option<usize>,
}

/// Trajet d'une chaîne de distribution.
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    /// Points du trajet, à pas régulier, dans le sens du moteur.
    points: Vec<Vec3>,
    /// Longueur (m).
    pub length: f32,
    /// Rayon du pignon de vilebrequin (m).
    pub radius: f32,
    turn: Quat,
}

impl Chain {
    /// Points gardés.
    const STEPS: usize = 180;

    fn new(path: Vec<Vec3>, radius: f32, turn: Quat) -> Self {
        let n = path.len();
        let next = |i: usize| path[(i + 1) % n];
        let length: f32 = (0..n).map(|i| path[i].distance(next(i))).sum();
        let mut points = Vec::with_capacity(Self::STEPS);
        let (mut i, mut before) = (0, 0.0);
        for k in 0..Self::STEPS {
            let wanted = length * k as f32 / Self::STEPS as f32;
            while i + 1 < n && before + path[i].distance(next(i)) < wanted {
                before += path[i].distance(next(i));
                i += 1;
            }
            let step = path[i].distance(next(i)).max(1e-9);
            points.push(path[i].lerp(next(i), ((wanted - before) / step).clamp(0.0, 1.0)));
        }
        Self {
            points,
            length,
            radius,
            turn,
        }
    }

    /// Pose d'un maillon à `along` mètres du départ, pour une forme au repos en `pivot`.
    #[must_use]
    pub fn link(&self, along: f64, pivot: Vec3) -> Mat4 {
        let n = self.points.len();
        let at = (along / f64::from(self.length)).rem_euclid(1.0) * n as f64;
        let i = at as usize % n;
        let (a, b) = (self.points[i], self.points[(i + 1) % n]);
        let to = (b - a).normalize_or(Vec3::Y);
        let turn = Quat::from_rotation_arc(self.turn * Vec3::Y, to);
        Mat4::from_rotation_translation(turn, a.lerp(b, at.fract() as f32))
            * Mat4::from_translation(-pivot)
    }
}

/// Forme d'une pièce.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// Nette.
    pub sharp: Solid,
    /// Brouillée par sa vitesse : ce qu'une pièce qui tourne vite laisse voir.
    pub swept: Option<Solid>,
}

/// Mécanique complète d'une voiture.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Works {
    /// Rôle, axe et place de chaque pièce.
    pub rig: Rig,
    /// Les mêmes pièces : forme, éclaté, groupe.
    pub pieces: Vec<Piece>,
    shapes: Vec<Solid>,
    /// Formes prêtes à dessiner.
    pub models: Vec<Shape>,
    /// Trajets des gaz.
    pub gas: Gas,
    /// Moteur en long.
    pub lengthwise: bool,
}

impl Works {
    /// Mécanique d'un moteur (`None` : électrique) et d'une boîte, posée dans une voiture.
    #[must_use]
    pub fn build(engine: Option<&EnginePlan>, gears: &GearPlan, place: &Place) -> Self {
        let mut works = build::build(engine, gears, place);
        works.raise(place.floor);
        works.gas.measure(engine);
        works.rig.engine = engine.cloned().map(Arc::new);
        works.rig.gears = Some(Arc::new(gears.clone()));
        works.rig.axle = if place.driven[1] || !place.driven[0] {
            2
        } else {
            0
        };
        works
    }

    /// Écartées, les pièces du dessous passeraient sous le sol : toutes montent d'autant.
    fn raise(&mut self, floor: f32) {
        let lowest = (self.pieces.iter())
            .flat_map(|p| {
                let groups = &self.models[p.shape].sharp.groups;
                let at = |v: &[f32; 3]| p.rest.transform_point3(Vec3::from(*v)).y + p.apart.y;
                groups
                    .iter()
                    .flat_map(move |(m, _)| m.positions.iter().map(at))
            })
            .fold(f32::INFINITY, f32::min);
        let lift = floor + 0.04 - lowest;
        if lift > 0.0 && lift.is_finite() {
            for piece in &mut self.pieces {
                piece.apart.y += lift;
            }
        }
    }

    /// Range les pièces par nom, comme celles d'un modèle.
    fn finish(mut self) -> Self {
        let mut order: Vec<usize> = (0..self.pieces.len()).collect();
        order.sort_by(|a, b| self.rig.items[*a].name.cmp(&self.rig.items[*b].name));
        let items = std::mem::take(&mut self.rig.items);
        let mut items: Vec<_> = items.into_iter().map(Some).collect();
        let mut pieces: Vec<_> = self.pieces.into_iter().map(Some).collect();
        self.rig.items = order.iter().filter_map(|i| items[*i].take()).collect();
        self.pieces = order.iter().filter_map(|i| pieces[*i].take()).collect();
        let mut turns = vec![false; self.shapes.len()];
        for (item, piece) in self.rig.items.iter().zip(&self.pieces) {
            turns[piece.shape] |= item.part.spins();
        }
        self.models = std::mem::take(&mut self.shapes)
            .into_iter()
            .zip(turns)
            .map(|(sharp, turns)| Shape {
                swept: turns.then(|| sharp.swept()),
                sharp,
            })
            .collect();
        self
    }

    /// Ce qui distingue une mécanique d'une autre.
    #[must_use]
    pub fn key(engine: Option<&EnginePlan>, gears: &GearPlan, place: &Place) -> String {
        format!("{engine:?}{gears:?}{place:?}")
    }

    /// Mécanique déjà construite pour ces mêmes réglages, ou construite maintenant.
    #[must_use]
    pub fn shared(
        engine: Option<&EnginePlan>,
        gears: &GearPlan,
        place: &Place,
    ) -> (String, Arc<Self>) {
        static KNOWN: Mutex<BTreeMap<String, Arc<Works>>> = Mutex::new(BTreeMap::new());
        /// Mécaniques gardées au plus.
        const MOST: usize = 24;
        let key = Self::key(engine, gears, place);
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(works) = known.get(&key) {
            return (key, works.clone());
        }
        let works = Arc::new(Self::build(engine, gears, place));
        if known.len() >= MOST {
            known.pop_first();
        }
        known.insert(key.clone(), works.clone());
        (key, works)
    }

    /// Triangles de toutes les pièces.
    #[must_use]
    pub fn triangles(&self) -> usize {
        let count = |p: &Piece| self.models[p.shape].sharp.triangles();
        self.pieces.iter().map(count).sum()
    }

    /// Noms des pièces, sans double.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.rig.items.iter().map(|i| i.name.as_str()).collect();
        names.dedup();
        names
    }

    /// Pièces que traverse le couple avec le rapport `gear` : de l'embrayage aux roues.
    #[must_use]
    pub fn carries(&self, part: Part, gear: i8) -> bool {
        if gear == 0 {
            return part == Part::ShaftIn;
        }
        let index = if gear < 0 { 8 } else { gear as u8 - 1 };
        let direct = self.rig.gears.as_ref().is_some_and(|g| {
            g.input.is_some()
                && usize::try_from(gear - 1)
                    .ok()
                    .and_then(|i| g.gears.get(i))
                    .is_some_and(Option::is_none)
        });
        match part {
            Part::ShaftIn
            | Part::ShaftOut
            | Part::Propshaft
            | Part::Differential
            | Part::Satellite(_)
            | Part::SideGear(_)
            | Part::Driveshaft(_) => true,
            Part::ShaftCounter => !direct,
            Part::Gear(n) => n == index,
            Part::Dog(low) => low == if gear < 0 { 8 } else { index / 2 * 2 },
            Part::Idler => gear < 0,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests;
