//! Un tour chronométré en voiture, comme l'écrirait un créateur : des portes (`Zone` et
//! script) sur la route, un pilote assis au volant. Le script lit `Seated`, range la course
//! dans les données du joueur, et une porte plus fine que le trajet d'un tick n'est pas ratée.
//!
//! Le serveur n'a pas de dossier de ressources : les scripts de la scène tournent quand même.
//!
//! `SE_PORTE=<fichier .luau>` : essayer le script d'un jeu à la place de celui du test.

#![allow(clippy::unwrap_used)]

use glam::Vec2;
use se_command::{EntityId, entity_by_id};
use se_ecs::Transform3d;
use se_net::ServerConfig;
use se_script::Player;
use se_vehicle::workshop::{Place, Wish, edit};
use se_vehicle::{VehicleControls, VehicleState, enter_vehicle};
use serde_json::{Value, json};
use server::GameServer;

const GATE: &str = r#"--!strict
function on_enter(self: EntityId, other: EntityId)
    local seated = entity.get(other, "Seated")
    if seated == nil or seated.seat ~= 0 then return end
    local gate = entity.get(self, "Data")
    local data = entity.get(other, "Data") or {}
    local course = data.course
    if gate.index ~= 0 then
        if course ~= nil and course.next == gate.index and course.vehicle == seated.vehicle then
            course.next = (gate.index + 1) % gate.count
            data.course = course
            entity.set(other, "Data", data)
        end
        return
    end
    local best = if course then course.best else nil
    if course ~= nil and course.next == 0 then
        best = (world.tick() - course.start) / 20
        net.broadcast("tour", { name = entity.get(other, "Player").name, time = best })
    end
    data.course = { start = world.tick(), next = 1, vehicle = seated.vehicle, best = best }
    entity.set(other, "Data", data)
end
"#;

#[test]
fn a_lap_is_timed_at_full_speed() {
    let assets = std::env::temp_dir().join(format!("se_chrono_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    for dir in ["scenes", "scripts"] {
        std::fs::create_dir_all(assets.join(dir)).unwrap();
    }
    let script = std::env::var("SE_PORTE").map_or_else(
        |_| GATE.to_owned(),
        |path| std::fs::read_to_string(path).unwrap(),
    );
    std::fs::write(assets.join("scripts/porte.luau"), script).unwrap();
    let mut entities = vec![json!({
        "Name": "sol", "Transform3d": { "translation": [0, -0.5, 0] },
        "Collider3d": { "shape": { "box": { "half_extents": [50, 0.5, 2000] } } }
    })];
    // Ligne de départ, porte 1, puis la ligne d'arrivée ; 20 cm d'épaisseur.
    for (i, (z, index)) in [(-300.0, 0), (-450.0, 1), (-600.0, 0)].iter().enumerate() {
        entities.push(json!({
            "Name": format!("porte {i}"), "Transform3d": { "translation": [0, 0, z] },
            "Zone": { "size": [16, 8, 0.2], "offset": [0, 3, 0], "detects": ["Player"] },
            "Script": { "path": "scripts/porte.luau" },
            "Data": { "index": index, "count": 2 }
        }));
    }
    let entities: Vec<Value> = entities
        .into_iter()
        .map(|c| json!({ "components": c }))
        .collect();
    let scene = assets.join("scenes/piste.sescene");
    std::fs::write(
        &scene,
        json!({ "version": 2, "entities": entities }).to_string(),
    )
    .unwrap();
    let mut game = GameServer::new(&ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        scene: Some(scene),
        ..ServerConfig::default()
    })
    .unwrap();

    let wish = Wish {
        text: Some("une moto de 200 kg".to_owned()),
        ..Wish::default()
    };
    let place = Place {
        name: "moto".to_owned(),
        at: Vec2::ZERO,
        ..Place::default()
    };
    let world = &mut game.engine.world;
    let (command, id) = edit::create_command(world, wish.design().unwrap().0, &place).unwrap();
    command.apply_forward(world, &game.engine.registry).unwrap();
    let bike = entity_by_id(world, id).unwrap();
    world.entity_mut(bike).insert(VehicleControls {
        throttle: 1,
        ..VehicleControls::default()
    });
    let pilot = world
        .spawn((
            EntityId(90_000),
            Player {
                name: "Ana".to_owned(),
            },
            Transform3d::IDENTITY,
        ))
        .id();
    enter_vehicle(world, pilot, bike, Some(0)).unwrap();

    let state = |game: &GameServer| *game.engine.world.get::<VehicleState>(bike).unwrap();
    let mut crossing = 0.0f32;
    for _ in 0..1200 {
        game.tick();
        let s = state(&game);
        crossing = crossing.max(s.velocity.length());
        if s.position.z < -640.0 {
            break;
        }
    }
    let world = &game.engine.world;
    let data = game.engine.registry.get(world, pilot, "Data").unwrap();
    let host = world.non_send::<se_script::ScriptHost>();
    // Un script peut lire et écrire tout ce que le serveur connaît (animations, ragdoll…).
    let known = &game.engine.registry;
    let missing: Vec<_> = known
        .names()
        .into_iter()
        .filter(|n| !host.registry().contains(n))
        .collect();
    assert!(missing.is_empty(), "inconnus des scripts : {missing:?}");
    let logs: Vec<String> = host.logs.entries().map(|l| format!("{l:?}")).collect();
    println!(
        "{crossing:.0} m/s, {:?}, {data:?}\n{}",
        state(&game).position,
        logs.join("\n")
    );
    assert!(crossing * 0.05 > 0.5, "trop lent pour sauter une porte");
    let best = data.unwrap()["course"]["best"].as_f64().unwrap();
    assert!((3.0..40.0).contains(&best), "{best} s");
    let _ = std::fs::remove_dir_all(&assets);
}
