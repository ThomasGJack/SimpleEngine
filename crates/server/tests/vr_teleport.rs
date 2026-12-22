//! Phase 84 : une téléportation VR sur un vrai serveur s'arrête aux murs, arrive sur le sol
//! et n'est pas prise pour de la triche.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::Vec3;
use se_ecs::Transform3d;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_xr::{RIG_MESSAGE_KIND, RigMessage};
use server::GameServer;

struct Play {
    game: GameServer,
    vera: NetClient,
    last: Instant,
}

impl Play {
    fn run(&mut self, seconds: f32) {
        let end = Instant::now() + Duration::from_secs_f32(seconds);
        while Instant::now() < end {
            self.game.poll();
            let now = Instant::now();
            self.vera.update(now - self.last, MoveInput::default());
            self.last = now;
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn position(&self) -> Vec3 {
        let entity = self
            .game
            .net
            .entity_of(self.vera.player().unwrap())
            .unwrap();
        let world = &self.game.engine.world;
        world.get::<Transform3d>(entity).unwrap().translation
    }

    fn teleport(&mut self, tick: u32, to: Vec3) {
        let rig = RigMessage {
            tick,
            teleport: Some(to),
            ..RigMessage::default()
        };
        self.vera
            .send_extension(RIG_MESSAGE_KIND, serde_json::to_value(rig).unwrap());
        self.run(0.6);
    }
}

#[test]
fn a_vr_teleport_respects_walls_ground_and_anticheat() {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("immersion.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    // Un mur : personne ne dépasse z = -10 (face du mur à -10,3, rayon du joueur 0,3).
    game.engine.world.spawn((
        Transform3d::from_xyz(0.0, 2.0, -10.8),
        se_physics::Collider3d::new(se_physics::ColliderShape3d::Box {
            half_extents: Vec3::new(100.0, 2.0, 0.5),
        }),
    ));
    let options = ClientOptions::new(game.net.local_addr().unwrap(), "Vera");
    let mut play = Play {
        game,
        vera: NetClient::connect(options).unwrap(),
        last: Instant::now(),
    };
    let begin = Instant::now();
    while play.vera.state() != &ClientState::Connected || play.vera.player().is_none() {
        assert!(begin.elapsed() < Duration::from_secs(10));
        play.run(0.05);
    }
    play.run(0.5);
    let start = play.position();

    // 9 m d'un coup (au-delà du seuil de 8 m de l'anti-triche), en visant le ciel : accepté,
    // mais au sol.
    play.teleport(1, start + Vec3::new(9.0, 50.0, 0.0));
    let landed = play.position();
    assert!((landed.x - start.x - 9.0).abs() < 0.05, "{landed}");
    // Un personnage se tient jusqu'à 1 cm au-dessus du sol (marge de contact du contrôleur).
    assert!(landed.y.abs() < 0.015, "{landed}");

    // Aussitôt après, le budget manque ; avec le temps, il revient. Le mur arrête le trajet.
    play.teleport(2, landed + Vec3::new(0.0, 0.0, -11.5));
    let refused = play.position();
    assert!(refused.distance(landed) < 0.015, "{refused} {landed}");
    play.run(2.0);
    play.teleport(3, landed + Vec3::new(0.0, 0.0, -11.5));
    let stopped = play.position();
    assert!((-10.05..=-9.7).contains(&stopped.z), "{stopped}");

    let detections = play.game.admin.guard.detections(None);
    assert!(detections.is_empty(), "{detections:?}");
}
