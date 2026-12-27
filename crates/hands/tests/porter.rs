//! Phase 202 : porter lourd, dans une vraie partie (physique, animation, marche).
#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_anim::stride::Stride;
use se_command::assign_ids;
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{EntityId, Model3d, Parent, Transform3d};
use se_hands::{Act, BuiltinShapes, HandEvents, Hands, Order, Way, What, install_hands};
use se_physics::{
    BodyKind, Burden, CharacterConfig, CharacterController, CharacterInput, CharacterMotion,
    Collider3d, ColliderShape3d, RigidBody3d,
};

const DT: f32 = 0.05;

struct Game {
    engine: Engine,
}

impl Game {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
        se_anim::install_anim(&mut engine, assets, true).unwrap();
        install_hands(&mut engine, BuiltinShapes(|_| None)).unwrap();
        let mut game = Self { engine };
        let ground = game.solid(Vec3::new(0.0, -0.5, 0.0), Vec3::new(60.0, 1.0, 60.0));
        assert!(game.engine.world.get_entity(ground).is_ok());
        game
    }

    fn solid(&mut self, at: Vec3, size: Vec3) -> Entity {
        self.engine
            .world
            .spawn((
                Transform3d {
                    translation: at,
                    ..Transform3d::IDENTITY
                },
                Collider3d::new(ColliderShape3d::Box {
                    half_extents: size * 0.5,
                }),
            ))
            .id()
    }

    fn crate_of(&mut self, at: Vec3, size: Vec3, mass: f32) -> Entity {
        let e = self.solid(at, size);
        let body = RigidBody3d::new(BodyKind::Dynamic);
        self.engine.world.entity_mut(e).insert(body);
        let mut collider = self.engine.world.get_mut::<Collider3d>(e).unwrap();
        collider.friction = 0.5;
        collider.density = mass / size.element_product();
        e
    }

    fn person(&mut self, at: Vec3, yaw: f32) -> Entity {
        self.engine
            .world
            .spawn((
                Transform3d {
                    translation: at,
                    rotation: Vec3::new(0.0, yaw, 0.0),
                    ..Transform3d::IDENTITY
                },
                Model3d::new("models/corps_reference.glb"),
                Stride::default(),
                CharacterController {
                    config: CharacterConfig {
                        motion: CharacterMotion::Realistic,
                        ..CharacterConfig::default()
                    },
                    ..CharacterController::default()
                },
            ))
            .id()
    }

    fn id(&mut self, e: Entity) -> u64 {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        self.engine.world.get::<EntityId>(e).unwrap().0
    }

    fn order(&mut self, who: Entity, act: Act) {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let mut hands = self
            .engine
            .world
            .get::<Hands>(who)
            .cloned()
            .unwrap_or_default();
        hands.orders.push(Order { hand: None, act });
        self.engine.world.entity_mut(who).insert(hands);
    }

    fn walk(&mut self, who: Entity, wish: Vec3) {
        let mut c = self
            .engine
            .world
            .get_mut::<CharacterController>(who)
            .unwrap();
        c.input = CharacterInput {
            wish,
            ..CharacterInput::default()
        };
    }

    fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds / DT).round() as u32 {
            self.engine.tick();
        }
    }

    fn at(&self, e: Entity) -> Vec3 {
        self.engine.world.get::<Transform3d>(e).unwrap().translation
    }

    fn events(&self) -> Vec<(What, String)> {
        let log = self.engine.world.resource::<HandEvents>();
        log.list
            .iter()
            .map(|e| (e.what, e.detail.clone()))
            .collect()
    }
}

/// « Prends » suffit : une caisse trop grosse pour une main se porte dans les bras, la marche
/// ralentit comme le dit Pandolf, et elle se pose où l'on veut.
#[test]
fn une_caisse_se_prend_dans_les_bras_et_ralentit_la_marche() {
    let mut g = Game::new();
    let who = g.person(Vec3::ZERO, 0.0);
    let item = g.crate_of(Vec3::new(0.0, 0.2, -0.75), Vec3::splat(0.4), 20.0);
    let id = g.id(item);
    g.run(0.5);
    g.order(
        who,
        Act::Take {
            item: id,
            grip: None,
        },
    );
    g.run(3.5);
    let parent = g.engine.world.get::<Parent>(item);
    let hands = [true, false].map(|r| se_anim::hand_place(&g.engine.world, who, r));
    assert!(parent.is_some(), "{:?} {hands:?}", g.events());
    let held = g.at(item);
    assert!((0.8..1.3).contains(&held.y), "caisse à {held}");
    let burden = *g.engine.world.get::<Burden>(who).unwrap();
    assert!((burden.total().mass - 20.0).abs() < 0.5, "{burden:?}");
    assert!(burden.lean(75.0, 1.8) < -3.0, "il se penche en arrière");

    g.walk(who, Vec3::new(0.0, 0.0, -1.34));
    g.run(1.5);
    let start = g.at(who).z;
    g.run(2.0);
    let speed = (start - g.at(who).z) / 2.0;
    assert!((speed - 1.15).abs() < 0.03, "{speed} m/s");
    g.walk(who, Vec3::ZERO);
    g.run(0.5);

    let goal = g.at(who) + Vec3::new(0.0, 0.2, -0.75);
    g.order(
        who,
        Act::Put {
            at: goal,
            yaw: None,
        },
    );
    g.run(2.5);
    assert!(g.engine.world.get::<Parent>(item).is_none());
    assert!(g.at(item).distance(goal) < 0.06, "{} {goal}", g.at(item));
    assert!(g.engine.world.get::<Burden>(who).is_none());
}

#[test]
fn trop_lourd_pour_un_seul_pas_pour_deux() {
    let mut g = Game::new();
    let one = g.person(Vec3::ZERO, 0.0);
    let two = g.person(Vec3::new(0.0, 0.0, -2.3), 180.0);
    let item = g.crate_of(Vec3::new(0.0, 0.2, -1.15), Vec3::new(0.5, 0.4, 1.4), 70.0);
    let id = g.id(item);
    g.run(0.5);
    let alone = Act::Lift {
        item: id,
        way: Way::Arms,
        with: None,
    };
    g.order(one, alone);
    g.run(0.2);
    let events = g.events();
    assert!(
        events
            .iter()
            .any(|e| e.0 == What::Failed && e.1.contains("à deux")),
        "{events:?}"
    );
    let with = Some(g.id(two));
    g.order(
        one,
        Act::Lift {
            item: id,
            way: Way::Arms,
            with,
        },
    );
    g.run(5.0);
    assert!(g.at(item).y > 0.7, "{} {:?}", g.at(item), g.events());
    for who in [one, two] {
        let mass = g.engine.world.get::<Burden>(who).unwrap().total().mass;
        assert!((mass - 35.0).abs() < 0.5, "{mass}");
    }
    // Le premier avance, le second suit à l'autre bout.
    g.walk(one, Vec3::new(0.0, 0.0, 0.8));
    g.run(4.0);
    let (a, b) = (g.at(one), g.at(two));
    assert!(a.z > 1.0, "{a} {:?}", g.events());
    let gap = a.distance(b);
    assert!((1.4..2.6).contains(&gap), "{gap} m, {:?}", g.events());
    assert!(g.at(item).y > 0.7);
}

#[test]
fn une_caisse_trop_lourde_se_tire() {
    let mut g = Game::new();
    let who = g.person(Vec3::ZERO, 0.0);
    let item = g.crate_of(Vec3::new(0.0, 0.4, -0.85), Vec3::splat(0.8), 60.0);
    let id = g.id(item);
    g.run(0.5);
    g.order(
        who,
        Act::Lift {
            item: id,
            way: Way::Drag,
            with: None,
        },
    );
    g.run(1.5);
    let start = g.at(item).z;
    g.walk(who, Vec3::new(0.0, 0.0, -1.34));
    g.run(4.0);
    let moved = start - g.at(item).z;
    assert!(g.at(item).y < 0.45, "elle reste au sol");
    assert!((1.0..4.5).contains(&moved), "{moved} m, {:?}", g.events());
}

#[test]
fn sur_l_epaule_puis_dans_le_dos() {
    let mut g = Game::new();
    let who = g.person(Vec3::ZERO, 0.0);
    let item = g.crate_of(Vec3::new(0.0, 0.15, -0.7), Vec3::new(0.9, 0.3, 0.3), 25.0);
    let id = g.id(item);
    g.run(0.5);
    for (way, low, high) in [(Way::Shoulder, 1.4, 2.0), (Way::Back, 0.9, 1.5)] {
        g.order(
            who,
            Act::Lift {
                item: id,
                way,
                with: None,
            },
        );
        g.run(3.5);
        let y = g.at(item).y;
        assert!((low..high).contains(&y), "{way:?} : {y} {:?}", g.events());
    }
    assert!(g.at(item).z > g.at(who).z + 0.2, "derrière lui");
}
