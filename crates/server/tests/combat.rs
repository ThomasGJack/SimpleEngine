//! Validation de la phase 35 (combat) : un vrai client UDP avec **150 ms d'aller-retour**
//! (`LagSettings`, 75 ms dans chaque sens) tire sur un autre vrai client qui court de
//! gauche à droite devant lui. Le tireur vise ce qu'il voit (entité interpolée) ; le
//! serveur rembobine la cible au tick affiché par le tireur et valide tout.
//!
//! Critères : ≥ 95 % de touches valides sur la cible mobile, tirs à côté refusés (aucune
//! touche), triche de cadence, de portée et de rembobinage refusée. Mesures lues par les
//! outils MCP `combat_stats` et `combat_fire`.
//!
//! `cargo test --release -p server --test combat -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use glam::Vec2;
use se_combat::Health;
use se_net::{
    ClientOptions, ClientState, CombatEvent, LagSettings, MoveInput, NetClient, NetId, ServerConfig,
};
use serde_json::{Map, Value, json};
use server::GameServer;

fn tool(game: &mut GameServer, name: &str, a: Value) -> Value {
    let args: Map<String, Value> = a.as_object().cloned().unwrap_or_default();
    let (content, _) = server::mcp::call(game, name, &args).unwrap();
    match &content[0] {
        se_mcp::ToolContent::Json(v) => v.clone(),
        other => panic!("JSON attendu : {other:?}"),
    }
}

struct Arena {
    game: GameServer,
    shooter: NetClient,
    target: NetClient,
    events: BTreeMap<u32, CombatEvent>,
    /// Plus long arrêt entre deux tours de boucle.
    longest: Duration,
}

impl Arena {
    /// Fait tourner serveur et clients pendant `seconds` ; `inputs` donne les entrées
    /// (tireur, cible) selon le temps écoulé ; `each` est appelé à chaque itération.
    fn run(
        &mut self,
        seconds: f64,
        inputs: impl Fn(f32) -> (MoveInput, MoveInput),
        mut each: impl FnMut(&mut Self, f32),
    ) {
        let start = Instant::now();
        let end = start + Duration::from_secs_f64(seconds);
        let mut last = Instant::now();
        while Instant::now() < end {
            self.game.poll();
            let now = Instant::now();
            let dt = now - last;
            self.longest = self.longest.max(dt);
            last = now;
            let t = (now - start).as_secs_f32();
            let (a, b) = inputs(t);
            self.shooter.update(dt, a);
            self.target.update(dt, b);
            for e in self.shooter.drain_combat_events() {
                self.events.insert(e.seq, e);
            }
            each(self, t);
            std::thread::sleep(self.game.until_next_tick().min(Duration::from_millis(1)));
        }
    }

    fn set_target_health(&mut self, id: u32, value: f32) {
        let world = &mut self.game.engine.world;
        let mut query = world.query::<(&NetId, &mut Health)>();
        for (net_id, mut health) in query.iter_mut(world) {
            if net_id.0 == id {
                *health = Health::full(value);
            }
        }
    }
}

fn still(_: f32) -> (MoveInput, MoveInput) {
    (MoveInput::default(), MoveInput::default())
}

#[test]
fn fair_combat_at_150_ms() {
    // Un serveur figé perd du temps : le tireur vise alors un instant que le serveur n'a pas
    // encore joué. La scène est rejouée, et la dernière fois rien n'est excusé. Le retour rapide de
    // l'écran après un gel est vérifié dans se_net (`the_screen_catches_up_after_a_reset…`).
    for _ in 0..2 {
        match fair_combat(Duration::from_millis(100)) {
            None => return,
            Some(gap) => eprintln!("machine figée {gap:?} pendant le combat : on recommence"),
        }
    }
    assert_eq!(fair_combat(Duration::MAX), None);
}

/// Joue et vérifie la scène ; renvoie l'arrêt, sans juger les tirs, si la machine s'est figée plus
/// de `frozen` entre deux tours de boucle.
fn fair_combat(frozen: Duration) -> Option<Duration> {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.scene = None; // terrain dégagé : pas de mur entre le tireur et la cible
    config.spawn = Vec2::ZERO;
    let game = GameServer::new(&config).unwrap();
    let udp = game.net.local_addr().unwrap();
    let mut options = ClientOptions::new(udp, "Tireur");
    options.lag = LagSettings {
        latency: Duration::from_millis(75),
        jitter: Duration::from_millis(5),
        loss: 0.0,
    };
    let shooter = NetClient::connect(options).unwrap();
    let target = NetClient::connect(ClientOptions::new(udp, "Cible")).unwrap();
    let mut arena = Arena {
        game,
        shooter,
        target,
        events: BTreeMap::new(),
        longest: Duration::ZERO,
    };

    // Le tireur s'éloigne de 10 m vers la gauche ; la cible reste au point d'apparition. Il
    // attend d'être connecté : une connexion lente lui mangerait sa marche, et un tireur resté sur
    // la course de la cible la touche même en visant à côté.
    let patience = Instant::now() + Duration::from_secs(30);
    while arena.shooter.state() != &ClientState::Connected
        || arena.target.state() != &ClientState::Connected
    {
        assert!(
            Instant::now() < patience,
            "connexion impossible en 30 s : tireur {:?}, cible {:?}",
            arena.shooter.state(),
            arena.target.state()
        );
        arena.run(0.1, still, |_, _| {});
    }
    arena.run(
        2.5,
        |t| {
            let a = if t < 2.5 {
                MoveInput::new(-1, 0)
            } else {
                MoveInput::default()
            };
            (a, MoveInput::default())
        },
        |_, _| {},
    );
    arena.run(1.0, still, |_, _| {});
    assert_eq!(arena.shooter.state(), &ClientState::Connected);
    assert_eq!(arena.target.state(), &ClientState::Connected);
    let target_id = arena.target.player().unwrap();
    let shooter_id = arena.shooter.player().unwrap();
    // Une connexion lente (machine occupée) laisse un aller-retour surestimé, donc un écran en
    // retard, pendant quelques secondes. On mesure le combat une fois le lien établi.
    let patience = Instant::now() + Duration::from_secs(15);
    while arena.shooter.rtt() > 0.19 {
        assert!(
            Instant::now() < patience,
            "aller-retour toujours à {:.0} ms après 15 s, pour 150 ms simulées",
            arena.shooter.rtt() * 1000.0
        );
        arena.run(0.5, still, |_, _| {});
    }
    arena.run(1.0, still, |_, _| {});
    arena.longest = Duration::ZERO; // la connexion peut prendre son temps
    // Santé énorme : la cible ne meurt pas pendant la mesure.
    arena.set_target_health(target_id, 1.0e6);

    // 1. Tirs honnêtes sur la cible qui court de haut en bas (perpendiculaire au tir) à
    //    4 m/s, demi-tour toutes les 1,2 s. Un tir toutes les 300 ms (cadence : 200 ms).
    let strafe = |t: f32| {
        let dir = if ((t / 1.2) as u32).is_multiple_of(2) {
            1
        } else {
            -1
        };
        (MoveInput::default(), MoveInput::new(0, dir))
    };
    let mut honest: Vec<u32> = Vec::new();
    let mut next_fire = 0.5f32;
    arena.run(15.0, strafe, |a, t| {
        if t >= next_fire && t < 14.0 {
            next_fire += 0.3;
            let seen = a.shooter.display_transform(target_id).unwrap().translation;
            honest.push(a.shooter.fire(seen).unwrap());
        }
    });
    arena.run(1.0, still, |_, _| {});
    let hits = honest
        .iter()
        .filter(|s| arena.events.get(s).is_some_and(|e| e.hit))
        .count();
    let answered = honest
        .iter()
        .filter(|s| arena.events.contains_key(s))
        .count();
    let rewinds: Vec<f32> = honest
        .iter()
        .filter_map(|s| arena.events.get(s))
        .map(|e| e.rewind_ms)
        .collect();
    let stats_honest = tool(&mut arena.game, "combat_stats", json!({ "last": 256 }));
    // Sans compensation : la cible était-elle à l'endroit visé au moment de la réception ?
    let recent = stats_honest["recent"].as_array().unwrap().clone();
    let mut without = 0;
    for r in &recent {
        let (Some(aim), Some(now)) = (r["aim"].as_array(), r["target_now"].as_array()) else {
            continue;
        };
        let d = Vec2::new(
            (aim[0].as_f64().unwrap() - now[0].as_f64().unwrap()) as f32,
            (aim[1].as_f64().unwrap() - now[1].as_f64().unwrap()) as f32,
        );
        if d.x.abs() <= 0.45 && d.y.abs() <= 0.45 {
            without += 1;
        }
    }

    // 2. Tirs volontairement à côté (1,5 m au-dessus de la cible vue) : aucune touche.
    let mut off: Vec<u32> = Vec::new();
    let mut next_fire = 0.2f32;
    arena.run(4.0, strafe, |a, t| {
        if t >= next_fire && t < 3.2 {
            next_fire += 0.3;
            let seen = a.shooter.display_transform(target_id).unwrap().translation;
            off.push(a.shooter.fire(seen + Vec2::new(0.0, 1.5)).unwrap());
        }
    });
    arena.run(0.8, still, |_, _| {});
    let off_hits = off
        .iter()
        .filter(|s| arena.events.get(s).is_some_and(|e| e.hit))
        .count();

    // 3. Triches : cadence (deux tirs dans la même image), portée (40 m), rembobinage
    //    au-delà du plafond (le client prétend voir le monde 600 ms plus tôt).
    let mut cheats: BTreeMap<&str, u32> = BTreeMap::new();
    let mut step = 0;
    arena.run(2.5, still, |a, t| {
        let seen = a.shooter.display_transform(target_id).unwrap().translation;
        if step == 0 && t > 0.2 {
            a.shooter.fire(seen).unwrap();
            cheats.insert("cooldown", a.shooter.fire(seen).unwrap());
            step = 1;
        } else if step == 1 && t > 0.8 {
            let me = a.shooter.display_transform(shooter_id).unwrap().translation;
            cheats.insert(
                "out_of_range",
                a.shooter.fire(me + Vec2::new(40.0, 0.0)).unwrap(),
            );
            step = 2;
        } else if step == 2 && t > 1.4 {
            let old = a.shooter.render_tick().unwrap() - 12.0;
            cheats.insert("bad_tick", a.shooter.fire_at_tick(seen, old).unwrap());
            step = 3;
        }
    });
    // Même validation pour l'IA (outil MCP) : un tir « vu » 1 s plus tôt est refusé.
    let mcp_cheat = tool(
        &mut arena.game,
        "combat_fire",
        json!({ "shooter": shooter_id, "aim": [0.0, 0.0], "rewind_ms": 1000.0 }),
    );
    let stats = tool(&mut arena.game, "combat_stats", json!({ "last": 256 }));

    let rate = hits as f64 / honest.len().max(1) as f64 * 100.0;
    let rewind_avg = rewinds.iter().sum::<f32>() / rewinds.len().max(1) as f32;
    let rewind_max = rewinds.iter().copied().fold(0.0f32, f32::max);
    println!(
        "--- combat à 150 ms d'aller-retour (RTT mesuré {:.0} ms) ---",
        arena.shooter.rtt() * 1000.0
    );
    println!(
        "tirs honnêtes : {hits}/{} touches ({rate:.1} %), {answered} réponses, rembobinage moyen {rewind_avg:.0} ms (max {rewind_max:.0} ms)",
        honest.len()
    );
    println!(
        "sans compensation, la cible n'aurait été sous le viseur que pour {without}/{} tirs ({:.1} %)",
        recent.len(),
        without as f64 / recent.len().max(1) as f64 * 100.0
    );
    println!("tirs à côté : {off_hits}/{} touches", off.len());
    for seq in honest.iter().chain(&off) {
        if let Some(reason) = arena.events.get(seq).and_then(|e| e.reason.as_ref()) {
            println!("tir {seq} : {reason}");
        }
    }
    for (kind, seq) in &cheats {
        let e = &arena.events[seq];
        println!(
            "triche {kind:<13} → touché = {}, raison : {:?}",
            e.hit, e.reason
        );
    }
    println!("triche MCP (rembobinage 1 s) → {mcp_cheat}");
    println!("combat_stats : {}", stats["stats"]);
    if let Ok(dir) = std::env::var("SE_PHASE35_OUT") {
        let report = json!({
            "hits": hits, "shots": honest.len(), "rate": rate,
            "without_compensation": without, "rewind_avg_ms": rewind_avg,
            "off_hits": off_hits, "off_shots": off.len(),
            "honest": stats_honest["recent"],
            "stats": stats["stats"],
        });
        std::fs::write(format!("{dir}/combat.json"), report.to_string()).unwrap();
    }

    if arena.longest > frozen {
        return Some(arena.longest);
    }
    assert!(honest.len() >= 40, "{}", honest.len());
    assert_eq!(
        answered,
        honest.len(),
        "chaque tir reçoit un résultat du serveur"
    );
    assert!(rate >= 95.0, "{hits}/{} touches", honest.len());
    assert!(rewind_avg > 120.0 && rewind_max <= 300.0, "{rewinds:?}");
    // La compensation sert vraiment : sans elle, beaucoup de tirs auraient raté.
    assert!(
        (without as f64) < hits as f64 * 0.8,
        "sans compensation {without}, avec {hits}"
    );
    assert_eq!(off_hits, 0, "un tir à côté ne doit jamais toucher");
    for (kind, seq) in &cheats {
        let e = &arena.events[seq];
        assert!(!e.hit, "{kind} : {e:?}");
        assert!(stats["stats"]["refused"][kind].as_u64().is_some(), "{kind}");
    }
    assert!(
        arena.events[&cheats["cooldown"]]
            .reason
            .as_ref()
            .unwrap()
            .contains("cadence")
    );
    assert!(
        arena.events[&cheats["out_of_range"]]
            .reason
            .as_ref()
            .unwrap()
            .contains("portée")
    );
    assert!(
        arena.events[&cheats["bad_tick"]]
            .reason
            .as_ref()
            .unwrap()
            .contains("plafond")
    );
    assert_eq!(mcp_cheat["hit"], false);
    // La cible a bien perdu de la santé (état dans l'ECS), une touche à la fois.
    let health = {
        let world = &mut arena.game.engine.world;
        let mut q = world.query::<(&NetId, &Health)>();
        q.iter(world)
            .find(|(id, _)| id.0 == target_id)
            .map(|(_, h)| h.current)
            .unwrap()
    };
    let all_hits = stats["stats"]["hits"].as_u64().unwrap() as f32;
    assert!(
        (1.0e6 - health - all_hits * 25.0).abs() < 1.0,
        "santé {health}"
    );
    None
}
