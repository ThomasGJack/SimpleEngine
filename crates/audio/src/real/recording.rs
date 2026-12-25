//! Un enregistrement du projet, et la même scène calculée : même objet, même chute, même
//! distance.

use std::path::Path;

use glam::Vec3;
use se_matter::Library;
use serde::{Deserialize, Serialize};

use super::analysis::{Clip, Comparison, compare};
use crate::AudioError;
use crate::contact::{BodySpec, Outline, RATE, SoundBody, Substance, Support, step, strike};
use crate::motor::{EngineSound, MotorState, Synth, engine_orders};

/// Objet décrit dans la fiche d'un enregistrement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedBody {
    /// Matériau de la bibliothèque.
    pub material: String,
    /// Côtés (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 3]>,
    /// Rayon (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    /// Hauteur ou longueur d'un objet rond (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Paroi d'un objet creux (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<f32>,
    /// Masse pesée (kg). Défaut : celle de la matière pleine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass: Option<f32>,
}

/// Ce qui a été enregistré.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecordingKind {
    /// Un objet lâché ou frappé.
    Impact {
        /// Objet.
        object: RecordedBody,
        /// Matière du sol.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        floor: Option<String>,
        /// Marteau, à la place du sol.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hammer: Option<RecordedBody>,
        /// Hauteur de chute (m).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        drop: Option<f32>,
        /// Vitesse du choc (m/s), à la place de la hauteur.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed: Option<f32>,
    },
    /// Un pas.
    Step {
        /// Matière du sol.
        floor: String,
        /// Matière de la semelle.
        sole: String,
        /// Poids du marcheur (kg).
        weight: f32,
        /// Vitesse de marche (m/s).
        speed: f32,
    },
    /// Un moteur tenu à un régime.
    Engine {
        /// Réglage du moteur ([`crate::ENGINE_SOUND_PRESETS`]).
        preset: String,
        /// Cylindres du vrai moteur. Défaut : ceux du réglage.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cylinders: Option<u32>,
        /// Régime (tr/min).
        rpm: f32,
        /// Charge (0 à 1).
        #[serde(default)]
        load: f32,
    },
}

/// Fiche d'un enregistrement (`<nom>.toml`, à côté de `<nom>.wav`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    /// Nom.
    pub name: String,
    /// Fichier son, à côté de la fiche.
    pub sound: String,
    /// Qui l'a fait et sous quelle licence. Obligatoire.
    pub source: String,
    /// Du micro à l'objet (m).
    #[serde(default = "one")]
    pub distance: f32,
    /// Le micro est étalonné : pression (Pa) d'un échantillon à pleine échelle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_scale: Option<f32>,
    /// Durée gardée après le choc (s), pour les deux sons : de quoi écarter les rebonds, que
    /// le calcul d'un seul choc n'a pas. Défaut : tout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep: Option<f32>,
    /// Ce qui a été enregistré.
    #[serde(flatten)]
    pub kind: RecordingKind,
}

fn one() -> f32 {
    1.0
}

/// Un enregistrement jugé.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordingCheck {
    /// Fiche.
    pub recording: Recording,
    /// Écarts. `level_db` n'a de sens que si `calibrated`.
    pub comparison: Comparison,
    /// Le niveau peut être comparé.
    pub calibrated: bool,
    /// Moteur : rapport au tour, niveau réel et niveau calculé (dB sous le plus fort).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<[f32; 3]>,
    /// Écart moyen sur ces rapports (dB).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orders_db: Option<f32>,
}

fn wrong(what: impl std::fmt::Display) -> AudioError {
    AudioError::Limit(format!("enregistrement : {what}"))
}

impl RecordedBody {
    fn body(&self, library: &Library) -> Result<SoundBody, AudioError> {
        let outline = match (self.size, self.radius, self.height) {
            (Some(size), ..) => Outline::Box(Vec3::from(size)),
            (None, Some(radius), Some(height)) => Outline::Tube(radius, height),
            (None, Some(radius), None) => Outline::Ball(radius),
            _ => {
                return Err(wrong(
                    "dimensions absentes (size, radius ou radius et height)",
                ));
            }
        };
        let material = library.material(&self.material).map_err(wrong)?;
        let density = Substance::of(material)
            .ok_or_else(|| wrong(format!("« {} » ne sonne pas", self.material)))?
            .density;
        BodySpec {
            material: self.material.clone(),
            outline,
            mass: Some(self.mass.unwrap_or(density * outline.volume())),
            wall: self.wall,
            support: Support::Dropped,
            fill: 0.0,
        }
        .body(library)
        .ok_or_else(|| wrong(format!("« {} » ne sonne pas", self.material)))
    }
}

fn floor(library: &Library, material: &str) -> Result<SoundBody, AudioError> {
    let found = library.material(material).map_err(wrong)?;
    let substance =
        Substance::of(found).ok_or_else(|| wrong(format!("« {material} » ne sonne pas")))?;
    let outline = Outline::Box(Vec3::new(20.0, 0.5, 20.0));
    Ok(SoundBody::new(substance, outline, None, None))
}

impl Recording {
    /// Lit une fiche.
    ///
    /// # Errors
    /// Fichier absent, champ inconnu ou manquant, source vide.
    pub fn load(path: &Path) -> Result<Self, AudioError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| wrong(format!("« {} » : {e}", path.display())))?;
        let recording: Self =
            toml::from_str(&text).map_err(|e| wrong(format!("« {} » : {e}", path.display())))?;
        if recording.source.trim().is_empty() {
            return Err(wrong(format!(
                "« {} » : `source` vide ; écrivez qui l'a fait et sous quelle licence",
                recording.name
            )));
        }
        if !(recording.distance.is_finite() && recording.distance > 0.0) {
            return Err(wrong("`distance` doit être positive (m)"));
        }
        if recording.keep.is_some_and(|k| !(k.is_finite() && k > 0.0)) {
            return Err(wrong("`keep` doit être positif (s)"));
        }
        Ok(recording)
    }

    /// Le même son, calculé, à la même distance (Pa).
    ///
    /// # Errors
    /// Matière ou réglage inconnu, dimensions absentes.
    pub fn compute(&self) -> Result<Clip, AudioError> {
        let library = Library::builtin().map_err(wrong)?;
        let mut samples = match &self.kind {
            RecordingKind::Impact {
                object,
                floor: ground,
                hammer,
                drop,
                speed,
            } => {
                let speed = match (speed, drop) {
                    (Some(v), _) => *v,
                    (None, Some(h)) => (2.0 * 9.81 * h.max(0.0)).sqrt(),
                    _ => return Err(wrong("donnez `drop` (m) ou `speed` (m/s)")),
                };
                let other = match (hammer, ground) {
                    (Some(h), _) => h.body(library)?,
                    (None, Some(g)) => floor(library, g)?,
                    _ => return Err(wrong("donnez `floor` ou `hammer`")),
                };
                strike(&object.body(library)?, &other, speed, 1).pressures()
            }
            RecordingKind::Step {
                floor: ground,
                sole,
                weight,
                speed,
            } => {
                let foot = crate::contact::foot(sole.clone(), *weight)
                    .body(library)
                    .ok_or_else(|| wrong(format!("semelle « {sole} » inconnue")))?;
                let heel = crate::contact::heel_speed(*speed);
                step(&foot, &floor(library, ground)?, heel, 1).pressures()
            }
            RecordingKind::Engine {
                preset, rpm, load, ..
            } => {
                let design = EngineSound::preset(preset).map_err(wrong)?;
                let mut synth = Synth::new(&design);
                synth.set(MotorState {
                    rpm: *rpm,
                    load: *load,
                    ..MotorState::default()
                });
                let mut warm = vec![0.0; RATE as usize / 2];
                synth.render(&mut warm);
                let mut out = vec![0.0; 2 * RATE as usize];
                synth.render(&mut out);
                out
            }
        };
        for s in &mut samples {
            *s /= self.distance;
        }
        Ok(Clip {
            rate: RATE,
            samples,
        })
    }
}

/// Juge le calcul contre un enregistrement. Renvoie aussi les deux sons, pour les écouter.
///
/// # Errors
/// Fiche ou son illisible, matière inconnue.
pub fn check_recording(path: &Path) -> Result<(RecordingCheck, [Clip; 2]), AudioError> {
    let recording = Recording::load(path)?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut real = Clip::load(&folder.join(&recording.sound))?;
    if let Some(full) = recording.full_scale {
        for s in &mut real.samples {
            *s *= full;
        }
    }
    let mut computed = recording.compute()?;
    if let Some(secs) = recording.keep {
        real.keep(secs);
        computed.keep(secs);
    }
    let mut orders = Vec::new();
    if let RecordingKind::Engine {
        preset,
        cylinders,
        rpm,
        ..
    } = &recording.kind
    {
        let count = cylinders
            .or_else(|| EngineSound::preset(preset).ok().map(|d| d.cylinders))
            .unwrap_or(4);
        let measure = |c: &Clip| engine_orders(&c.samples, c.rate, *rpm, count);
        orders = measure(&real)
            .iter()
            .zip(measure(&computed))
            .map(|(r, c)| [r[0], r[1], c[1]])
            .collect();
    }
    let orders_db = (!orders.is_empty()).then(|| {
        // Un rapport 30 dB sous le plus fort ne s'entend plus.
        let heard: Vec<f32> = orders
            .iter()
            .filter(|o| o[1] > -30.0)
            .map(|o| (o[1] - o[2]).abs())
            .collect();
        heard.iter().sum::<f32>() / heard.len().max(1) as f32
    });
    Ok((
        RecordingCheck {
            comparison: compare(&real, &computed),
            calibrated: recording.full_scale.is_some(),
            orders,
            orders_db,
            recording,
        },
        [real, computed],
    ))
}
