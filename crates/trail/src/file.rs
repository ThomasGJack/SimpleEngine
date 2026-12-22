//! Format `.setrail` : un trajet enregistré ou généré (JSON versionné, lisible).
//!
//! Un échantillon par tick du pas fixe : position, rotation (degrés, convention de
//! `Transform3d`), vitesse et entrées de conduite. Les véhicules gardent en plus leur état
//! physique de départ, pour la relecture exacte par les entrées.

use std::path::Path;

use glam::{DVec3, Vec3};
use se_vehicle::VehicleState;
use serde::{Deserialize, Serialize};

use crate::TrailError;

/// Version du format `.setrail` écrite par ce moteur.
pub const TRAIL_VERSION: u32 = 1;
/// Extension des fichiers de trajet.
pub const TRAIL_EXTENSION: &str = "setrail";

/// Ce que le trajet fait bouger (règle la rotation des trajets générés).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrailKind {
    /// Voiture, moto, bateau, cheval : cap seulement.
    #[default]
    Vehicle,
    /// Personnage à pied.
    Npc,
    /// Hélicoptère ou avion : cap, tangage et roulis dans les virages.
    Helicopter,
    /// Caméra de cinématique : cap et tangage vers le point suivant.
    Camera,
    /// Autre objet.
    Other,
}

impl TrailKind {
    /// Toutes les sortes.
    pub const ALL: [Self; 5] = [
        Self::Vehicle,
        Self::Npc,
        Self::Helicopter,
        Self::Camera,
        Self::Other,
    ];

    /// Nom en texte (`vehicle`, `npc`…).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Vehicle => "vehicle",
            Self::Npc => "npc",
            Self::Helicopter => "helicopter",
            Self::Camera => "camera",
            Self::Other => "other",
        }
    }

    /// Lit un nom.
    ///
    /// # Errors
    /// Nom inconnu (la liste des noms est dans le message).
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|k| k.name() == name)
            .ok_or_else(|| {
                format!(
                    "sorte de trajet « {name} » inconnue ; sortes : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }
}

/// Entrées de conduite d'un tick (mêmes axes que `VehicleControls`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrailInputs {
    /// Braquage −1, 0, 1.
    pub steer: i8,
    /// Gaz −1, 0, 1.
    pub throttle: i8,
    /// Boutons (bits de `se_vehicle::controls`).
    pub buttons: u8,
}

impl TrailInputs {
    /// Aucune entrée.
    #[must_use]
    pub fn is_neutral(&self) -> bool {
        *self == Self::default()
    }
}

/// Un échantillon (un tick).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrailSample {
    /// Position (m), exacte même loin du centre du monde.
    #[serde(rename = "p")]
    pub position: [f64; 3],
    /// Rotation en degrés (X, Y, Z ; appliquée Y, X, Z comme `Transform3d`).
    #[serde(rename = "r", default)]
    pub rotation: [f32; 3],
    /// Vitesse (m/s).
    #[serde(rename = "v", default)]
    pub speed: f32,
    /// Entrées de conduite.
    #[serde(rename = "i", default, skip_serializing_if = "TrailInputs::is_neutral")]
    pub inputs: TrailInputs,
}

impl TrailSample {
    /// Position en `DVec3`.
    #[must_use]
    pub fn pos(&self) -> DVec3 {
        DVec3::from(self.position)
    }

    /// Rotation en `Vec3` (degrés).
    #[must_use]
    pub fn rot(&self) -> Vec3 {
        Vec3::from(self.rotation)
    }
}

/// Un trajet complet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrailFile {
    /// Version du format ([`TRAIL_VERSION`]).
    pub version: u32,
    /// Nom affiché.
    #[serde(default)]
    pub name: String,
    /// Ce que le trajet fait bouger.
    #[serde(default)]
    pub kind: TrailKind,
    /// Ticks par seconde des échantillons (20 au serveur).
    pub tick_rate: f32,
    /// Origine : `recorded` (enregistré) ou `generated` (points de passage).
    #[serde(default)]
    pub source: String,
    /// État physique du véhicule avant le premier échantillon (relecture par les entrées).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_state: Option<VehicleState>,
    /// Un échantillon par tick.
    pub samples: Vec<TrailSample>,
}

impl TrailFile {
    /// Trajet vide.
    #[must_use]
    pub fn new(name: &str, kind: TrailKind, tick_rate: f32) -> Self {
        Self {
            version: TRAIL_VERSION,
            name: name.to_owned(),
            kind,
            tick_rate,
            source: "recorded".into(),
            start_state: None,
            samples: Vec::new(),
        }
    }

    /// Vérifie la cohérence (version, cadence, nombres finis).
    ///
    /// # Errors
    /// Ce qui ne va pas, avec l'indice de l'échantillon fautif.
    pub fn validate(&self) -> Result<(), TrailError> {
        if !(self.tick_rate.is_finite() && (1.0..=240.0).contains(&self.tick_rate)) {
            return Err(TrailError::Invalid(format!(
                "cadence {} ticks/s hors limites (1 à 240)",
                self.tick_rate
            )));
        }
        if self.samples.is_empty() {
            return Err(TrailError::Invalid(
                "aucun échantillon (au moins 1 attendu)".into(),
            ));
        }
        for (i, s) in self.samples.iter().enumerate() {
            let finite = s
                .position
                .iter()
                .chain(&s.rotation)
                .chain(std::iter::once(&s.speed))
                .all(|v| v.is_finite());
            if !finite {
                return Err(TrailError::Invalid(format!(
                    "échantillon {i} : nombre non fini (NaN ou infini)"
                )));
            }
        }
        Ok(())
    }

    /// Lit un JSON.
    ///
    /// # Errors
    /// JSON invalide, version inconnue, contenu incohérent.
    pub fn from_json(text: &str, path: &str) -> Result<Self, TrailError> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| TrailError::Json {
                path: path.to_owned(),
                reason: e.to_string(),
            })?;
        let found = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as u32;
        if found == 0 || found > TRAIL_VERSION {
            return Err(TrailError::Version {
                path: path.to_owned(),
                found,
                supported: TRAIL_VERSION,
            });
        }
        let file: Self = serde_json::from_value(value).map_err(|e| TrailError::Json {
            path: path.to_owned(),
            reason: e.to_string(),
        })?;
        file.validate()?;
        Ok(file)
    }

    /// Lit un fichier `.setrail`.
    ///
    /// # Errors
    /// Fichier absent ou invalide.
    pub fn load(path: &Path) -> Result<Self, TrailError> {
        let shown = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|e| TrailError::Io {
            path: shown.clone(),
            reason: e.to_string(),
        })?;
        Self::from_json(&text, &shown)
    }

    /// JSON lisible (un échantillon par ligne).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut head = serde_json::to_value(self).unwrap_or_default();
        if let Some(map) = head.as_object_mut() {
            map.remove("samples");
        }
        let head = serde_json::to_string_pretty(&head).unwrap_or_default();
        let head = head.trim_end().trim_end_matches('}').trim_end();
        let lines: Vec<String> = self
            .samples
            .iter()
            .map(|s| format!("    {}", serde_json::to_string(s).unwrap_or_default()))
            .collect();
        let sep = if head.ends_with('{') { "" } else { "," };
        format!(
            "{head}{sep}\n  \"samples\": [\n{}\n  ]\n}}\n",
            lines.join(",\n")
        )
    }

    /// Durée en secondes.
    #[must_use]
    pub fn duration(&self) -> f32 {
        self.samples.len().saturating_sub(1) as f32 / self.tick_rate
    }

    /// Longueurs cumulées le long du trajet (m), une par échantillon.
    #[must_use]
    pub fn cumulative_lengths(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.samples.len());
        let mut total = 0.0;
        let mut last: Option<DVec3> = None;
        for s in &self.samples {
            if let Some(prev) = last {
                total += prev.distance(s.pos()) as f32;
            }
            out.push(total);
            last = Some(s.pos());
        }
        out
    }

    /// Longueur totale (m).
    #[must_use]
    pub fn length(&self) -> f32 {
        self.cumulative_lengths().last().copied().unwrap_or(0.0)
    }

    /// Échantillon interpolé au tick (fractionnaire) `t` depuis le début, borné au trajet.
    #[must_use]
    pub fn sample_at(&self, t: f32) -> Option<TrailSample> {
        let last = self.samples.len().checked_sub(1)?;
        let t = t.clamp(0.0, last as f32);
        let i = (t.floor() as usize).min(last);
        let j = (i + 1).min(last);
        Some(lerp_sample(
            &self.samples[i],
            &self.samples[j],
            t - i as f32,
        ))
    }

    /// Point, rotation et vitesse à la distance `s` (m) le long du trajet, avec la
    /// direction (unitaire, dans le plan au sol si le trajet y reste).
    #[must_use]
    pub fn at_distance(&self, lengths: &[f32], s: f32) -> Option<(TrailSample, Vec3)> {
        let last = self.samples.len().checked_sub(1)?;
        if last == 0 {
            return Some((self.samples[0], Vec3::NEG_Z));
        }
        let total = lengths.get(last).copied().unwrap_or(0.0);
        let s = s.clamp(0.0, total);
        // Premier segment dont la fin dépasse `s`.
        let j = lengths.partition_point(|l| *l < s).clamp(1, last);
        let i = j - 1;
        let seg = (lengths[j] - lengths[i]).max(1e-6);
        let f = ((s - lengths[i]) / seg).clamp(0.0, 1.0);
        let a = &self.samples[i];
        let b = &self.samples[j];
        let dir = (b.pos() - a.pos()).as_vec3().normalize_or(Vec3::NEG_Z);
        Some((lerp_sample(a, b, f), dir))
    }

    /// Trajet généré par des points de passage (l'IA, l'éditeur) : courbe de Catmull-Rom
    /// parcourue à `speeds` m/s (une vitesse par point, ou une seule pour tout le trajet),
    /// un échantillon par tick, rotation suivant la direction.
    ///
    /// # Errors
    /// Moins de 2 points, vitesse nulle ou négative, nombres non finis.
    pub fn from_waypoints(
        name: &str,
        kind: TrailKind,
        tick_rate: f32,
        points: &[DVec3],
        speeds: &[f32],
    ) -> Result<Self, TrailError> {
        if points.len() < 2 {
            return Err(TrailError::Invalid(format!(
                "{} point(s) de passage : au moins 2 attendus",
                points.len()
            )));
        }
        if speeds.is_empty() || (speeds.len() != 1 && speeds.len() != points.len()) {
            return Err(TrailError::Invalid(format!(
                "{} vitesse(s) pour {} points : 1 ou {} attendues",
                speeds.len(),
                points.len(),
                points.len()
            )));
        }
        if let Some(v) = speeds.iter().find(|v| !(v.is_finite() && **v > 0.05)) {
            return Err(TrailError::Invalid(format!(
                "vitesse {v} m/s refusée (positive attendue)"
            )));
        }
        if !points.iter().all(|p| p.is_finite()) {
            return Err(TrailError::Invalid("point de passage non fini".into()));
        }
        // Le tracé se calcule près de son départ : exact partout dans le monde.
        let start = points[0];
        let points: Vec<Vec3> = points.iter().map(|p| (*p - start).as_vec3()).collect();
        let speed_at = |i: usize| speeds.get(i).copied().unwrap_or(speeds[0]);
        // Courbe densément échantillonnée : (point, vitesse) puis parcours à vitesse donnée.
        let mut dense: Vec<(Vec3, f32)> = Vec::new();
        const STEPS: usize = 24;
        for i in 0..points.len() - 1 {
            let p0 = points[i.saturating_sub(1)];
            let p1 = points[i];
            let p2 = points[i + 1];
            let p3 = points[(i + 2).min(points.len() - 1)];
            for k in 0..STEPS {
                let t = k as f32 / STEPS as f32;
                let v = speed_at(i) + (speed_at(i + 1) - speed_at(i)) * t;
                dense.push((catmull_rom(p0, p1, p2, p3, t), v));
            }
        }
        let end = points.len() - 1;
        dense.push((points[end], speed_at(end)));
        let mut lengths = vec![0.0f32];
        for w in dense.windows(2) {
            let l = lengths.last().copied().unwrap_or(0.0) + w[0].0.distance(w[1].0);
            lengths.push(l);
        }
        let total = lengths.last().copied().unwrap_or(0.0);
        let dt = 1.0 / tick_rate;
        let mut s = 0.0f32;
        let mut positions = Vec::new();
        let mut velocities = Vec::new();
        loop {
            let j = lengths
                .partition_point(|l| *l < s)
                .clamp(1, dense.len() - 1);
            let i = j - 1;
            let f = ((s - lengths[i]) / (lengths[j] - lengths[i]).max(1e-6)).clamp(0.0, 1.0);
            let p = dense[i].0.lerp(dense[j].0, f);
            let v = dense[i].1 + (dense[j].1 - dense[i].1) * f;
            positions.push(p);
            velocities.push(v);
            if s >= total || positions.len() > 200_000 {
                break;
            }
            s = (s + v * dt).min(total);
        }
        let mut file = Self::new(name, kind, tick_rate);
        file.source = "generated".into();
        let mut last_yaw = 0.0f32;
        for (k, p) in positions.iter().enumerate() {
            let next = positions.get(k + 1).copied();
            let prev = k.checked_sub(1).map(|i| positions[i]);
            let dir = match (prev, next) {
                (_, Some(n)) if n.distance(*p) > 1e-4 => n - *p,
                (Some(q), _) if p.distance(q) > 1e-4 => *p - q,
                _ => Vec3::ZERO,
            };
            let yaw = if dir.x.abs() + dir.z.abs() > 1e-5 {
                (-dir.x).atan2(-dir.z)
            } else {
                last_yaw
            };
            let turn = wrap_angle(yaw - last_yaw) * tick_rate;
            last_yaw = yaw;
            let flat = Vec3::new(dir.x, 0.0, dir.z).length();
            let pitch = match kind {
                TrailKind::Camera | TrailKind::Helicopter if flat + dir.y.abs() > 1e-5 => {
                    dir.y.atan2(flat)
                }
                _ => 0.0,
            };
            let roll = if kind == TrailKind::Helicopter {
                (-turn * 0.35).clamp(-0.6, 0.6)
            } else {
                0.0
            };
            file.samples.push(TrailSample {
                position: stored(start + p.as_dvec3()),
                rotation: [pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees()],
                speed: velocities[k],
                inputs: TrailInputs::default(),
            });
        }
        file.validate()?;
        Ok(file)
    }
}

/// Position écrite dans un trajet, au centième de millimètre.
pub(crate) fn stored(p: DVec3) -> [f64; 3] {
    p.to_array().map(|x| (x * 1e5).round() / 1e5)
}

fn catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (p2 - p0) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3)
}

/// Angle ramené dans ]−π, π].
#[must_use]
pub fn wrap_angle(a: f32) -> f32 {
    let two_pi = std::f32::consts::TAU;
    let mut a = a % two_pi;
    if a > std::f32::consts::PI {
        a -= two_pi;
    } else if a <= -std::f32::consts::PI {
        a += two_pi;
    }
    a
}

/// Interpolation d'angles en degrés par le plus court chemin.
#[must_use]
pub fn lerp_degrees(a: f32, b: f32, f: f32) -> f32 {
    let d = wrap_angle((b - a).to_radians()).to_degrees();
    a + d * f
}

fn lerp_sample(a: &TrailSample, b: &TrailSample, f: f32) -> TrailSample {
    let rot = [0, 1, 2].map(|k| lerp_degrees(a.rotation[k], b.rotation[k], f));
    TrailSample {
        position: a.pos().lerp(b.pos(), f64::from(f)).to_array(),
        rotation: rot,
        speed: a.speed + (b.speed - a.speed) * f,
        inputs: if f < 0.5 { a.inputs } else { b.inputs },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn json_round_trip_and_errors() {
        let file = TrailFile::from_waypoints(
            "boucle",
            TrailKind::Vehicle,
            20.0,
            &[
                DVec3::ZERO,
                DVec3::new(0.0, 0.0, -50.0),
                DVec3::new(30.0, 0.0, -80.0),
            ],
            &[15.0],
        )
        .unwrap();
        let text = file.to_json();
        assert!(text.contains("\"version\": 1"));
        let back = TrailFile::from_json(&text, "boucle.setrail").unwrap();
        assert_eq!(back, file);
        let err = TrailFile::from_json(&text.replace("\"version\": 1", "\"version\": 9"), "x")
            .unwrap_err()
            .to_string();
        assert!(err.contains("version 9"), "{err}");
        let err = TrailFile::from_waypoints("x", TrailKind::Npc, 20.0, &[DVec3::ZERO], &[1.0])
            .unwrap_err()
            .to_string();
        assert!(err.contains("au moins 2"), "{err}");
    }

    #[test]
    fn generated_trail_follows_speed_and_heading() {
        let file = TrailFile::from_waypoints(
            "droit",
            TrailKind::Vehicle,
            20.0,
            &[DVec3::ZERO, DVec3::new(0.0, 0.0, -100.0)],
            &[10.0],
        )
        .unwrap();
        // 100 m à 10 m/s, 20 ticks/s : ≈ 200 ticks.
        assert!(
            (file.samples.len() as i32 - 201).abs() <= 2,
            "{}",
            file.samples.len()
        );
        assert!((file.duration() - 10.0).abs() < 0.15);
        // Vers −Z : cap 0.
        assert!(file.samples[10].rotation[1].abs() < 0.01);
        let mid = file.sample_at(100.5).unwrap();
        assert!((mid.position[2] + 50.25).abs() < 0.1, "{mid:?}");
        let lengths = file.cumulative_lengths();
        let (at, dir) = file.at_distance(&lengths, 30.0).unwrap();
        assert!((at.position[2] + 30.0).abs() < 1e-3);
        assert!(dir.distance(Vec3::NEG_Z) < 1e-4);
    }

    #[test]
    fn helicopter_banks_in_turns() {
        let file = TrailFile::from_waypoints(
            "virage",
            TrailKind::Helicopter,
            20.0,
            &[
                DVec3::new(0.0, 30.0, 0.0),
                DVec3::new(0.0, 30.0, -60.0),
                DVec3::new(60.0, 40.0, -60.0),
            ],
            &[20.0],
        )
        .unwrap();
        let max_roll = file
            .samples
            .iter()
            .map(|s| s.rotation[2].abs())
            .fold(0.0, f32::max);
        assert!(max_roll > 5.0, "roulis max {max_roll}");
    }

    #[test]
    fn angle_interpolation_takes_shortest_path() {
        assert!((lerp_degrees(170.0, -170.0, 0.5).abs() - 180.0).abs() < 1e-3);
        assert!((lerp_degrees(10.0, 30.0, 0.5) - 20.0).abs() < 1e-4);
    }
}
