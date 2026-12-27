//! Phase 201 : gestes complets des mains, joués tick par tick comme au serveur.

#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_anim::{entity_joint_positions, install_anim};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{
    Animator, EntityId, Grip, LiquidLayer, LiquidTank, Model3d, Name, Parent, RealMaterial,
    Transform3d, WetFilm, ensure_id,
};
use se_hands::live::{Act, Hands, Order, Side, What};
use se_hands::{BuiltinShapes, HandEvents, catalog, install_hands};
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};

fn shapes(name: &str) -> Option<Vec<[Vec3; 3]>> {
    let name = name.strip_prefix('@')?;
    catalog::things()
        .into_iter()
        .find(|t| t.name == name)
        .map(|t| t.triangles)
}

struct Scene {
    engine: Engine,
    seen: u64,
}

impl Scene {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        se_liquid::install_liquids(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
        install_hands(&mut engine, BuiltinShapes(shapes)).unwrap();
        install_anim(&mut engine, assets, true).unwrap();
        let mut scene = Self { engine, seen: 0 };
        scene.block(Vec3::new(0.0, -0.5, 0.0), Vec3::new(20.0, 0.5, 20.0));
        scene
    }

    fn block(&mut self, at: Vec3, half: Vec3) -> Entity {
        let shape = ColliderShape3d::Box { half_extents: half };
        self.engine
            .world
            .spawn((
                Transform3d::from_xyz(at.x, at.y, at.z),
                Collider3d::new(shape),
            ))
            .id()
    }

    /// Table dont le dessus est à 0,8 m.
    fn table(&mut self, at: Vec3) {
        self.block(at.with_y(0.78), Vec3::new(0.5, 0.02, 0.3));
    }

    fn person(&mut self, at: Vec3, yaw: f32) -> (Entity, u64) {
        let world = &mut self.engine.world;
        let e = world
            .spawn((
                Transform3d {
                    translation: at,
                    rotation: Vec3::new(0.0, yaw, 0.0),
                    ..Transform3d::IDENTITY
                },
                Model3d::new("models/corps_reference.glb"),
                Animator::new("repos"),
                Hands::default(),
            ))
            .id();
        let id = ensure_id(world, e).unwrap().0;
        (e, id)
    }

    /// Un objet du catalogue, posé.
    fn thing(&mut self, name: &str, at: Vec3, yaw: f32) -> (Entity, u64) {
        let thing = catalog::things()
            .into_iter()
            .find(|t| t.name == name)
            .unwrap();
        let (low, high) = thing
            .triangles
            .iter()
            .flatten()
            .fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let mut collider = Collider3d::new(ColliderShape3d::Box {
            half_extents: (high - low) * 0.5,
        });
        collider.offset = low.midpoint(high);
        collider.density = thing.mass / (high - low).element_product();
        let world = &mut self.engine.world;
        let e = world
            .spawn((
                Name(name.to_owned()),
                Transform3d {
                    translation: at,
                    rotation: Vec3::new(0.0, yaw, 0.0),
                    ..Transform3d::IDENTITY
                },
                Model3d::new(format!("@{name}")),
                RealMaterial {
                    material: thing.material.to_owned(),
                    finish: "raw".to_owned(),
                    wet: false,
                },
                collider,
                RigidBody3d::new(se_physics::BodyKind::Dynamic),
            ))
            .id();
        let id = ensure_id(world, e).unwrap().0;
        (e, id)
    }

    fn order(&mut self, who: Entity, hand: Option<Side>, act: Act) {
        self.engine
            .world
            .get_mut::<Hands>(who)
            .unwrap()
            .orders
            .push(Order { hand, act });
    }

    fn ticks(&mut self, count: usize) {
        for _ in 0..count {
            self.engine.tick();
        }
    }

    fn news(&mut self) -> Vec<(What, u64, String)> {
        let events = self.engine.world.resource::<HandEvents>();
        let out = events
            .since(self.seen)
            .map(|e| (e.what, e.who, e.detail.clone()))
            .collect();
        self.seen = events.count;
        out
    }

    fn at(&self, e: Entity) -> Transform3d {
        *self.engine.world.get::<Transform3d>(e).unwrap()
    }

    fn joint(&self, e: Entity, name: &str) -> Vec3 {
        let all = entity_joint_positions(&self.engine.world, e).unwrap();
        all.iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| {
                panic!(
                    "{name} : {:?}",
                    all.iter().map(|a| &a.0).collect::<Vec<_>>()
                )
            })
            .1
    }
}

fn take(item: u64) -> Act {
    Act::Take { item, grip: None }
}

/// « Prends la tasse par l'anse et donne-la à l'autre personnage. »
#[test]
fn the_mug_is_taken_by_its_handle_then_given() {
    let mut s = Scene::new();
    s.table(Vec3::new(0.0, 0.0, -0.45));
    let (alice, a) = s.person(Vec3::ZERO, 0.0);
    let (bob, b) = s.person(Vec3::new(0.2, 0.0, -1.05), 180.0);
    let (mug, id) = s.thing("mug", Vec3::new(0.2, 0.8, -0.35), 0.0);
    s.ticks(5);
    s.order(alice, None, take(id));
    s.order(alice, None, Act::Give { to: b });
    let mut owner = Vec::new();
    for _ in 0..200 {
        s.ticks(1);
        let parent = s.engine.world.get::<Parent>(mug).map(|p| p.id.0);
        if owner.last() != Some(&parent) {
            owner.push(parent);
        }
    }
    let news = s.news();
    assert_eq!(
        news.iter().map(|n| (n.0, n.1)).collect::<Vec<_>>(),
        [(What::Taken, a), (What::Given, b)],
        "{news:?}"
    );
    assert_eq!(news[0].2, "small_wrap", "{news:?}");
    // Jamais lâchée entre les deux : une main, puis l'autre, au même tick.
    assert_eq!(owner, [None, Some(a), Some(b)]);
    let hands = s.engine.world.get::<Hands>(alice).unwrap();
    assert!(hands.at_rest(), "{hands:?}");
    let up = s.at(mug).quat() * Vec3::Y;
    assert!(up.y > 0.97, "tasse penchée : {up}");
    let near = ["main.G", "main.D"]
        .map(|n| s.joint(bob, n).distance(s.at(mug).translation))
        .into_iter()
        .fold(f32::MAX, f32::min);
    assert!(near < 0.2, "à {near} m de la main");
}

#[test]
fn an_object_on_the_floor_is_reached_by_crouching() {
    let mut s = Scene::new();
    let (who, _) = s.person(Vec3::ZERO, 0.0);
    let (ball, id) = s.thing("balle de tennis", Vec3::new(0.2, 0.0, -0.4), 0.0);
    s.ticks(5);
    let feet = s.joint(who, "pied.G");
    s.order(who, None, take(id));
    let mut lowest = f32::MAX;
    let mut slide = 0.0f32;
    for _ in 0..80 {
        s.ticks(1);
        lowest = lowest.min(s.joint(who, "tete").y);
        slide = slide.max(s.joint(who, "pied.G").distance(feet));
    }
    let news = s.news();
    assert_eq!(news.len(), 1, "{news:?}");
    assert_eq!(news[0].0, What::Taken, "{news:?}");
    assert!(lowest < 1.3, "tête au plus bas à {lowest} m");
    assert!(slide < 0.02, "pied glissé de {slide} m");
    assert!(s.at(ball).translation.y > 0.8, "{:?}", s.at(ball));
    assert!(s.joint(who, "tete").y > 1.4);
}

#[test]
fn a_full_glass_is_carried_five_metres() {
    let mut s = Scene::new();
    s.table(Vec3::new(0.0, 0.0, -0.45));
    let (who, _) = s.person(Vec3::ZERO, 0.0);
    s.engine
        .world
        .entity_mut(who)
        .remove::<Animator>()
        .insert(se_anim::Allure::default());
    let (glass, id) = s.thing("verre", Vec3::new(0.2, 0.8, -0.38), 0.0);
    // Rempli comme on sert à table : à un centimètre du bord.
    let volume = 0.056 * 0.056 * 0.117;
    s.engine.world.entity_mut(glass).insert((
        LiquidTank {
            size: [0.056, 0.127, 0.056],
            layers: vec![LiquidLayer {
                liquid: "water".to_owned(),
                volume,
            }],
            outlet: None,
            levels: Vec::new(),
            glass: false,
        },
        se_liquid::OpenVessel::default(),
    ));
    s.ticks(5);
    s.order(who, None, take(id));
    s.ticks(60);
    assert_eq!(s.news()[0].0, What::Taken);
    let spilled = |s: &Scene| {
        s.engine
            .world
            .get::<se_liquid::OpenVessel>(glass)
            .unwrap()
            .spilled
            / volume
    };
    println!("renversé en prenant : {:.2} %", 100.0 * spilled(&s));
    // Cinq mètres à 1,2 m/s, départ et arrêt en une seconde, comme un passant.
    let from = s.at(glass).translation;
    let (mut speed, mut done, mut tilt) = (0.0f32, 0.0f32, 0.0f32);
    while done < 5.0 {
        let left = 5.0 - done;
        let goal = 1.2f32.min((2.0 * 1.2 * left).sqrt()).max(0.05);
        speed += (goal - speed).clamp(-1.2 * 0.05, 1.2 * 0.05);
        done += speed * 0.05;
        s.engine
            .world
            .get_mut::<Transform3d>(who)
            .unwrap()
            .translation
            .x = done;
        s.ticks(1);
        let up = s.at(glass).quat() * Vec3::Y;
        tilt = tilt.max(up.angle_between(Vec3::Y).to_degrees());
    }
    s.ticks(20);
    let lost = spilled(&s);
    println!(
        "renversé en tout : {:.2} %, verre penché de {tilt:.1}° au plus",
        100.0 * lost
    );
    assert!(s.at(glass).translation.distance(from) > 4.8);
    assert!(lost < 0.01, "{:.2} % renversés", 100.0 * lost);

    // Lancé en l'air, il se vide.
    s.order(
        who,
        None,
        Act::Throw {
            at: None,
            velocity: Some(Vec3::new(1.0, 3.0, 0.0)),
        },
    );
    s.ticks(80);
    assert!(spilled(&s) > 0.5, "{:.2}", spilled(&s));
}

#[test]
fn pass_put_and_throw() {
    let mut s = Scene::new();
    s.table(Vec3::new(0.0, 0.0, -0.45));
    let (who, _) = s.person(Vec3::ZERO, 0.0);
    let (ball, id) = s.thing("balle de tennis", Vec3::new(0.2, 0.8, -0.35), 0.0);
    s.ticks(5);
    s.order(who, Some(Side::Right), take(id));
    s.order(who, None, Act::Pass);
    s.ticks(90);
    let news = s.news();
    let hands = s.engine.world.get::<Hands>(who).unwrap();
    assert!(hands.held(Side::Left).is_some(), "{hands:?} {news:?}");
    let spot = Vec3::new(-0.2, 0.8, -0.4);
    s.order(
        who,
        None,
        Act::Put {
            at: spot,
            yaw: None,
        },
    );
    s.ticks(60);
    assert!(
        s.at(ball).translation.distance(spot) < 0.05,
        "{:?} {:?}",
        s.at(ball),
        s.news()
    );
    s.order(who, None, take(id));
    let goal = Vec3::new(1.0, 0.03, -5.0);
    s.order(
        who,
        None,
        Act::Throw {
            at: Some(goal),
            velocity: None,
        },
    );
    let mut near = f32::MAX;
    for _ in 0..120 {
        s.ticks(1);
        near = near.min(s.at(ball).translation.distance(goal));
    }
    let news = s.news();
    assert!(news.iter().any(|n| n.0 == What::Thrown), "{news:?}");
    assert!(near < 0.6, "passe à {near} m du but");
}

/// Mouillé, le verre est serré plus fort ; trop lourd, un objet lisse glisse et tombe.
#[test]
fn wet_needs_more_force_and_too_heavy_slips() {
    let force = |wet: bool| {
        let mut s = Scene::new();
        s.table(Vec3::new(0.0, 0.0, -0.45));
        let (who, _) = s.person(Vec3::ZERO, 0.0);
        let (glass, id) = s.thing("verre", Vec3::new(0.2, 0.8, -0.35), 0.0);
        if wet {
            s.engine.world.entity_mut(glass).insert(WetFilm {
                liquid: "water".to_owned(),
                seconds: None,
            });
        }
        s.ticks(3);
        s.order(who, None, take(id));
        s.ticks(80);
        let hands = s.engine.world.get::<Hands>(who).unwrap();
        hands.right.as_ref().unwrap().squeeze.force
    };
    let (dry, wet) = (force(false), force(true));
    assert!(wet > 2.0 * dry, "{dry} N sec, {wet} N mouillé");

    let mut s = Scene::new();
    s.table(Vec3::new(0.0, 0.0, -0.45));
    let (who, _) = s.person(Vec3::ZERO, 0.0);
    let (bottle, id) = s.thing("bouteille d'eau", Vec3::new(0.2, 0.8, -0.35), 0.0);
    let mut world = s.engine.world.get_mut::<Collider3d>(bottle).unwrap();
    // Juste sous les 25 kg où elle la prendrait à deux mains, pour une personne peu forte.
    world.density *= 23.0;
    s.engine.world.get_mut::<Hands>(who).unwrap().strength = 0.3;
    s.ticks(3);
    s.order(who, None, take(id));
    s.ticks(100);
    let news = s.news();
    assert!(news.iter().any(|n| n.0 == What::Slipped), "{news:?}");
    assert!(s.engine.world.get::<Parent>(bottle).is_none());
}

#[test]
fn turn_a_key_push_a_crate_and_clear_errors() {
    let mut s = Scene::new();
    let (who, w) = s.person(Vec3::ZERO, 0.0);
    // Une clé dans une serrure : fixe, son panneton vers le mur.
    let (key, id) = s.thing("clé", Vec3::new(0.2, 1.1, -0.45), 90.0);
    s.engine.world.get_mut::<RigidBody3d>(key).unwrap().kind = se_physics::BodyKind::Fixed;
    let before = s.at(key).quat();
    s.order(
        who,
        None,
        Act::Turn {
            item: id,
            degrees: 70.0,
            axis: Vec3::X,
            seconds: 0.6,
        },
    );
    s.ticks(100);
    let news = s.news();
    assert_eq!(news[0].0, What::Turned, "{news:?}");
    let angle = before.angle_between(s.at(key).quat()).to_degrees();
    assert!((angle - 70.0).abs() < 0.5, "{angle}");
    s.engine.world.despawn(key);

    let half = Vec3::splat(0.4);
    let mut collider = Collider3d::new(ColliderShape3d::Box { half_extents: half });
    collider.density = 60.0;
    let boxed = s
        .engine
        .world
        .spawn((
            Transform3d::from_xyz(0.0, 0.7, -0.95),
            collider.clone(),
            RigidBody3d::new(se_physics::BodyKind::Dynamic),
        ))
        .id();
    s.engine
        .world
        .get_mut::<Transform3d>(boxed)
        .unwrap()
        .translation
        .y = 0.4;
    let id = ensure_id(&mut s.engine.world, boxed).unwrap().0;
    s.ticks(2);
    s.order(
        who,
        None,
        Act::Push {
            item: id,
            force: 400.0,
            seconds: 0.5,
        },
    );
    s.ticks(60);
    let news = s.news();
    assert_eq!(news[0].0, What::Pushed, "{news:?}");
    assert!(s.at(boxed).translation.z < -1.0, "{:?}", s.at(boxed));

    for (act, words) in [
        (take(9999), "introuvable"),
        (Act::Drop, "aucun objet en main"),
        (Act::Give { to: w }, "aucun objet en main"),
    ] {
        s.order(who, None, act);
        s.ticks(60);
        let news = s.news();
        assert!(news[0].2.contains(words), "{words} : {news:?}");
    }
    let far = s.thing("balle de tennis", Vec3::new(4.0, 0.0, 0.0), 0.0).1;
    s.order(who, None, take(far));
    s.ticks(5);
    let news = s.news();
    assert!(news[0].2.contains("s'approcher"), "{news:?}");
}

/// Trente objets pris sur une table, par une main puis l'autre, dans la vraie boucle de jeu.
#[test]
fn thirty_objects_are_taken_from_a_table() {
    let mut failed = Vec::new();
    let mut same = 0;
    let only = std::env::var("SE_OBJET").ok();
    for thing in catalog::things() {
        if only.as_ref().is_some_and(|o| o != thing.name) {
            continue;
        }
        let mut s = Scene::new();
        s.table(Vec3::new(0.0, 0.0, -0.5));
        let (who, _) = s.person(Vec3::ZERO, 0.0);
        let (_, id) = s.thing(thing.name, Vec3::new(0.22, 0.801, -0.42), 0.0);
        s.ticks(2);
        s.order(who, None, take(id));
        s.ticks(100);
        let news = s.news();
        let held = s
            .engine
            .world
            .get::<Hands>(who)
            .unwrap()
            .right
            .as_ref()
            .map(|h| h.grip);
        if held == Some(thing.expected) {
            same += 1;
        } else {
            eprintln!("{} : {held:?} au lieu de {:?}", thing.name, thing.expected);
        }
        if held.is_none() || news.len() != 1 {
            failed.push(format!("{} : {held:?} {news:?}", thing.name));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    assert!(same >= 25, "{same} prises attendues sur 30");
    let _ = (Grip::default(), EntityId(0));
}
