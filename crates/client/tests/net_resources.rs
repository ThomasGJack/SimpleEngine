//! Validation phase 11 sur le vrai réseau : 10 clients connectés en UDP (`renet2`) à un
//! serveur ; on modifie un script serveur et un script client d'une ressource, puis
//! `restart demo` dans la console du serveur → les deux côtés rechargent sans aucune
//! déconnexion ni perte d'état.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use se_core::Engine;
use se_ecs::{Name, Transform};
use se_net::{
    ClientState, MoveInput, NetServer, Replicated, ReplicationRegistry, ServerConfig, ServerEvent,
};
use se_resources::{ConsoleCommand, ResourceManager, ResourceState, Side};
use se_script::{ScriptHost, register_script_component, run_scripts};

const CLIENTS: usize = 10;

const MANIFEST: &str = r#"version = 1
name = "demo"
server_scripts = ["server/pnj.luau"]
client_scripts = ["client/hud.luau"]
"#;

fn pnj(speed: u32) -> String {
    format!(
        r#"--!strict
-- Script serveur : déplace le PNJ (répliqué vers les clients).
function on_tick(dt: number)
    for _, id in world.query("Name", "Transform") do
        if entity.get(id, "Name") == "pnj" then
            local t = entity.get(id, "Transform")
            t.translation[1] += {speed} * dt
            entity.set(id, "Transform", t)
        end
    end
end
"#
    )
}

fn hud(step: u32) -> String {
    format!(
        r#"--!strict
-- Script client : compteur local « hud » (jamais répliqué), état dans l'ECS du client.
function on_tick(dt: number)
    for _, id in world.query("Name", "Transform") do
        if entity.get(id, "Name") == "hud" then
            local t = entity.get(id, "Transform")
            t.translation[1] += {step}
            entity.set(id, "Transform", t)
            return
        end
    end
    entity.create({{ Name = "hud", Transform = {{ translation = {{ 0, -100 }} }} }})
end
"#
    )
}

struct Server {
    engine: Engine,
    net: NetServer,
    manager: ResourceManager,
    accumulator: Duration,
    disconnects: usize,
}

impl Server {
    fn new(root: &Path) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        register_script_component(&mut engine.registry).unwrap();
        let mut manager = ResourceManager::scan(root, Side::Server).unwrap();
        let mut host = ScriptHost::new(root.to_path_buf(), engine.registry.clone()).unwrap();
        manager.install_filter(&mut host);
        let reports = manager.start_all(&mut host);
        assert!(reports.iter().all(|r| r.errors.is_empty()), "{reports:?}");
        manager.drain_outbox();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        engine
            .world
            .spawn((Name::new("pnj"), Transform::from_xy(0.0, 0.0), Replicated));
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            slots: 16,
            ..ServerConfig::default()
        };
        let net = NetServer::bind(&config, ReplicationRegistry::base()).unwrap();
        Self {
            engine,
            net,
            manager,
            accumulator: Duration::ZERO,
            disconnects: 0,
        }
    }

    /// Même enchaînement que le binaire `server`.
    fn frame(&mut self, dt: Duration) {
        self.net.receive(dt, &mut self.engine.world);
        self.accumulator += dt;
        let step = self.engine.step();
        while self.accumulator >= step {
            self.accumulator -= step;
            self.net
                .apply_inputs(&mut self.engine.world, step.as_secs_f32());
            self.engine.tick();
            self.net.send(&mut self.engine.world, &self.engine.registry);
        }
        for bundle in self.manager.drain_outbox() {
            let value = serde_json::to_value(&bundle).unwrap();
            self.net.broadcast_resource(&value);
        }
        for event in self.net.drain_events() {
            match event {
                ServerEvent::PlayerJoined { client_id, .. } => {
                    for name in self.manager.started() {
                        let bundle = self.manager.client_bundle(&name).unwrap();
                        let value = serde_json::to_value(&bundle).unwrap();
                        self.net.send_resource(client_id, &value);
                    }
                }
                ServerEvent::Disconnected { .. } => self.disconnects += 1,
                ServerEvent::Rejected { .. } => panic!("client refusé"),
                _ => {}
            }
        }
    }

    fn pnj_x(&mut self) -> f32 {
        let mut q = self.engine.world.query::<(&Name, &Transform)>();
        q.iter(&self.engine.world)
            .find(|(n, _)| n.0 == "pnj")
            .map(|(_, t)| t.translation.x)
            .unwrap()
    }

    fn console(&mut self, line: &str) -> String {
        let mut host = self.engine.world.get_non_send_mut::<ScriptHost>().unwrap();
        ConsoleCommand::parse(line)
            .unwrap()
            .execute(&mut self.manager, &mut host)
            .unwrap()
    }
}

fn hud_x(session: &mut NetSession) -> Option<f32> {
    let mut q = session.engine.world.query::<(&Name, &Transform)>();
    q.iter(&session.engine.world)
        .find(|(n, _)| n.0 == "hud")
        .map(|(_, t)| t.translation.x)
}

fn run(
    server: &mut Server,
    clients: &mut [NetSession],
    last: &mut Instant,
    until: impl Fn(&mut Server, &mut [NetSession]) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        std::thread::sleep(Duration::from_millis(5));
        let now = Instant::now();
        let dt = now - *last;
        *last = now;
        server.frame(dt);
        for c in clients.iter_mut() {
            c.frame(dt, MoveInput::default());
        }
        if until(server, clients) {
            return;
        }
        assert!(Instant::now() < deadline, "délai dépassé");
    }
}

#[test]
fn ten_udp_clients_hot_restart_without_disconnect() {
    let base: PathBuf = std::env::temp_dir().join(format!("se_p11_net_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let res = base.join("resources/demo");
    for sub in ["server", "client", "shared"] {
        std::fs::create_dir_all(res.join(sub)).unwrap();
    }
    std::fs::write(res.join("demo.seres"), MANIFEST).unwrap();
    std::fs::write(res.join("server/pnj.luau"), pnj(1)).unwrap();
    std::fs::write(res.join("client/hud.luau"), hud(1)).unwrap();

    let mut server = Server::new(&base.join("resources"));
    let addr = server.net.local_addr().unwrap();
    let mut clients: Vec<NetSession> = (0..CLIENTS)
        .map(|i| {
            let args = [
                "--connect".to_owned(),
                addr.to_string(),
                "--name".to_owned(),
                format!("joueur{i}"),
                "--headless".to_owned(),
                "--resource-cache".to_owned(),
                base.join(format!("cache{i}")).display().to_string(),
            ];
            NetSession::new(NetOptions::parse(args).unwrap()).unwrap()
        })
        .collect();
    let mut last = Instant::now();

    // Tous connectés, scripts client reçus et en route.
    run(&mut server, &mut clients, &mut last, |s, cs| {
        s.net.player_count() == CLIENTS
            && cs.iter_mut().all(|c| {
                c.net.state() == &ClientState::Connected
                    && c.scripts.resources.applied() == 1
                    && hud_x(c).is_some_and(|x| x > 5.0)
            })
    });
    let ids: Vec<u64> = clients.iter().map(|c| c.net.client_id().unwrap()).collect();
    let pnj_before = server.pnj_x();
    let tick_before = server.engine.tick_count();
    let huds_before: Vec<f32> = clients.iter_mut().map(|c| hud_x(c).unwrap()).collect();
    assert!(pnj_before > 0.0);

    // Modification d'un script serveur ET d'un script client, puis « restart demo ».
    std::fs::write(res.join("server/pnj.luau"), pnj(3)).unwrap();
    std::fs::write(res.join("client/hud.luau"), hud(100)).unwrap();
    let out = server.console("restart demo");
    assert!(
        out.contains("redémarrée") && out.contains("envoyée aux clients"),
        "{out}"
    );
    let restart_tick = server.engine.tick_count();

    run(&mut server, &mut clients, &mut last, |_, cs| {
        cs.iter_mut().all(|c| c.scripts.resources.applied() == 2)
    });
    // 1 s de jeu avec la nouvelle version.
    let target = server.engine.tick_count() + 20;
    run(&mut server, &mut clients, &mut last, |s, _| {
        s.engine.tick_count() >= target
    });

    // Serveur : la position a continué depuis l'ancienne (aucune remise à zéro), à 3 m/s.
    let ticks_v1 = (restart_tick - tick_before) as f32;
    let ticks_v2 = (server.engine.tick_count() - restart_tick) as f32;
    let expected = pnj_before + ticks_v1 * 0.05 + ticks_v2 * 0.05 * 3.0;
    let pnj_after = server.pnj_x();
    assert!(
        (pnj_after - expected).abs() < 1e-2,
        "{pnj_after} ≠ {expected}"
    );

    for (i, c) in clients.iter_mut().enumerate() {
        assert_eq!(c.net.state(), &ClientState::Connected, "client {i}");
        assert_eq!(
            c.net.client_id().unwrap(),
            ids[i],
            "client {i} : même connexion"
        );
        let after = hud_x(c).unwrap();
        // Compteur conservé (pas de remise à zéro) et nouveau pas de 100.
        assert!(
            after > huds_before[i] + 1000.0,
            "client {i} : {} → {after}",
            huds_before[i]
        );
        assert_eq!((after - huds_before[i]) % 1.0, 0.0);
        let huds = {
            let mut q = c.engine.world.query::<&Name>();
            q.iter(&c.engine.world).filter(|n| n.0 == "hud").count()
        };
        assert_eq!(huds, 1, "client {i} : une seule entité hud");
        // Le code serveur n'arrive jamais chez le client.
        assert!(!base.join(format!("cache{i}/demo/server")).exists());
        // Le PNJ répliqué suit le serveur.
        let mirror = {
            let mut q = c.engine.world.query::<(&Name, &Transform)>();
            q.iter(&c.engine.world)
                .find(|(n, _)| n.0 == "pnj")
                .map(|(_, t)| t.translation.x)
                .unwrap()
        };
        assert!(mirror > pnj_before, "client {i} : PNJ {mirror}");
    }
    assert_eq!(server.disconnects, 0, "aucune déconnexion");
    assert_eq!(server.net.player_count(), CLIENTS);
    assert_eq!(server.manager.state("demo"), Some(ResourceState::Started));
}

/// Un script client ouvre un écran du projet, reçoit le clic du joueur, et ne peut pas changer
/// la scène que tous partagent.
#[test]
fn a_client_script_opens_a_screen_and_hears_its_buttons() {
    let base = std::env::temp_dir().join(format!("se_menu_net_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let res = base.join("resources/demo");
    for dir in [
        res.join("server"),
        res.join("client"),
        base.join("assets/ui"),
    ] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(res.join("demo.seres"), MANIFEST).unwrap();
    std::fs::write(res.join("server/pnj.luau"), pnj(1)).unwrap();
    std::fs::write(
        res.join("client/hud.luau"),
        r#"--!strict
function on_start()
    ui.open("boutique")
end
function on_ui_action(action: string, screen: string)
    local ok, why = pcall(scene.load, "niveau2")
    entity.create({ Name = action .. " " .. screen .. " " .. tostring(ok) .. " " .. tostring(why) })
end
"#,
    )
    .unwrap();
    std::fs::write(
        base.join("assets/ui/boutique.seui"),
        r#"{ "version": 1, "name": "boutique", "pause": true, "root": { "type": "panel",
            "children": [{ "type": "button", "id": "a", "text": "Acheter", "action": "acheter" }] } }"#,
    )
    .unwrap();
    let mut server = Server::new(&base.join("resources"));
    let addr = server.net.local_addr().unwrap().to_string();
    let args = [
        "--connect",
        &addr,
        "--headless",
        "--assets",
        base.join("assets").to_str().unwrap(),
        "--resource-cache",
        base.join("cache").to_str().unwrap(),
    ]
    .map(str::to_owned);
    let mut clients = [NetSession::new(NetOptions::parse(args).unwrap()).unwrap()];
    let mut last = Instant::now();
    let current = |c: &NetSession| {
        let flow = c.engine.world.get_non_send::<se_ui::UiFlow>().unwrap();
        flow.current().map(str::to_owned)
    };
    run(&mut server, &mut clients, &mut last, |_, cs| {
        current(&cs[0]).as_deref() == Some("boutique")
    });
    let mut flow = clients[0]
        .engine
        .world
        .get_non_send_mut::<se_ui::UiFlow>()
        .unwrap();
    flow.click("a").unwrap();
    let names = |c: &mut NetSession| -> Vec<String> {
        let mut q = c.engine.world.query::<&Name>();
        q.iter(&c.engine.world)
            .map(|n| n.0.clone())
            .filter(|n| n.starts_with("acheter"))
            .collect()
    };
    run(&mut server, &mut clients, &mut last, |_, cs| {
        !names(&mut cs[0]).is_empty()
    });
    // Un menu n'arrête jamais une partie en ligne.
    let x = server.pnj_x();
    run(&mut server, &mut clients, &mut last, |s, _| {
        s.pnj_x() > x + 0.5
    });
    let heard = names(&mut clients[0]);
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(
        heard[0].starts_with("acheter boutique false")
            && heard[0].contains("partagent la scène du serveur"),
        "{heard:?}"
    );
    let _ = std::fs::remove_dir_all(base);
}
