//! Tissu (`se_cloth::living`, phase 189) face à la fiche 14 : drapeau dans le vent du moteur et
//! t-shirt ample d'un coureur.
//!
//! Mesures : « flag7/… » et « flag14/… » (`height`, `reach`, `swing`), sur deux minutes, car le
//! mouvement est chaotique ; « runner/… » (`back_hem`, `back_rise`, `front_hem`, `front_rise`,
//! `back_gap`, `belly`, `inside`).

use glam::Mat4;
use se_cloth::living::trial::{Air, Flag, Runner, flag};
use se_cloth::living::{Loom, Wear};
use se_ecs::Environment;
use se_ecs::world::World;
use se_wind::WindField;

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Durée d'un essai de drapeau (s), dont dix de mise en route.
const SECONDS: f32 = 130.0;
/// Rafales de la fiche à 7 et 14 m/s.
const GUSTS: f32 = 1.3;
/// Foulées du coureur, dont trois de mise en route.
const STRIDES: usize = 8;

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Cloths;

fn fly(speed: f32) -> Result<Flag, ProbeError> {
    let mut world = World::new();
    // 87 % du vent à 10 m reste au milieu du drapeau, à 5,1 m du sol.
    world.spawn(Environment {
        wind: [speed / 0.874, 0.0],
        gusts: GUSTS,
        roughness: 0.05,
        ..Environment::default()
    });
    se_wind::refresh_field(&mut world);
    let field = world
        .get_resource::<WindField>()
        .cloned()
        .ok_or_else(|| ProbeError::Failed("le vent de l'essai manque".to_owned()))?;
    flag(SECONDS, 2, |time, at| {
        let now = field.later(time);
        at.map(|p| now.at(p))
    })
    .map_err(|e| ProbeError::Failed(e.to_string()))
}

impl Probe for Cloths {
    fn name(&self) -> &'static str {
        "cloth"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/cloth/src/living", "crates/wind/src"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        // Longs et indépendants : ensemble.
        let flags = std::thread::scope(|s| {
            let runs: Vec<_> = [("flag7/", 7.0), ("flag14/", 14.0)]
                .into_iter()
                .filter(|(name, _)| ask.wants(name))
                .map(|(name, speed)| (name, s.spawn(move || timed(|| fly(speed)))))
                .collect();
            (runs.into_iter())
                .map(|(name, run)| (name, run.join()))
                .collect::<Vec<_>>()
        });
        let stopped = |_| ProbeError::Failed("le calcul du drapeau s'est arrêté".to_owned());
        for (name, run) in flags {
            let (found, ms) = run.map_err(stopped)?;
            let found = found?;
            for (what, value) in [
                ("height", found.height),
                ("reach", found.reach),
                ("swing", found.swing),
            ] {
                let reading = Reading::new(format!("{name}{what}"), f64::from(value));
                out.push(reading.costing(ms / f64::from(SECONDS), "seconde"));
            }
        }
        if ask.wants("runner/") {
            let failed = |e: se_cloth::ClothError| ProbeError::Failed(e.to_string());
            let runner = Runner::reference().map_err(failed)?;
            let (found, ms) = timed(|| {
                let follow = |loom: &mut Loom, wears: &[Wear], steps, bones: &[Mat4]| {
                    loom.follow(wears, steps, bones);
                };
                runner.run(Air::Headwind, STRIDES, [0, 0], follow)
            });
            let found = found.map_err(failed)?;
            for (what, value) in [
                ("back_hem", found.back_hem[0]),
                ("back_rise", found.back_hem[1]),
                ("front_hem", found.front_hem[0]),
                ("front_rise", found.front_hem[1]),
                ("back_gap", found.gaps[1]),
                ("belly", found.belly),
                ("inside", (-found.deepest).max(0.0) * 10.0),
            ] {
                let reading = Reading::new(format!("runner/{what}"), f64::from(value) * 100.0);
                out.push(reading.costing(ms / STRIDES as f64, "foulée"));
            }
        }
        Ok(out)
    }
}
