//! Phase 138 : Instinct perçoit ce que les sens du PNJ perçoivent et va où ils disent.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use glam::Vec3;
use se_brain::{Brain, BrainSpec, Network, decide_now, install_brains, save_brain};
use se_core::Engine;
use se_ecs::Transform3d;
use se_nav::NavAgent;
use se_script::Player;
use se_senses::Senses;

fn spec(text: &str) -> Result<BrainSpec, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

const HUNTER: &str = r#"
version = 1
name = "chasseur"
hidden = [4]
[[senses]]
kind = "perceived"
scale = 10.0
[[senses]]
kind = "target"
target = "@home"
[[actions]]
kind = "move_to"
targets = ["@perceived"]
"#;

#[test]
fn places_are_checked() {
    let s = spec(HUNTER).unwrap();
    s.validate().unwrap();
    assert!(s.named_targets().is_empty(), "un lieu n'est pas une entité");
    let bad = HUNTER.replace("@home", "@maison");
    let e = spec(&bad).and_then(|s| s.validate().map_err(|e| e.to_string()));
    assert!(e.unwrap_err().contains("@patrol"));
    let costly = HUNTER.replace("kind = \"target\"", "kind = \"nav_direction\"");
    let e = spec(&costly).and_then(|s| s.validate().map_err(|e| e.to_string()));
    assert!(e.unwrap_err().contains("nav_direction"));
}

#[test]
fn each_npc_follows_its_own_perception() {
    let root = std::env::temp_dir().join(format!("se_brain_senses_{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut s = spec(HUNTER).unwrap();
    let net = Network::random(&s, 3);
    save_brain(&root, "chasseur.sebrain", &mut s, &net).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_script::register_script_component(&mut engine.registry).unwrap();
    se_senses::install(&mut engine).unwrap();
    install_brains(&mut engine, root).unwrap();
    let at = |x: f32, z: f32| Transform3d {
        translation: Vec3::new(x, 0.0, z),
        ..Transform3d::default()
    };
    // Deux chasseurs loin l'un de l'autre, une proie devant chacun ; le troisième est seul.
    let mut hunters = Vec::new();
    for x in [0.0, 200.0, 400.0] {
        let hunter = (
            at(x, 0.0),
            Senses::default(),
            Brain::new("chasseur.sebrain"),
            NavAgent::default(),
        );
        hunters.push(engine.world.spawn(hunter).id());
    }
    for x in [0.0, 200.0] {
        engine.world.spawn((at(x, -10.0), Player::default()));
    }
    se_command::assign_ids(&mut engine.world, &engine.registry);
    engine.run_ticks(40);
    let goals: Vec<Option<Vec3>> = hunters
        .iter()
        .map(|h| engine.world.get::<NavAgent>(*h).unwrap().destination)
        .collect();
    let prey = |x: f32| Some(Vec3::new(x, 0.0, -10.0));
    assert_eq!(goals, [prey(0.0), prey(200.0), None]);
    let inputs: BTreeMap<_, _> = decide_now(&mut engine.world, None)
        .into_iter()
        .map(|d| (d.entity, d.inputs))
        .collect();
    // Direction −Z, 10 m / 10, visible, certain ; puis le poste (sur place).
    assert_eq!(
        inputs[&hunters[0]],
        [0.0, -1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(inputs[&hunters[2]][..5], [0.0, 0.0, 4.0, 0.0, 0.0]);
}
