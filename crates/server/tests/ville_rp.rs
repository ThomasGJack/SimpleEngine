//! Phase 65 : la ville RP jouée en réseau, avec le vrai client (sans fenêtre).
//!
//! Le client calcule le même décor que le serveur, voit piétons et voitures bouger, ne
//! traverse pas les murs (sans correction de prédiction), achète dans un commerce et conduit.
//!
//! Tick de la ville complète : `cargo test --release -p server --test ville_rp -- --ignored
//! --nocapture`

#![allow(clippy::unwrap_used)]

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use client::net_input::{NetTouch, move_input};
use client::net_pad::NetPad;
use client::winit::event::TouchPhase;
use glam::{Vec2, Vec3};
use se_ecs::Transform3d;
use se_gameplay::{Inventory, Wallet};
use se_input::TouchShape;
use se_input::gilrs::Button;
use se_living_city::LivingCity;
use se_net::{MoveInput, ServerConfig};
use se_vehicle::controls::BUTTON_USE;
use server::GameServer;

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Serveur sur un port libre ; `city` remplace la ville de la scène.
fn start(city: Option<LivingCity>, dir: &str) -> GameServer {
    let mut config = ServerConfig::load(assets().join("ville_rp.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    if let Some(city) = city {
        let dir = std::env::temp_dir().join(format!("{dir}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let scene = dir.join("ville.sescene");
        let json = serde_json::json!({
            "version": 1,
            "entities": [{ "components": { "Name": "ville", "LivingCity": city } }]
        });
        std::fs::write(&scene, json.to_string()).unwrap();
        config.scene = Some(scene);
    }
    GameServer::new(&config).unwrap()
}

struct Play {
    game: GameServer,
    session: NetSession,
    last: Instant,
}

impl Play {
    /// Fait vivre serveur et client pendant `seconds`, avec la même entrée.
    fn run(&mut self, seconds: f32, input: MoveInput, mut each: impl FnMut(&mut Self)) {
        let end = Instant::now() + Duration::from_secs_f32(seconds);
        while Instant::now() < end {
            self.game.poll();
            let now = Instant::now();
            self.session.frame(now - self.last, input);
            self.last = now;
            each(self);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn avatar(&self) -> bevy_ecs::entity::Entity {
        let id = self.session.net.player().unwrap();
        self.game.net.entity_of(id).unwrap()
    }

    fn server_position(&self) -> Vec3 {
        let world = &self.game.engine.world;
        world.get::<Transform3d>(self.avatar()).unwrap().translation
    }

    fn teleport(&mut self, to: Vec2) {
        let entity = self.avatar();
        let world = &mut self.game.engine.world;
        let mut t = world.get_mut::<Transform3d>(entity).unwrap();
        t.translation.x = to.x;
        t.translation.z = to.y;
    }
}

fn join(game: GameServer) -> Play {
    let mut game = game;
    let addr = game.net.local_addr().unwrap();
    let kit = std::env::temp_dir().join(format!("se_ville_client_{}", std::process::id()));
    let options = NetOptions::parse(
        [
            "--connect",
            &addr.to_string(),
            "--name",
            "Ana",
            "--assets",
            kit.to_str().unwrap(),
            "--resource-cache",
            kit.join("cache").to_str().unwrap(),
        ]
        .map(str::to_owned),
    )
    .unwrap();
    game.poll();
    let mut play = Play {
        game,
        session: NetSession::new(options).unwrap(),
        last: Instant::now(),
    };
    let begin = Instant::now();
    while play.session.city.decor().is_none() {
        assert!(begin.elapsed() < Duration::from_secs(30), "ville non reçue");
        play.run(0.1, MoveInput::default(), |_| {});
    }
    play.run(0.6, MoveInput::default(), |_| {});
    play
}

/// Phase 144 : la minimap de la ville suit le joueur pas à pas, montre les commerces, et la
/// grande carte s'ouvre. `SE_INTERFACE_PNG=<dossier>` garde les captures.
#[test]
fn the_minimap_follows_the_player_in_the_demo_city() {
    let city = LivingCity {
        size: [240.0, 240.0],
        walkers: 20,
        cars: 10,
        parked: 6,
        shops: 12,
        trees: 200,
        ..LivingCity::default()
    };
    let mut play = join(start(Some(city), "se_ville_carte"));
    let kit = std::env::temp_dir().join(format!("se_ville_client_{}", std::process::id()));
    let world = &mut play.session.engine.world;
    client::game_ui::GameUi::with_screens(world, &kit, &client::city_view::SCREENS).unwrap();
    world
        .get_non_send_mut::<se_ui::UiFlow>()
        .unwrap()
        .reset(client::city_view::HUD_SCREEN)
        .unwrap();
    let shot = |play: &mut Play, name: &str| {
        if let Ok(dir) = std::env::var("SE_INTERFACE_PNG") {
            std::fs::create_dir_all(&dir).unwrap();
            // Modèles que le serveur enverrait à un vrai joueur.
            for folder in ["models", "models/vehicles"] {
                std::fs::create_dir_all(kit.join(folder)).unwrap();
                for file in std::fs::read_dir(assets().join(folder)).unwrap() {
                    let file = file.unwrap();
                    if file.path().is_file() {
                        let to = kit.join(folder).join(file.file_name());
                        std::fs::copy(file.path(), to).unwrap();
                    }
                }
            }
            play.session
                .screenshot(&std::path::Path::new(&dir).join(name))
                .unwrap();
        }
    };
    let center = |play: &mut Play| {
        let world = &mut play.session.engine.world;
        client::world_map::update(world, &kit, true);
        let flow = world.get_non_send::<se_ui::UiFlow>().unwrap();
        let (_, view) = flow.map_views().pop().unwrap();
        assert!(view.ground.is_some(), "plan de la ville");
        (view.center, view.points.len())
    };
    let mut walked = 0.0;
    let mut last = center(&mut play).0;
    shot(&mut play, "ville_minimap_0.png");
    for (x, y) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
        play.run(1.5, MoveInput::new(x, y), |_| {});
        let (now, _) = center(&mut play);
        let player = play.session.player_position_3d().unwrap();
        assert!(
            now.distance(Vec2::new(player.x, -player.z)) < 0.3,
            "carte {now}, joueur {player}"
        );
        walked += now.distance(last);
        last = now;
    }
    assert!(walked > 5.0, "la carte n'a pas bougé : {walked} m");
    shot(&mut play, "ville_minimap_1.png");

    // Grande carte : toute la ville, avec ses commerces. La manette l'ouvre et la ferme, puis le
    // doigt l'ouvre avec le bouton « Carte ».
    let shown = |play: &Play| {
        let flow = play.session.engine.world.get_non_send::<se_ui::UiFlow>();
        flow.unwrap().current() == Some(client::city_view::MAP_SCREEN)
    };
    let mut pad = NetPad::new().unwrap();
    for open in [true, false] {
        for pressed in [true, false] {
            pad.players.pad_button(0, Button::Select, pressed);
            pad.play(&mut play.session, true, 0.016);
        }
        assert_eq!(shown(&play), open, "manette");
    }
    let screen = (2400, 1080);
    let mut touch = NetTouch::load(&kit).0;
    let mut pressed = HashSet::new();
    // Les commandes n'apparaissent qu'après un premier doigt.
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        let _ = touch
            .input
            .handle(9, phase, Vec2::splat(500.0), screen, false);
    }
    touch.play(&mut play.session, &mut pressed, 0.016);
    let at = touch
        .input
        .shapes(screen)
        .into_iter()
        .find_map(|s| match s {
            TouchShape::Button { label, at, .. } if label == "Carte" => {
                Some(Vec2::new(at[0] * 2400.0, at[1] * 1080.0))
            }
            _ => None,
        });
    touch
        .input
        .handle(1, TouchPhase::Started, at.unwrap(), screen, false);
    touch.play(&mut play.session, &mut pressed, 0.016);
    assert!(shown(&play), "doigt");
    let (_, points) = center(&mut play);
    assert!(points >= 12, "{points} repères");
    shot(&mut play, "ville_carte.png");
}

#[test]
fn a_player_walks_buys_and_drives_in_the_shared_city() {
    let city = LivingCity {
        size: [240.0, 240.0],
        walkers: 150,
        cars: 60,
        parked: 12,
        shops: 12,
        trees: 1000,
        ..LivingCity::default()
    };
    let mut play = join(start(Some(city), "se_ville_scene"));
    let plan = play.game.city.as_ref().unwrap().plan.clone();

    // Même ville des deux côtés, sans l'avoir envoyée.
    let decor = play.session.city.decor().unwrap();
    assert_eq!(decor.plan.city.buildings, plan.city.buildings);
    assert_eq!(decor.plan.shops, plan.shops);
    assert!(decor.objects() > 2000, "{}", decor.objects());

    // Piétons et voitures arrivent par le réseau et bougent.
    let models = |play: &Play, name: &str| {
        play.session
            .net
            .entities()
            .values()
            .filter(|e| {
                e.components
                    .get("Model3d")
                    .is_some_and(|m| m.to_string().contains(name))
            })
            .count()
    };
    let (walkers, cars) = (
        models(&play, "personnage_lod0"),
        models(&play, "vehicles/car"),
    );
    println!("visibles : {walkers} piétons, {cars} voitures");
    assert!(
        walkers > 10 && cars > 10,
        "{walkers} piétons, {cars} voitures"
    );

    // Dans chaque direction, on marche jusqu'à buter : jamais dans un bâtiment, et la
    // prédiction du client n'est pas corrigée puisqu'elle connaît les mêmes murs.
    let before = play.session.net.stats().corrections;
    let footprints = plan.city.building_footprints(&plan.kit);
    for (x, y) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
        play.run(3.0, MoveInput::new(x, y), |play| {
            let p = play.server_position();
            let at = Vec2::new(p.x, p.z);
            assert!(
                !footprints.iter().any(|f| f.contains(at, 0.24)),
                "dans un mur : {p}"
            );
        });
    }
    let corrections = play.session.net.stats().corrections - before;
    assert!(
        corrections <= 2,
        "{corrections} corrections le long des murs"
    );

    // Achat : refusé loin des commerces, accepté devant la porte.
    let shop = plan.shops[0].clone();
    play.teleport(plan.city.bounds.min - Vec2::splat(15.0));
    play.run(0.3, MoveInput::default(), |_| {});
    play.session.city.buy(&mut play.session.net, 1);
    play.run(0.3, MoveInput::default(), |_| {});
    let notice = |play: &Play| play.session.net.notices().back().unwrap().message.clone();
    assert!(
        notice(&play).contains("Aucun commerce"),
        "{}",
        notice(&play)
    );
    play.teleport(shop.door);
    play.run(0.3, MoveInput::default(), |_| {});
    play.session.city.buy(&mut play.session.net, 1);
    play.run(0.3, MoveInput::default(), |_| {});
    assert!(notice(&play).contains(shop.items[1]), "{}", notice(&play));
    let avatar = play.avatar();
    let world = &play.game.engine.world;
    assert!(world.get::<Wallet>(avatar).unwrap().coins < 200);
    assert_eq!(
        world.get::<Inventory>(avatar).unwrap().count(shop.items[1]),
        1
    );

    // À pied, on bute contre une voiture garée, sans correction de la prédiction.
    let spot = plan.parked[0];
    // Sur le trottoir, à côté de la voiture garée la plus centrale.
    let inward = if spot.yaw == 0.0 { -Vec2::X } else { -Vec2::Y };
    let beside = spot.position + inward * 1.8;
    let to_car = spot.position - beside;
    let toward = if to_car.x.abs() > to_car.y.abs() {
        MoveInput::new(to_car.x.signum() as i8, 0)
    } else {
        MoveInput::new(0, -to_car.y.signum() as i8)
    };
    play.teleport(beside);
    play.run(0.6, MoveInput::default(), |_| {});
    let before = play.session.net.stats().corrections;
    play.run(2.0, toward, |play| {
        let p = play.server_position();
        let d = Vec2::new(p.x, p.z).distance(spot.position);
        assert!(d > 1.0, "dans la voiture garée, à {d} m de son centre");
    });
    let corrections = play.session.net.stats().corrections - before;
    assert!(
        corrections <= 1,
        "{corrections} corrections contre une voiture"
    );

    // Conduite à la manette : à côté d'une voiture garée, Y puis la gâchette droite.
    play.teleport(beside);
    play.run(0.3, MoveInput::default(), |_| {});
    let mut pad = NetPad::new().unwrap();
    let mut press = |play: &mut Play, button: Option<Button>| {
        pad.release_all();
        if let Some(button) = button {
            pad.players.pad_button(0, button, true);
        }
        pad.play(&mut play.session, true, 0.016);
        move_input(pad.held())
    };
    let get_in = press(&mut play, Some(Button::North));
    assert_eq!(get_in, MoveInput::default().with_buttons(BUTTON_USE));
    play.run(0.2, get_in, |_| {});
    let rest = press(&mut play, None);
    play.run(0.4, rest, |_| {});
    assert!(play.session.vehicles.vehicle().is_some(), "pas au volant");
    let go = press(&mut play, Some(Button::RightTrigger2));
    assert_eq!(go, MoveInput::new(0, 1));
    play.run(3.0, go, |_| {});
    let p = play.server_position();
    let moved = Vec2::new(p.x, p.z).distance(spot.position);
    assert!(moved > 5.0, "la voiture n'a avancé que de {moved} m");
    let shown = play.session.player_position_3d().unwrap();
    assert!(shown.distance(p) < 8.0, "client {shown}, serveur {p}");
}

/// Mesure de la ville publiée (celle de `assets/ville_rp.seserver`).
#[test]
#[ignore = "mesure, à lancer en release"]
fn public_city_tick_time() {
    let begin = Instant::now();
    let mut play = join(start(None, ""));
    println!("prête en {:.1} s", begin.elapsed().as_secs_f32());
    play.run(20.0, MoveInput::new(1, 0), |_| {});
    let metrics = serde_json::to_string_pretty(&play.game.metrics()).unwrap();
    println!("{metrics}");
    println!("{}", play.session.status());
}

/// Vingt minutes de ville sans attendre (`SE_VILLE_MINUTES` pour une autre durée) : aucune
/// voiture ne reste bloquée, et les piétons continuent de circuler (feux, passages piétons, voitures garées).
#[test]
#[ignore = "long, à lancer en release"]
fn traffic_and_walkers_never_jam() {
    use bevy_ecs::entity::Entity;
    use se_nav::NavAgent;
    use se_populate::TrafficSim;
    let mut game = start(None, "");
    let mut still: Vec<f32> = Vec::new();
    let mut before: HashMap<Entity, Vec3> = HashMap::new();
    let minutes = std::env::var("SE_VILLE_MINUTES").map_or(20, |m| m.parse().unwrap());
    for tick in 1..=(minutes * 60 * 20) {
        game.engine.tick();
        let sim = game.engine.world.resource::<TrafficSim>();
        still.resize(sim.cars.len(), 0.0);
        for (t, car) in still.iter_mut().zip(&sim.cars) {
            *t = if car.speed < 0.5 { *t + 0.05 } else { 0.0 };
        }
        let longest = still.iter().copied().fold(0.0, f32::max);
        assert!(longest < 90.0, "voiture arrêtée {longest:.0} s");
        if tick % (20 * 120) == 0 {
            let stats = sim.stats;
            let world = &mut game.engine.world;
            let mut agents = world.query::<(Entity, &NavAgent, &Transform3d)>();
            let now: HashMap<Entity, Vec3> = agents
                .iter(world)
                .map(|(e, _, t)| (e, t.translation))
                .collect();
            let idle = now
                .iter()
                .filter(|(e, p)| before.get(e).is_some_and(|b| b.distance(**p) < 2.0))
                .count();
            println!(
                "{:4} s : {} voitures arrêtées (au plus {longest:.0} s), {:.1} m/s, {idle} piétons sur place",
                tick / 20,
                stats.stopped,
                stats.mean_speed,
            );
            assert!(stats.mean_speed > 2.5, "{stats:?}");
            assert!(
                idle * 25 < now.len(),
                "{idle} piétons bloqués sur {}",
                now.len()
            );
            before = now;
        }
    }
}
