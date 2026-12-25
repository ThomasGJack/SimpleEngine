//! Phase 179 : dix essais de physique de référence, rejoués par le vrai moteur.
//!
//! Les références sont dans `docs/reference-physique` : l'état de chaque objet à chaque image,
//! soixante fois par seconde. Chaque essai est une vraie scène ([`spawn`]), avancée par les
//! systèmes d'un jeu (liquides, vent, physique), puis comparée image par image ([`run`]).
//! L'outil MCP `physics_trials` et les tests passent par la même fonction ; le projet
//! `demos/essais-physique` contient les mêmes scènes, à ouvrir dans l'éditeur.
//!
//! Ce que l'essai impose (coefficient de traînée, eau à 1000 kg/m³, courbe de portance) est
//! écrit sur ses objets ([`se_physics::ImposedDrag`], [`PhysicsTrial`]). Rien n'est changé dans
//! les réglages du moteur.

mod csv;
mod plane;
mod report;
mod scenes;
mod trials;

use glam::Vec3;
use se_command::MatterLibrary;
use se_core::{Engine, FixedStep};
use se_ecs::bevy_ecs::entity::Entity;
use se_ecs::bevy_ecs::query::QueryState;
use se_ecs::bevy_ecs::schedule::IntoScheduleConfigs;
use se_ecs::bevy_ecs::world::World;
use se_ecs::{Camera3d, PhysicsTrial, Transform3d};
use se_physics::{ExternalForce3d, Physics3dConfig, RigidBody3d};

pub use report::{Gap, Kind, TrialLine, TrialReport, table};
pub use scenes::spawn;

/// Matière des essais : l'eau à 1000 kg/m³, à ranger dans `materials/` d'un projet.
pub const TRIAL_WATER: &str = include_str!("../data/eau_essai.semat");

/// Un essai.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trial {
    /// Numéro, de « 01 » à « 10 ».
    pub id: &'static str,
    /// Nom du fichier, sans extension : `scenes/<file>.sescene`, et la vidéo de référence.
    pub file: &'static str,
    /// Titre.
    pub title: &'static str,
    /// Durée comparée (s).
    pub seconds: u32,
}

const fn trial(id: &'static str, file: &'static str, title: &'static str, seconds: u32) -> Trial {
    Trial {
        id,
        file,
        title,
        seconds,
    }
}

/// Les dix essais.
pub const TRIALS: [Trial; 10] = [
    trial("01", "01_chute_vide_air", "Chute libre, vide et air", 7),
    trial("02", "02_rebonds", "Rebonds et restitution", 7),
    trial("03", "03_gravite_mondes", "Même saut, quatre gravités", 7),
    trial("04", "04_frottement", "Poids et frottement", 5),
    trial("05", "05_pente_inertie", "Pente de 10° et inertie", 5),
    trial("06", "06_tir_trainee", "Tir à 45°, effet de l'air", 4),
    trial("07", "07_impact_masse", "Même vitesse, masse différente", 4),
    trial("08", "08_flottaison", "Flottaison", 40),
    trial("09", "09_portance_decollage", "Décollage", 11),
    trial("10", "10_decrochage", "Décrochage de l'aile", 12),
];

/// Cadence de comparaison : celle des CSV et des sous-pas de la physique (Hz).
pub const REFERENCE_RATE: u32 = 60;
/// Cadence d'un jeu (Hz) : l'air et l'eau y sont calculés un pas sur trois.
pub const GAME_RATE: u32 = 20;

/// Essai portant ce numéro : « 4 », « 04 » ou le nom de son fichier.
///
/// # Errors
/// Essai inconnu : la liste des essais.
pub fn find(name: &str) -> Result<&'static Trial, String> {
    let name = name.trim();
    TRIALS
        .iter()
        .find(|t| t.id == name || t.file == name || t.id.trim_start_matches('0') == name)
        .ok_or_else(|| {
            let known: Vec<String> = TRIALS
                .iter()
                .map(|t| format!("{} ({})", t.id, t.title))
                .collect();
            format!(
                "essai « {name} » inconnu ; essais : all, {}",
                known.join(", ")
            )
        })
}

/// Rejoue un essai, ou tous avec `"all"`, à `rate` ticks par seconde ([`REFERENCE_RATE`] ou
/// [`GAME_RATE`]), avec les réglages `config` de la physique.
///
/// # Errors
/// Essai ou cadence inconnus.
pub fn run(name: &str, rate: u32, config: &Physics3dConfig) -> Result<Vec<TrialReport>, String> {
    if rate != REFERENCE_RATE && rate != GAME_RATE {
        return Err(format!(
            "cadence {rate} Hz inconnue ; possibles : {REFERENCE_RATE} (images de référence), \
             {GAME_RATE} (jeu)"
        ));
    }
    let list: Vec<&Trial> = if name == "all" {
        TRIALS.iter().collect()
    } else {
        vec![find(name)?]
    };
    // Essais indépendants : un par cœur.
    se_core::par_map(&list, 1, |_, t| trials::replay(t, rate, config))
        .into_iter()
        .collect()
}

/// Monde vide d'un essai, à `rate` ticks par seconde : liquides, vent et physique d'un jeu.
///
/// # Errors
/// Cadence nulle, ou bibliothèque de matières illisible.
pub fn engine(rate: u32, config: &Physics3dConfig) -> Result<Engine, String> {
    let mut engine = Engine::new(f64::from(rate)).map_err(|e| e.to_string())?;
    let mut library = MatterLibrary::of(&engine.world).map_err(|e| e.to_string())?;
    library
        .add_text("eau_essai.semat", TRIAL_WATER)
        .map_err(|e| e.to_string())?;
    engine.world.insert_resource(MatterLibrary(library));
    se_physics::register_physics3d_components(&mut engine.registry).map_err(|e| e.to_string())?;
    se_liquid::install_liquids(&mut engine);
    install(&mut engine);
    se_wind::install_wind(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, *config);
    Ok(engine)
}

/// Fait vivre les scènes des essais : poussée de « 04 », avion de « 09 » et « 10 ». À installer
/// après les liquides et avant le vent. Sans objet d'essai, le système ne fait rien.
pub fn install(engine: &mut Engine) {
    engine.add_fixed_systems(
        trial_step
            .after(se_liquid::liquid_step)
            .before(se_wind::wind_step)
            .before(se_physics::physics3d_step),
    );
}

/// Force appliquée pendant l'essai « 04 » (N) et sa durée (s).
const PUSH: (Vec3, f32) = (Vec3::new(250.0, 0.0, 0.0), 0.6);

/// Système exclusif : ce que l'essai impose à ses objets pendant ce tick.
pub fn trial_step(world: &mut World, objects: &mut QueryState<(Entity, &'static PhysicsTrial)>) {
    let waiting: Vec<(Entity, PhysicsTrial)> = objects
        .query(world)
        .iter()
        .map(|(e, t)| (e, t.clone()))
        .collect();
    if waiting.is_empty() {
        return;
    }
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut plane = None;
    let (cameras, bodies): (Vec<_>, Vec<_>) = waiting
        .into_iter()
        .partition(|(e, _)| world.get::<Camera3d>(*e).is_some());
    for (entity, trial) in bodies {
        let Some(velocity) = world.get::<RigidBody3d>(entity).map(|b| b.velocity) else {
            continue;
        };
        // Milieu du tick : 50 ms de jeu ne décalent pas l'assiette imposée.
        let middle = trial.time + 0.5 * (dt - dt.min(1.0 / REFERENCE_RATE as f32));
        let force = match trial.trial.as_str() {
            "04" if trial.time < PUSH.1 - 1e-3 => PUSH.0,
            "09" | "10" => {
                let pitch = scenes::pitch(&trial.trial, middle).to_radians();
                if let Some(mut place) = world.get_mut::<Transform3d>(entity) {
                    place.rotation.z = pitch.to_degrees();
                    plane = Some(place.translation);
                }
                plane::force(velocity, pitch, plane::thrust(&trial.trial))
            }
            _ => Vec3::ZERO,
        };
        if let Some(mut external) = world.get_mut::<ExternalForce3d>(entity) {
            external.add(force, Vec3::ZERO);
        } else if let Ok(mut e) = world.get_entity_mut(entity) {
            let mut external = ExternalForce3d::default();
            external.set(force, Vec3::ZERO);
            e.insert(external);
        }
        if let Some(mut clock) = world.get_mut::<PhysicsTrial>(entity) {
            clock.time += dt;
        }
    }
    let Some(plane) = plane else { return };
    for (entity, trial) in cameras {
        let (offset, low) = scenes::film(&trial.trial);
        if let Some(mut place) = world.get_mut::<Transform3d>(entity) {
            place.translation = plane + offset;
            place.translation.y = place.translation.y.max(low);
        }
    }
}
