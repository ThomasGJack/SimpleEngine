//! Phase 132 : une partie en ligne se joue au doigt, par le chemin que prennent les vrais
//! doigts. Le joueur marche du pouce, ramasse un objet avec le bouton qui apparaît à portée,
//! et ne voit que les commandes qui servent.

#![allow(clippy::unwrap_used)]

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use client::net_input::{NetTouch, move_input};
use client::net_pad::NetPad;
use client::touch_view::Pointer;
use client::winit::event::TouchPhase;
use client::winit::keyboard::KeyCode;
use glam::{Vec2, Vec3};
use se_action::Pickup;
use se_ecs::{Model3d, Transform3d};
use se_gameplay::{GameData, ItemDef};
use se_input::TouchShape;
use se_input::gilrs::{Axis, Button};
use se_net::{Replicated, ServerConfig};
use server::GameServer;

const SCREEN: (u32, u32) = (2400, 1080);

struct Phone {
    game: GameServer,
    session: NetSession,
    touch: NetTouch,
    pressed: HashSet<KeyCode>,
    pad: NetPad,
    last: Instant,
}

impl Phone {
    fn join() -> Self {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut config = ServerConfig::load(assets.join("immersion.seserver")).unwrap();
        config.bind = [127, 0, 0, 1].into();
        config.port = 0;
        config.scene = None;
        let mut game = GameServer::new(&config).unwrap();
        game.engine
            .world
            .insert_resource(se_anim::AnimAssets::new(&assets));
        let bread: ItemDef =
            serde_json::from_value(serde_json::json!({"id": "pain", "name": "Pain"})).unwrap();
        let mut data = game
            .engine
            .world
            .get_resource_or_insert_with(GameData::default);
        std::sync::Arc::make_mut(&mut data.items).insert("pain".to_owned(), bread);
        let cache = std::env::temp_dir().join(format!("se_tactile_ligne_{}", std::process::id()));
        let address = game.net.local_addr().unwrap().to_string();
        let args = [
            "--connect",
            &address,
            "--name",
            "pouce",
            "--headless",
            "--resource-cache",
            cache.to_str().unwrap(),
        ];
        let options = NetOptions::parse(args.map(str::to_owned)).unwrap();
        let (touch, problems) = NetTouch::load(&assets);
        assert!(problems.is_empty(), "{problems:?}");
        let mut phone = Self {
            game,
            session: NetSession::new(options).unwrap(),
            touch,
            pressed: HashSet::new(),
            pad: NetPad::new().unwrap(),
            last: Instant::now(),
        };
        let begin = Instant::now();
        while phone.session.player_position_3d().is_none() {
            assert!(begin.elapsed() < Duration::from_secs(10), "connexion");
            phone.run(0.05);
        }
        phone.run(0.5);
        phone
    }

    /// Serveur et client pendant `seconds`, à environ 60 images par seconde.
    fn run(&mut self, seconds: f32) {
        let end = Instant::now() + Duration::from_secs_f32(seconds);
        let mut next = Instant::now();
        while Instant::now() < end {
            self.game.poll();
            if Instant::now() >= next {
                next += Duration::from_millis(16);
                let dt = self.last.elapsed();
                self.last = Instant::now();
                self.touch
                    .play(&mut self.session, &mut self.pressed, dt.as_secs_f32());
                self.pad.play(&mut self.session, true, dt.as_secs_f32());
                let held = self.pressed.union(self.pad.held()).copied().collect();
                self.session.frame(dt, move_input(&held));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn finger(&mut self, phase: TouchPhase, at: [f32; 2]) -> Option<Pointer> {
        let at = Vec2::new(at[0] * SCREEN.0 as f32, at[1] * SCREEN.1 as f32);
        self.touch.input.handle(1, phase, at, SCREEN, false)
    }

    fn buttons(&self) -> Vec<(String, [f32; 2])> {
        let shapes = self.touch.input.shapes(SCREEN);
        shapes
            .into_iter()
            .filter_map(|s| match s {
                TouchShape::Button { label, at, .. } => Some((label, at)),
                TouchShape::Stick { .. } => None,
            })
            .collect()
    }

    /// Pose un pain à portée du joueur.
    fn drop_bread(&mut self) {
        let at = self.position();
        self.game.engine.world.spawn((
            Model3d::new("@cube"),
            Transform3d::from_xyz(at.x + 0.6, at.y + 0.5, at.z),
            Pickup {
                item: "pain".to_owned(),
                ..Pickup::default()
            },
            Replicated,
        ));
    }

    fn position(&self) -> Vec3 {
        self.session.player_position_3d().unwrap()
    }
}

#[test]
fn an_online_game_is_played_with_a_finger() {
    let mut phone = Phone::join();
    // Le pouce pousse le manche vers le haut, puis se lève.
    let start = phone.position();
    assert_eq!(phone.finger(TouchPhase::Started, [0.2, 0.7]), None);
    assert_eq!(phone.finger(TouchPhase::Moved, [0.2, 0.5]), None);
    phone.run(1.0);
    phone.finger(TouchPhase::Ended, [0.2, 0.5]);
    phone.run(0.3);
    let there = phone.position();
    assert!(start.z - there.z > 1.0, "de {start} à {there}");
    phone.run(0.5);
    assert!(
        there.distance(phone.position()) < 0.1,
        "le joueur continue seul"
    );

    // Rien à portée : pas de bouton pour agir, ni pour conduire.
    let names = |p: &Phone| p.buttons().into_iter().map(|b| b.0).collect::<Vec<_>>();
    assert_eq!(names(&phone), ["Sauter", "Accroupi"]);
    phone.drop_bread();
    phone.run(0.6);
    let act = phone
        .buttons()
        .into_iter()
        .find(|(label, _)| label == "Agir")
        .unwrap_or_else(|| panic!("pas de bouton « Agir » : {:?}", names(&phone)))
        .1;
    assert_eq!(phone.finger(TouchPhase::Started, act), None);
    phone.run(0.1);
    phone.finger(TouchPhase::Ended, act);
    phone.run(0.6);
    let bag = phone.session.actions.inventory().map(|i| i.count("pain"));
    assert_eq!(bag, Some(1));
    assert_eq!(names(&phone), ["Sauter", "Accroupi"]);

    // Ailleurs, le doigt sert de souris : il vise et il tire.
    assert!(matches!(
        phone.finger(TouchPhase::Started, [0.6, 0.3]),
        Some(Pointer::Down(_))
    ));
}

/// La manette ne servait qu'aux courses : à pied, elle ne faisait rien.
#[test]
fn an_online_game_is_played_with_a_gamepad() {
    let mut player = Phone::join();
    let start = player.position();
    player.pad.players.pad_axis(0, Axis::LeftStickY, 1.0);
    player.run(1.0);
    player.pad.players.pad_axis(0, Axis::LeftStickY, 0.0);
    player.run(0.8);
    let there = player.position();
    assert!(start.z - there.z > 1.0, "de {start} à {there}");

    player.drop_bread();
    player.run(0.6);
    player.pad.players.pad_button(0, Button::West, true);
    player.run(0.1);
    player.pad.players.pad_button(0, Button::West, false);
    player.run(0.6);
    let bag = player.session.actions.inventory().map(|i| i.count("pain"));
    assert_eq!(bag, Some(1));

    // Le stick droit vise, la gâchette tire de ce côté de l'écran.
    let screen = Vec2::new(1280.0, 720.0);
    assert_eq!(player.pad.fires_at(screen), None);
    player.pad.players.pad_axis(0, Axis::RightStickX, 1.0);
    player
        .pad
        .players
        .pad_button(0, Button::RightTrigger2, true);
    player.run(0.1);
    let aimed = player.pad.fires_at(screen).unwrap();
    assert!(aimed.x > 800.0 && (aimed.y - 360.0).abs() < 1.0, "{aimed}");
}
