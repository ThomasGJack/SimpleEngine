//! Simulation à détail variable (phase 184) : un objet mou qui tombe et se pose, calculé à détail
//! variable puis au plus grossier, face au calcul complet.
//! Mesures : « forme/détail/grandeur », par exemple « balle/variable/volume ».

use glam::Vec3;
use se_command::EntityId;
use se_core::Engine;
use se_destruction::{SoftBody, SoftShape, Softs, install_physics_with_destruction};
use se_detail::{DetailSettings, Limit};
use se_ecs::Transform3d;
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig};

use super::timed;
use crate::file::Tolerance;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct SoftDetail;

/// Durée d'un essai (ticks) : chute, rebonds et repos.
const TICKS: u16 = 160;
/// Hauteur de départ (m).
const HEIGHT: f32 = 1.5;
/// Écart accepté sur le volume, et sur la place finale en part de la chute (%).
const SLACK: f64 = 1.0;

const SHAPES: [(&str, ColliderShape3d); 2] = [
    ("balle", ColliderShape3d::Sphere { radius: 0.3 }),
    (
        "bloc",
        ColliderShape3d::Box {
            half_extents: Vec3::new(0.3, 0.2, 0.3),
        },
    ),
];

/// Volume (m³) et place finale.
fn drop(shape: &ColliderShape3d, settings: DetailSettings) -> Result<(f64, Vec3), String> {
    let mut engine = Engine::new(20.0).map_err(|e| e.to_string())?;
    se_physics::register_physics3d_components(&mut engine.registry).map_err(|e| e.to_string())?;
    se_destruction::register_destruction_components(&mut engine.registry)
        .map_err(|e| e.to_string())?;
    se_liquid::install_liquids(&mut engine);
    install_physics_with_destruction(&mut engine, Physics3dConfig::default());
    engine.world.spawn(settings);
    engine.world.spawn((
        EntityId(1),
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(20.0, 0.5, 20.0),
        }),
    ));
    let body = engine
        .world
        .spawn((
            EntityId(2),
            Transform3d::from_xyz(0.0, HEIGHT, 0.0),
            SoftBody {
                young: Some(0.1),
                density: Some(100.0),
                damping: 0.3,
                cells: 6,
                ..SoftBody::new(shape.clone())
            },
        ))
        .id();
    engine.run_ticks(TICKS.into());
    let world = &engine.world;
    let mesh = world.get_resource::<Softs>().and_then(|s| s.mesh(body));
    match (
        mesh,
        world.get::<SoftShape>(body),
        world.get::<Transform3d>(body),
    ) {
        (Some(mesh), Some(shape), Some(at)) => {
            Ok((f64::from(mesh.volume(&shape.points)), at.translation))
        }
        _ => Err("objet mou perdu pendant l'essai".to_owned()),
    }
}

impl Probe for SoftDetail {
    fn name(&self) -> &'static str {
        "detail"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/detail", "crates/destruction", "vendor/rapier"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let full = DetailSettings {
            everything: true,
            ..DetailSettings::default()
        };
        // Une limite que rien ne peut tenir : tout au plus grossier.
        let coarse = DetailSettings {
            limits: vec![Limit {
                of: "soft_bodies".to_owned(),
                ms: 0.001,
            }],
            ..DetailSettings::default()
        };
        let levels = [
            ("complet", full.clone()),
            ("variable", DetailSettings::default()),
            ("grossier", coarse),
        ];
        let mut out = Vec::new();
        for (name, shape) in SHAPES
            .iter()
            .filter(|(name, _)| ask.wants(&format!("{name}/")))
        {
            let (volume, place) = drop(shape, full.clone()).map_err(ProbeError::Failed)?;
            for (level, settings) in &levels {
                let (seen, ms) = timed(|| drop(shape, settings.clone()));
                let (v, at) = seen.map_err(ProbeError::Failed)?;
                let ms = ms / f64::from(TICKS);
                let away = f64::from(at.distance(place) / HEIGHT) * 100.0;
                out.push(
                    Reading::new(format!("{name}/{level}/volume"), v)
                        .expecting(volume)
                        .within(Tolerance::Percent(SLACK))
                        .costing(ms, "tick"),
                );
                out.push(
                    Reading::new(format!("{name}/{level}/place"), away)
                        .expecting(0.0)
                        .within(Tolerance::Absolute(SLACK))
                        .costing(ms, "tick"),
                );
            }
        }
        Ok(out)
    }
}
