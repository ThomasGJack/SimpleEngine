//! Phase 201 en ligne : deux joueurs voient l'objet changer de main au même moment, et ce qu'un
//! joueur prend va dans sa main.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use glam::Vec3;
use se_action::Action;
use se_command::EntityId;
use se_ecs::entity::Entity;
use se_ecs::{Grasp, Model3d, Parent, RealMaterial, Transform3d};
use se_hands::{Act, Hands, Order};
use se_net::{MoveInput, NetId, ServerConfig};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, RigidBody3d};
use se_xr::{ByHand, Grabbable, Held};
use server::GameServer;

const STEP: Duration = Duration::from_millis(50);
const BODY: &str = "models/corps_reference.glb";

struct Table {
    game: GameServer,
    screens: Vec<NetSession>,
    dir: PathBuf,
    shown: Duration,
    beat: (u32, Instant),
}

impl Table {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("se_mains_{name}_{}/assets", std::process::id()));
        std::fs::create_dir_all(dir.join("models")).unwrap();
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        std::fs::copy(assets.join(BODY), dir.join(BODY)).unwrap();
        std::fs::write(
            dir.join("sol.sescene"),
            r#"{ "version": 2, "entities": [ { "components": { "Name": "sol",
                "Transform3d": { "translation": [0, -0.5, 0] },
                "Collider3d": { "shape": { "box": { "half_extents": [50, 0.5, 50] } } } } } ] }"#,
        )
        .unwrap();
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            slots: 4,
            scene: Some(dir.join("sol.sescene")),
            player_model: Some(BODY.into()),
            ..ServerConfig::default()
        };
        let mut table = Self {
            game: GameServer::new(&config).unwrap(),
            screens: Vec::new(),
            dir,
            shown: Duration::ZERO,
            beat: (0, Instant::now()),
        };
        table.join();
        table.join();
        table.live(1.5, |_| {});
        table
    }

    fn join(&mut self) {
        let to = self.game.net.local_addr().unwrap().to_string();
        let args = ["--connect", &to, "--headless"].map(str::to_owned);
        let mut options = NetOptions::parse(args).unwrap();
        options.assets.clone_from(&self.dir);
        options.resource_cache = Some(self.dir.join(format!("cache{}", self.screens.len())));
        self.screens.push(NetSession::new(options).unwrap());
    }

    /// `seconds` du temps du serveur ; `look` regarde les deux écrans à chaque image.
    fn live(&mut self, seconds: f32, mut look: impl FnMut(&mut Self)) {
        let first = self.game.net.tick();
        let ticks = (seconds * 20.0) as u32;
        let limit = Instant::now() + Duration::from_secs(60);
        loop {
            self.game.poll();
            let done = self.game.net.tick() - first;
            let now = Instant::now();
            if self.beat.0 != first + done {
                self.beat = (first + done, now);
            }
            let within = (now - self.beat.1).min(STEP);
            let dt = (STEP * (first + done) + within).saturating_sub(self.shown);
            self.shown += dt;
            for s in &mut self.screens {
                s.advance(dt, MoveInput::default());
            }
            look(self);
            if done >= ticks {
                return;
            }
            assert!(now < limit, "le serveur n'avance plus : {done} ticks");
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn person(&mut self, id: u64, at: Vec3, yaw: f32) -> Entity {
        let pose = Transform3d {
            translation: at,
            rotation: Vec3::Y * yaw,
            ..Transform3d::IDENTITY
        };
        let world = &mut self.game.engine.world;
        world
            .spawn((EntityId(id), pose, Model3d::new(BODY), Hands::default()))
            .id()
    }

    /// Une balle de 7 cm sur une tablette.
    fn ball(&mut self, id: u64, at: Vec3) -> Entity {
        let world = &mut self.game.engine.world;
        let half_extents = Vec3::new(0.2, 0.02, 0.2);
        world.spawn((
            Transform3d::from_xyz(at.x, at.y - 0.055, at.z),
            Collider3d::new(ColliderShape3d::Box { half_extents }),
        ));
        let mut ball = Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::splat(0.5),
        });
        ball.density = 200.0;
        world
            .spawn((
                EntityId(id),
                Transform3d {
                    scale: Vec3::splat(0.07),
                    ..Transform3d::from_xyz(at.x, at.y, at.z)
                },
                Model3d::new("@sphere"),
                RealMaterial {
                    material: "rubber".to_owned(),
                    finish: "raw".to_owned(),
                    wet: false,
                },
                ball,
                RigidBody3d::new(BodyKind::Dynamic),
            ))
            .id()
    }

    fn net_id(&self, e: Entity) -> u32 {
        self.game.engine.world.get::<NetId>(e).unwrap().0
    }

    /// Personnage qui tient l'objet à l'écran.
    fn holder(&self, screen: usize, item: u32, who: &[u32]) -> Option<u32> {
        let s = &self.screens[screen];
        let holder = se_ecs::parent_of(&s.engine.world, s.net.mirror_entity(item)?)?;
        who.iter()
            .copied()
            .find(|id| s.net.mirror_entity(*id) == Some(holder))
    }

    fn seen<T: Clone + se_ecs::component::Component>(&self, screen: usize, id: u32) -> Option<T> {
        let s = &self.screens[screen];
        s.engine.world.get::<T>(s.net.mirror_entity(id)?).cloned()
    }
}

/// Distance entre la paume droite et l'objet, telle que l'écran `screen` les montre.
fn in_palm(table: &Table, screen: usize, who: u32, item: u32) -> Option<f32> {
    let s = &table.screens[screen];
    let world = &s.engine.world;
    let body = world.get::<Transform3d>(s.net.mirror_entity(who)?)?;
    let item = world.get::<Transform3d>(s.net.mirror_entity(item)?)?;
    let own = body.quat().inverse() * (item.translation - body.translation);
    let near = [true, false].map(|right| {
        se_anim::hand_place(world, s.net.mirror_entity(who).unwrap(), right)
            .map_or(f32::MAX, |h| h.palm.distance(own))
    });
    Some(near[0].min(near[1]))
}

#[test]
fn both_players_see_the_object_change_hands_together() {
    let mut table = Table::new("don");
    let ana = table.person(9001, Vec3::new(3.0, 0.0, 0.0), 0.0);
    let bob = table.person(9002, Vec3::new(3.0, 0.0, -1.0), 180.0);
    let ball = table.ball(9003, Vec3::new(3.25, 0.95, -0.35));
    table.live(1.0, |_| {});
    let ids = [ana, bob, ball].map(|e| table.net_id(e));
    let orders = [
        Act::Take {
            item: 9003,
            grip: None,
        },
        Act::Give { to: 9002 },
    ];
    for act in orders {
        let world = &mut table.game.engine.world;
        let mut hands = world.get_mut::<Hands>(ana).unwrap();
        hands.orders.push(Order { hand: None, act });
    }
    // Moment (temps du serveur, s) où chaque écran montre l'objet chez Ana puis chez Bob.
    let mut taken = [[None::<f32>; 2]; 2];
    let mut worst = 0.0f32;
    table.live(8.0, |t| {
        for (screen, taken) in taken.iter_mut().enumerate() {
            let Some(holder) = t.holder(screen, ids[2], &ids[..2]) else {
                continue;
            };
            for (n, who) in ids[..2].iter().enumerate() {
                if holder == *who {
                    let now = t.shown.as_secs_f32();
                    let since = now - *taken[n].get_or_insert(now);
                    // Prise faite : l'objet reste dans la paume que cet écran dessine.
                    if since > 0.4 && taken[1].is_none_or(|_| n == 1) {
                        worst = worst.max(in_palm(t, screen, *who, ids[2]).unwrap());
                    }
                }
            }
        }
    });
    println!(
        "{:?}",
        table
            .game
            .engine
            .world
            .resource::<se_hands::HandEvents>()
            .list
    );
    println!(
        "{taken:?}, objet à {:.1} cm de la paume au plus",
        worst * 100.0
    );
    let when = taken.map(|s| s.map(|t| t.expect("l'objet n'a pas changé de main à cet écran")));
    for n in 0..2 {
        let gap = (when[0][n] - when[1][n]).abs();
        assert!(gap <= 0.051, "vu à {gap:.3} s d'écart");
    }
    assert!(worst < 0.09, "objet à {worst} m de la paume");
    let grasp = table.seen::<Grasp>(1, ids[1]).unwrap();
    assert!(grasp.right.is_some() || grasp.left.is_some());
}

#[test]
fn what_a_player_grabs_goes_into_their_hand() {
    let mut table = Table::new("prise");
    let me = table.screens[0].net.player().unwrap();
    let avatar = table.game.net.entity_of(me).unwrap();
    let pose = *table.game.engine.world.get::<Transform3d>(avatar).unwrap();
    let front = pose.translation + pose.quat() * Vec3::new(0.25, 0.95, -0.4);
    let ball = table.ball(9003, front);
    let grab = Grabbable::default();
    table.game.engine.world.entity_mut(ball).insert(grab);
    table.live(1.0, |_| {});
    let id = table.net_id(ball);
    let act = |table: &mut Table, action| {
        let s = &mut table.screens[0];
        assert!(s.actions.perform(&mut s.net, &mut s.engine.world, action));
    };
    act(&mut table, Action::Grab { target: id });
    table.live(3.0, |_| {});
    let world = &table.game.engine.world;
    println!("{:?}", world.resource::<se_hands::HandEvents>().list);
    assert_eq!(world.get::<ByHand>(ball), Some(&ByHand::Taken));
    assert!(world.get::<Held>(ball).is_some());
    for screen in 0..2 {
        let far = in_palm(&table, screen, me, id).unwrap();
        assert!(far < 0.09, "écran {screen} : objet à {far} m de la paume");
    }
    act(&mut table, Action::Drop {});
    table.live(2.0, |_| {});
    let world = &table.game.engine.world;
    assert!(world.get::<ByHand>(ball).is_none() && world.get::<Parent>(ball).is_none());
    let y = world.get::<Transform3d>(ball).unwrap().translation.y;
    assert!(y < 0.95 && y > 0.0, "tombé à {y} m");
}
