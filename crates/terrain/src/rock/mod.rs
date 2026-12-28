//! Roches (phase 198) : ce qu'il y a sous l'herbe. Des couches empilées, penchées, plissées et
//! décalées par des failles ; chacune résiste à sa manière à l'eau et à la pente, et donne sa
//! forme aux falaises, aux éboulis et aux blocs.

pub mod blocks;
pub mod columns;
pub mod land;
pub mod paint;
pub mod skin;
pub mod surveys;
pub mod weather;
pub mod wish;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::exact;
use crate::noise::Fbm;

/// Couleur sRGB en valeurs linéaires, comme les sommets d'un `.glb`.
pub(crate) fn linear(c: Vec3) -> [f32; 3] {
    c.to_array().map(|v| exact::pow(v.max(0.0), 2.2))
}

/// Une roche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rock {
    /// Massif, fissuré en grandes dalles, arrondi par le temps.
    Granite,
    /// Lave durcie en prismes.
    Basalt,
    /// Bancs clairs, à pic, creusés de grottes.
    Limestone,
    /// Blanche et tendre, debout en falaise droite.
    Chalk,
    /// Bancs roux.
    Sandstone,
    /// Feuillets tendres : ils reculent et donnent les replats.
    Shale,
    /// Sable sec.
    Sand,
}

impl Rock {
    /// Toutes.
    pub const ALL: [Self; 7] = [
        Self::Granite,
        Self::Basalt,
        Self::Limestone,
        Self::Chalk,
        Self::Sandstone,
        Self::Shale,
        Self::Sand,
    ];

    /// Nom français.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Granite => "granite",
            Self::Basalt => "basalte",
            Self::Limestone => "calcaire",
            Self::Chalk => "craie",
            Self::Sandstone => "grès",
            Self::Shale => "schiste argileux",
            Self::Sand => "sable",
        }
    }

    /// Matière réelle (`se_matter`), pour le poids, les chocs et les bruits de pas.
    #[must_use]
    pub fn matter(self) -> &'static str {
        match self {
            Self::Granite => "granite",
            Self::Basalt => "basalt",
            Self::Limestone => "limestone",
            Self::Chalk => "chalk",
            Self::Sandstone => "sandstone",
            Self::Shale => "shale",
            Self::Sand => "sand",
        }
    }

    /// Pente (hauteur sur longueur) où une face de cette roche tient encore.
    #[must_use]
    pub fn stand(self) -> f32 {
        match self {
            Self::Granite => 2.6,
            Self::Basalt => 5.0,
            Self::Limestone => 4.0,
            Self::Chalk => 6.0,
            Self::Sandstone => 3.5,
            Self::Shale => 0.72,
            Self::Sand => SAND_SLOPE,
        }
    }

    /// Pente de son éboulis. Wegner et al. (2021, *NHESS* 21, 1159) et les relevés qu'ils citent :
    /// 29 à 33° pour le basalte, 33° pour le gneiss et le granite, 32 à 36° pour le calcaire.
    #[must_use]
    pub fn scree(self) -> f32 {
        let degrees: f32 = match self {
            Self::Granite => 33.0,
            Self::Basalt => 31.0,
            Self::Limestone => 34.0,
            Self::Chalk | Self::Sandstone => 33.0,
            Self::Shale => 32.0,
            Self::Sand => 33.0,
        };
        exact::sin(degrees.to_radians()) / exact::cos(degrees.to_radians())
    }

    /// Couleur d'une face fraîche (sRGB).
    #[must_use]
    pub fn color(self) -> [f32; 3] {
        match self {
            Self::Granite => [0.60, 0.57, 0.54],
            Self::Basalt => [0.27, 0.27, 0.28],
            Self::Limestone => [0.74, 0.70, 0.61],
            Self::Chalk => [0.90, 0.89, 0.84],
            Self::Sandstone => [0.70, 0.43, 0.28],
            Self::Shale => [0.52, 0.46, 0.40],
            Self::Sand => [0.85, 0.69, 0.46],
        }
    }

    /// Côté ordinaire (m) d'un bloc détaché, d'après l'écart de ses fissures.
    #[must_use]
    pub fn block(self) -> f32 {
        match self {
            Self::Granite => 1.4,
            Self::Basalt => 0.8,
            Self::Limestone => 1.0,
            Self::Chalk | Self::Sandstone => 0.9,
            Self::Shale => 0.4,
            Self::Sand => 0.0,
        }
    }

    /// Arrondi de ses blocs : 0 arêtes vives, 1 galet.
    #[must_use]
    pub fn roundness(self) -> f32 {
        match self {
            Self::Granite => 0.65,
            Self::Chalk => 0.35,
            Self::Sandstone => 0.3,
            Self::Limestone => 0.15,
            Self::Basalt | Self::Shale => 0.05,
            Self::Sand => 1.0,
        }
    }

    /// Part feuilletée : 0 pour une roche massive à cristaux, 1 pour des feuillets.
    #[must_use]
    pub fn layered(self) -> f32 {
        match self {
            Self::Granite | Self::Basalt => 0.0,
            Self::Chalk | Self::Sand => 0.35,
            Self::Limestone => 0.7,
            Self::Sandstone => 0.8,
            Self::Shale => 1.0,
        }
    }
}

/// Couche peinte des éboulis.
pub const SCREE: &str = "scree";

/// Face d'une dune sous le vent : 32 à 34° pour du sable sec.
pub const SAND_SLOPE: f32 = 0.65;

/// Un banc de roche.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bed {
    /// Roche.
    pub rock: Rock,
    /// Épaisseur (m).
    pub thickness: f32,
    /// Clarté rapportée à la couleur ordinaire de la roche.
    #[serde(default = "one")]
    pub shade: f32,
}

fn one() -> f32 {
    1.0
}

/// Plis : les couches montent et descendent comme une vague.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fold {
    /// Hauteur du creux au sommet, divisée par deux (m).
    pub height: f32,
    /// Longueur d'un pli (m).
    pub length: f32,
    /// Direction (x, z) dans laquelle les plis se suivent.
    pub toward: [f32; 2],
}

/// Une faille verticale : les couches sont décalées d'un côté.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fault {
    /// Un point (x, z) de la faille.
    pub at: [f32; 2],
    /// Côté (x, z) qui a bougé.
    pub toward: [f32; 2],
    /// De combien il est monté (m).
    pub throw: f32,
}

/// Le sous-sol d'un terrain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subsoil {
    /// Couches de bas en haut. La pile se répète au-dessus et au-dessous.
    pub beds: Vec<Bed>,
    /// Altitude (m) du bas de la première couche, au centre.
    #[serde(default)]
    pub base: f32,
    /// Pendage : montée des couches (m par m) vers +x et vers +z.
    #[serde(default)]
    pub dip: [f32; 2],
    /// Plis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fold: Option<Fold>,
    /// Failles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faults: Vec<Fault>,
}

impl Subsoil {
    /// Une seule roche partout.
    #[must_use]
    pub fn solid(rock: Rock) -> Self {
        Self::layered(&[(rock, 30.0)])
    }

    /// Couches à plat, de bas en haut.
    #[must_use]
    pub fn layered(beds: &[(Rock, f32)]) -> Self {
        Self {
            beds: (beds.iter())
                .map(|(rock, thickness)| Bed {
                    rock: *rock,
                    thickness: *thickness,
                    shade: 1.0,
                })
                .collect(),
            base: 0.0,
            dip: [0.0; 2],
            fold: None,
            faults: Vec::new(),
        }
    }

    /// Premier défaut trouvé.
    ///
    /// # Errors
    /// Aucune couche, épaisseur ou pli impossible.
    pub fn validate(&self) -> Result<(), String> {
        if self.beds.is_empty() || self.beds.len() > 64 {
            return Err(format!(
                "sous-sol : {} couches, de 1 à 64 attendues",
                self.beds.len()
            ));
        }
        for (k, bed) in self.beds.iter().enumerate() {
            if !(0.05..=5000.0).contains(&bed.thickness) || !(0.1..=2.0).contains(&bed.shade) {
                return Err(format!(
                    "sous-sol, couche n° {k} ({}) : épaisseur {} m (0,05 à 5 000) et clarté {} (0,1 à 2)",
                    bed.rock.label(),
                    bed.thickness,
                    bed.shade
                ));
            }
        }
        let numbers = (self.dip.iter().copied())
            .chain([self.base])
            .chain(
                self.fold
                    .iter()
                    .flat_map(|f| [f.height, f.length, f.toward[0], f.toward[1]]),
            )
            .chain(
                self.faults
                    .iter()
                    .flat_map(|f| [f.at[0], f.at[1], f.toward[0], f.toward[1], f.throw]),
            );
        if !numbers.into_iter().all(f32::is_finite) {
            return Err("sous-sol : nombre invalide".to_owned());
        }
        if self.fold.is_some_and(|f| f.length < 1.0) {
            return Err("sous-sol : un pli mesure au moins 1 m de long".to_owned());
        }
        Ok(())
    }

    /// Hauteur (m) de toute la pile.
    #[must_use]
    pub fn height(&self) -> f32 {
        self.beds.iter().map(|b| b.thickness).sum()
    }

    /// De combien les couches sont montées en (x, z).
    #[must_use]
    pub fn rise(&self, at: Vec2) -> f32 {
        let mut up = self.base + Vec2::from(self.dip).dot(at);
        if let Some(fold) = self.fold {
            let along = at.dot(Vec2::from(fold.toward).normalize_or(Vec2::X));
            up += fold.height * exact::sin(along / fold.length * std::f32::consts::TAU);
        }
        for fault in &self.faults {
            if (at - Vec2::from(fault.at)).dot(Vec2::from(fault.toward)) > 0.0 {
                up += fault.throw;
            }
        }
        up
    }

    /// Couche à la hauteur `up` au-dessus du bas de la pile : son numéro, et où l'on est dedans
    /// (0 en bas, 1 en haut).
    #[must_use]
    pub fn bed_at(&self, up: f32) -> (usize, f32) {
        let mut left = up.rem_euclid(self.height().max(1e-3));
        for (k, bed) in self.beds.iter().enumerate() {
            if left < bed.thickness {
                return (k, left / bed.thickness);
            }
            left -= bed.thickness;
        }
        (self.beds.len() - 1, 1.0)
    }

    /// Roche en un point.
    #[must_use]
    pub fn rock_at(&self, p: Vec3) -> Rock {
        let (k, _) = self.bed_at(p.y - self.rise(Vec2::new(p.x, p.z)));
        self.beds[k].rock
    }

    /// Roche la plus épaisse.
    #[must_use]
    pub fn main_rock(&self) -> Rock {
        (self.beds.iter())
            .max_by(|a, b| a.thickness.total_cmp(&b.thickness))
            .map_or(Rock::Granite, |b| b.rock)
    }

    /// Ce que le rendu lit d'un point de roche nue, à la place d'une image : hauteur (m) dans
    /// l'empilement des couches et part feuilletée ([`Rock::layered`]).
    #[must_use]
    pub fn grain_at(&self, p: Vec3) -> [f32; 2] {
        let up = p.y - self.rise(Vec2::new(p.x, p.z));
        [up, self.beds[self.bed_at(up).0].rock.layered()]
    }

    /// Couleur (sRGB) de la roche en un point : la couche, ses lits fins et ses taches.
    #[must_use]
    pub fn color_at(&self, p: Vec3, grain: &Fbm) -> Vec3 {
        let up = p.y - self.rise(Vec2::new(p.x, p.z));
        let bed = &self.beds[self.bed_at(up).0];
        let color = Vec3::from(bed.rock.color()) * bed.shade;
        let wavy = up + grain.sample(Vec2::new(p.x, p.z)) * 0.6;
        // Lits fins : chaque dépôt a sa teinte. Une roche massive n'en a pas.
        let lines = match bed.rock {
            Rock::Granite | Rock::Basalt => 0.02,
            Rock::Chalk => 0.05,
            Rock::Sandstone => 0.16,
            _ => 0.11,
        };
        let leaf = |size: f32| {
            let at = (wavy / size).floor();
            crate::noise::hash_unit(at as i32, (size * 100.0) as i32, 0x5717) * 2.0 - 1.0
        };
        let tint = 1.0
            + lines * (0.6 * leaf(1.7) + 0.4 * leaf(0.45))
            + 0.07 * grain.sample(Vec2::new(p.x + p.y * 0.7, p.z - p.y * 0.4));
        color * tint
    }
}
