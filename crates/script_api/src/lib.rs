//! `se_script_api` — phase 136 : le moteur dans les scripts Luau.
//!
//! `se_script` porte l'API de base ; cette crate y ajoute, par [`se_script::ScriptExtensions`],
//! les systèmes que `se_script` ne doit pas connaître :
//!
//! - `physics` : rayons, zones de recherche, vitesses, poussées, gravité ;
//! - `body` : corps des personnages, muscles, chair et chutes de référence (phase 181) ;
//! - `face` : ce que dit et ressent un visage (phase 200) ;
//! - `hands` : prendre, donner, lancer, poser, pousser, tourner (phase 201) ;
//! - `camera` : placer la caméra, suivre une entité, zoomer ;
//! - `cine` : jouer une cinématique `.secine` ; `trail` : suivre un trajet `.setrail` ;
//! - `scene` : niveau suivant, recommencer, retour au menu ;
//! - `ui` : ouvrir un écran `.seui`, lire et changer ses valeurs ;
//! - `nav` : envoyer un personnage quelque part, chercher un chemin ;
//! - `senses` : ce que les PNJ voient, entendent et retiennent ;
//! - `vehicle` : créer un véhicule pièce par pièce, le régler, le réparer.
//! - `save` et `stats` : parties enregistrées, niveaux suivis par le créateur (phase 164) ;
//! - `net` : messages entre le serveur et les joueurs.
//!
//! Chaque fonction est écrite avec sa description ([`ApiSpec`]) : types, documentation et
//! exemple. Installation : [`install`] sur un moteur, [`install_world`] sur un monde miroir
//! sans boucle de jeu (client réseau).

mod body;
pub mod camera;
pub mod cine;
pub mod creator;
mod face;
mod hands;
mod light;
mod loading;
pub mod nav;
pub mod net;
mod physics;
pub mod scene;
mod senses;
mod trail;
pub mod ui;
mod vehicle;

use std::sync::Arc;

use glam::{Vec2, Vec3};
use se_command::{Command, EntityId, entity_by_id};
use se_core::{Engine, PauseWhen, SessionHooks};
use se_ecs::entity::Entity;
use se_ecs::schedule::common_conditions::any_with_component;
use se_ecs::schedule::{IntoScheduleConfigs, SystemCondition};
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, EcsError};
use se_script::{ApiSpec, ScriptExtensions};
use serde::Serialize;
use serde_json::{Map, Value};

pub use camera::{Camera2d, CameraFollow, camera_step};
pub use cine::{CinePlayback, CineStatus, cine_step, start_cinematics};
pub use nav::NavTrip;
pub use net::{NetOutbox, NetRole, OutgoingMessage, receive};
pub use scene::{
    GameScenes, SceneTurn, return_to_first_scene, scene_opened, scene_turn, start_scenes,
    stop_scenes,
};

/// Implémentation d'une fonction : monde, registre, arguments déjà contrôlés.
pub(crate) type Call = fn(&mut World, &ComponentRegistry, &Args<'_>) -> Result<Value, String>;

/// Fonctions d'un module, avec leur description.
pub(crate) type Functions = &'static [(ApiSpec, Call)];

/// Arguments nommés, dont les types ont été contrôlés avant l'appel.
pub(crate) struct Args<'a>(&'a Map<String, Value>);

impl Args<'_> {
    pub(crate) fn value(&self, name: &str) -> Option<&Value> {
        self.0.get(name).filter(|v| !v.is_null())
    }

    pub(crate) fn text(&self, name: &str) -> &str {
        self.value(name).and_then(Value::as_str).unwrap_or_default()
    }

    pub(crate) fn number(&self, name: &str) -> Option<f32> {
        #[allow(clippy::cast_possible_truncation)]
        self.value(name).and_then(Value::as_f64).map(|n| n as f32)
    }

    pub(crate) fn flag(&self, name: &str) -> bool {
        self.value(name).and_then(Value::as_bool).unwrap_or(false)
    }

    pub(crate) fn id(&self, name: &str) -> Result<EntityId, String> {
        self.opt_id(name)?
            .ok_or_else(|| format!("« {name} » : numéro d'entité attendu"))
    }

    pub(crate) fn opt_id(&self, name: &str) -> Result<Option<EntityId>, String> {
        self.value(name)
            .map(|v| {
                v.as_u64()
                    .filter(|n| *n >= 1)
                    .map(EntityId)
                    .ok_or_else(|| format!("« {name} » : numéro d'entité invalide ({v})"))
            })
            .transpose()
    }

    /// Point ou vecteur : 2 ou 3 nombres.
    pub(crate) fn point(&self, name: &str) -> Result<Point, String> {
        self.opt_point(name)?
            .ok_or_else(|| format!("« {name} » : {{ x, y }} ou {{ x, y, z }} attendu"))
    }

    pub(crate) fn opt_point(&self, name: &str) -> Result<Option<Point>, String> {
        self.value(name)
            .map(|v| Point::parse(v).map_err(|e| format!("« {name} » : {e}")))
            .transpose()
    }

    pub(crate) fn vec3(&self, name: &str) -> Result<Vec3, String> {
        match self.point(name)? {
            Point::Space(v) => Ok(v),
            Point::Plane(_) => Err(format!("« {name} » : {{ x, y, z }} attendu")),
        }
    }
}

/// Point 2D ou 3D, selon le nombre de valeurs donné par le script.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Point {
    Plane(Vec2),
    Space(Vec3),
}

impl Point {
    pub(crate) fn parse(value: &Value) -> Result<Self, String> {
        #[allow(clippy::cast_possible_truncation)]
        let numbers: Vec<f32> = value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n.as_f64().map(|n| n as f32))
            .collect();
        match numbers[..] {
            [x, y] => Ok(Self::Plane(Vec2::new(x, y))),
            [x, y, z] => Ok(Self::Space(Vec3::new(x, y, z))),
            _ => Err("{ x, y } ou { x, y, z } attendu".to_owned()),
        }
    }
}

pub(crate) fn json<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// Entité `id`, avec une erreur qui liste les numéros existants.
pub(crate) fn find(world: &mut World, id: EntityId) -> Result<Entity, String> {
    entity_by_id(world, id).map_err(|e| e.to_string())
}

/// Écrit un composant par une commande, comme `entity.set`.
pub(crate) fn set_component<T: Serialize>(
    world: &mut World,
    registry: &ComponentRegistry,
    id: EntityId,
    name: &str,
    value: &T,
) -> Result<(), String> {
    Command::SetComponent {
        id,
        name: name.to_owned(),
        value: json(value)?,
    }
    .apply_forward(world, registry)
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Ajoute les composants et les fonctions Luau, sans système : pour un monde qui n'a pas de
/// boucle de jeu (client réseau). Appeler alors [`camera_step`] à chaque tick de scripts.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install_world(world: &mut World, registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains("Camera2d") {
        registry.register::<Camera2d>("Camera2d")?;
    }
    if !registry.contains("CameraFollow") {
        registry.register::<CameraFollow>("CameraFollow")?;
        registry.link_entities("CameraFollow", |v, map| {
            se_ecs::link_id_or_zero(v.get_mut("target"), map);
        });
    }
    if !registry.contains("CinePlayback") {
        registry.register::<CinePlayback>("CinePlayback")?;
    }
    se_trail::register_trail_components(registry)?;
    if !registry.contains("NavTrip") {
        registry.register::<nav::NavTrip>("NavTrip")?;
    }
    se_nav::register_nav_components(registry)?;
    se_hands::register_hands(registry)?;
    se_senses::register_senses_components(registry)?;
    world.get_resource_or_insert_with(NetRole::default);
    world.get_resource_or_insert_with(NetOutbox::default);
    world.get_resource_or_insert_with(creator::PlayerData::default);
    let mut ext = world
        .remove_resource::<ScriptExtensions>()
        .unwrap_or_default();
    for (spec, call) in [
        physics::FUNCTIONS,
        body::FUNCTIONS,
        face::FUNCTIONS,
        hands::FUNCTIONS,
        camera::FUNCTIONS,
        scene::FUNCTIONS,
        ui::FUNCTIONS,
        nav::FUNCTIONS,
        senses::FUNCTIONS,
        net::FUNCTIONS,
        vehicle::FUNCTIONS,
        cine::FUNCTIONS,
        trail::FUNCTIONS,
        creator::FUNCTIONS,
        loading::FUNCTIONS,
        light::FUNCTIONS,
    ]
    .into_iter()
    .flatten()
    {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_api(
            spec,
            Arc::new(move |world, registry, args| {
                let empty = Map::new();
                call(world, registry, &Args(args.as_object().unwrap_or(&empty)))
            }),
        );
    }
    world.insert_resource(ext);
    world.insert_resource(PauseWhen(ui::pauses_game));
    add_session_hooks(world);
    Ok(())
}

/// Parties rejouables (phase 111) : gravité choisie par un script et tirages de `nav`.
fn add_session_hooks(world: &mut World) {
    let mut hooks = world
        .get_resource_or_insert_with(SessionHooks::default)
        .clone();
    hooks.channel("gravity", physics::read_gravity, physics::write_gravity);
    hooks.channel("scene", scene::read_state, scene::write_state);
    hooks.reset("nav_random", nav::seed_random);
    world.insert_resource(hooks);
}

/// Installe l'API sur un moteur, avec ses systèmes (caméra qui suit, arrivées de `nav`, sens des PNJ). À
/// appeler après [`se_nav::install_nav`] et avant de créer l'hôte de scripts.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install(engine: &mut Engine) -> Result<(), EcsError> {
    install_world(&mut engine.world, &mut engine.registry)?;
    se_senses::install(engine)?;
    engine.add_fixed_systems((ui::report_pending, scene::switch_system).chain());
    engine.add_paused_systems(
        (
            ui::report_pending,
            scene::switch_system,
            se_script::run_scripts,
            creator::run_requests,
        )
            .chain(),
    );
    se_vehicle::install(engine)?;
    engine.add_fixed_systems(
        se_trail::trail_system
            .run_if(
                any_with_component::<se_trail::TrailPlayback>
                    .or_else(any_with_component::<se_trail::TrailRecorder>),
            )
            .before(se_vehicle::vehicle_step_system),
    );
    engine.add_fixed_systems((nav::report_arrivals, camera::follow_system));
    // Après la caméra du jeu : une cinématique la remplace le temps de sa lecture.
    engine.add_fixed_systems(
        cine::cine_system
            .run_if(any_with_component::<CinePlayback>)
            .after(camera::follow_system),
    );
    engine.add_fixed_systems(creator::step);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spec_is_readable() {
        let mut ext = ScriptExtensions::default();
        for (spec, _) in [
            physics::FUNCTIONS,
            body::FUNCTIONS,
            face::FUNCTIONS,
            camera::FUNCTIONS,
            scene::FUNCTIONS,
            ui::FUNCTIONS,
            nav::FUNCTIONS,
            senses::FUNCTIONS,
            net::FUNCTIONS,
            vehicle::FUNCTIONS,
            cine::FUNCTIONS,
            trail::FUNCTIONS,
            creator::FUNCTIONS,
            loading::FUNCTIONS,
            light::FUNCTIONS,
        ]
        .into_iter()
        .flatten()
        {
            let added = ext.add_api(spec, Arc::new(|_, _, _| Ok(Value::Null)));
            assert_eq!(added, Ok(()), "{}.{}", spec.module, spec.name);
        }
    }
}
