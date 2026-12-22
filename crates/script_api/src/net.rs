//! `net.*` : messages entre les scripts du serveur et ceux des joueurs.
//!
//! Les envois attendent dans [`NetOutbox`] ; le serveur et le client les vident après chaque
//! tick (canal fiable, messages de module `se_net`). À l'arrivée, [`receive`] les dépose dans
//! les signaux sous un nom réservé : seul `net.on` les voit, un joueur ne peut donc pas imiter
//! un message interne du serveur. En solo, serveur et joueur sont le même monde : les messages
//! reviennent aux scripts locaux.

use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_command::{EntityId, Signal, Signals};
use se_ecs::ComponentRegistry;
use se_net::{MAX_EXTENSION_BYTES, NetId};
use se_script::{NET_MESSAGE_PREFIX, Player, api};
use serde_json::{Value, json};

use crate::{Args, Functions, find};

pub use se_net::protocol::SCRIPT_MESSAGE_KIND;
/// Sorte des messages « erreur d'un script client » : le serveur les montre au créateur.
pub const SCRIPT_ERROR_KIND: &str = "script_error";
/// Messages acceptés d'un même joueur par tick ; les suivants sont ignorés.
pub const MAX_MESSAGES_PER_TICK: usize = 32;

/// Rôle de ce monde.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetRole {
    /// Jeu solo ou éditeur : serveur et joueur à la fois.
    #[default]
    Local,
    /// Serveur : décide de l'état du jeu.
    Server,
    /// Joueur connecté à un serveur.
    Client,
}

impl NetRole {
    fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Server => "server",
            Self::Client => "client",
        }
    }
}

/// Message à envoyer.
#[derive(Debug, Clone, PartialEq)]
pub struct OutgoingMessage {
    /// Joueur visé par le serveur (`None` : tous, ou le serveur pour un client).
    pub to: Option<EntityId>,
    /// Contenu : `{"name": …, "data": …}`.
    pub payload: Value,
}

/// Messages des scripts en attente d'envoi.
#[derive(Resource, Debug, Default)]
pub struct NetOutbox(pub Vec<OutgoingMessage>);

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "net",
            "role",
            &[],
            "\"local\" | \"server\" | \"client\"",
            "Où tourne le script : serveur, joueur connecté, ou les deux à la fois en solo.",
            "if net.role() ~= \"client\" then log.info(\"ici on décide\") end",
        ),
        role,
    ),
    (
        api(
            "net",
            "players",
            &[],
            "{NetPlayer}",
            "Joueurs connectés (côté serveur).",
            "for _, joueur in net.players() do\n    log.info(joueur.name)\nend",
        ),
        players,
    ),
    (
        api(
            "net",
            "send",
            &[("player", "EntityId"), ("name", "string"), ("data", "any?")],
            "",
            "Le serveur envoie un message aux scripts d'un joueur (reçu par net.on).",
            "for _, joueur in net.players() do\n    net.send(joueur.entity, \"bienvenue\", { texte = \"Salut \" .. joueur.name })\nend",
        ),
        send,
    ),
    (
        api(
            "net",
            "broadcast",
            &[("name", "string"), ("data", "any?")],
            "",
            "Le serveur envoie un message aux scripts de tous les joueurs.",
            "net.broadcast(\"manche\", { numero = 2 })",
        ),
        broadcast,
    ),
    (
        api(
            "net",
            "to_server",
            &[("name", "string"), ("data", "any?")],
            "",
            "Un joueur envoie une demande au serveur, qui la vérifie avant de décider.",
            "net.to_server(\"ouvrir\", { coffre = 12 })",
        ),
        to_server,
    ),
    (
        api(
            "net",
            "id",
            &[("id", "EntityId")],
            "number?",
            "Numéro réseau d'une entité, le même chez tous : à mettre dans un message au lieu de son numéro local.",
            "local numero = net.id(self)\nif numero then net.broadcast(\"cible\", numero) end",
        ),
        net_id,
    ),
    (
        api(
            "net",
            "entity",
            &[("net_id", "number")],
            "EntityId?",
            "Entité locale qui porte ce numéro réseau, ou nil.",
            "local numero = net.id(self)\nif numero then log.info(\"c'est\", net.entity(numero)) end",
        ),
        entity,
    ),
];

fn current_role(world: &World) -> NetRole {
    world.get_resource::<NetRole>().copied().unwrap_or_default()
}

fn role(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    Ok(json!(current_role(world).as_str()))
}

fn player_list(world: &mut World) -> Vec<(EntityId, String)> {
    let mut query = world.query::<(&EntityId, &Player)>();
    let mut list: Vec<(EntityId, String)> = query
        .iter(world)
        .map(|(id, p)| (*id, p.name.clone()))
        .collect();
    list.sort();
    list
}

fn players(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    let list: Vec<Value> = player_list(world)
        .into_iter()
        .map(|(entity, name)| json!({ "entity": entity, "name": name }))
        .collect();
    Ok(json!(list))
}

fn payload(a: &Args<'_>) -> Result<Value, String> {
    let value = json!({
        "name": a.text("name"),
        "data": a.value("data").cloned().unwrap_or_default(),
    });
    let size = value.to_string().len();
    if size > MAX_EXTENSION_BYTES {
        return Err(format!(
            "message « {} » trop gros : {size} octets, {MAX_EXTENSION_BYTES} au plus ; envoyer \
             moins de données ou en plusieurs messages",
            a.text("name")
        ));
    }
    Ok(value)
}

fn emit(world: &mut World, to: Option<EntityId>, payload: Value) {
    world
        .get_resource_or_insert_with(NetOutbox::default)
        .0
        .push(OutgoingMessage { to, payload });
}

/// Envoie un message aux scripts d'un joueur.
pub(crate) fn to_player(world: &mut World, player: EntityId, payload: Value) -> Result<(), String> {
    let e = find(world, player)?;
    if world.get::<Player>(e).is_none() {
        let names: Vec<String> = player_list(world)
            .into_iter()
            .map(|(id, name)| format!("{id} ({name})"))
            .collect();
        return Err(format!(
            "l'entité {player} n'est pas un joueur ; joueurs : {}",
            if names.is_empty() {
                "aucun".to_owned()
            } else {
                names.join(", ")
            }
        ));
    }
    emit(world, Some(player), payload);
    Ok(())
}

fn send(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let player = a.id("player")?;
    let payload = payload(a)?;
    match current_role(world) {
        NetRole::Client => {
            return Err("net.send est réservé au serveur ; utiliser net.to_server".to_owned());
        }
        NetRole::Local => receive(world, &payload, None)?,
        NetRole::Server => {
            to_player(world, player, payload)?;
        }
    }
    Ok(Value::Null)
}

fn broadcast(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let payload = payload(a)?;
    match current_role(world) {
        NetRole::Client => {
            return Err("net.broadcast est réservé au serveur ; utiliser net.to_server".to_owned());
        }
        NetRole::Local => receive(world, &payload, None)?,
        NetRole::Server => emit(world, None, payload),
    }
    Ok(Value::Null)
}

fn to_server(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let payload = payload(a)?;
    match current_role(world) {
        NetRole::Server => {
            return Err(
                "net.to_server est réservé aux joueurs ; entre scripts du serveur, utiliser \
                 message.send ou message.broadcast"
                    .to_owned(),
            );
        }
        NetRole::Local => {
            let player = player_list(world).first().map(|(id, _)| *id);
            receive(world, &payload, player)?;
        }
        NetRole::Client => emit(world, None, payload),
    }
    Ok(Value::Null)
}

fn net_id(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let e = find(world, a.id("id")?)?;
    Ok(json!(world.get::<NetId>(e).map(|n| n.0)))
}

fn entity(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let wanted = a.value("net_id").and_then(Value::as_u64);
    let mut query = world.query::<(&EntityId, &NetId)>();
    Ok(json!(
        query
            .iter(world)
            .find(|(_, n)| Some(u64::from(n.0)) == wanted)
            .map(|(id, _)| *id)
    ))
}

/// Remet aux scripts (`net.on`) un message arrivé par le réseau. `from` : joueur qui l'envoie,
/// donné par la connexion et jamais par le message.
///
/// # Errors
/// Message sans nom.
pub fn receive(world: &mut World, payload: &Value, from: Option<EntityId>) -> Result<(), String> {
    let name = payload
        .get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
        .ok_or("message de script sans nom")?;
    world
        .get_resource_or_insert_with(Signals::default)
        .push(Signal::Message {
            name: format!("{NET_MESSAGE_PREFIX}{name}"),
            data: payload.get("data").cloned().unwrap_or_default(),
            from,
            to: None,
        });
    Ok(())
}
