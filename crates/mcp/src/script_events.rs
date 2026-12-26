//! Phase 135 : outils MCP des événements de scripts.
//!
//! - `script_events` : ce que les scripts attendent (abonnements, minuteries) et qui se
//!   trouve dans chaque zone.
//! - `send_script_event` : provoque un clic, une entrée en zone, une arrivée de joueur ou un
//!   message, pour essayer un script sans jouer la scène à la main.

use se_command::{EntityId, SenseEvent, Signal, Signals, entity_by_id, existing_ids};
use se_script::{GlobalScriptStates, Script, ScriptState, Zone, ZoneOccupants};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

const EVENTS: [&str; 22] = [
    "click",
    "enter",
    "exit",
    "contact",
    "contact_end",
    "served",
    "burst",
    "anim_event",
    "hurt",
    "fire",
    "fire_out",
    "power",
    "power_out",
    "break",
    "see",
    "lose",
    "hear",
    "give_up",
    "player_join",
    "player_leave",
    "message",
    "broadcast",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let id = |what: &str| json!({ "type": "integer", "minimum": 1, "description": what });
    vec![
        ToolDef {
            name: "script_events",
            description: "Ce que les scripts attendent : par entité (ou seulement `id`), abonnements aux messages (message.on), minuteries en cours avec le temps restant en secondes (timer.after / timer.every) et entités présentes dans sa Zone ; plus l'état des scripts globaux. Sert à vérifier pourquoi un événement n'arrive pas.",
            schema: object(json!({ "id": id("Limite à cette entité") }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "send_script_event",
            description: "Provoque un événement de script, reçu au prochain tick (faire step ensuite). `event` : « click » (on_click de `id` ; `button` : left, right ou middle ; `other` = joueur), « enter » / « exit » (on_enter / on_exit de la zone `id` pour `other`), « contact » / « contact_end » (entre `id` et `other`), « anim_event » (événement d'animation `name` avec `data`, reçu par on_anim_event de `id`), « hurt » (on_hurt de `id`, blessé par `other` ; `data` = dégâts, sans toucher à sa vie), « break » (on_break de `id`, frappé par `other` ; `data` = point [x, y, z], sans le casser : pour le casser vraiment, destruction_hit), « fire » / « fire_out » (on_fire de `id` ; `data` = position ; aucun vrai feu, voir heat_object), « power » / « power_out » (on_power de `id`, sans toucher au circuit : pour couper vraiment, electric_device), « burst » (on_burst de `id` ; `name` : explosion, burst ou implosion ; `data` : énergie en joules), « player_join » / « player_leave » (`id` = joueur, `name` = son nom), « message » (abonnés `name` de l'entité `id`, avec `data`), « broadcast » (tous les abonnés à `name`). Pour essayer une vraie zone, déplacer plutôt l'entité avec set_component puis step.",
            schema: object(
                json!({
                    "event": { "type": "string", "enum": EVENTS },
                    "id": id("Entité visée (inutile pour broadcast)"),
                    "other": id("Autre entité (visiteur, objet touché, joueur qui clique)"),
                    "button": { "type": "string", "enum": ["left", "right", "middle"] },
                    "name": { "type": "string", "description": "Nom du message ou du joueur" },
                    "data": { "description": "Contenu du message (JSON libre)" }
                }),
                &["event"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
    ]
}

fn state_json(state: &ScriptState) -> Value {
    let mut value = json!({
        "script": state.script,
        "subscriptions": state.subscriptions,
        "timers": state.timers,
    });
    if !state.others.is_empty() {
        value["others"] = state.others.values().map(state_json).collect();
    }
    value
}

impl ToolContext<'_> {
    /// Entité de l'argument `name` ; erreur lisible si elle n'existe pas.
    fn event_entity(
        &mut self,
        args: &Map<String, Value>,
        name: &str,
    ) -> Result<Option<EntityId>, String> {
        let id = match args.get(name) {
            None | Some(Value::Null) => return Ok(None),
            Some(v) => v
                .as_u64()
                .filter(|n| *n >= 1)
                .map(EntityId)
                .ok_or_else(|| format!("argument « {name} » invalide (entier ≥ 1 attendu)"))?,
        };
        entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        Ok(Some(id))
    }

    fn script_events(&mut self, args: &Map<String, Value>) -> Out {
        let only = self.event_entity(args, "id")?;
        let world = &mut self.engine.world;
        let ids = only.map_or_else(|| existing_ids(world), |id| vec![id]);
        let mut entities = Vec::new();
        let (mut timers, mut subscriptions) = (0, 0);
        for id in ids {
            let Ok(e) = entity_by_id(world, id) else {
                continue;
            };
            let mut line = json!({ "id": id });
            if let Some(state) = world.get::<ScriptState>(e) {
                for state in std::iter::once(state).chain(state.others.values()) {
                    timers += state.timers.len();
                    subscriptions += state.subscriptions.len();
                }
                line["state"] = state_json(state);
            } else if let Some(script) = world.get::<Script>(e) {
                line["state"] = state_json(&ScriptState::new(&script.path));
            }
            if world.get::<Zone>(e).is_some() {
                let inside = world.get::<ZoneOccupants>(e).cloned().unwrap_or_default();
                line["zone_inside"] = json!(inside.0);
            }
            if line.as_object().is_some_and(|l| l.len() > 1) {
                entities.push(line);
            }
        }
        let globals: Vec<Value> = world
            .get_resource::<GlobalScriptStates>()
            .filter(|_| only.is_none())
            .map(|g| g.0.values().map(state_json).collect())
            .unwrap_or_default();
        let summary = format!(
            "{} entité(s) à script ou zone : {timers} minuterie(s), {subscriptions} abonnement(s)",
            entities.len()
        );
        let value = json!({ "entities": entities, "global_scripts": globals });
        Ok((vec![json_text(&value)], summary))
    }

    fn send_script_event(&mut self, args: &Map<String, Value>) -> Out {
        let event = arg_str(args, "event")?.to_owned();
        let id = self.event_entity(args, "id")?;
        let other = self.event_entity(args, "other")?;
        let need = |v: Option<EntityId>, name: &str| {
            v.ok_or_else(|| format!("argument « {name} » requis pour l'événement « {event} »"))
        };
        let text = |name: &str| args.get(name).and_then(Value::as_str).map(str::to_owned);
        let signal = match event.as_str() {
            "click" => {
                let button = text("button").unwrap_or_else(|| "left".to_owned());
                if !["left", "right", "middle"].contains(&button.as_str()) {
                    return Err(format!(
                        "bouton « {button} » inconnu ; boutons : left, right, middle"
                    ));
                }
                Signal::Click {
                    target: need(id, "id")?,
                    button,
                    by: other,
                }
            }
            "enter" | "exit" => Signal::Zone {
                zone: need(id, "id")?,
                other: need(other, "other")?,
                entered: event == "enter",
            },
            "contact" | "contact_end" => Signal::Contact {
                a: need(id, "id")?,
                b: need(other, "other")?,
                started: event == "contact",
            },
            "served" => Signal::Served {
                queue: need(id, "id")?,
                entity: need(other, "other")?,
            },
            "burst" => {
                let entity = need(id, "id")?;
                let world = &mut self.engine.world;
                let e = entity_by_id(world, entity).map_err(|e| e.to_string())?;
                let at = world.get::<se_ecs::Transform3d>(e);
                Signal::Burst {
                    entity,
                    kind: text("name").unwrap_or_else(|| "explosion".to_owned()),
                    position: at.map_or([0.0; 3], |t| t.translation.into()),
                    energy: args.get("data").and_then(Value::as_f64).unwrap_or(1e6) as f32,
                }
            }
            "anim_event" => Signal::Anim {
                entity: need(id, "id")?,
                name: arg_str(args, "name")?.to_owned(),
                clip: String::new(),
                data: args.get("data").cloned().unwrap_or(Value::Null),
            },
            "hurt" => Signal::Hurt {
                target: need(id, "id")?,
                damage: args
                    .get("data")
                    .and_then(Value::as_f64)
                    .ok_or("argument « data » requis : dégâts (nombre)")?
                    as f32,
                by: other,
            },
            "break" => {
                let position = match args.get("data").filter(|v| !v.is_null()) {
                    Some(v) => serde_json::from_value(v.clone()).map_err(|_| {
                        format!("argument « data » : position [x, y, z] attendue, reçu {v}")
                    })?,
                    None => [0.0; 3],
                };
                Signal::Break {
                    entity: need(id, "id")?,
                    by: other,
                    pieces: 1,
                    position,
                    energy: 0.0,
                }
            }
            "see" | "lose" | "hear" | "give_up" => Signal::Sense {
                entity: need(id, "id")?,
                event: match event.as_str() {
                    "see" => SenseEvent::See,
                    "lose" => SenseEvent::Lose,
                    "hear" => SenseEvent::Hear,
                    _ => SenseEvent::GiveUp,
                },
                other,
                kind: text("name").unwrap_or_default(),
                position: match args.get("data").filter(|v| !v.is_null()) {
                    Some(v) => serde_json::from_value(v.clone()).map_err(|_| {
                        format!("argument « data » : position [x, y, z] attendue, reçu {v}")
                    })?,
                    None => [0.0; 3],
                },
            },
            "fire" | "fire_out" => Signal::Fire {
                entity: need(id, "id")?,
                burning: event == "fire",
                position: match args.get("data").filter(|v| !v.is_null()) {
                    Some(v) => serde_json::from_value(v.clone()).map_err(|_| {
                        format!("argument « data » : position [x, y, z] attendue, reçu {v}")
                    })?,
                    None => [0.0; 3],
                },
                power: 0.0,
            },
            "power" | "power_out" => Signal::Power {
                entity: need(id, "id")?,
                on: event == "power",
                fault: None,
            },
            "player_join" | "player_leave" => Signal::Player {
                player: need(id, "id")?,
                name: text("name").unwrap_or_default(),
                joined: event == "player_join",
            },
            "message" | "broadcast" => Signal::Message {
                name: arg_str(args, "name")?.to_owned(),
                data: args.get("data").cloned().unwrap_or(Value::Null),
                from: other,
                to: if event == "message" {
                    Some(need(id, "id")?)
                } else {
                    None
                },
            },
            _ => {
                return Err(format!(
                    "événement « {event} » inconnu ; événements : {}",
                    EVENTS.join(", ")
                ));
            }
        };
        self.engine
            .world
            .get_resource_or_insert_with(Signals::default)
            .push(signal);
        let summary = format!("événement « {event} » envoyé : reçu au prochain tick");
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    pub(crate) fn call_script_events(
        &mut self,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "script_events" => self.script_events(args),
            "send_script_event" => self.send_script_event(args),
            _ => return None,
        })
    }
}
