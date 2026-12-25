//! Scène jouée telle quelle : une référence sans code.
//!
//! La ligne nomme une scène, une entité, un champ de composant et une durée ; la sonde relève
//! le champ à chaque tick et en tire la valeur demandée.

use std::path::{Path, PathBuf};
use std::time::Instant;

use se_core::{DEFAULT_TICK_RATE, Engine};
use se_ecs::Name;
use se_ecs::bevy_ecs::entity::Entity;
use se_physics::{Physics3dConfig, install_physics3d};
use serde_json::Value;

use super::SCENE;
use crate::file::{Scene, Take};
use crate::probe::{Ask, Curve, Probe, ProbeError, Reading};

/// Pose les systèmes du moteur dans une partie neuve.
pub type Install = fn(&mut Engine) -> Result<(), String>;

/// Voir le module.
pub struct Scenes {
    install: Install,
}

impl Default for Scenes {
    /// Physique 3D seule.
    fn default() -> Self {
        Self::new(|engine| {
            install_physics3d(engine, Physics3dConfig::default()).map_err(|e| e.to_string())
        })
    }
}

impl Scenes {
    /// Sonde dont les parties reçoivent les systèmes posés par `install`.
    #[must_use]
    pub fn new(install: Install) -> Self {
        Self { install }
    }

    fn play(&self, scene: &Scene, file: &Path) -> Result<Reading, String> {
        let mut engine = Engine::new(DEFAULT_TICK_RATE).map_err(|e| e.to_string())?;
        (self.install)(&mut engine)?;
        engine.load_scene(file).map_err(|e| e.to_string())?;
        let entity = find(&mut engine, &scene.entity)?;
        let (component, path) = scene.field.split_once('.').ok_or_else(|| {
            format!(
                "champ « {} » : Composant.champ attendu, par exemple Transform3d.translation.1",
                scene.field
            )
        })?;
        let read = |engine: &Engine| -> Result<f64, String> {
            let value = engine
                .registry
                .get(&engine.world, entity, component)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("« {} » n'a pas de {component}", scene.entity))?;
            field(&value, path).ok_or_else(|| format!("{component} n'a pas de nombre « {path} »"))
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ticks = (scene.seconds * DEFAULT_TICK_RATE).round() as u32;
        let mut points = vec![[0.0, read(&engine)?]];
        let mut spent = 0.0;
        for tick in 1..=ticks {
            let start = Instant::now();
            engine.tick();
            spent += start.elapsed().as_secs_f64() * 1000.0;
            points.push([f64::from(tick) / DEFAULT_TICK_RATE, read(&engine)?]);
        }
        let value = take(scene, &points)?;
        Ok(Reading::new("", value)
            .costing(spent / f64::from(ticks.max(1)), "tick")
            .drawn(Curve {
                x: "temps (s)".to_owned(),
                y: scene.field.clone(),
                measured: points,
                expected: Vec::new(),
            }))
    }
}

fn find(engine: &mut Engine, name: &str) -> Result<Entity, String> {
    let world = &mut engine.world;
    let mut query = world.query::<(Entity, &Name)>();
    let mut names: Vec<String> = Vec::new();
    for (entity, n) in query.iter(world) {
        if n.0 == name {
            return Ok(entity);
        }
        names.push(n.0.clone());
    }
    names.sort();
    names.truncate(20);
    Err(format!(
        "entité « {name} » introuvable ; noms de la scène : {}",
        names.join(", ")
    ))
}

/// Nombre au bout de `path` : clés d'objet et rangs de liste séparés par des points.
fn field(value: &Value, path: &str) -> Option<f64> {
    path.split('.')
        .try_fold(value, |v, key| match v {
            Value::Array(items) => items.get(key.parse::<usize>().ok()?),
            _ => v.get(key),
        })?
        .as_f64()
}

fn take(scene: &Scene, points: &[[f64; 2]]) -> Result<f64, String> {
    let kept: Vec<[f64; 2]> = points
        .iter()
        .copied()
        .filter(|p| p[0] >= scene.from - 1e-9)
        .collect();
    let values = kept.iter().map(|p| p[1]);
    let crossing = |above: bool| {
        kept.windows(2)
            .find(|w| {
                let (a, b) = (w[0][1] - scene.level, w[1][1] - scene.level);
                if above {
                    a <= 0.0 && b > 0.0
                } else {
                    a >= 0.0 && b < 0.0
                }
            })
            .map(|w| {
                // Instant du passage, entre deux ticks.
                let part = (scene.level - w[0][1]) / (w[1][1] - w[0][1]);
                w[0][0] + part * (w[1][0] - w[0][0])
            })
            .ok_or_else(|| {
                format!(
                    "« {} » ne passe jamais {} de {}",
                    scene.field,
                    if above { "au-dessus" } else { "au-dessous" },
                    scene.level
                )
            })
    };
    match scene.take {
        Take::Last => kept
            .last()
            .map(|p| p[1])
            .ok_or_else(|| "aucun relevé".to_owned()),
        Take::Max => Ok(values.fold(f64::NEG_INFINITY, f64::max)),
        Take::Min => Ok(values.fold(f64::INFINITY, f64::min)),
        #[allow(clippy::cast_precision_loss)]
        Take::Mean => Ok(values.sum::<f64>() / kept.len() as f64),
        Take::TimeBelow => crossing(false),
        Take::TimeAbove => crossing(true),
    }
}

impl Probe for Scenes {
    fn name(&self) -> &'static str {
        SCENE
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        for line in ask.lines {
            let Some(scene) = &line.scene else { continue };
            let file = ask
                .assets
                .map_or_else(|| PathBuf::from(&scene.file), |a| a.join(&scene.file));
            let mut reading = self
                .play(scene, &file)
                .map_err(|e| ProbeError::Failed(format!("« {} » : {e}", scene.file)))?;
            line.measure_name().clone_into(&mut reading.measure);
            out.push(reading);
        }
        Ok(out)
    }
}
