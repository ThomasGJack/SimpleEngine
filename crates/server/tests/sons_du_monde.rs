//! Validation de la phase 130 en ligne : une caisse en bois tombe sur du métal au serveur, sans
//! script ; le vrai client d'un joueur proche fait le même son, au moment où il voit le choc.
//! Un joueur qui marche entend ses pas sur ce sol.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use glam::Vec3;
use se_audio::contact::{WorldSound, WorldSoundKind, WorldSounds};
use se_ecs::{Model3d, RealMaterial, Transform3d};
use se_net::{MoveInput, NetId, Replicated, ServerConfig};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, RigidBody3d};
use server::GameServer;

struct Stage {
    game: GameServer,
    session: NetSession,
    audio: Option<se_audio::AudioEngine>,
    last: Instant,
    /// Plus long arrêt entre deux images depuis la dernière remise à zéro.
    longest: Duration,
}

impl Stage {
    fn new() -> Self {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut config = ServerConfig::load(assets.join("immersion.seserver")).unwrap();
        config.bind = [127, 0, 0, 1].into();
        config.port = 0;
        config.scene = None;
        let mut game = GameServer::new(&config).unwrap();
        game.engine
            .world
            .insert_resource(se_anim::AnimAssets::new(&assets));
        let server = game.net.local_addr().unwrap().to_string();
        let cache = std::env::temp_dir().join(format!("se_sons_{}", std::process::id()));
        let args = [
            "--connect",
            &server,
            "--name",
            "Ana",
            "--headless",
            "--resource-cache",
            cache.to_str().unwrap(),
        ];
        let options = NetOptions::parse(args.map(str::to_owned)).unwrap();
        Self {
            game,
            session: NetSession::new(options).unwrap(),
            audio: None,
            last: Instant::now(),
            longest: Duration::ZERO,
        }
    }

    /// Fait tourner le serveur et le client jusqu'à `done` ; `false` après `limit` secondes.
    fn run(
        &mut self,
        limit: f32,
        input: MoveInput,
        mut done: impl FnMut(&mut Self) -> bool,
    ) -> bool {
        let end = Instant::now() + Duration::from_secs_f32(limit);
        while Instant::now() < end {
            self.game.poll();
            if self.last.elapsed() >= Duration::from_millis(16) {
                let dt = self.last.elapsed();
                self.last = Instant::now();
                self.longest = self.longest.max(dt);
                self.session.advance(dt, input);
                self.session.play_audio(&mut self.audio, dt);
                if done(self) {
                    return true;
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    }

    fn heard(&self, kind: WorldSoundKind) -> Vec<WorldSound> {
        self.session
            .engine
            .world
            .get_resource::<WorldSounds>()
            .map(|s| s.recent().filter(|s| s.kind == kind).cloned().collect())
            .unwrap_or_default()
    }
}

fn made_of(material: &str) -> RealMaterial {
    RealMaterial {
        material: material.to_owned(),
        finish: "raw".to_owned(),
        wet: false,
    }
}

/// Machine figée plus longtemps que le retard d'affichage : l'écran a sauté des instants, on ne
/// peut plus comparer l'image et le son.
const FROZEN: Duration = Duration::from_millis(80);

/// Un joueur sur un sol d'acier et une caisse qui tombe, jusqu'au bruit du choc. Renvoie aussi
/// l'entité du joueur et la hauteur affichée de la caisse à cet instant.
fn drop_a_crate() -> (Stage, bevy_ecs::entity::Entity, f32) {
    let mut s = Stage::new();
    assert!(s.run(10.0, MoveInput::default(), |s| {
        let net = &s.session.net;
        net.player()
            .is_some_and(|id| net.mirror_entity(id).is_some())
    }));
    let id = s.session.net.player().unwrap();
    let player = s.game.net.entity_of(id).unwrap();
    let stand = s
        .game
        .engine
        .world
        .get::<Transform3d>(player)
        .unwrap()
        .translation;
    let floor = Vec3::new(20.0, 0.25, 20.0);
    s.game.engine.world.spawn((
        Transform3d::from_xyz(stand.x, stand.y - 0.24, stand.z),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: floor,
        }),
        made_of("steel"),
    ));
    let top = stand + Vec3::new(3.0, 1.8, 0.0);
    let falling = s
        .game
        .engine
        .world
        .spawn((
            Transform3d {
                scale: Vec3::splat(0.5),
                ..Transform3d::from_xyz(top.x, top.y, top.z)
            },
            Model3d::new("@cube"),
            Collider3d {
                density: 130.0,
                ..Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::splat(0.5),
                })
            },
            RigidBody3d::new(BodyKind::Dynamic),
            made_of("oak"),
            Replicated,
        ))
        .id();
    s.longest = Duration::ZERO;
    assert!(
        s.run(8.0, MoveInput::default(), |s| !s
            .heard(WorldSoundKind::Impact)
            .is_empty()),
        "aucun choc entendu"
    );
    let net_id = s.game.engine.world.get::<NetId>(falling).unwrap().0;
    let shown = s.session.net.mirror_entity(net_id).unwrap();
    let height = s
        .session
        .engine
        .world
        .get::<Transform3d>(shown)
        .unwrap()
        .translation
        .y
        - (stand.y + 0.01);
    (s, player, height)
}

#[test]
fn a_player_hears_the_crate_that_falls_on_the_server() {
    let (mut s, mut player, mut height) = drop_a_crate();
    for _ in 0..4 {
        if s.longest < FROZEN {
            break;
        }
        eprintln!(
            "machine figée {:?} pendant la chute : on recommence",
            s.longest
        );
        (s, player, height) = drop_a_crate();
    }
    // Le choc s'entend quand la caisse affichée touche le sol, pas avant.
    assert!(height < 0.6, "caisse affichée à {height} m du sol");
    let sound = s.heard(WorldSoundKind::Impact).remove(0);
    let mut names = sound.bodies.clone().map(|b| b.material);
    names.sort();
    assert_eq!(names, ["oak", "steel"]);
    assert!(sound.level > 60.0, "{sound:?}");

    let walk = MoveInput::new(0, 1);
    assert!(
        s.run(8.0, walk, |s| s.heard(WorldSoundKind::Step).len() >= 3),
        "aucun pas entendu"
    );
    let steps = s.heard(WorldSoundKind::Step);
    assert!(
        steps.iter().all(|s| s.bodies[1].material == "steel"),
        "{steps:?}"
    );

    // Une vitre casse au serveur : le joueur l'entend casser, puis ses éclats tomber.
    let world = &mut s.game.engine.world;
    let at = world.get::<Transform3d>(player).unwrap().translation + Vec3::new(3.0, 1.0, 0.0);
    let pane = se_command::EntityId(900_001);
    world.spawn((
        pane,
        Transform3d::from_xyz(at.x, at.y, at.z),
        Collider3d {
            density: 2500.0,
            ..Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(0.5, 0.5, 0.002),
            })
        },
        made_of("glass"),
        se_destruction::Breakable::default(),
        Replicated,
    ));
    assert!(!s.run(0.3, MoveInput::default(), |_| false));
    let shot = se_destruction::HitRequest {
        id: Some(pane),
        speed: Some(12.0),
        mass: Some(5.0),
        ..se_destruction::HitRequest::default()
    };
    se_destruction::hit(&mut s.game.engine.world, &shot).unwrap();
    assert!(
        s.run(8.0, MoveInput::default(), |s| {
            !s.heard(WorldSoundKind::Break).is_empty()
                && s.heard(WorldSoundKind::Impact)
                    .iter()
                    .any(|i| i.bodies.iter().any(|b| b.material == "glass"))
        }),
        "la vitre casse en silence"
    );
    let broken = s.heard(WorldSoundKind::Break).remove(0);
    assert_eq!(broken.bodies[0].material, "glass");
    assert!(broken.burst.unwrap().pieces > 1, "{broken:?}");

    // Des charges explosent à 400 m pendant que les éclats glissent encore : bien au-delà d'un
    // choc, le joueur les entend toutes.
    let at = at + Vec3::X * 400.0;
    for i in 0..5_usize {
        s.game.engine.world.spawn((
            se_ecs::EntityId(9_999_001 + i as u64),
            se_ecs::GasBlast {
                tnt: 1.0,
                vanish: false,
            },
            Transform3d::from_xyz(at.x, at.y, at.z),
        ));
        assert!(
            s.run(5.0, MoveInput::default(), |s| {
                s.heard(WorldSoundKind::Blast).len() > i
            }),
            "l'explosion {i} est muette"
        );
        let blast = s.heard(WorldSoundKind::Blast).remove(i);
        assert!(blast.position.distance(at) < 0.1, "{blast:?}");
    }
    // Tout est joué au fur et à mesure.
    let mut sounds = s.session.engine.world.resource_mut::<WorldSounds>();
    assert!(sounds.take().is_empty());
}
