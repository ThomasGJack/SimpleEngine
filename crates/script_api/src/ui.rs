//! `ui.*` : écrans `.seui` du jeu ([`se_ui::UiFlow`], présent chez le joueur seulement). Un script
//! du serveur les commande par messages ([`se_ui::orders`]).

use bevy_ecs::world::World;
use se_command::{Signal, Signals};
use se_ecs::ComponentRegistry;
use se_script::api;
use se_ui::{FlowEvent, Subtitles, UiFlow, UiValue, orders};
use serde_json::{Value, json};

use crate::{Args, Functions, json};

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "ui",
            "open",
            &[
                ("screen", "string"),
                ("replace", "boolean?"),
                ("player", "EntityId?"),
            ],
            "",
            "Ouvre un écran .seui par-dessus les autres, ou à la place de l'écran courant. Depuis le serveur, donner le joueur : l'écran s'ouvre chez lui, et net.on(\"ui.action\", …) dit quels boutons il presse.",
            "ui.open(\"pause\")\nfor _, joueur in net.players() do\n    ui.open(\"score\", false, joueur.entity)\nend",
        ),
        open,
    ),
    (
        api(
            "ui",
            "close",
            &[("player", "EntityId?")],
            "boolean",
            "Ferme l'écran du dessus ; faux s'il n'y en avait pas. Depuis le serveur, donner le joueur.",
            "ui.open(\"pause\")\nui.close()",
        ),
        close,
    ),
    (
        api(
            "ui",
            "current",
            &[],
            "string?",
            "Nom de l'écran du dessus, ou nil.",
            "ui.open(\"pause\")\nlog.info(\"écran\", ui.current())",
        ),
        current,
    ),
    (
        api(
            "ui",
            "screens",
            &[],
            "{string}",
            "Noms des écrans du jeu.",
            "log.info(table.concat(ui.screens(), \", \"))",
        ),
        screens,
    ),
    (
        api(
            "ui",
            "get",
            &[("key", "string")],
            "UiValue",
            "Valeur d'un élément de l'écran du dessus, ou dernière valeur choisie par le joueur.",
            "ui.open(\"options.audio\")\nlog.info(\"volume\", ui.get(\"options.audio.master\"))",
        ),
        get,
    ),
    (
        api(
            "ui",
            "set",
            &[
                ("key", "string"),
                ("value", "UiValue"),
                ("player", "EntityId?"),
            ],
            "",
            "Change la valeur d'un élément de l'écran du dessus. Depuis le serveur, donner le joueur.",
            "ui.open(\"options.audio\")\nui.set(\"options.audio.master\", 50)",
        ),
        set,
    ),
    (
        api(
            "ui",
            "subtitle",
            &[
                ("text", "string"),
                ("speaker", "string?"),
                ("seconds", "number?"),
            ],
            "",
            "Affiche la réplique d'un personnage en sous-titre, si le joueur les a gardés. Sans durée : le temps de la lire.",
            "ui.subtitle(\"Le port est fermé.\", \"Ana\")",
        ),
        subtitle,
    ),
    (
        api(
            "ui",
            "caption",
            &[("text", "string"), ("seconds", "number?")],
            "",
            "Décrit un son important pour les joueurs qui n'entendent pas : montré si le joueur a demandé les légendes des sons.",
            "ui.caption(\"Une porte grince à gauche\")",
        ),
        caption,
    ),
];

fn seconds(a: &Args<'_>, text: &str) -> f32 {
    a.number("seconds")
        .unwrap_or_else(|| se_ui::reading_time(text))
        .clamp(0.5, 60.0)
}

fn subtitle(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let text = a.text("text");
    let speaker = Some(a.text("speaker")).filter(|s| !s.is_empty());
    let time = seconds(a, text);
    world
        .get_resource_or_insert_with(Subtitles::default)
        .say(speaker, text, time);
    Ok(Value::Null)
}

fn caption(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let text = a.text("text");
    let time = seconds(a, text);
    world
        .get_resource_or_insert_with(Subtitles::default)
        .caption(text, time);
    Ok(Value::Null)
}

/// Fait passer le temps des sous-titres.
pub fn subtitles_step(world: &mut World, dt: f32) {
    if let Some(mut subtitles) = world.get_resource_mut::<Subtitles>() {
        subtitles.update(dt);
    }
}

fn with_flow<T>(
    world: &mut World,
    f: impl FnOnce(&mut UiFlow) -> Result<T, String>,
) -> Result<T, String> {
    let mut flow = world.get_non_send_mut::<UiFlow>().ok_or(
        "pas d'interface ici : les écrans existent chez le joueur (script client, ou jeu solo \
         avec un dossier assets/ui), pas sur le serveur",
    )?;
    f(&mut flow)
}

/// Depuis le serveur, l'écran est chez un joueur : l'ordre lui est envoyé. `None` : ce monde est
/// celui du joueur.
fn at_player(
    world: &mut World,
    a: &Args<'_>,
    name: &str,
    data: &Value,
) -> Option<Result<Value, String>> {
    if world.get_resource() != Some(&crate::NetRole::Server) {
        return None;
    }
    let sent = match a.opt_id("player") {
        Ok(Some(player)) => {
            crate::net::to_player(world, player, json!({ "name": name, "data": data }))
        }
        Ok(None) => Err(format!(
            "les écrans sont chez les joueurs : depuis le serveur, « {name} » attend le joueur \
             visé en dernier paramètre (voir net.players)"
        )),
        Err(e) => Err(e),
    };
    Some(sent.map(|()| Value::Null))
}

fn open(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let screen = a.text("screen");
    let data = json!({ "screen": screen, "replace": a.flag("replace") });
    if let Some(sent) = at_player(world, a, orders::OPEN, &data) {
        return sent;
    }
    with_flow(world, |flow| {
        if a.flag("replace") {
            flow.replace(screen)
        } else {
            flow.open(screen)
        }
        .map_err(|e| e.to_string())
    })?;
    Ok(Value::Null)
}

fn close(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    if let Some(sent) = at_player(world, a, orders::CLOSE, &Value::Null) {
        return sent.map(|_| json!(true));
    }
    with_flow(world, |flow| Ok(json!(flow.close_top())))
}

fn current(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    with_flow(world, |flow| Ok(json!(flow.current())))
}

fn screens(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    with_flow(world, |flow| Ok(json!(flow.screens())))
}

fn get(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let value = with_flow(world, |flow| {
        flow.value(a.text("key")).map_err(|e| e.to_string())
    })?;
    json(value)
}

fn set(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let value: UiValue = serde_json::from_value(a.value("value").cloned().unwrap_or_default())
        .map_err(|e| format!("valeur illisible : {e}"))?;
    let data = json!({ "key": a.text("key"), "value": value });
    if let Some(sent) = at_player(world, a, orders::SET, &data) {
        return sent;
    }
    with_flow(world, |flow| {
        // Le changement d'un script n'est pas un choix du joueur : pas de `on_ui_change`.
        flow.set_value_quietly(a.text("key"), value)
            .map_err(|e| e.to_string())
    })?;
    Ok(Value::Null)
}

/// Un menu de pause est ouvert dans un jeu solo. En ligne, la partie continue pour les autres.
pub(crate) fn pauses_game(world: &World) -> bool {
    matches!(
        world.get_resource::<crate::NetRole>(),
        None | Some(crate::NetRole::Local)
    ) && world
        .get_non_send::<UiFlow>()
        .is_some_and(|flow| flow.pauses_game())
}

/// Système : transmet aux scripts les clics de l'IA (`ui_click`), même sans fenêtre et quand la
/// partie avance tick par tick. L'affichage les reçoit ensuite, sans les redire aux scripts.
pub fn report_pending(world: &mut World) {
    let events = world
        .get_non_send_mut::<UiFlow>()
        .map(|mut flow| flow.take_untold())
        .unwrap_or_default();
    if !events.is_empty() {
        report_events(world, &events);
    }
}

/// Transmet aux scripts ce que le joueur a fait dans l'interface (`on_ui_action`,
/// `on_ui_change`).
pub fn report_events(world: &mut World, events: &[FlowEvent]) {
    for event in events {
        if let FlowEvent::Action { action, .. } = event {
            crate::scene::ui_action(world, action);
        }
    }
    let signals: Vec<Signal> = events
        .iter()
        .filter_map(|e| match e {
            FlowEvent::Action { action, screen, .. } => Some(Signal::UiAction {
                action: action.clone(),
                screen: screen.clone(),
            }),
            FlowEvent::Changed { key, value } => Some(Signal::UiChange {
                key: key.clone(),
                value: serde_json::to_value(value).unwrap_or_default(),
            }),
            // Clic sur une carte : `on_ui_change(carte, {x, y})`, en mètres.
            FlowEvent::MapClicked { key, position } => Some(Signal::UiChange {
                key: key.clone(),
                value: json!(position),
            }),
            _ => None,
        })
        .collect();
    if signals.is_empty() {
        return;
    }
    let mut queue = world.get_resource_or_insert_with(Signals::default);
    for signal in signals {
        queue.push(signal);
    }
}
