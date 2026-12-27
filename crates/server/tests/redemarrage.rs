//! Un serveur arrêté puis relancé avec son instantané retrouve le monde tel qu'il était, quelle
//! que soit la sorte d'objet : chaque composant connu du serveur est posé, sauvé et relu.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use glam::Vec3;
use se_ecs::{Name, Transform3d};
use se_net::{Replicated, ServerConfig};
use serde_json::{Value, json};
use server::{GameServer, ServerSetup};

/// Composants qui règlent toute la partie : posés, ils changeraient le reste de l'essai.
const WHOLE_GAME: &[&str] = &["Player", "LivingCity", "RaceGame", "TrackPoint"];

fn state(game: &mut GameServer) -> BTreeMap<String, BTreeMap<String, Value>> {
    let registry = game.engine.registry.clone();
    let world = &mut game.engine.world;
    let named: Vec<_> = world
        .query::<(se_ecs::entity::Entity, &Name)>()
        .iter(world)
        .map(|(e, n)| (n.0.clone(), e))
        .collect();
    named
        .into_iter()
        .map(|(name, e)| {
            let parts = registry
                .names()
                .into_iter()
                .filter_map(|c| Some((c.to_owned(), registry.get(world, e, c).ok()??)))
                .collect();
            (name, parts)
        })
        .collect()
}

#[test]
fn every_kind_of_object_survives_a_restart() {
    let dir = std::env::temp_dir().join(format!("se-redemarrage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = ServerConfig {
        port: 0,
        player_model: Some("@capsule".into()),
        ..ServerConfig::default()
    };
    let mut game = GameServer::new(&config).unwrap();
    let registry = game.engine.registry.clone();
    let mut not_tried = Vec::new();
    for (i, name) in registry.names().into_iter().enumerate() {
        if WHOLE_GAME.contains(&name) || name == "Name" || name.starts_with("Transform") {
            continue;
        }
        let at = Vec3::new((i % 20) as f32 * 6.0, 3.0, (i / 20) as f32 * 6.0);
        let mut e = game.engine.world.spawn((
            Name::new(name),
            Transform3d::from_xyz(at.x, at.y, at.z),
            Replicated,
        ));
        let value = match name {
            "Collider3d" => json!({"shape": {"sphere": {"radius": 0.5}}}),
            "Data" => json!({"or": 12, "sac": ["épée"]}),
            "NetAudible" | "NetImportance" | "NetReach" => json!(30.0),
            "AudioEmitter" => json!({"sound": "audio/pluie.ogg", "volume": 0.3}),
            "Creature" | "Monster" => json!({"kind": "loup"}),
            "GrassField" => json!({"area": [4.0, 6.0]}),
            "Health" => json!({"current": 40.0, "max": 100.0}),
            "LiquidTank" => json!({
                "size": [1.0, 1.0, 1.0], "layers": [{"liquid": "water", "volume": 0.5}]
            }),
            "MachinePart" => json!({"part": {"motor": {"watts": 500.0, "rpm": 300.0}}}),
            "Maille" | "Model3d" => json!({"model": "@cube"}),
            "MusicTrigger" => json!({"state": "calme", "radius": 5.0}),
            "NavSurface" => json!({"half_extents": [3.0, 0.1, 3.0]}),
            "NpcPlace" => json!({"tag": "marché"}),
            "RealMaterial" => json!({"material": "oak"}),
            "ReverbZone" => json!({"size": [8.0, 4.0, 8.0], "preset": "hall"}),
            "Rubble" => json!({"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}}),
            "Rope" => json!({"to_anchor": [2.0, 0.0, 0.0], "length": 2.5}),
            "Script" => json!({"path": "absent.luau"}),
            "SoftBody" => json!({"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}}),
            "Sprite" => json!({"image": "sprites/arbre.png"}),
            "SpriteAnimation" => json!({"anim": "sprites/piece.seanim"}),
            "UiLabel" => json!({"text": "Bienvenue"}),
            "Vehicle" => json!({"params": {}}),
            "VehicleDamage" => json!({
                "dents": [{"at": [0.1, 0.2, -2.2], "push": [0.0, 0.0, 1.0],
                           "depth": 0.4, "width": 0.8, "height": 0.6}],
                "broken": ["headlight_l"], "loose": ["hood"], "gone": ["bumper_front"],
                "cracks": [[0.1, 0.6, -0.7]], "engine": "smoke"
            }),
            "VehicleDebris" => json!({
                "model": "@cube", "tint": [1.0, 0.2, 0.1, 1.0], "part": "door_fl",
                "missing": ["window_fl"], "seat": [-0.9, 0.0, -0.3], "dents": [],
                "center": [0.0, 0.3, 0.0]
            }),
            "Wallet" => json!({"coins": 250}),
            "Water" => json!({"size": [6.0, 6.0]}),
            "Weapon" => json!({"damage": 10.0}),
            "WetFilm" => json!({"liquid": "water"}),
            _ => json!({}),
        };
        if let Err(why) = registry.insert(&mut e, name, value) {
            not_tried.push(format!("{name} : {why}"));
            e.despawn();
        }
    }
    println!(
        "sans valeur par défaut, non essayés :\n{}",
        not_tried.join("\n")
    );
    for _ in 0..40 {
        game.engine.tick();
    }
    let stopped = game.engine.disabled_systems();
    assert!(stopped.is_empty(), "systèmes arrêtés : {stopped:?}");
    let before = state(&mut game);
    game.shutdown_for_update("mise à jour", &dir).unwrap();

    let mut back = GameServer::with_setup(
        &config,
        ServerSetup {
            restore: Some(&dir),
            ..ServerSetup::default()
        },
    )
    .unwrap();
    assert!(back.restored);
    let after = state(&mut back);
    let mut lost = Vec::new();
    for (name, parts) in &before {
        let found = after.get(name);
        for (component, value) in parts {
            let now = found.and_then(|f| f.get(component));
            if now != Some(value) {
                lost.push(format!("{name}.{component} : {value} → {now:?}"));
            }
        }
    }
    assert!(
        lost.is_empty(),
        "perdu au redémarrage :\n{}",
        lost.join("\n")
    );
    let _ = std::fs::remove_dir_all(&dir);
}
