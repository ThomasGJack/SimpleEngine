//! `trail.*` : faire suivre un trajet Sillage (`.setrail`) à une entité pendant la partie. L'état
//! est le composant `TrailPlayback`, qui marche aussi posé dans une scène, sans script.

use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;
use se_script::api;
use se_trail::{TrailLibrary, TrailMode, TrailPlayback};
use serde_json::{Value, json};

use crate::{Args, Functions, find, json, set_component};

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "trail",
            "play",
            &[
                ("id", "EntityId"),
                ("path", "string"),
                (
                    "options",
                    "{mode: string?, loop: boolean?, clearance: number?}?",
                ),
            ],
            "",
            "Fait suivre un trajet .setrail à une entité 3D. mode : exact (défaut), inputs (rejoue les commandes d'une voiture) ou mixed (contourne les TrailObstacle, à clearance mètres).",
            "trail.play(self, \"trails/ronde.setrail\", { loop = true })",
        ),
        play,
    ),
    (
        api(
            "trail",
            "stop",
            &[("id", "EntityId")],
            "boolean",
            "L'entité quitte son trajet et reste où elle est ; false si elle n'en suivait pas.",
            "trail.play(self, \"trails/ronde.setrail\")\ntrail.stop(self)",
        ),
        stop,
    ),
    (
        api(
            "trail",
            "state",
            &[("id", "EntityId")],
            "{path: string, status: string, message: string}?",
            "Trajet suivi par une entité, ou nil. status : waiting, following, avoiding, rejoining, finished ou error (message dit pourquoi).",
            "trail.play(self, \"trails/ronde.setrail\")\nlocal trajet = trail.state(self)\nif trajet and trajet.status == \"finished\" then log.info(\"arrivé\") end",
        ),
        state,
    ),
];

fn play(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("id")?;
    let entity = find(world, id)?;
    if world.get::<se_ecs::Transform3d>(entity).is_none() {
        return Err(format!(
            "l'entité {id} n'a pas de Transform3d : un trajet se suit en 3D"
        ));
    }
    let path = a.text("path");
    // Lu tout de suite : l'erreur arrive à la ligne du script.
    world
        .get_resource_mut::<TrailLibrary>()
        .ok_or("aucune partie lancée : lancer le jeu avant de jouer un trajet")?
        .get(path)
        .map_err(|e| e.to_string())?;
    let option = |name: &str| a.value("options").and_then(|o| o.get(name));
    let mode = match option("mode").and_then(Value::as_str) {
        Some(mode) => TrailMode::parse(mode)?,
        None => TrailMode::Exact,
    };
    let mut playback = TrailPlayback::new(path, mode);
    playback.looped = option("loop").and_then(Value::as_bool).unwrap_or(false);
    #[allow(clippy::cast_possible_truncation)]
    if let Some(clearance) = option("clearance").and_then(Value::as_f64) {
        playback.clearance = clearance.max(0.0) as f32;
    }
    set_component(world, registry, id, "TrailPlayback", &playback)?;
    Ok(Value::Null)
}

fn stop(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let entity = find(world, a.id("id")?)?;
    let was = world
        .entity_mut(entity)
        .take::<TrailPlayback>()
        .is_some_and(|p| {
            !matches!(
                p.status,
                se_trail::TrailStatus::Finished | se_trail::TrailStatus::Error
            )
        });
    if was {
        world
            .entity_mut(entity)
            .remove::<se_vehicle::ScriptedMotion>();
    }
    json(was)
}

fn state(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let entity = find(world, a.id("id")?)?;
    Ok(world.get::<TrailPlayback>(entity).map_or(
        Value::Null,
        |p| json!({ "path": p.trail, "status": p.status, "message": p.message }),
    ))
}
