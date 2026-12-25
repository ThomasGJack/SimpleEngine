//! Phase 170 : un joueur connecté pilote une navette au clavier. Vrai serveur, deux vrais
//! clients : l'un pilote, l'autre est passager et voit le même vol.

#![allow(clippy::unwrap_used)]

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use client::net_input::player_input;
use client::winit::keyboard::KeyCode;
use glam::DVec3;
use se_command::EntityId;
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_net::{LagSettings, MoveInput, ServerConfig};
use se_space::authoring::{Plan, board_command, ship_command};
use se_space::{Helm, HelmKeys, SpaceFlight, Spaceship};
use serde_json::{Value, json};
use server::GameServer;

type Keys<'a> = &'a [KeyCode];

struct Party {
    game: GameServer,
    clients: Vec<NetSession>,
    ship: EntityId,
    last: Instant,
    /// Par client : instant affiché (tick) et hauteur du vaisseau à l'écran.
    seen: Vec<Vec<(f64, f64)>>,
    /// Plus long arrêt entre deux tours de boucle.
    longest: Duration,
}

impl Party {
    /// Deux joueurs au sol, une navette posée à côté du premier.
    fn new(name: &str) -> Self {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
        config.bind = [127, 0, 0, 1].into();
        config.port = 0;
        let dir = std::env::temp_dir().join(format!("se_helm_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let scene = dir.join("base.sescene");
        let json = json!({ "version": 1, "entities": [
            { "components": { "Name": "sol",
                "Transform3d": { "translation": [0.0, -0.5, 0.0] },
                "Collider3d": { "shape": { "box": { "half_extents": [100.0, 0.5, 100.0] } } } } },
        ]});
        std::fs::write(&scene, json.to_string()).unwrap();
        config.scene = Some(scene);
        let game = GameServer::new(&config).unwrap();
        let address = game.net.local_addr().unwrap();
        let clients = [("pilote", 0), ("passager", 60)]
            .into_iter()
            .map(|(who, ms)| {
                let args = ["--connect", &address.to_string(), "--headless"];
                let mut options = NetOptions::parse(args.map(str::to_owned)).unwrap();
                options.name = who.to_owned();
                options.lag = LagSettings {
                    latency: Duration::from_millis(ms),
                    ..LagSettings::default()
                };
                NetSession::new(options).unwrap()
            })
            .collect();
        let mut party = Self {
            game,
            clients,
            ship: EntityId(0),
            last: Instant::now(),
            seen: vec![Vec::new(), Vec::new()],
            longest: Duration::ZERO,
        };
        let begin = Instant::now();
        while (party.clients.iter()).any(|c| c.player_position_3d().is_none()) {
            assert!(begin.elapsed() < Duration::from_secs(15), "connexion");
            party.run(0.05, [&[], &[]]);
        }
        party.run(0.5, [&[], &[]]);
        let at = party.place(0) + DVec3::X * 6.0;
        let asked = json!({ "kind": "shuttle", "position": [at.x, 0.0, at.z] });
        let plan = ship_command(
            &mut party.game.engine.world,
            serde_json::from_value(asked).unwrap(),
        )
        .unwrap();
        party.ship = plan.id;
        party.apply(plan);
        party.run(0.5, [&[], &[]]);
        party
    }

    fn apply(&mut self, plan: Plan) {
        let engine = &mut self.game.engine;
        plan.command
            .apply_forward(&mut engine.world, &engine.registry)
            .unwrap();
    }

    fn board(&mut self, who: usize, more: &Value) {
        let mut asked = json!({ "id": self.id(who), "ship": self.ship });
        let fields = asked.as_object_mut().unwrap();
        fields.extend(more.as_object().unwrap().clone());
        let request = serde_json::from_value(asked).unwrap();
        let plan = board_command(&mut self.game.engine.world, &request).unwrap();
        self.apply(plan);
    }

    /// Le serveur et les clients pendant `seconds`, touches `keys` tenues par chacun.
    fn run(&mut self, seconds: f32, keys: [Keys; 2]) {
        let held = keys.map(|k| k.iter().copied().collect::<HashSet<_>>());
        self.run_with(seconds, |i, client| player_input(client, &held[i]));
    }

    fn run_with(&mut self, seconds: f32, input: impl Fn(usize, &NetSession) -> MoveInput) {
        let end = Instant::now() + Duration::from_secs_f32(seconds);
        while Instant::now() < end {
            self.game.poll();
            let dt = self.last.elapsed();
            self.last = Instant::now();
            self.longest = self.longest.max(dt);
            for (i, client) in self.clients.iter_mut().enumerate() {
                let keys = input(i, client);
                client.frame(dt, keys);
                let tick = client.net.display_tick();
                let world = &mut client.engine.world;
                let mut ships = world.query::<(&Transform3d, &Spaceship)>();
                if let (Some(tick), Some((t, _))) = (tick, ships.iter(world).next()) {
                    self.seen[i].push((tick, t.position().y));
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Un appui bref.
    fn tap(&mut self, who: usize, key: KeyCode) {
        let held = [key];
        let mut keys: [Keys; 2] = [&[], &[]];
        keys[who] = &held;
        self.run(0.2, keys);
        self.run(0.4, [&[], &[]]);
    }

    fn avatar(&mut self, who: usize) -> Entity {
        let name = ["pilote", "passager"][who];
        let viewers = self.game.net.viewers_info();
        viewers.iter().find(|v| v.name == name).unwrap().entity
    }

    fn id(&mut self, who: usize) -> EntityId {
        let avatar = self.avatar(who);
        *self.game.engine.world.get::<EntityId>(avatar).unwrap()
    }

    fn place(&mut self, who: usize) -> DVec3 {
        let avatar = self.avatar(who);
        let world = &self.game.engine.world;
        world.get::<Transform3d>(avatar).unwrap().position()
    }

    fn vessel(&mut self) -> Entity {
        se_ecs::find_entity(&mut self.game.engine.world, self.ship).unwrap()
    }

    fn flight(&mut self) -> SpaceFlight {
        let ship = self.vessel();
        let world = &self.game.engine.world;
        world.get::<SpaceFlight>(ship).unwrap().clone()
    }

    fn height(&mut self) -> f64 {
        self.flight().reading.height
    }

    fn pilot(&mut self) -> Option<String> {
        let ship = self.vessel();
        let helm = self.game.engine.world.get::<Helm>(ship);
        helm.map(|h| h.name.clone())
    }
}

#[test]
fn a_player_flies_and_the_passenger_sees_the_same_flight() {
    // Une machine figée pile à un changement d'allure prolonge à l'écran d'un joueur l'ancienne
    // vitesse (jusqu'à 300 m/s) : l'écart est alors normal. Un arrêt plus court qu'un tick (50 ms)
    // tient dans la marge d'affichage ; au-delà, l'écart atteint 9 m dès 60 ms d'arrêt. La scène est
    // rejouée, et la dernière fois rien n'est excusé.
    for _ in 0..2 {
        match fly_together(Duration::from_millis(50)) {
            None => return,
            Some(gap) => eprintln!("machine figée {gap:?} pendant le vol : on recommence"),
        }
    }
    assert_eq!(fly_together(Duration::MAX), None);
}

/// Joue et vérifie la scène. Les écrans ne sont pas comparés, et l'arrêt est renvoyé, si la machine
/// s'est figée plus de `frozen` entre deux tours de boucle ; les règles du vol le sont toujours.
fn fly_together(frozen: Duration) -> Option<Duration> {
    let mut party = Party::new("vol");
    party.longest = Duration::ZERO;
    // F au pied de la navette : à bord et aux commandes.
    party.tap(0, KeyCode::KeyF);
    assert_eq!(party.pilot().as_deref(), Some("pilote"));
    assert!(party.clients[0].piloted_ship().is_some());
    party.board(1, &json!({ "at": [1.5, -6.9, -1.5] }));
    party.run(0.5, [&[], &[]]);
    assert!(party.clients[1].piloted_ship().is_none());

    // Décollage.
    party.run(2.0, [&[KeyCode::Space], &[]]);
    // Le temps qu'elle s'arrête tout à fait.
    party.run(6.0, [&[], &[]]);
    let high = party.height();
    assert!(high > 150.0, "{high} m");

    // Le passager appuie sur tout, et son jeu modifié envoie n'importe quoi : rien ne change,
    // sauf qu'il marche.
    let before = party.flight();
    let walked = party.place(1);
    let all = [KeyCode::Space, KeyCode::KeyW, KeyCode::KeyC, KeyCode::KeyF];
    party.run(0.8, [&[], &all]);
    party.run_with(0.6, |i, _| match i {
        1 => MoveInput {
            x: 127,
            y: -128,
            buttons: u8::MAX,
            ..MoveInput::default()
        },
        _ => MoveInput::default(),
    });
    let after = party.flight();
    assert_eq!(party.pilot().as_deref(), Some("pilote"));
    assert_eq!(after.controls, before.controls);
    assert_eq!(after.pilot, before.pilot);
    assert!((party.height() - high).abs() < 0.5);
    assert!(party.place(1).distance(walked) > 0.3, "il marche");

    // Un tour sur soi, avec des axes hors bornes : le serveur les borne.
    let level = party.flight().state.attitude;
    let still = party.place(0);
    party.run(1.0, [&[KeyCode::KeyE], &[]]);
    party.run(0.5, [&[], &[]]);
    let turned = party.flight().state.attitude;
    let angle = level.angle_between(turned).to_degrees();
    assert!((10.0..90.0).contains(&angle), "tourné de {angle}°");
    party.run_with(0.5, |i, _| MoveInput {
        x: if i == 0 { 127 } else { 0 },
        y: 0,
        buttons: 0,
        ..MoveInput::default()
    });
    let ship = party.vessel();
    let keys = party.game.engine.world.get::<HelmKeys>(ship).unwrap();
    assert_eq!(keys.roll, 1);
    let turn = party.flight().controls.turn;
    assert!(turn.abs().max_element() <= 1.0, "{turn}");
    assert!(
        party.place(0).distance(still) < 1e-6,
        "le pilote ne marche pas"
    );

    // « Reculer » tenu jusqu'au bout la pose en douceur.
    let begin = Instant::now();
    while !party.flight().state.landed {
        assert!(begin.elapsed() < Duration::from_secs(40), "pas posée");
        party.run(0.5, [&[KeyCode::KeyX], &[]]);
    }
    party.run(0.5, [&[], &[]]);
    let end = party.flight().state;
    assert!(end.destroyed.is_none(), "{end:?}");

    if party.longest > frozen {
        return Some(party.longest);
    }

    // Même vol à l'écran des deux joueurs, au même instant affiché.
    let (mine, theirs) = (&party.seen[0], &party.seen[1]);
    let (mut worst, mut compared) = (0.0f64, 0);
    for (tick, height) in theirs {
        let next = mine.partition_point(|(t, _)| t < tick);
        if next == 0 || next >= mine.len() {
            continue;
        }
        let ((t0, h0), (t1, h1)) = (mine[next - 1], mine[next]);
        if t1 - t0 > 2.0 {
            continue;
        }
        let expected = h0 + (h1 - h0) * (tick - t0) / (t1 - t0).max(1e-9);
        worst = worst.max((height - expected).abs());
        compared += 1;
    }
    let top = theirs.iter().map(|s| s.1).fold(0.0, f64::max);
    println!("{compared} images comparées, sommet {top:.0} m, écart au plus {worst:.2} m");
    assert!(compared > 500 && top > 150.0, "{compared} images, {top} m");
    // Une trajectoire qui change part au même tick : les écrans ne diffèrent que de quelques
    // centimètres. En retard de quatre ticks, l'un voyait encore le vaisseau au sol, 5 m plus bas.
    assert!(worst < 1.0, "écart de {worst} m");

    // F quitte les commandes, F encore fait descendre au pied.
    party.tap(0, KeyCode::KeyF);
    assert_eq!(party.pilot(), None);
    party.tap(0, KeyCode::KeyF);
    assert!(party.place(0).y > -5.0, "{}", party.place(0));
    None
}

#[test]
fn a_pilot_who_disconnects_leaves_a_steady_ship() {
    let mut party = Party::new("coupure");
    party.board(0, &json!({ "pilot": true }));
    party.board(1, &json!({ "at": [1.5, -6.9, -1.5] }));
    party.run(0.5, [&[], &[]]);
    // Installé par un outil : le même pilote, sous son nom de joueur.
    assert_eq!(party.pilot().as_deref(), Some("pilote"));
    party.run(1.5, [&[KeyCode::Space, KeyCode::KeyD], &[]]);
    party.clients[0].net.disconnect();
    party.run(6.0, [&[], &[]]);
    assert_eq!(party.game.net.viewers_info().len(), 1);
    assert_eq!(party.pilot(), None);
    let high = party.height();
    party.run(1.0, [&[], &[]]);
    let drift = party.height() - high;
    assert!(high > 50.0 && drift.abs() < 0.5, "{high} m, {drift} m");

    // Le passager reprend les commandes et la fait se poser toute seule.
    party.tap(1, KeyCode::KeyF);
    assert_eq!(party.pilot().as_deref(), Some("passager"));
    party.tap(1, KeyCode::KeyG);
    let begin = Instant::now();
    while !party.flight().state.landed {
        assert!(begin.elapsed() < Duration::from_secs(90), "pas posée");
        party.run(0.5, [&[], &[]]);
    }
    let end = party.flight().state;
    assert!(end.destroyed.is_none(), "{end:?}");
}
