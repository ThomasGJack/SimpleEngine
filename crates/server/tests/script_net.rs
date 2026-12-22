//! Phase 136 : un script client et un script serveur se parlent par `net.*` sur un vrai
//! serveur UDP. Le serveur connaît l'expéditeur par la connexion, un joueur bavard est limité.

#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_script::{Data, ScriptHost, register_script_component};
use se_script_api::net::{MAX_MESSAGES_PER_TICK, SCRIPT_MESSAGE_KIND};
use se_script_api::{NetOutbox, NetRole};
use serde_json::{Value, json};
use server::{GameServer, ServerSetup};

const MANIFEST: &str = r#"version = 1
name = "coffre"
server_scripts = ["server/coffre.luau"]
"#;

const SERVER: &str = r#"--!strict
function on_start()
    entity.create({ Name = "journal", Data = { demandes = 0, bavard = 0 } })
    net.on("ouvrir", "ouvrir")
    net.on("bruit", "bruit")
end

local function journal(): number
    for _, id in world.query("Name", "Data") do
        if entity.get(id, "Name") == "journal" then return id end
    end
    error("journal absent")
end

function ouvrir(data: any, player: number?)
    if not player then return end
    ui.open("coffre", false, player)
    ui.set("coffre.pieces", 20, player)
    entity.patch(journal(), "Data", { par = entity.get(player, "Player").name })
    net.send(player, "contenu", { coffre = data.coffre, pieces = 20 })
    net.broadcast("annonce", "coffre ouvert")
end

function bruit()
    local id = journal()
    entity.patch(id, "Data", { bavard = entity.get(id, "Data").bavard + 1 })
end
"#;

const CLIENT: &str = r#"--!strict
function on_start()
    net.on("contenu", "contenu")
    net.on("annonce", "annonce")
    net.to_server("ouvrir", { coffre = "bois", player = 999 })
end
function contenu(data: any)
    entity.create({ Name = "contenu", Data = data })
end
function annonce(texte: string)
    entity.create({ Name = "annonce", Data = { texte = texte } })
end
"#;

fn free_port() -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

/// Monde local d'un joueur : ses scripts, sans moteur, comme dans le client réseau.
struct ClientScripts {
    world: World,
    host: ScriptHost,
    /// Écrans commandés par le serveur.
    orders: Vec<Value>,
}

impl ClientScripts {
    fn new(root: &std::path::Path) -> Self {
        let mut registry = ComponentRegistry::with_base_components();
        register_script_component(&mut registry).unwrap();
        let mut world = World::new();
        se_script_api::install_world(&mut world, &mut registry).unwrap();
        world.insert_resource(NetRole::Client);
        let mut host = ScriptHost::new(root, registry).unwrap();
        host.load_global("client.luau").unwrap();
        Self {
            world,
            host,
            orders: Vec::new(),
        }
    }

    fn frame(&mut self, net: &mut NetClient) {
        for payload in net.drain_extensions_of(SCRIPT_MESSAGE_KIND) {
            if se_ui::orders::is_order(&payload) {
                self.orders.push(payload);
                continue;
            }
            se_script_api::receive(&mut self.world, &payload, None).unwrap();
        }
        self.host.run_tick(&mut self.world, 0.05);
        if let Some(mut outbox) = self.world.get_resource_mut::<NetOutbox>() {
            for message in outbox.0.drain(..) {
                assert!(net.send_extension(SCRIPT_MESSAGE_KIND, message.payload));
            }
        }
    }

    fn data(&mut self, name: &str) -> Vec<Value> {
        let mut query = self.world.query::<(&se_ecs::Name, &Data)>();
        query
            .iter(&self.world)
            .filter(|(n, _)| n.0 == name)
            .map(|(_, d)| serde_json::to_value(d).unwrap())
            .collect()
    }
}

fn journal(game: &mut GameServer) -> Value {
    let world = &mut game.engine.world;
    let mut query = world.query::<(&se_ecs::Name, &Data)>();
    query
        .iter(world)
        .find(|(n, _)| n.0 == "journal")
        .map_or(Value::Null, |(_, d)| serde_json::to_value(d).unwrap())
}

#[test]
fn client_and_server_scripts_talk() {
    let root = std::env::temp_dir().join(format!("se_script_net_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let res = root.join("resources/coffre");
    std::fs::create_dir_all(res.join("server")).unwrap();
    std::fs::write(res.join("coffre.seres"), MANIFEST).unwrap();
    std::fs::write(res.join("server/coffre.luau"), SERVER).unwrap();
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(root.join("scripts/client.luau"), CLIENT).unwrap();

    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: free_port(),
        ..ServerConfig::default()
    };
    let resources = root.join("resources");
    let mut game = GameServer::with_setup(
        &config,
        ServerSetup {
            resources: Some(&resources),
            ..ServerSetup::default()
        },
    )
    .unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], config.port));
    let mut ana = NetClient::connect(ClientOptions::new(addr, "Ana")).unwrap();
    let mut leo = NetClient::connect(ClientOptions::new(addr, "Léo")).unwrap();
    let mut scripts = ClientScripts::new(&root.join("scripts"));

    let step = Duration::from_millis(10);
    let start = Instant::now();
    let mut leo_heard = Vec::new();
    let mut flooded = false;
    loop {
        game.poll();
        for client in [&mut ana, &mut leo] {
            client.update(step, MoveInput::default());
        }
        let ready = [&ana, &leo]
            .iter()
            .all(|c| matches!(c.state(), ClientState::Connected));
        if ready {
            scripts.frame(&mut ana);
            leo_heard.extend(leo.drain_extensions_of(SCRIPT_MESSAGE_KIND));
            if !flooded {
                flooded = true;
                for _ in 0..MAX_MESSAGES_PER_TICK * 4 {
                    leo.send_extension(SCRIPT_MESSAGE_KIND, json!({ "name": "bruit" }));
                }
                // Message mal formé : ignoré, sans gêner les autres.
                leo.send_extension(SCRIPT_MESSAGE_KIND, json!({ "nom": "?" }));
            }
        }
        if !scripts.data("contenu").is_empty()
            && !leo_heard.is_empty()
            && journal(&mut game)["bavard"].as_u64() > Some(0)
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "pas de réponse : {} / {:?} / {leo_heard:?}",
            journal(&mut game),
            scripts.data("contenu")
        );
        thread::sleep(step);
    }
    // Le serveur a répondu au bon joueur, reconnu par sa connexion et non par le message.
    assert_eq!(
        scripts.data("contenu"),
        vec![json!({ "coffre": "bois", "pieces": 20 })]
    );
    // Écrans ouverts et remplis chez Ana par le script du serveur (navigateur et PC).
    assert_eq!(
        scripts.orders,
        [
            json!({ "name": "ui.open", "data": { "screen": "coffre", "replace": false } }),
            json!({ "name": "ui.set", "data": { "key": "coffre.pieces", "value": 20.0 } }),
        ]
    );
    let log = journal(&mut game);
    assert_eq!(log["par"], "Ana", "{log}");
    let noise = log["bavard"].as_u64().unwrap();
    assert!(
        noise < MAX_MESSAGES_PER_TICK as u64 * 4,
        "le flot de messages n'est pas limité : {noise}"
    );
    // La réponse privée n'est pas arrivée chez Léo, l'annonce oui.
    assert!(
        leo_heard.iter().all(|m| m["name"] == "annonce"),
        "{leo_heard:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_resource_script_knows_every_component_of_the_server() {
    // L'animation, le corps mou et les véhicules sont installés après les ressources.
    const SCRIPT: &str = r#"--!strict
function on_start()
    entity.create({ Name = "décor", AnimGraph = { graph = "anim/perso.seanimgraph" } })
end
"#;
    let tmp = std::env::temp_dir().join(format!("se_script_registre_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let resource = tmp.join("coffre");
    std::fs::create_dir_all(resource.join("server")).unwrap();
    std::fs::write(resource.join("coffre.seres"), MANIFEST).unwrap();
    std::fs::write(resource.join("server/coffre.luau"), SCRIPT).unwrap();
    let mut game = GameServer::with_setup(
        &ServerConfig {
            port: free_port(),
            bind: [127, 0, 0, 1].into(),
            ..ServerConfig::default()
        },
        ServerSetup {
            resources: Some(&tmp),
            ..ServerSetup::default()
        },
    )
    .unwrap();
    for _ in 0..3 {
        game.tick();
    }
    let world = &mut game.engine.world;
    let graphs = world
        .query::<&se_anim::graph::AnimGraph>()
        .iter(world)
        .count();
    assert_eq!(graphs, 1, "AnimGraph doit être connu des scripts");
    std::fs::remove_dir_all(&tmp).unwrap();
}
