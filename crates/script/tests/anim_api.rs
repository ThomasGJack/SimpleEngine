//! Phase 31 : API Luau `anim.*` — un script règle la vitesse du graphe, déclenche un salut,
//! joue une émote et démarre une poignée de main ; l'état reste dans l'ECS.

#![allow(clippy::unwrap_used)]

use se_anim::{AnimGraph, Emote, Interaction, install_anim};
use se_command::{EntityId, entity_by_id};
use se_core::Engine;
use se_ecs::{Model3d, Transform3d};
use se_script::{Script, ScriptHost, register_script_component, run_scripts};

const SCRIPT: &str = r#"--!strict
function on_tick(self: number, dt: number)
    if world.tick() == 1 then
        anim.set_param(self, "vitesse", 1.1)
        anim.trigger(self, "saluer")
        anim.play_emote(self, "salut", {"torse"})
        anim.start_interaction(self, self + 1)
    end
end
"#;

#[test]
fn luau_drives_animation_components() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::temp_dir().join(format!("se_script_anim_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("anim.luau"), SCRIPT).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    se_anim::register_anim_components(&mut engine.registry).unwrap();
    let host = ScriptHost::new(dir.clone(), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    install_anim(&mut engine, &assets, true).unwrap();
    engine.world.spawn((
        Model3d::new("models/personnage.glb"),
        Transform3d::IDENTITY,
        AnimGraph::new("anim/locomotion.seanimgraph"),
        Script::new("anim.luau"),
    ));
    engine.world.spawn((
        Model3d::new("models/personnage.glb"),
        Transform3d::from_xyz(2.0, 0.0, 0.0),
    ));
    engine.run_ticks(3);
    let get = |engine: &mut Engine, id: u64| entity_by_id(&mut engine.world, EntityId(id)).unwrap();
    let a = get(&mut engine, 1);
    let g = engine.world.get::<AnimGraph>(a).unwrap();
    assert_eq!(g.params["vitesse"], 1.1);
    assert_eq!(g.state, "salut", "déclencheur → transition");
    assert_eq!(engine.world.get::<Emote>(a).unwrap().mask, vec!["torse"]);
    let ia = engine.world.get::<Interaction>(a).unwrap();
    assert_eq!(ia.partner, 2);
    assert!(ia.started());
    let _ = std::fs::remove_dir_all(&dir);
}

const PUSH: &str = r#"--!strict
function on_tick(self: number, dt: number)
    if world.tick() == 1 then
        anim.push(self, {x = 0, y = 0, z = 3})
    end
    if world.tick() == 30 then
        log.info("état : " .. anim.ragdoll_state(self))
    end
end
"#;

/// Phase 33 bis : `anim.push` fait tomber le personnage ; l'état vit dans l'ECS.
#[test]
fn luau_pushes_active_ragdoll() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::temp_dir().join(format!("se_script_push_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("push.luau"), PUSH).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    se_anim::register_anim_components(&mut engine.registry).unwrap();
    let host = ScriptHost::new(dir.clone(), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    install_anim(&mut engine, &assets, true).unwrap();
    engine.world.spawn((
        Model3d::new("models/personnage.glb"),
        Transform3d::IDENTITY,
        AnimGraph::new("anim/locomotion.seanimgraph"),
        Script::new("push.luau"),
    ));
    engine.run_ticks(30);
    let e = entity_by_id(&mut engine.world, EntityId(1)).unwrap();
    let rag = engine.world.get::<se_anim::ActiveRagdoll>(e).unwrap();
    assert_eq!(rag.falls, 1, "{:?}", rag.state);
    assert_ne!(rag.state, se_anim::RagdollState::Standing);
    let _ = std::fs::remove_dir_all(&dir);
}
