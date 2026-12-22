//! Phase 84 — le mode VR du client, de bout en bout sans casque : un vrai serveur UDP, un
//! joueur VR (`NetVr`, la même partie que `client --connect --vr`) piloté par un casque
//! simulé, et un joueur PC (`NetSession`).
//!
//! Le joueur VR prend un cube, le tend, le joueur PC le lui prend ; il se téléporte ; les
//! deux yeux sont dessinés avec le vrai moteur 3D.
//!
//! `cargo test -p client --test vr -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use client::net_game::{NetOptions, NetSession};
use client::view3d::{SceneModels, StereoViews, draw_stereo};
use client::vr::avatars::XrAvatars;
use client::vr::net::NetVr;
use client::vr::{VrFrame, VrHost};
use glam::{Vec2, Vec3};
use se_ecs::{ComponentRegistry, Model3d, Transform3d};
use se_net::{
    ClientState, MoveInput, NetId, NetServer, Replicated, ReplicationRegistry, ServerConfig,
};
use se_render::{EyeImage, GpuContext, OffscreenRenderer};
use se_xr::{
    Grabbable, Hand, Held, HoldSlot, SimulatedHeadset, XR_REPLICATED, XrClient, XrDevice, XrServer,
    XrSettings, register_xr_components, send_use,
};

struct Game {
    net: NetServer,
    xr_server: XrServer,
    world: World,
    registry: ComponentRegistry,
    accumulator: Duration,
    last: Instant,
    vera: NetVr,
    xr: XrClient,
    headset: SimulatedHeadset,
    paul: NetSession,
}

impl Game {
    /// Une image (~8 ms) du serveur, du joueur VR et du joueur PC.
    fn frame(&mut self) -> VrFrame {
        std::thread::sleep(Duration::from_millis(8));
        let now = Instant::now();
        let dt = now - self.last;
        self.last = now;
        self.net.receive(dt, &mut self.world);
        self.accumulator += dt;
        let step = Duration::from_millis(50);
        while self.accumulator >= step {
            self.accumulator -= step;
            self.net.apply_inputs(&mut self.world, step.as_secs_f32());
            self.xr_server.tick(&mut self.net, &mut self.world);
            self.net.assign_net_ids(&mut self.world);
            self.net.send(&mut self.world, &self.registry);
        }
        let image = self.headset.poll().unwrap();
        let frame = self.vera.frame(&mut self.xr, &image, dt).unwrap();
        self.paul.frame(dt, MoveInput::default());
        frame
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self, &VrFrame) -> bool) {
        let start = Instant::now();
        loop {
            let frame = self.frame();
            if done(self, &frame) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "jamais arrivé : {what}"
            );
        }
    }

    fn avatar(&mut self, id: u32) -> Entity {
        let mut q = self.world.query::<(Entity, &NetId)>();
        q.iter(&self.world).find(|(_, n)| n.0 == id).unwrap().0
    }
}

fn session(port: u16, name: &str) -> NetSession {
    let args = [
        "--connect",
        &format!("127.0.0.1:{port}"),
        "--name",
        name,
        "--resource-cache",
        std::env::temp_dir()
            .join(format!("se_vr_test_{name}_{}", std::process::id()))
            .to_str()
            .unwrap(),
    ]
    .map(str::to_owned);
    NetSession::new(NetOptions::parse(args).unwrap()).unwrap()
}

#[test]
fn a_vr_player_hands_an_object_to_a_pc_player_and_sees_in_stereo() {
    let mut eyes = Eyes::new();
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        player_model: Some("@cube".into()),
        ..ServerConfig::default()
    };
    let mut registry = ComponentRegistry::with_base_components();
    register_xr_components(&mut registry).unwrap();
    let mut replication = ReplicationRegistry::base();
    for name in XR_REPLICATED {
        replication.add(name, &registry).unwrap();
    }
    let net = NetServer::bind(&config, replication).unwrap();
    let port = net.local_addr().unwrap().port();
    let mut world = World::new();
    let start = Vec3::new(0.2, 1.15, -0.4);
    let object = world
        .spawn((
            Replicated,
            Transform3d {
                scale: Vec3::splat(0.2),
                ..Transform3d::from_xyz(start.x, start.y, start.z)
            },
            Model3d {
                tint: [1.0, 0.05, 0.05, 1.0],
                ..Model3d::new("@cube")
            },
            Grabbable::default(),
        ))
        .id();
    let mut game = Game {
        net,
        xr_server: XrServer::default(),
        world,
        registry,
        accumulator: Duration::ZERO,
        last: Instant::now(),
        vera: NetVr::new(session(port, "Vera")),
        xr: XrClient::new(XrSettings::default()),
        headset: SimulatedHeadset::standing(1.75),
        paul: session(port, "Paul"),
    };
    game.until("connexion", |g, _| {
        [&g.vera.session, &g.paul]
            .iter()
            .all(|s| s.net.state() == &ClientState::Connected && s.net.entities().len() >= 3)
    });
    let vera_id = game.vera.session.net.player().unwrap();
    let paul_id = game.paul.net.player().unwrap();
    let (vera, paul) = (game.avatar(vera_id), game.avatar(paul_id));
    game.world
        .entity_mut(vera)
        .insert(Transform3d::from_xyz(0.0, 0.0, 0.0));
    game.world
        .entity_mut(paul)
        .insert(Transform3d::from_xyz(0.0, 0.0, -1.6));
    game.until("joueurs en place", |_, f| {
        f.avatar.length() < 0.05 && f.entity.is_some()
    });

    // Vera serre la main sur le cube, le PC le voit dans sa main.
    game.headset.hand_mut(Hand::Right).grip = 1.0;
    game.until("prise", |g, _| g.vera.holding() == [false, true]);
    // Son cube suit sa main à l'image même, sans attendre le serveur.
    let hand = Vec3::new(0.15, 1.2, -0.85);
    game.headset.hand_mut(Hand::Right).pose.position = hand;
    let frame = game.frame();
    let shown = {
        let engine = game.vera.engine();
        let mut q = engine.world.query::<(&Held, &Transform3d)>();
        q.iter(&engine.world).next().unwrap().1.translation
    };
    assert!(shown.distance(frame.avatar + hand) < 1e-3, "{shown}");
    game.until("le serveur suit la main", |g, _| {
        let at = g.world.get::<Transform3d>(object).unwrap().translation;
        at.distance(hand) < 0.05
    });
    // Le joueur PC voit le casque et les deux mains de Vera (5 pièces).
    let seen = XrAvatars::default().models(&mut game.paul.engine.world, None, 0.0);
    assert_eq!(seen.len(), 5);

    if let Some(eyes) = &mut eyes {
        stereo_image(&mut game, eyes);
    }

    // Paul prend le cube tendu.
    assert!(send_use(&mut game.paul.net, 1));
    game.until("échange", |g, _| {
        g.world
            .get::<Held>(object)
            .is_some_and(|h| h.holder == paul_id && h.slot == HoldSlot::Carry)
            && g.vera.holding() == [false; 2]
    });
    game.headset.hand_mut(Hand::Right).grip = 0.0;

    // Téléportation : viser devant soi, puis relâcher le stick. Une seule image la porte,
    // elle arrive quand même au serveur.
    game.headset.hand_mut(Hand::Right).stick = Vec2::Y;
    let mut target = None;
    game.until("visée", |_, f| {
        target = f.update.teleport_aim;
        target.is_some()
    });
    game.headset.hand_mut(Hand::Right).stick = Vec2::ZERO;
    let target = target.unwrap();
    game.until("téléportation", |g, f| {
        let at = g.world.get::<Transform3d>(vera).unwrap().translation;
        at.distance(target) < 0.3 && f.avatar.distance(target) < 0.3
    });
}

/// Moteur 3D des deux yeux. Une première image compile les shaders avant la partie : sur un
/// GPU logiciel, cela dure plus que le délai de déconnexion du réseau.
struct Eyes {
    gpu: GpuContext,
    images: [EyeImage; 2],
    renderer: OffscreenRenderer,
    models: SceneModels,
}

impl Eyes {
    fn new() -> Option<Self> {
        let gpu = match GpuContext::new_headless() {
            Ok(gpu) => gpu,
            Err(e) => {
                println!("pas de GPU ({e}) : rendu stéréo non vérifié");
                return None;
            }
        };
        let image = || EyeImage::new(&gpu, (160, 176)).unwrap();
        let mut eyes = Self {
            images: [image(), image()],
            renderer: OffscreenRenderer::with_gpu(gpu.clone(), 16, 16).unwrap(),
            models: SceneModels::new("."),
            gpu,
        };
        let mut engine = se_core::Engine::new(20.0).unwrap();
        engine.world.spawn(Model3d::new("@cube"));
        let mut headset = SimulatedHeadset::standing(1.75);
        let update = XrClient::new(XrSettings::default()).update(
            &headset.poll().unwrap(),
            None,
            Vec3::ZERO,
            &|_, _| 0.0,
            0.01,
        );
        eyes.draw(&mut engine, update.eyes);
        Some(eyes)
    }

    fn draw(&mut self, engine: &mut se_core::Engine, eyes: [se_xr::EyeView; 2]) {
        let views = StereoViews {
            eyes,
            vignette: 0.0,
        };
        draw_stereo(
            &mut self.renderer,
            &self.images,
            engine,
            &mut self.models,
            &views,
            0.016,
        )
        .unwrap();
    }

    /// Colonne moyenne des pixels rouges d'un œil.
    fn red_column(&self, eye: usize) -> f32 {
        let pixels = self.images[eye].read(&self.gpu).unwrap();
        let (mut sum, mut count) = (0u32, 0u32);
        for (i, p) in pixels.rgba().chunks(4).enumerate() {
            if u32::from(p[0]) > 60 + u32::from(p[2]) {
                sum += i as u32 % pixels.width();
                count += 1;
            }
        }
        assert!(count > 20, "cube tendu invisible ({count} pixels)");
        sum as f32 / count as f32
    }
}

/// Le cube rouge tendu par Vera est visible, décalé d'un œil à l'autre, et son propre corps
/// (un cube autour de sa tête) ne bouche pas la vue.
fn stereo_image(game: &mut Game, eyes: &mut Eyes) {
    let frame = game.frame();
    eyes.models.hidden = frame.entity;
    eyes.draw(game.vera.engine(), frame.update.eyes);
    let (left, right) = (eyes.red_column(0), eyes.red_column(1));
    println!("cube tendu : colonne {left:.1} (œil gauche), {right:.1} (œil droit) sur 160");
    assert!(left - right > 1.0, "pas de relief : {left} / {right}");
}
