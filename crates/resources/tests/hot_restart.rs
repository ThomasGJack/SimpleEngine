//! Validation phase 11 : 10 clients branchés sur un serveur ; on modifie un script serveur et
//! un script client d'une ressource, puis `restart demo` → tout est rechargé sans
//! déconnexion ni perte d'état.
//!
//! Le transport est une file en mémoire qui sérialise les paquets en JSON, comme le fera le
//! réseau de jeu (phase 8) : seul le support change, pas les données échangées.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use se_command::{EntityId, entity_by_id};
use se_core::Engine;
use se_ecs::{Name, Transform};
use se_resources::{ClientResources, ConsoleCommand, ResourceBundle, ResourceManager, Side};
use se_script::{Script, ScriptHost, register_script_component, run_scripts};

const MANIFEST: &str = r#"version = 1
name = "demo"
description = "Ressource de validation"
server_scripts = []
client_scripts = ["client/hud.luau"]
shared_scripts = ["shared/config.luau"]
"#;

const CONFIG: &str = r#"--!strict
function on_start()
    log.info("config partagée chargée")
end
"#;

fn mover(speed: f32) -> String {
    format!(
        r#"--!strict
local SPEED: number = {speed}
function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    t.translation[1] += SPEED * dt
    entity.set(self, "Transform", t)
end
"#
    )
}

fn hud(step: f32) -> String {
    format!(
        r#"--!strict
local STEP: number = {step}
function on_tick(dt: number)
    for _, id in world.query("Name", "Transform") do
        if entity.get(id, "Name") == "hud" then
            local t = entity.get(id, "Transform")
            t.translation[1] += STEP
            entity.set(id, "Transform", t)
        end
    end
end
"#
    )
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_resources_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn engine_with_host(root: &Path) -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(root.to_path_buf(), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    engine
}

struct Client {
    engine: Engine,
    resources: ClientResources,
    /// Lien « réseau » : le client reste connecté tant que la file existe.
    inbox: Receiver<String>,
    session: u32,
}

impl Client {
    fn pump(&mut self) -> usize {
        let mut n = 0;
        while let Ok(json) = self.inbox.try_recv() {
            let bundle: ResourceBundle = serde_json::from_str(&json).unwrap();
            let mut host = self.engine.world.get_non_send_mut::<ScriptHost>().unwrap();
            let report = self.resources.apply(&bundle, &mut host).unwrap();
            assert!(report.errors.is_empty(), "{report:?}");
            n += 1;
        }
        n
    }

    fn hud_x(&mut self) -> f32 {
        let mut q = self.engine.world.query::<(&Name, &Transform)>();
        q.iter(&self.engine.world)
            .find(|(n, _)| n.0 == "hud")
            .map(|(_, t)| t.translation.x)
            .unwrap()
    }
}

fn broadcast(manager: &mut ResourceManager, links: &[Sender<String>]) -> usize {
    let bundles = manager.drain_outbox();
    for bundle in &bundles {
        let json = serde_json::to_string(bundle).unwrap();
        for link in links {
            link.send(json.clone()).unwrap();
        }
    }
    bundles.len()
}

fn server_positions(engine: &mut Engine) -> Vec<(EntityId, f32)> {
    let mut q = engine.world.query::<(&EntityId, &Transform)>();
    let mut v: Vec<_> = q
        .iter(&engine.world)
        .map(|(id, t)| (*id, t.translation.x))
        .collect();
    v.sort_by_key(|(id, _)| *id);
    v
}

#[test]
fn ten_clients_restart_without_disconnect_or_state_loss() {
    let base = temp_dir("restart");
    let res_root = base.join("resources");
    let res_dir = res_root.join("demo");
    for sub in ["server", "client", "shared"] {
        std::fs::create_dir_all(res_dir.join(sub)).unwrap();
    }
    std::fs::write(res_dir.join("demo.seres"), MANIFEST).unwrap();
    std::fs::write(res_dir.join("shared/config.luau"), CONFIG).unwrap();
    std::fs::write(res_dir.join("server/move.luau"), mover(1.0)).unwrap();
    std::fs::write(res_dir.join("client/hud.luau"), hud(1.0)).unwrap();

    // Serveur : 5 entités pilotées par le script serveur de la ressource.
    let mut server = engine_with_host(&res_root);
    let mut manager = ResourceManager::scan(&res_root, Side::Server).unwrap();
    {
        let mut host = server.world.get_non_send_mut::<ScriptHost>().unwrap();
        manager.install_filter(&mut host);
        let reports = manager.start_all(&mut host);
        assert_eq!(reports.len(), 1);
        assert!(reports[0].errors.is_empty(), "{:?}", reports[0]);
        assert!(reports[0].broadcast);
    }
    for i in 0..5 {
        server.world.spawn((
            Name::new(format!("pnj{i}")),
            Transform::from_xy(0.0, i as f32),
            Script::new("demo/server/move.luau"),
        ));
    }

    // 10 clients connectés, chacun avec son cache de scripts et une entité « hud ».
    let mut links = Vec::new();
    let mut clients: Vec<Client> = (0..10)
        .map(|i| {
            let cache = base.join(format!("client{i}"));
            let resources = ClientResources::new(&cache).unwrap();
            let mut engine = engine_with_host(&cache);
            {
                let mut host = engine.world.get_non_send_mut::<ScriptHost>().unwrap();
                resources.install_filter(&mut host);
            }
            engine
                .world
                .spawn((Name::new("hud"), Transform::from_xy(0.0, 0.0)));
            let (tx, rx) = channel();
            links.push(tx);
            Client {
                engine,
                resources,
                inbox: rx,
                session: 1000 + i,
            }
        })
        .collect();
    assert_eq!(broadcast(&mut manager, &links), 1);
    for c in &mut clients {
        assert_eq!(c.pump(), 1);
    }

    // 1 s de jeu.
    server.run_ticks(20);
    for c in &mut clients {
        c.engine.run_ticks(20);
    }
    let before = server_positions(&mut server);
    assert_eq!(before.len(), 5);
    for (_, x) in &before {
        assert!((x - 1.0).abs() < 1e-4, "{before:?}");
    }
    for c in &mut clients {
        assert!((c.hud_x() - 20.0).abs() < 1e-4);
    }

    // Modification d'un script serveur ET d'un script client, puis « restart demo ».
    std::fs::write(res_dir.join("server/move.luau"), mover(3.0)).unwrap();
    std::fs::write(res_dir.join("client/hud.luau"), hud(100.0)).unwrap();
    let out = {
        let mut host = server.world.get_non_send_mut::<ScriptHost>().unwrap();
        ConsoleCommand::parse("restart demo")
            .unwrap()
            .execute(&mut manager, &mut host)
            .unwrap()
    };
    assert!(
        out.contains("redémarrée") && out.contains("envoyée aux clients"),
        "{out}"
    );
    assert_eq!(broadcast(&mut manager, &links), 1);
    for c in &mut clients {
        assert_eq!(c.pump(), 1);
        assert_eq!(c.resources.applied(), 2);
    }

    // Encore 1 s : la nouvelle logique part de l'état conservé.
    server.run_ticks(20);
    for c in &mut clients {
        c.engine.run_ticks(20);
    }
    let after = server_positions(&mut server);
    assert_eq!(
        after.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        before.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        "mêmes entités, mêmes IDs"
    );
    for (_, x) in &after {
        assert!((x - 4.0).abs() < 1e-3, "1 m avant + 3 m après : {after:?}");
    }
    for (i, c) in clients.iter_mut().enumerate() {
        assert!(
            (c.hud_x() - 2020.0).abs() < 1e-2,
            "client {i} : {}",
            c.hud_x()
        );
        assert_eq!(c.session, 1000 + i as u32, "aucune reconnexion");
        // Le code serveur n'est jamais envoyé ni exécutable côté client.
        assert!(!base.join(format!("client{i}/demo/server")).exists());
        let mut host = c.engine.world.get_non_send_mut::<ScriptHost>().unwrap();
        let denied = host
            .reload("demo/server/move.luau")
            .unwrap_err()
            .to_string();
        assert!(denied.contains("côté client"), "{denied}");
    }
    // Les liens sont toujours ouverts : aucun client n'a été déconnecté.
    assert!(links.iter().all(|l| l.send(String::new()).is_ok()));

    // La console du serveur liste la ressource redémarrée une fois.
    let info = manager.list();
    assert_eq!(info[0].restarts, 1);
    assert_eq!(info[0].entity_scripts, vec!["demo/server/move.luau"]);
    let _ = entity_by_id(&mut server.world, after[0].0).unwrap();
}

#[test]
fn stop_unloads_and_dependencies_start_first() {
    let base = temp_dir("deps");
    let root = base.join("resources");
    for (name, deps, script) in [
        ("base", "", "shared/a.luau"),
        ("jeu", "dependencies = [\"base\"]\n", "shared/b.luau"),
    ] {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join("shared")).unwrap();
        std::fs::write(
            dir.join(format!("{name}.seres")),
            format!("version = 1\nname = \"{name}\"\n{deps}shared_scripts = [\"{script}\"]\n"),
        )
        .unwrap();
        std::fs::write(dir.join(script), "function on_tick(dt: number) end\n").unwrap();
    }
    let mut engine = engine_with_host(&root);
    let mut manager = ResourceManager::scan(&root, Side::Local).unwrap();
    let mut host = engine.world.get_non_send_mut::<ScriptHost>().unwrap();
    manager.install_filter(&mut host);
    let report = manager.start("jeu", &mut host).unwrap();
    assert_eq!(report.started_dependencies, vec!["base"]);
    assert_eq!(
        host.globals(),
        vec!["base/shared/a.luau", "jeu/shared/b.luau"]
    );
    // Arrêter « base » arrête aussi « jeu », qui en dépend.
    let stopped = manager.stop("base", &mut host).unwrap();
    assert_eq!(stopped, vec!["jeu", "base"]);
    assert!(host.globals().is_empty());
    let denied = host.reload("jeu/shared/b.luau").unwrap_err().to_string();
    assert!(denied.contains("n'est pas démarrée"), "{denied}");
    let missing = manager
        .start("inconnue", &mut host)
        .unwrap_err()
        .to_string();
    assert!(missing.contains("base, jeu"), "{missing}");
    // Cycle de dépendances : message lisible.
    std::fs::write(
        root.join("base/base.seres"),
        "version = 1\nname = \"base\"\ndependencies = [\"jeu\"]\n",
    )
    .unwrap();
    let cycle = manager.start("jeu", &mut host).unwrap_err().to_string();
    assert!(cycle.contains("circulaires"), "{cycle}");
}

/// Un projet a ses scripts libres à côté de ceux des ressources : le filtre des ressources ne
/// les bloque pas, et ils se rechargent aussi à chaud.
#[test]
fn project_scripts_run_beside_the_resources() {
    let base = temp_dir("libres");
    let (resources, scripts) = (base.join("resources"), base.join("scripts"));
    std::fs::create_dir_all(resources.join("demo/server")).unwrap();
    std::fs::create_dir_all(scripts.join("ennemis")).unwrap();
    std::fs::write(
        resources.join("demo/demo.seres"),
        "version = 1\nname = \"demo\"\n",
    )
    .unwrap();
    let text = "function on_tick(self, dt) end\n";
    for file in [
        resources.join("demo/server/porte.luau"),
        scripts.join("heros.luau"),
        scripts.join("ennemis/loup.luau"),
    ] {
        std::fs::write(file, text).unwrap();
    }
    let mut manager = ResourceManager::scan(&resources, Side::Local).unwrap();
    let registry = se_ecs::ComponentRegistry::with_base_components();
    let mut host = ScriptHost::new(resources.clone(), registry).unwrap();
    host.set_loose_folder(scripts.clone());
    host.watch().unwrap();
    manager.install_filter(&mut host);

    // Ressource pas encore démarrée : ses scripts seuls attendent.
    host.reload("heros.luau").unwrap();
    host.reload("ennemis/loup.luau").unwrap();
    assert!(host.reload("demo/server/porte.luau").is_err());
    manager.start_all(&mut host);
    host.reload("demo/server/porte.luau").unwrap();
    // Un script absent est cherché, et annoncé, dans le dossier du projet.
    let error = host.reload("fantome.luau").unwrap_err().to_string();
    assert!(error.contains("scripts"), "{error}");

    std::fs::write(scripts.join("heros.luau"), format!("-- v2\n{text}")).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !host.poll_changes().contains(&"heros.luau".to_owned()) {
        assert!(std::time::Instant::now() < deadline, "pas de rechargement");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&base);
}
