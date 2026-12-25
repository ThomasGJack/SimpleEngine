//! Phase 115 : murs, pentes, marches, saut, accroupi, plateformes, en 3D et en 2D.
use glam::{Vec2, Vec3};
use se_ecs::world::World;
use se_ecs::{Transform, Transform3d};
use se_physics::{
    BodyKind, CharacterConfig, CharacterInput, CharacterMotion, CharacterState, CharacterView,
    Collider, Collider3d, ColliderShape3d, Physics, Physics3d, Physics3dConfig, PhysicsConfig,
    RigidBody, RigidBody3d,
};

const DT: f32 = 0.05;

struct Scene {
    world: World,
    physics: Physics3d,
    config: CharacterConfig,
    feet: Vec3,
    state: CharacterState,
}

impl Scene {
    fn new(feet: Vec3) -> Self {
        let mut s = Self {
            world: World::new(),
            physics: Physics3d::default(),
            config: CharacterConfig::default(),
            feet,
            state: CharacterState::default(),
        };
        s.block(Vec3::new(0.0, -0.5, 0.0), Vec3::new(200.0, 1.0, 200.0), 0.0);
        s
    }
    fn block(&mut self, at: Vec3, size: Vec3, roll: f32) -> se_ecs::entity::Entity {
        let e = self
            .world
            .spawn((
                Transform3d {
                    translation: at,
                    rotation: Vec3::new(0.0, 0.0, roll),
                    ..Transform3d::IDENTITY
                },
                Collider3d::new(ColliderShape3d::Box {
                    half_extents: size * 0.5,
                }),
            ))
            .id();
        self.physics.mirror(&mut self.world);
        e
    }
    fn go(&mut self, wish: Vec3, jump: bool, crouch: bool, ticks: usize) -> Vec<Vec3> {
        (0..ticks)
            .map(|_| {
                let out = self.physics.move_character(
                    &self.config,
                    self.feet,
                    &self.state,
                    &CharacterInput {
                        wish,
                        jump,
                        crouch,
                        ..CharacterInput::default()
                    },
                    DT,
                    None,
                );
                self.feet = out.position;
                self.state = out.state;
                self.physics.push_bodies(&out.pushes);
                self.feet
            })
            .collect()
    }
}

/// Réaliste (phase 190) : les marches se prennent à 0,31 m/s, l'arrêt demande plusieurs pas, et
/// aucun mur ni vide devant ne ralentit.
#[test]
fn realiste_ralentit_dans_un_escalier_et_s_arrete_en_plusieurs_pas() {
    let mut s = Scene::new(Vec3::ZERO);
    s.config.motion = CharacterMotion::Realistic;
    for i in 0..12 {
        let top = 0.2 * (i + 1) as f32;
        let at = Vec3::new(2.0 + 0.28 * i as f32 + 5.0, top * 0.5, 0.0);
        s.block(at, Vec3::new(10.0, top, 4.0), 0.0);
    }
    s.go(Vec3::X * 1.11, false, false, 30);
    assert!((s.state.moving.length() - 1.11).abs() < 1e-3);
    let path = s.go(Vec3::X * 1.11, false, false, 300);
    let steady: Vec<_> = path.iter().filter(|p| p.y > 0.5 && p.y < 2.1).collect();
    let speed = (steady[steady.len() - 1].x - steady[0].x) / ((steady.len() - 1) as f32 * DT);
    assert!((speed - 0.31).abs() < 0.0155, "{speed} m/s dans l'escalier");
    s.feet = Vec3::new(-20.0, 0.0, 0.0);
    s.go(Vec3::NEG_X * 2.64, false, false, 40);
    let from = s.feet.x;
    s.go(Vec3::ZERO, false, false, 25);
    let far = from - s.feet.x;
    assert!((far - 1.6).abs() < 0.08, "arrêt en {far} m");
    // La première image après l'appui avance déjà.
    s.go(Vec3::ZERO, false, false, 20);
    let from = s.feet.x;
    s.go(Vec3::X * 1.11, false, false, 1);
    assert!(s.feet.x - from > 0.01);
}

#[test]
fn marche_a_plat_a_la_vitesse_exacte_et_glisse_sur_un_mur() {
    let mut s = Scene::new(Vec3::ZERO);
    s.go(Vec3::X * 4.0, false, false, 20);
    assert!((s.feet - Vec3::X * 4.0).length() < 1e-3, "{}", s.feet);
    assert!(s.state.grounded);
    // Mur mince (5 cm) de face : jamais traversé, même en courant à 40 m/s.
    s.block(Vec3::new(6.0, 1.0, 0.0), Vec3::new(0.05, 2.0, 50.0), 0.0);
    for p in s.go(Vec3::X * 40.0, false, false, 40) {
        assert!(p.x < 5.975 - 0.3, "{p}");
    }
    // De biais : la vitesse le long du mur reste entière.
    let z = s.feet.z;
    s.go(Vec3::new(3.0, 0.0, 3.0), false, false, 20);
    assert!((s.feet.z - z - 3.0).abs() < 0.02, "{}", s.feet);
    // Coin rentrant : immobile, sans trembler.
    let corner = s.feet.z + 1.0;
    s.block(Vec3::new(0.0, 1.0, corner), Vec3::new(30.0, 2.0, 0.05), 0.0);
    let path = s.go(Vec3::new(3.0, 0.0, 3.0), false, false, 60);
    let last = path[40];
    assert!(
        path[40..].iter().all(|p| (*p - last).length() < 2e-3),
        "{path:?}"
    );
}

#[test]
fn pentes_praticables_et_trop_raides() {
    for (angle, ok) in [(20.0f32, true), (45.0, true), (55.0, false), (70.0, false)] {
        let mut s = Scene::new(Vec3::ZERO);
        // Rampe dont la face du dessus passe par (2, 0).
        let (sin, cos) = angle.to_radians().sin_cos();
        let center = Vec3::new(2.0, 0.0, 0.0) + Vec3::new(cos, sin, 0.0) * 10.0
            - Vec3::new(-sin, cos, 0.0) * 0.5;
        s.block(center, Vec3::new(24.0, 1.0, 10.0), angle);
        let path = s.go(Vec3::X * 4.0, false, false, 40);
        if ok {
            assert!((s.feet.x - 8.0).abs() < 0.1, "{angle}° : {}", s.feet);
            let expected = (s.feet.x - 2.0) * angle.to_radians().tan();
            assert!((s.feet.y - expected).abs() < 0.35, "{angle}° : {}", s.feet);
            // Immobile sur la pente : ne glisse pas. Redescendre : toujours au sol.
            let here = s.feet;
            s.go(Vec3::ZERO, false, false, 40);
            assert!((s.feet - here).length() < 0.01, "{here} {}", s.feet);
            for _ in 0..40 {
                s.go(Vec3::NEG_X * 4.0, false, false, 1);
                assert!(s.state.grounded, "{angle}° : décolle en {}", s.feet);
            }
        } else {
            assert!(
                path.iter().all(|p| p.y < 0.4),
                "{angle}° grimpée : {}",
                s.feet
            );
        }
    }
}

#[test]
fn marches_escalier_et_muret() {
    let mut s = Scene::new(Vec3::ZERO);
    for i in 0..10 {
        let h = 0.2 * (i + 1) as f32;
        s.block(
            Vec3::new(2.0 + 0.3 * i as f32 + 5.0, h - 0.1, 0.0),
            Vec3::new(10.0, 0.2, 4.0),
            0.0,
        );
    }
    let path = s.go(Vec3::X * 4.0, false, false, 40);
    assert!(
        (s.feet.y - 2.0).abs() < 0.01,
        "haut de l'escalier : {path:?}"
    );
    assert!(s.feet.x > 7.0, "ralenti par l'escalier : {}", s.feet);
    // Descente : reste collé aux marches.
    for _ in 0..40 {
        s.go(Vec3::NEG_X * 4.0, false, false, 1);
        assert!(s.state.grounded, "{}", s.feet);
    }
    assert!(s.feet.y.abs() < 0.01, "{}", s.feet);
    // Accroupi (2 m/s) aussi.
    s.go(Vec3::X * 4.0, false, true, 120);
    assert!((s.feet.y - 2.0).abs() < 0.01, "{}", s.feet);
    // Muret de 50 cm : arrêté, puis franchi en sautant.
    let mut s = Scene::new(Vec3::ZERO);
    s.block(Vec3::new(3.0, 0.25, 0.0), Vec3::new(1.0, 0.5, 10.0), 0.0);
    s.go(Vec3::X * 4.0, false, false, 60);
    assert!(s.feet.x < 2.21 && s.feet.y < 0.01, "{}", s.feet);
    s.go(Vec3::X * 4.0, true, false, 40);
    assert!(s.feet.x > 5.0, "{}", s.feet);
}

#[test]
fn saut_accroupi_et_plafond() {
    let mut s = Scene::new(Vec3::ZERO);
    s.go(Vec3::ZERO, false, false, 1);
    // Bouton tenu : un seul saut, à la hauteur réglée.
    let path = s.go(Vec3::ZERO, true, false, 40);
    let top = path.iter().map(|p| p.y).fold(0.0, f32::max);
    assert!((top - 1.0).abs() < 0.03, "{top}");
    assert!(path[30..].iter().all(|p| p.y.abs() < 1e-3));
    // Tunnel de 1,4 m : debout non, accroupi oui, et on ne se relève pas dedans.
    s.block(Vec3::new(5.0, 2.4, 0.0), Vec3::new(6.0, 2.0, 10.0), 0.0);
    s.go(Vec3::X * 4.0, false, false, 40);
    assert!(s.feet.x < 1.75, "{}", s.feet);
    s.go(Vec3::X * 4.0, false, true, 25);
    assert!(s.feet.x > 3.0, "{}", s.feet);
    s.go(Vec3::ZERO, false, false, 5);
    assert!(s.state.crouched);
    s.go(Vec3::X * 4.0, false, false, 80);
    assert!(!s.state.crouched && s.feet.x > 8.0, "{}", s.feet);
    // Plafond : le saut est coupé.
    let mut s = Scene::new(Vec3::ZERO);
    s.block(Vec3::new(0.0, 2.6, 0.0), Vec3::new(6.0, 1.0, 6.0), 0.0);
    s.go(Vec3::ZERO, false, false, 1);
    let path = s.go(Vec3::ZERO, true, false, 20);
    assert!(path.iter().all(|p| p.y < 0.31), "{path:?}");
    assert!(s.state.grounded);
}

#[test]
fn plateforme_mobile_porte_le_personnage() {
    let mut s = Scene::new(Vec3::new(20.0, 1.0, 0.0));
    let e = s
        .world
        .spawn((
            Transform3d::from_xyz(20.0, 0.75, 0.0),
            RigidBody3d::new(BodyKind::Kinematic),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(2.0, 0.25, 2.0),
            }),
        ))
        .id();
    let config = Physics3dConfig::default();
    s.physics.step(&mut s.world, DT, config);
    let mut x = 20.0;
    // Place sur la plateforme une fois posé dessus.
    let mut place = None;
    for tick in 0..200 {
        // 2 m/s à l'horizontale et ± 1 m/s en hauteur.
        let vy = if (tick / 40) % 2 == 0 { 1.0 } else { -1.0 };
        {
            let mut t = s.world.get_mut::<Transform3d>(e).unwrap();
            t.translation += Vec3::new(2.0, vy, 0.0) * DT;
            x = t.translation.x;
        }
        // Ordre du serveur : les entrées des joueurs, puis le pas de physique.
        s.go(Vec3::ZERO, false, false, 1);
        s.physics.step(&mut s.world, DT, config);
        let top = s.world.get::<Transform3d>(e).unwrap().translation.y + 0.25;
        if tick == 2 {
            place = Some(s.feet.x - x);
        }
        assert!(s.state.grounded, "tick {tick}");
        assert!(
            tick % 40 < 2 || (s.feet.y - top).abs() < 0.005,
            "tick {tick} : {} / {top}",
            s.feet.y
        );
    }
    let slipped = s.feet.x - x - place.unwrap();
    // Porté exactement ; seuls les deux chocs vers le haut (de −1 à +1 m/s d'un coup) le
    // font glisser, de 9 mm chacun.
    assert!(slipped.abs() < 0.02, "glisse de {slipped} m");
}

#[test]
fn caisse_legere_poussee_caisse_lourde_non() {
    for (density, moves) in [(40.0, true), (4000.0, false)] {
        let mut s = Scene::new(Vec3::ZERO);
        let mut crate_ = Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::splat(0.5),
        });
        crate_.density = density;
        let e = s
            .world
            .spawn((
                Transform3d::from_xyz(2.0, 0.5, 0.0),
                RigidBody3d::new(BodyKind::Dynamic),
                crate_,
            ))
            .id();
        for _ in 0..40 {
            s.physics.step(&mut s.world, DT, Physics3dConfig::default());
            s.go(Vec3::X * 2.0, false, false, 1);
            let c = s.world.get::<Transform3d>(e).unwrap().translation.x;
            assert!(s.feet.x < c - 0.7, "dans la caisse : {} / {c}", s.feet.x);
        }
        let c = s.world.get::<Transform3d>(e).unwrap().translation.x;
        assert_eq!(c > 2.5, moves, "densité {density} : caisse en {c}");
    }
}

#[test]
fn monde_sans_sol_garde_la_hauteur_de_depart() {
    let mut s = Scene::new(Vec3::new(500.0, 3.0, 0.0));
    s.go(Vec3::X * 4.0, false, false, 20);
    assert!(
        (s.feet - Vec3::new(504.0, 3.0, 0.0)).length() < 1e-3,
        "{}",
        s.feet
    );
    let path = s.go(Vec3::ZERO, true, false, 40);
    let top = path.iter().map(|p| p.y).fold(0.0, f32::max);
    assert!((top - 4.0).abs() < 0.03, "{top}");
    assert!((s.feet.y - 3.0).abs() < 1e-3);
}

#[test]
fn apparition_hors_des_murs_et_au_sol() {
    let mut s = Scene::new(Vec3::ZERO);
    s.block(Vec3::new(0.0, 2.0, 0.0), Vec3::new(4.0, 4.0, 4.0), 0.0);
    let p = s.physics.stand_at(&s.config, Vec3::new(1.5, 0.0, 0.0));
    assert!(
        (p.y).abs() < 0.01 && p.x > 2.29 || (p.y - 4.0).abs() < 0.01,
        "{p}"
    );
}

fn world2d(blocks: &[(Vec2, Vec2, f32)]) -> (World, Physics) {
    let mut world = World::new();
    for (at, size, rotation) in blocks {
        world.spawn((
            Transform {
                translation: *at,
                rotation: rotation.to_radians(),
                ..Transform::IDENTITY
            },
            Collider::cuboid(size.x * 0.5, size.y * 0.5),
        ));
    }
    let mut physics = Physics::new();
    physics.mirror(&mut world);
    (world, physics)
}

#[test]
fn vue_de_dessus_2d_murs_et_caisse() {
    let (mut world, mut physics) = world2d(&[(Vec2::new(3.0, 0.0), Vec2::new(0.1, 20.0), 0.0)]);
    let config = CharacterConfig::flat(CharacterView::TopDown);
    let mut p = Vec2::ZERO;
    for _ in 0..40 {
        let input = CharacterInput {
            wish: Vec3::new(4.0, 2.0, 0.0),
            ..CharacterInput::default()
        };
        let out = physics.move_character(&config, p, &CharacterState::default(), &input, DT, None);
        p = out.position.truncate();
        assert!(p.x < 2.65 + 1e-3, "{p}");
    }
    assert!((p.y - 4.0).abs() < 0.02, "{p}");
    let e = world
        .spawn((
            Transform::from_xy(0.0, p.y),
            RigidBody::dynamic(),
            Collider::cuboid(0.5, 0.5),
        ))
        .id();
    let top = PhysicsConfig {
        gravity: Vec2::ZERO,
        ..PhysicsConfig::default()
    };
    for _ in 0..40 {
        physics.step(&mut world, DT, top);
        let input = CharacterInput {
            wish: Vec3::new(-4.0, 0.0, 0.0),
            ..CharacterInput::default()
        };
        let out = physics.move_character(&config, p, &CharacterState::default(), &input, DT, None);
        p = out.position.truncate();
        physics.push_bodies(&out.pushes);
    }
    assert!(world.get::<Transform>(e).unwrap().translation.x < -1.0);
}

#[test]
fn vue_de_cote_2d_pente_marche_saut() {
    let (_world, physics) = world2d(&[
        (Vec2::new(0.0, -0.5), Vec2::new(100.0, 1.0), 0.0),
        (Vec2::new(4.0, 0.1), Vec2::new(2.0, 0.2), 0.0),
        (Vec2::new(12.0, 1.0), Vec2::new(1.0, 2.0), 0.0),
    ]);
    let config = CharacterConfig::flat(CharacterView::Side);
    let mut p = Vec2::new(0.0, 0.5);
    let mut state = CharacterState::default();
    let mut top = 0.0f32;
    let mut go = |p: &mut Vec2, state: &mut CharacterState, x: f32, jump: bool, n: usize| {
        for _ in 0..n {
            let input = CharacterInput {
                wish: Vec3::X * x,
                jump,
                crouch: false,
                ..CharacterInput::default()
            };
            let out = physics.move_character(&config, *p, state, &input, DT, None);
            *p = out.position.truncate();
            *state = out.state;
            top = top.max(p.y);
        }
    };
    go(&mut p, &mut state, 4.0, false, 20);
    assert!((p - Vec2::new(4.0, 0.7)).length() < 0.02, "{p}");
    go(&mut p, &mut state, 4.0, false, 60);
    assert!(p.x < 11.21 && (p.y - 0.5).abs() < 0.01, "{p}");
    go(&mut p, &mut state, 4.0, true, 60);
    assert!((top - 2.53).abs() < 0.04, "{top}");
    assert!(p.x > 13.0, "saut par-dessus le mur de 2 m : {p}");
}
/// Décor tiré au hasard (murs minces, caisses, rampes) : après chaque pas, la capsule n'est
/// dans rien et ne passe jamais sous le sol.
#[test]
fn jamais_dans_un_obstacle() {
    let mut rng = 0x2545_F491_4F6C_DD1Du64;
    let mut next = |min: f32, max: f32| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        min + (max - min) * ((rng >> 40) as f32 / (1u64 << 24) as f32)
    };
    let mut s = Scene::new(Vec3::ZERO);
    for i in 0..300 {
        let size = match i % 3 {
            0 => Vec3::new(next(1.0, 8.0), next(0.2, 4.0), 0.1),
            1 => Vec3::splat(next(0.1, 1.5)),
            _ => Vec3::new(next(2.0, 6.0), 0.3, next(1.0, 4.0)),
        };
        let at = Vec3::new(next(-25.0, 25.0), size.y * 0.5, next(-25.0, 25.0));
        let yaw = next(0.0, 180.0);
        let roll = if i % 3 == 2 { next(-60.0, 60.0) } else { 0.0 };
        s.world.spawn((
            Transform3d {
                translation: at,
                rotation: Vec3::new(0.0, yaw, roll),
                ..Transform3d::IDENTITY
            },
            Collider3d::new(ColliderShape3d::Box {
                half_extents: size * 0.5,
            }),
        ));
    }
    s.physics.mirror(&mut s.world);
    // Un peu plus fine que le personnage : tolère 2 cm (précision du test de chevauchement).
    let probe = ColliderShape3d::Capsule {
        half_height: 0.3,
        radius: 0.28,
    };
    let mut travelled = 0.0;
    for walker in 0..100 {
        s.state = CharacterState::default();
        let from = Vec3::new(next(-25.0, 25.0), 0.0, next(-25.0, 25.0));
        s.feet = s.physics.stand_at(&s.config, from);
        for _ in 0..12 {
            let angle = next(0.0, std::f32::consts::TAU);
            let wish = Vec3::new(angle.cos(), 0.0, angle.sin()) * next(1.0, 8.0);
            let (jump, crouch) = (next(0.0, 1.0) > 0.7, next(0.0, 1.0) > 0.8);
            for _ in 0..15 {
                let before = s.feet;
                s.go(wish, jump, crouch, 1);
                travelled += (s.feet - before).length();
                assert!(
                    s.feet.y > -0.01,
                    "marcheur {walker} sous le sol : {}",
                    s.feet
                );
                let height = s.config.height_of(s.state.crouched);
                let hits = s.physics.overlap(
                    &probe,
                    s.feet + Vec3::Y * (height * 0.5 + 0.005),
                    glam::Quat::IDENTITY,
                    &se_physics::QueryFilter3d::default(),
                );
                if let Some(e) = hits.first() {
                    let t = s.world.get::<Transform3d>(*e);
                    let c = s.world.get::<Collider3d>(*e);
                    panic!(
                        "marcheur {walker} dans {t:?} {:?} de {before} à {}, {:?}, {wish}",
                        c.map(|c| c.shape.clone()),
                        s.feet,
                        s.state
                    );
                }
            }
        }
    }
    assert!(travelled > 2500.0, "marcheurs bloqués : {travelled} m");
}

/// Un client replace la plateforme à chaque entrée rejouée : le sol doit rester trouvé
/// aussitôt, elle comme le décor.
#[test]
fn une_plateforme_replacee_porte_tout_de_suite() {
    let mut world = World::new();
    let solid = |size: Vec3| {
        Collider3d::new(ColliderShape3d::Box {
            half_extents: size * 0.5,
        })
    };
    world.spawn((
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        solid(Vec3::new(60.0, 1.0, 60.0)),
    ));
    let platform = world
        .spawn((
            Transform3d::from_xyz(3.0, 0.1, 0.0),
            RigidBody3d::new(BodyKind::Kinematic),
            solid(Vec3::new(3.0, 0.2, 3.0)),
        ))
        .id();
    let mut physics = Physics3d::default();
    physics.mirror(&mut world);
    let config = CharacterConfig::default();
    let state = CharacterState {
        grounded: true,
        settled: true,
        ..CharacterState::default()
    };
    for k in 0..5 {
        let x = 4.0 + k as f32 * 0.2;
        physics.place(platform, Vec3::new(x, 0.1, 0.0));
        let still = CharacterInput::default();
        let feet = Vec3::new(x, 0.2, 0.0);
        let step = physics.move_character(&config, feet, &state, &still, 0.05, None);
        assert_eq!(step.state.ground, Some(platform), "place {k}");
    }
}

/// Course : élan à l'accélération réglée, essoufflement, second souffle, arrêt contre un mur.
#[test]
fn court_prend_de_l_elan_et_s_essouffle() {
    let mut s = Scene::new(Vec3::ZERO);
    s.config = CharacterConfig {
        sprint_speed: 3.0,
        acceleration: 4.0,
        braking: 8.0,
        stamina: 2.0,
        stamina_recovery: 4.0,
        ..CharacterConfig::default()
    };
    s.config.validate().unwrap();
    let run = |s: &mut Scene, wish: f32, sprint: bool, ticks: usize| {
        for _ in 0..ticks {
            let out = s.physics.move_character(
                &s.config,
                s.feet,
                &s.state,
                &CharacterInput {
                    wish: Vec3::X * wish,
                    sprint,
                    ..CharacterInput::default()
                },
                DT,
                None,
            );
            (s.feet, s.state) = (out.position, out.state);
        }
        s.state.moving.x
    };
    // 1 s à 4 m/s² : 4 m/s, puis 6 m/s, la vitesse de course.
    assert!((run(&mut s, 2.0, true, 20) - 4.0).abs() < 1e-3);
    assert!((run(&mut s, 2.0, true, 15) - 6.0).abs() < 1e-3);
    // Après 2 s de course, il retombe à la marche même si le bouton reste tenu.
    assert!((run(&mut s, 2.0, true, 20) - 2.0).abs() < 1e-3);
    assert!(s.state.winded);
    // Il s'arrête en un quart de seconde, pas d'un coup.
    assert!(run(&mut s, 0.0, false, 2) > 0.5);
    assert_eq!(run(&mut s, 0.0, false, 5), 0.0);
    run(&mut s, 0.0, false, 40);
    assert!(!s.state.winded);
    assert!(run(&mut s, 2.0, true, 20) > 3.9);
    // Un mur coupe l'élan.
    let wall = s.feet + Vec3::X * 2.0;
    s.block(wall, Vec3::new(0.2, 4.0, 4.0), 0.0);
    run(&mut s, 2.0, true, 10);
    assert!(s.state.moving.x < 0.5, "{}", s.state.moving);
}

/// Sans réglage, un jeu existant ne change pas : ni course, ni élan, ni état en plus.
#[test]
fn sans_reglage_le_bouton_de_course_ne_fait_rien() {
    let mut s = Scene::new(Vec3::ZERO);
    let out = s.physics.move_character(
        &s.config,
        s.feet,
        &s.state,
        &CharacterInput {
            wish: Vec3::X * 4.0,
            sprint: true,
            ..CharacterInput::default()
        },
        DT,
        None,
    );
    s.go(Vec3::X * 4.0, false, false, 1);
    assert_eq!((out.position, out.state), (s.feet, s.state));
    assert_eq!((s.state.moving, s.state.effort), (Vec3::ZERO, 0.0));
}

/// Collé à une paroi (voiture, mur qui penche à peine), un personnage immobile reste au sol à
/// chaque pas : pris pour un corps en l'air, il perdait le saut demandé à ce pas-là.
#[test]
fn colle_a_une_paroi_on_reste_au_sol_et_on_saute() {
    for lean in [0.0f32, 0.05, 0.5, 2.0, -0.05, -0.5, -2.0] {
        for gap in 0..50 {
            let gap = gap as f32 * 5e-4;
            let mut s = Scene::new(Vec3::ZERO);
            // Trottoir de 15 cm, et une paroi de 1,3 m posée dessus.
            s.block(Vec3::new(0.0, 0.075, 0.0), Vec3::new(20.0, 0.15, 20.0), 0.0);
            let radius = s.config.radius;
            s.block(Vec3::new(2.0, 0.8, 0.0), Vec3::new(2.0, 1.3, 4.0), lean);
            s.feet = Vec3::new(1.0 - radius - gap, 0.15, 0.0);
            s.go(Vec3::ZERO, false, false, 3);
            for tick in 0..12 {
                s.go(Vec3::ZERO, false, false, 1);
                assert!(
                    s.state.grounded && (s.feet.y - 0.15).abs() < 1e-3,
                    "paroi à {lean}°, écart {gap}, pas {tick} : {} {:?}",
                    s.feet,
                    s.state
                );
            }
            s.go(Vec3::ZERO, true, false, 1);
            assert!(s.feet.y > 0.3, "saut perdu, paroi à {lean}°, écart {gap}");
        }
    }
}
