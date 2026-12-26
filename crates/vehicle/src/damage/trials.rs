//! Essais de choc normalisés, comparés à de vraies voitures (phase 187).
//!
//! Les valeurs attendues viennent des essais de la NHTSA et des articles cités dans
//! `docs/references-calculees/docs/12_choc.md`, pas des vidéos calculées. Elles décrivent une
//! voiture de série de 1,2 à 1,7 t : un camion ou une karting n'y tombera pas.

use glam::Vec3;
use serde::Serialize;

use super::black_box::Shock;
use super::strike::Frame;
use super::{VehicleDamage, bent};

/// Un essai normalisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trial {
    /// Mur rigide sur toute la largeur, 50 km/h.
    Wall50,
    /// Le même à 56 km/h (NCAP des États-Unis).
    Wall56,
    /// Poteau de 254 mm au milieu de l'avant, 40 km/h.
    FrontPole,
    /// Poteau de 254 mm contre la portière avant, 32 km/h, 75° (FMVSS 214).
    SidePole,
}

/// Largeur d'un poteau d'essai (m).
pub const POLE: f32 = 0.254;
/// Largeur d'un mur d'essai (m).
pub const WALL: f32 = 4.0;
/// Écart (m) entre le vrai point de mesure le plus en travers et l'axe, en part de la
/// demi-largeur.
const EDGE: f32 = 0.8;

/// Une grandeur mesurée face à ce que donnent de vraies voitures.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrialRow {
    /// Grandeur.
    pub name: String,
    /// Unité.
    pub unit: &'static str,
    /// Ce que cette voiture donne.
    pub value: f32,
    /// Ce qu'un vrai essai donne.
    pub expected: f32,
    /// Bornes acceptées.
    pub range: [f32; 2],
    /// La valeur est dans les bornes.
    pub ok: bool,
}

/// Tableau d'un essai.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrialReport {
    /// Nom de l'essai.
    pub trial: &'static str,
    /// Description.
    pub about: &'static str,
    /// Toutes les grandeurs sont dans les bornes.
    pub ok: bool,
    /// Grandeurs.
    pub rows: Vec<TrialRow>,
}

impl Trial {
    /// Tous les essais.
    pub const ALL: [Self; 4] = [Self::Wall50, Self::Wall56, Self::FrontPole, Self::SidePole];

    /// Nom de l'essai pour les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Wall50 => "wall_50",
            Self::Wall56 => "wall_56",
            Self::FrontPole => "pole_front_40",
            Self::SidePole => "pole_side_32",
        }
    }

    /// Ce que l'essai fait.
    #[must_use]
    pub fn about(self) -> &'static str {
        match self {
            Self::Wall50 => "mur rigide de face à 50 km/h",
            Self::Wall56 => "mur rigide de face à 56 km/h",
            Self::FrontPole => "poteau de 254 mm au milieu de l'avant à 40 km/h",
            Self::SidePole => "poteau de 254 mm contre la portière avant à 32 km/h, 75°",
        }
    }

    /// Essai de ce nom.
    ///
    /// # Errors
    /// Nom inconnu : le message liste ceux qui existent.
    pub fn named(name: &str) -> Result<Self, String> {
        let asked = name.trim().to_lowercase();
        (Self::ALL.into_iter())
            .find(|t| t.name() == asked)
            .ok_or_else(|| {
                let names = Self::ALL.map(Self::name).join(", ");
                format!("essai « {name} » inconnu ; essais : {names}")
            })
    }

    /// Vitesse (km/h).
    #[must_use]
    pub fn speed_kmh(self) -> f32 {
        match self {
            Self::Wall50 => 50.0,
            Self::Wall56 => 56.0,
            Self::FrontPole => 40.0,
            Self::SidePole => 32.0,
        }
    }

    /// Largeur de l'obstacle (m).
    #[must_use]
    pub fn width(self) -> f32 {
        match self {
            Self::Wall50 | Self::Wall56 => WALL,
            Self::FrontPole | Self::SidePole => POLE,
        }
    }

    /// Point touché d'une caisse de coins `low` et `high`, poussée de la tôle, et sens du
    /// mouvement de la voiture, dans son repère.
    #[must_use]
    pub fn aim(self, low: Vec3, high: Vec3) -> (Vec3, Vec3, Vec3) {
        let c = (low + high) * 0.5;
        if self == Self::SidePole {
            // La tête du conducteur, un peu devant le milieu de la voiture.
            let at = Vec3::new(low.x, c.y, c.z - 0.03 * (high.z - low.z));
            let (sin, cos) = 75f32.to_radians().sin_cos();
            return (at, Vec3::X, Vec3::new(-sin, 0.0, -cos));
        }
        (Vec3::new(c.x, c.y, low.z), Vec3::Z, Vec3::NEG_Z)
    }

    /// Compare un choc de cet essai, sur une voiture neuve, à de vraies voitures. `ground` :
    /// hauteur du sol dans le repère de la voiture (m).
    #[must_use]
    pub fn compare(
        self,
        frame: &Frame,
        ground: f32,
        shock: &Shock,
        damage: &VehicleDamage,
    ) -> TrialReport {
        let mut rows = Vec::new();
        let mut row = |name: &str, unit, value: f32, expected, range: [f32; 2]| {
            rows.push(TrialRow {
                name: name.into(),
                unit,
                value: (value * 1000.0).round() / 1000.0,
                expected,
                range,
                ok: (range[0]..=range[1]).contains(&value),
            });
        };
        let near = |v: f32, share: f32| {
            [1.0 - share, 1.0 + share].map(|by| (v * by * 1000.0).round() / 1000.0)
        };
        let center = frame.center();
        let moved = |p: Vec3| bent(p, &damage.dents, center) - p;
        match self {
            Self::Wall50 => {
                row("peak_deceleration", "g", shock.peak_g, 38.0, [28.0, 48.0]);
                row("peak_time", "ms", shock.peak_ms, 51.0, [40.0, 62.0]);
                row("pulse_duration", "ms", shock.pulse_ms, 98.0, [83.0, 113.0]);
                let change = shock.change_kmh;
                row("speed_change", "km/h", change, 56.5, near(56.5, 0.1));
                row("rebound", "", shock.rebound, 0.12, [0.10, 0.22]);
            }
            Self::Wall56 => {
                // Ford Focus 2012, enfoncement après l'essai, d'un bord à l'autre.
                let real = [0.37, 0.47, 0.45, 0.44, 0.42, 0.34];
                for (i, expected) in real.into_iter().enumerate() {
                    let across = EDGE * (i as f32 / 2.5 - 1.0);
                    let p = self.on_front(frame, across);
                    let name = format!("crush_c{}", i + 1);
                    row(&name, "m", moved(p).z, expected, near(expected, 0.2));
                }
            }
            Self::FrontPole => {}
            Self::SidePole => {
                // Volkswagen Jetta 2012 (NHTSA CC5803), hauteurs depuis le sol (mm).
                let at = self.aim(frame.low, frame.high).0;
                let doors = [
                    (221.0, 305.0),
                    (493.0, 318.0),
                    (594.0, 330.0),
                    (895.0, 293.0),
                ];
                for (up_mm, expected_mm) in doors {
                    let (up, expected) = (up_mm / 1000.0, expected_mm / 1000.0);
                    let p = Vec3::new(at.x, ground + up, at.z);
                    let name = format!("crush_door_{up_mm:.0}mm");
                    row(&name, "m", moved(p).x, expected, near(expected, 0.2));
                }
                let top = Vec3::new(at.x, ground + 0.92 * (frame.high.y - ground), at.z);
                let bend = moved(top).x;
                row("crush_window_top", "m", bend, 0.101, near(0.101, 0.2));
                let g = shock.peak_g;
                row("peak_deceleration", "g", g, 17.5, near(17.5, 0.25));
                row("peak_time", "ms", shock.peak_ms, 34.0, near(34.0, 0.25));
                row("rebound", "", shock.rebound, 0.169, [0.12, 0.22]);
            }
        }
        if self != Self::SidePole {
            // Derrière le pied milieu, la caisse garde sa longueur au centimètre.
            let far = (0..=20)
                .map(|i| {
                    let z = center.z + (frame.high.z - center.z) * i as f32 / 20.0;
                    let y = center.y + 0.3 * (i % 3) as f32 * (frame.high.y - center.y);
                    moved(Vec3::new(frame.high.x, y, z)).length()
                })
                .fold(0.0, f32::max);
            row("moved_behind_pillar", "m", far, 0.0, [0.0, 0.01]);
        }
        let known = shock.sheet_kj + shock.parts_kj + shock.rub_kj;
        let share = known / shock.lost_kj.max(0.01);
        row("energy_accounted", "", share, 1.0, [0.95, 1.05]);
        TrialReport {
            trial: self.name(),
            about: self.about(),
            ok: rows.iter().all(|r| r.ok),
            rows,
        }
    }

    /// Point du pare-chocs à `across` (part de la demi-largeur) de l'axe.
    fn on_front(self, frame: &Frame, across: f32) -> Vec3 {
        let c = frame.center();
        let half = 0.5 * (frame.high - frame.low);
        // Sur le contour arrondi de la caisse (`crush::outline`).
        let round = (1.0 - across.abs().powf(1.0 / 0.15)).max(0.0).powf(0.15);
        Vec3::new(
            c.x + across * half.x,
            c.y - 0.3 * half.y,
            c.z - half.z * round,
        )
    }
}
