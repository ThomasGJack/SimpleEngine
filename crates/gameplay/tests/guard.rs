//! Phase 138, critère de validation : un garde entend un pas, cherche, perd le joueur caché
//! derrière un mur, puis abandonne et reprend son poste.

#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_command::{EntityId, SenseEvent, Signal, Signals, assign_ids};
use se_core::Engine;
use se_ecs::Transform3d;
use se_gameplay::{GameData, GameplayConfig, install};
use se_nav::{CrowdSettings, NavConfig, build_nav_world, install_nav};
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig, install_physics3d};
use se_script::Player;
use se_senses::{Mood, NoiseMaker, Perception, Senses};
use serde_json::json;

fn block(engine: &mut Engine, center: Vec3, half: Vec3) {
    engine.world.spawn((
        Transform3d {
            translation: center,
            ..Transform3d::default()
        },
        Collider3d::new(ColliderShape3d::Box { half_extents: half }),
    ));
}

struct Scene {
    engine: Engine,
    guard: Entity,
    player: Entity,
    guard_id: EntityId,
    player_id: EntityId,
}

/// Cour de 80 m, un long mur en travers, une remise en U plus loin derrière.
fn scene() -> Scene {
    let mut engine = Engine::new(20.0).unwrap();
    se_script::register_script_component(&mut engine.registry).unwrap();
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    install_nav(&mut engine).unwrap();
    let root = std::env::temp_dir().join("se_guard_none");
    let errors = install(&mut engine, GameplayConfig::new(root)).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    se_senses::install(&mut engine).unwrap();
    block(
        &mut engine,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(40.0, 0.5, 40.0),
    );
    block(
        &mut engine,
        Vec3::new(0.0, 1.5, 0.0),
        Vec3::new(12.0, 1.5, 0.2),
    );
    // Deux murets partent du mur vers le nord : de quoi disparaître deux fois.
    for x in [9.0, -2.0] {
        block(
            &mut engine,
            Vec3::new(x, 1.5, -9.0),
            Vec3::new(0.2, 1.5, 6.0),
        );
    }
    // La remise s'ouvre vers le nord : du mur, on n'en voit que le dos.
    block(
        &mut engine,
        Vec3::new(-8.0, 1.5, -20.0),
        Vec3::new(3.0, 1.5, 0.2),
    );
    block(
        &mut engine,
        Vec3::new(-11.0, 1.5, -22.0),
        Vec3::new(0.2, 1.5, 2.2),
    );
    block(
        &mut engine,
        Vec3::new(-5.0, 1.5, -22.0),
        Vec3::new(0.2, 1.5, 2.2),
    );
    let guard = engine
        .world
        .spawn((
            Transform3d {
                translation: Vec3::new(0.0, 0.0, 10.0),
                // Dos au joueur : il regarde vers +Z.
                rotation: Vec3::new(0.0, 180.0, 0.0),
                ..Transform3d::default()
            },
            Senses::default(),
        ))
        .id();
    let player = engine
        .world
        .spawn((
            Transform3d {
                translation: Vec3::new(8.0, 0.0, 4.0),
                ..Transform3d::default()
            },
            Player::default(),
        ))
        .id();
    assign_ids(&mut engine.world, &engine.registry);
    let brain = engine.world.resource::<GameData>().npc_brains["sentinelle"].clone();
    let npc: se_gameplay::Npc = serde_json::from_value(json!({ "brain": brain.id })).unwrap();
    engine.world.entity_mut(guard).insert(npc);
    let config = NavConfig {
        min: [-38.0, -38.0],
        max: [38.0, 38.0],
        ..NavConfig::default()
    };
    build_nav_world(&mut engine.world, config, CrowdSettings::default()).unwrap();
    let guard_id = *engine.world.get::<EntityId>(guard).unwrap();
    let player_id = *engine.world.get::<EntityId>(player).unwrap();
    Scene {
        engine,
        guard,
        player,
        guard_id,
        player_id,
    }
}

impl Scene {
    fn at(&self, e: Entity) -> Vec3 {
        self.engine.world.get::<Transform3d>(e).unwrap().translation
    }

    fn mind(&self) -> Perception {
        self.engine
            .world
            .get::<Perception>(self.guard)
            .cloned()
            .unwrap_or_default()
    }

    /// Fait avancer le joueur vers `to` pendant un tick.
    fn step(&mut self, to: Option<(Vec3, f32)>) {
        if let Some((to, speed)) = to {
            let mut t = self
                .engine
                .world
                .get_mut::<Transform3d>(self.player)
                .unwrap();
            t.translation = t.translation.move_towards(to, speed * 0.05);
        }
        self.engine.run_ticks(1);
    }

    /// Le joueur va vers `to` ; s'arrête à l'arrivée ou dès que `until` est vrai.
    fn walk(&mut self, to: Vec3, speed: f32, until: impl Fn(&Self) -> bool) {
        while self.at(self.player).distance(to) > 0.01 && !until(self) {
            self.step(Some((to, speed)));
        }
    }

    fn events(&self) -> Vec<(SenseEvent, Option<EntityId>)> {
        self.engine
            .world
            .resource::<Signals>()
            .since(0)
            .0
            .filter_map(|s| match s {
                Signal::Sense {
                    entity,
                    event,
                    other,
                    ..
                } if *entity == self.guard_id => Some((*event, *other)),
                _ => None,
            })
            .collect()
    }
}

/// Joue toute la scène ; renvoie la trajectoire du garde.
fn story(s: &mut Scene) {
    // 1. Immobile dans son dos : ni vu, ni entendu.
    for _ in 0..40 {
        s.step(None);
    }
    assert_eq!(s.mind().mood, Mood::Calm);
    // 2. Un pas : il entend et vient voir.
    s.walk(Vec3::new(6.0, 0.0, 5.0), 1.4, |s| {
        s.mind().mood != Mood::Calm
    });
    assert_eq!(s.mind().mood, Mood::Curious, "{:?}", s.mind());
    assert_eq!(s.events()[0].0, SenseEvent::Hear);
    let start = s.at(s.guard);
    for _ in 0..200 {
        s.step(None);
        if s.mind().mood == Mood::Alert {
            break;
        }
    }
    assert!(s.at(s.guard).distance(start) > 0.3, "il se déplace");
    // 3. Il l'a vu ; le joueur s'enfuit, contourne le mur et se cache dans la remise.
    assert_eq!(s.mind().mood, Mood::Alert);
    //    Il court sur la pointe des pieds : sinon ses pas le trahiraient de loin.
    let quiet = NoiseMaker {
        steps: 15.0,
        ..NoiseMaker::default()
    };
    s.engine.world.entity_mut(s.player).insert(quiet);
    for (x, z) in [
        (13.0, 0.5),
        (12.5, -1.5),
        (-4.0, -1.5),
        (-12.5, -18.0),
        (-12.5, -25.0),
        (-8.0, -25.0),
        (-8.0, -21.5),
    ] {
        s.walk(Vec3::new(x, 0.0, z), 6.0, |_| false);
    }
}

#[test]
fn a_guard_hears_searches_loses_and_gives_up() {
    let mut s = scene();
    story(&mut s);
    let mut searched = 0;
    let mut visited: Vec<Vec3> = Vec::new();
    for tick in 0..3000 {
        s.step(None);
        let mind = s.mind();
        searched = searched.max(mind.searched.len());
        if tick % 40 == 0 {
            visited.push(s.at(s.guard));
        }
        if mind.mood == Mood::Calm {
            break;
        }
    }
    let events: Vec<SenseEvent> = s.events().into_iter().map(|e| e.0).collect();
    assert_eq!(s.mind().mood, Mood::Calm, "il abandonne");
    assert!(events.contains(&SenseEvent::See) && events.contains(&SenseEvent::Lose));
    assert_eq!(events.last(), Some(&SenseEvent::GiveUp));
    assert!(searched >= 2, "il fouille plusieurs endroits : {searched}");
    assert!(
        s.events().contains(&(SenseEvent::See, Some(s.player_id))),
        "il sait qui il a vu"
    );
    // Il est passé de l'autre côté du mur, sans jamais le traverser.
    assert!(visited.iter().any(|p| p.z < -1.0));
    // Puis il rentre à son poste.
    for _ in 0..1600 {
        s.step(None);
    }
    let home = s.at(s.guard).distance(Vec3::new(0.0, 0.0, 10.0));
    assert!(home < 1.5, "à {home} m de son poste");
}

#[test]
fn the_same_scene_gives_the_same_guard() {
    let run = || {
        let mut s = scene();
        story(&mut s);
        for _ in 0..200 {
            s.step(None);
        }
        (s.at(s.guard), s.mind())
    };
    assert_eq!(run(), run());
}
