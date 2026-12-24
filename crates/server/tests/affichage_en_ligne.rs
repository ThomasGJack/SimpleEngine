//! Affichage d'une partie en ligne : liste des joueurs, arrivées et départs dans le chat, noms
//! au-dessus des autres joueurs, compteur au volant. `SE_INTERFACE_PNG=<dossier>` garde les images.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use client::name_tags::NameTags;
use client::net_game::{NetOptions, NetSession};
use glam::Vec3;
use se_ecs::Transform3d;
use se_net::{MoveInput, ServerConfig};
use se_render::Camera2d;
use se_ui::UiFlow;
use serde_json::{Value, json};
use server::GameServer;

const SIZE: (u32, u32) = (960, 540);

struct Table {
    game: GameServer,
    players: Vec<NetSession>,
    root: PathBuf,
}

impl Table {
    fn new(name: &str) -> Self {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut config = ServerConfig::load(assets.join("immersion.seserver")).unwrap();
        config.bind = [127, 0, 0, 1].into();
        config.port = 0;
        config.scene = None;
        Self {
            game: GameServer::new(&config).unwrap(),
            players: Vec::new(),
            root: std::env::temp_dir().join(format!("se_{name}_{}", std::process::id())),
        }
    }

    fn join(&mut self, name: &str) {
        let cache = self.root.join(name);
        let args = [
            "--connect",
            &self.game.net.local_addr().unwrap().to_string(),
            "--name",
            name,
            "--headless",
            "--size",
            &format!("{}x{}", SIZE.0, SIZE.1),
            "--resource-cache",
            cache.to_str().unwrap(),
        ]
        .map(str::to_owned);
        let session = NetSession::new(NetOptions::parse(args).unwrap()).unwrap();
        self.players.push(session);
        let count = self.players.len();
        self.until("arrivée", |t| {
            t.players
                .iter()
                .all(|p| p.player_position_3d().is_some() && p.roster.players().len() == count)
        });
    }

    fn step(&mut self) {
        self.game.poll();
        for player in &mut self.players {
            player.frame(Duration::from_millis(5), MoveInput::default());
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let begin = Instant::now();
        while !done(self) {
            assert!(begin.elapsed() < Duration::from_secs(15), "{what}");
            self.step();
        }
    }

    fn read(&mut self, player: usize, field: &str) -> Value {
        let engine = &mut self.players[player].engine;
        let path = format!("Joueur local.PlayerHud.{field}");
        client::game_ui::resolve_path(&mut engine.world, &engine.registry, &path).unwrap()
    }

    fn put(&mut self, player: usize, feet: Vec3) {
        let id = self.players[player].net.player().unwrap();
        let entity = self.game.net.entity_of(id).unwrap();
        let mut place = self
            .game
            .engine
            .world
            .get_mut::<Transform3d>(entity)
            .unwrap();
        place.translation = feet;
    }

    fn names(&mut self, player: usize) -> Vec<String> {
        let p = &mut self.players[player];
        let mut names = NameTags::new(PathBuf::from("assets"));
        names.update(
            &mut p.engine.world,
            &p.net,
            &p.roster,
            SIZE,
            &Camera2d::default(),
            true,
        );
        names.tags().iter().map(|t| t.name.clone()).collect()
    }

    fn picture(&mut self, player: usize, file: &str) {
        if let Ok(dir) = std::env::var("SE_INTERFACE_PNG") {
            std::fs::create_dir_all(&dir).unwrap();
            self.players[player]
                .screenshot(&Path::new(&dir).join(file))
                .unwrap();
        }
    }
}

#[test]
fn players_see_who_is_there_and_who_leaves() {
    let mut table = Table::new("liste_joueurs");
    table.join("Ana");
    table.join("Bob");
    assert_eq!(table.read(0, "players"), json!(["Ana", "Bob"]));
    assert_eq!(table.read(1, "player_lines.1"), json!("2. Bob (toi)"));
    // Le dernier arrivé voit les autres dans l'ordre où ils sont venus.
    let names: Vec<String> = ["Chloé", "Dan", "Eva"].map(str::to_owned).to_vec();
    for name in &names {
        table.join(name);
    }
    let all = json!(["Ana", "Bob", "Chloé", "Dan", "Eva"]);
    for player in 0..5 {
        assert_eq!(table.read(player, "players"), all, "vu par {player}");
    }
    table.players.truncate(2);
    table.until("départ des trois", |t| {
        t.players.iter().all(|p| p.roster.players().len() == 2)
    });
    assert_eq!(table.read(0, "player_count"), json!(2));
    assert_eq!(table.read(0, "driving"), json!(false));
    let said = |p: &NetSession, text: &str| p.chat.log().iter().any(|l| l.contains(text));
    table.until("annonce d'arrivée", |t| {
        said(&t.players[0], "Bob a rejoint la partie")
    });
    let gone = table.players.remove(1);
    drop(gone);
    table.until("annonce de départ", |t| {
        said(&t.players[0], "Bob a quitté la partie")
    });
    assert_eq!(table.read(0, "players"), json!(["Ana"]));
    // Rien n'est écrit dans la scène : ni entité « Joueur local », ni composant.
    let world = &mut table.players[0].engine.world;
    let mut named = world.query::<&se_ecs::Name>();
    assert!(named.iter(world).all(|n| n.0 != "Joueur local"));
}

#[test]
fn a_name_stands_above_the_other_player_unless_a_wall_hides_it() {
    let mut table = Table::new("noms_joueurs");
    table.join("Ana");
    table.join("Bob");
    table.put(0, Vec3::new(0.0, 0.0, 0.0));
    table.put(1, Vec3::new(2.0, 0.0, -6.0));
    table.until("nom de Bob", |t| t.names(0) == ["Bob"]);
    table.picture(0, "noms_a_pied.png");
    // Jamais le sien, et chacun voit l'autre.
    assert!(!table.names(1).contains(&"Bob".to_owned()));

    // Un mur entre la caméra et Bob.
    let wall: Vec<(&str, Value)> = vec![
        ("Name", json!("mur")),
        (
            "Transform3d",
            json!({ "translation": [1.5, 2.0, -4.0], "scale": [8.0, 8.0, 0.3] }),
        ),
        (
            "Model3d",
            json!({ "model": "models/building/cube.glb", "tint": [0.5, 0.4, 0.35, 1.0] }),
        ),
        (
            "Collider3d",
            json!({ "shape": { "box": { "half_extents": [4.0, 4.0, 0.15] } } }),
        ),
    ];
    let engine = &mut table.game.engine;
    let mut entity = engine.world.spawn(se_net::Replicated);
    for (name, value) in wall {
        engine.registry.insert(&mut entity, name, value).unwrap();
    }
    table.until("nom caché", |t| t.names(0).is_empty());
    table.picture(0, "noms_derriere_un_mur.png");
}

#[test]
fn the_speedometer_shows_only_at_the_wheel() {
    let mut table = Table::new("compteur_volant");
    table.join("Ana");
    let flow = |t: &mut Table| {
        let engine = &mut t.players[0].engine;
        client::game_ui::apply_bindings(&mut engine.world, &engine.registry);
        let mut flow = engine.world.remove_non_send::<UiFlow>().unwrap();
        flow.frame(&se_ui::UiInput::default(), glam::Vec2::new(1280.0, 720.0))
            .unwrap();
        let shown = flow.top().unwrap().draw_list().len();
        engine.world.insert_non_send(flow);
        shown
    };
    let screen = json!({ "version": 1, "name": "compteur", "hud": true, "overlay": true, "root": {
        "type": "panel", "width": "100%", "height": "100%", "align": "end", "justify": "end", "padding": 24,
        "children": [{ "type": "panel", "visible_if": "Joueur local.PlayerHud.driving", "background": "#141418",
            "radius": 130, "padding": 14, "align": "center",
            "children": [
                { "type": "gauge", "id": "compteur.regime", "alt": "Régime du moteur", "width": 230,
                  "bind": "Joueur local.PlayerHud.rpm", "bind_max": "Joueur local.PlayerHud.rpm_max",
                  "bind_red": "Joueur local.PlayerHud.rpm_red", "step": 1000, "unit": 1000, "needle": true },
                { "type": "text", "bind": "Joueur local.PlayerHud.speed", "text": "0", "size": 34 },
                { "type": "text", "bind": "Joueur local.PlayerHud.gear", "text": "N", "size": 22 }] }] } });
    {
        let mut flow = table.players[0]
            .engine
            .world
            .get_non_send_mut::<UiFlow>()
            .unwrap();
        flow.insert(se_ui::ScreenDoc::parse(&screen.to_string(), "compteur").unwrap())
            .unwrap();
        flow.reset("compteur").unwrap();
    }
    assert_eq!(flow(&mut table), 0, "à pied, rien");

    let id = table.players[0].net.player().unwrap();
    let avatar = table.game.net.entity_of(id).unwrap();
    let engine = &mut table.game.engine;
    let mut car = engine.world.spawn(se_net::Replicated);
    for (name, value) in [
        ("Name", json!("voiture")),
        ("Transform3d", json!({ "translation": [2.0, 0.6, 0.0] })),
        (
            "Vehicle",
            json!({ "type_name": "berline_sport", "params": { "real_car": {} } }),
        ),
    ] {
        engine.registry.insert(&mut car, name, value).unwrap();
    }
    let car = car.id();
    table.put(0, Vec3::new(0.5, 0.0, 0.0));
    for _ in 0..40 {
        table.step();
    }
    se_vehicle::enter_vehicle(&mut table.game.engine.world, avatar, car, None).unwrap();
    table.until("au volant", |t| {
        t.read(0, "driving") == json!(true) && t.read(0, "rpm").as_u64() > Some(0)
    });
    assert_eq!(table.read(0, "vehicle"), json!("Berline sport"));
    assert_eq!(table.read(0, "in_vehicle"), json!(true));
    assert!(flow(&mut table) > 10, "au volant, le compteur");
    table.picture(0, "compteur_au_volant.png");
}

/// Dans un jeu 2D aussi, on lit le nom des autres joueurs au-dessus d'eux, jamais le sien.
#[test]
fn flat_games_show_the_names_too() {
    let root = std::env::temp_dir().join(format!("se_noms_2d_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let project = se_starter::create_project("Arène", &root, "arene-multijoueur").unwrap();
    let assets = project.dir.join("assets");
    let mut config = ServerConfig::load(assets.join("serveur.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let resources = assets.join("resources");
    let setup = server::ServerSetup {
        resources: Some(&resources),
        ..server::ServerSetup::default()
    };
    let mut game = GameServer::with_setup(&config, setup).unwrap();
    let address = game.net.local_addr().unwrap().to_string();
    let mut players = ["Ana", "Bob"].map(|name| {
        let cache = root.join(name);
        let args = [
            "--connect",
            &address,
            "--name",
            name,
            "--headless",
            "--assets",
            assets.to_str().unwrap(),
            "--resource-cache",
            cache.to_str().unwrap(),
        ]
        .map(str::to_owned);
        NetSession::new(NetOptions::parse(args).unwrap()).unwrap()
    });
    let mut names = NameTags::new(assets.clone());
    let begin = Instant::now();
    loop {
        game.poll();
        for player in &mut players {
            player.frame(Duration::from_millis(5), MoveInput::default());
        }
        std::thread::sleep(Duration::from_millis(5));
        let ana = &mut players[0];
        let camera = Camera2d::new(ana.player_position().unwrap_or_default(), 200.0);
        names.update(
            &mut ana.engine.world,
            &ana.net,
            &ana.roster,
            SIZE,
            &camera,
            true,
        );
        if let [tag] = names.tags() {
            assert_eq!(tag.name, "Bob");
            break;
        }
        assert!(
            begin.elapsed() < Duration::from_secs(15),
            "{:?}",
            names.tags()
        );
    }
    if let Ok(dir) = std::env::var("SE_INTERFACE_PNG") {
        std::fs::create_dir_all(&dir).unwrap();
        let file = Path::new(&dir).join("noms_2d.png");
        players[0].screenshot(&file).unwrap();
    }
    std::fs::remove_dir_all(&root).unwrap();
}
