//! Outils de plateforme (phase 61) : appareil et profil (Steam Deck), vérification « Deck »
//! des contrôles, fonctions Steam (présence enrichie, statistiques, classements, amis).
//!
//! Les fonctions Steam passent par la ressource [`se_platform::Platform`] du monde : celle du
//! jeu lancé (client avec `--mcp`, Steam actif si compilé avec `--features steam` et App 480),
//! sinon une plateforme locale créée au premier appel (éditeur). En mode local, tout est
//! enregistré dans le dossier du joueur : l'IA teste la logique sans Steam. Ces appels
//! agissent hors du monde (Steam, fichiers du joueur) : ils sont journalisés mais pas
//! annulables, comme `build_game`.

use std::path::{Component, Path};

use bevy_ecs::world::World;
use se_build::DistPlatform;
use se_input::{Binding, InputMap};
use se_platform::{DeviceProfile, Platform, PlatformConfig};
use serde_json::{Map, Value, json};

use crate::{Permission, ToolContent, ToolDef, ToolHints};

type Out = Result<(Vec<ToolContent>, String), String>;

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Définitions des outils de ce module.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Run};
    vec![
        ToolDef {
            name: "platform_info",
            description: "Appareil détecté (système, Steam Deck, SteamOS, raison), profil conseillé (fenêtre 1280×800 et plein écran sur Deck, échelle minimale du texte, manette d'abord, préréglage de rendu, limite d'i/s), état Steam (actif ou raison du mode local) et plateformes de build (windows, linux, macos, steamdeck, android ; iOS et consoles non pris en charge). Simuler un Deck : lancer le client avec --deck ou SE_DEVICE=steam_deck.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "deck_check",
            description: "Vérifie qu'un jeu est jouable au Steam Deck (manette seule) : chaque action d'input.toml doit avoir une liaison manette (Pad: ou PadAxis:), les actions de menu (ui_*) et pause sont attendues. Rend ok, les actions sans manette avec leurs touches, et le profil Deck à respecter (1280×800, texte ≥ 1,25×). `input` : fichier relatif aux assets (défaut input.toml).",
            schema: object(json!({ "input": { "type": "string" } }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "steam_set_presence",
            description: "Présence enrichie Steam (ce que voient les amis) : pose `value` sur `key`, ou retire la clé sans `value`. `steam_display` choisit un texte localisé déclaré dans Steamworks (ex. #EnPartie) ; les autres clés le complètent (ex. niveau). 30 clés au plus, valeurs ≤ 256 octets. Rend la présence complète.",
            schema: object(
                json!({ "key": { "type": "string" }, "value": { "type": "string" } }),
                &["key"],
            ),
            permission: Run,
            hints: ToolHints::SET.online(),
        },
        ToolDef {
            name: "steam_set_stat",
            description: "Statistique Steam entière (déclarée dans Steamworks avec Steam actif) : `value` la fixe, `add` l'augmente (ex. parties_jouees +1). Rend la nouvelle valeur et toutes les statistiques.",
            schema: object(
                json!({ "name": { "type": "string" }, "value": { "type": "integer" }, "add": { "type": "integer" } }),
                &["name"],
            ),
            permission: Run,
            hints: ToolHints::CHANGE.online(),
        },
        ToolDef {
            name: "steam_submit_score",
            description: "Envoie un score au classement `board` (créé s'il manque ; plus grand = meilleur, le meilleur score du joueur est gardé). `player` : nom dans la copie locale (défaut « joueur »). Avec Steam, l'envoi part en arrière-plan (résultat dans les journaux). Rend meilleur score, amélioration, rang.",
            schema: object(
                json!({ "board": { "type": "string" }, "score": { "type": "integer" }, "player": { "type": "string" } }),
                &["board", "score"],
            ),
            permission: Run,
            hints: ToolHints::SET.online(),
        },
        ToolDef {
            name: "steam_leaderboard",
            description: "Classement `board` (copie locale), du meilleur au moins bon, `max` entrées (défaut 10). Sans `board` : liste des classements existants.",
            schema: object(
                json!({ "board": { "type": "string" }, "max": { "type": "integer", "minimum": 1 } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ.online(),
        },
        ToolDef {
            name: "steam_friends",
            description: "Amis Steam : pseudo, identifiant, état (online, away…), joue à ce jeu ou non. Liste vide en mode local (sans Steam), avec la raison.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ.online(),
        },
    ]
}

/// Appelle un outil de ce module (`None` : outil d'un autre module).
pub fn call(
    world: &mut World,
    assets: &Path,
    tool: &str,
    args: &Map<String, Value>,
) -> Option<Out> {
    Some(match tool {
        "platform_info" => info(world),
        "deck_check" => deck_check(assets, args),
        "steam_set_presence" => set_presence(world, args),
        "steam_set_stat" => set_stat(world, args),
        "steam_submit_score" => submit_score(world, args),
        "steam_leaderboard" => leaderboard(world, args),
        "steam_friends" => friends(world),
        _ => return None,
    })
}

fn reply(value: &Value, summary: String) -> Out {
    Ok((
        vec![ToolContent::Text(
            serde_json::to_string_pretty(value).unwrap_or_default(),
        )],
        summary,
    ))
}

fn arg<'a>(args: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("argument « {name} » manquant (texte attendu)"))
}

fn int(args: &Map<String, Value>, name: &str) -> Result<Option<i32>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("argument « {name} » : entier 32 bits attendu")),
    }
}

/// Plateforme du monde ; créée en mode local (jeu « editeur ») si absente.
fn platform(world: &mut World) -> bevy_ecs::world::Mut<'_, Platform> {
    if !world.contains_resource::<Platform>() {
        let (platform, _) = Platform::init(&PlatformConfig {
            game: "editeur".to_owned(),
            steam_app_id: None,
            require_steam: false,
            local_dir: None,
        });
        world.insert_resource(platform);
    }
    world.resource_mut::<Platform>()
}

fn info(world: &mut World) -> Out {
    let p = platform(world);
    let device = p.device().clone();
    let profile = p.profile();
    let value = json!({
        "device": device,
        "profile": profile,
        "steam_deck_profile": DeviceProfile::steam_deck(),
        "steam": { "active": p.is_steam(), "status": p.status(), "overlay": p.overlay_enabled() },
        "build_platforms": DistPlatform::ALL.map(DistPlatform::name),
        "local_dir": p.local_dir().display().to_string(),
    });
    let summary = format!(
        "{} {} — profil {} ; {}",
        device.os.name(),
        if device.steam_deck {
            "(Steam Deck)"
        } else {
            ""
        },
        profile.name,
        p.status()
    );
    reply(&value, summary)
}

fn deck_check(assets: &Path, args: &Map<String, Value>) -> Out {
    let rel = args
        .get("input")
        .and_then(Value::as_str)
        .unwrap_or("input.toml");
    let safe = !rel.is_empty()
        && Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if !safe {
        return Err(format!(
            "input « {rel} » refusé : chemin relatif aux assets, sans « .. »"
        ));
    }
    let path = assets.join(rel);
    if !path.is_file() {
        return Err(format!(
            "« {rel} » introuvable dans « {} » (fichier d'actions, ex. pong/input.toml)",
            assets.display()
        ));
    }
    let map = InputMap::load(&path).map_err(|e| e.to_string())?;
    let mut missing = Vec::new();
    let mut ok_actions = Vec::new();
    for action in map.actions() {
        let bindings = map.bindings(action);
        let pad = bindings.iter().any(Binding::is_gamepad);
        if pad {
            ok_actions.push(action.to_owned());
        } else {
            missing.push(json!({
                "action": action,
                "bindings": bindings.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "hint": format!("ajouter une liaison manette, ex. set_input_action {action} avec \"Pad:South\""),
            }));
        }
    }
    let has_menu = ok_actions.iter().any(|a| a.starts_with("ui_"));
    let mut warnings = Vec::new();
    if !has_menu {
        warnings.push(
            "aucune action de menu ui_* jouable à la manette : les menus doivent se \
             parcourir sans souris ni clavier"
                .to_owned(),
        );
    }
    let ok = missing.is_empty() && has_menu;
    let value = json!({
        "ok": ok,
        "input": rel,
        "actions_with_gamepad": ok_actions,
        "actions_without_gamepad": missing,
        "warnings": warnings,
        "profile": DeviceProfile::steam_deck(),
        "manual_checks": [
            "textes lisibles à 1280×800 (client --deck, puis screenshot)",
            "aucune saisie de texte sans clavier virtuel (Steam + X)",
            "icônes de boutons manette dans les menus",
        ],
    });
    let summary = if ok {
        format!(
            "Deck : {} actions, toutes jouables à la manette",
            value["actions_with_gamepad"].as_array().map_or(0, Vec::len)
        )
    } else {
        format!(
            "Deck : {} action(s) sans manette{}",
            value["actions_without_gamepad"]
                .as_array()
                .map_or(0, Vec::len),
            if has_menu { "" } else { ", pas de menu ui_*" }
        )
    };
    reply(&value, summary)
}

fn set_presence(world: &mut World, args: &Map<String, Value>) -> Out {
    let key = arg(args, "key")?;
    let value = args.get("value").and_then(Value::as_str);
    let mut p = platform(world);
    p.set_rich_presence(key, value).map_err(|e| e.to_string())?;
    let summary = match value {
        Some(v) => format!("présence « {key} » = « {v} »"),
        None => format!("présence « {key} » retirée"),
    };
    reply(
        &json!({ "presence": p.rich_presence(), "steam": p.is_steam() }),
        summary,
    )
}

fn set_stat(world: &mut World, args: &Map<String, Value>) -> Out {
    let name = arg(args, "name")?;
    let value = int(args, "value")?;
    let add = int(args, "add")?;
    let mut p = platform(world);
    let now = match (value, add) {
        (Some(v), None) => {
            p.set_stat(name, v).map_err(|e| e.to_string())?;
            v
        }
        (None, Some(d)) => p.add_stat(name, d).map_err(|e| e.to_string())?,
        _ => {
            return Err("donner soit « value » (fixer), soit « add » (augmenter)".to_owned());
        }
    };
    reply(
        &json!({ "name": name, "value": now, "stats": p.stats(), "steam": p.is_steam() }),
        format!("statistique « {name} » = {now}"),
    )
}

fn submit_score(world: &mut World, args: &Map<String, Value>) -> Out {
    let board = arg(args, "board")?;
    let score = int(args, "score")?.ok_or("argument « score » manquant (entier)")?;
    let player = args
        .get("player")
        .and_then(Value::as_str)
        .unwrap_or("joueur");
    let mut p = platform(world);
    let result = p
        .submit_score(board, player, score)
        .map_err(|e| e.to_string())?;
    let summary = format!(
        "classement « {board} » : {score} → meilleur {} (rang {}{})",
        result.best,
        result.rank,
        if result.improved { ", record" } else { "" }
    );
    reply(
        &json!({ "result": result, "top": p.leaderboard(board, 10), "steam": p.is_steam() }),
        summary,
    )
}

fn leaderboard(world: &mut World, args: &Map<String, Value>) -> Out {
    let max = args
        .get("max")
        .and_then(Value::as_u64)
        .map_or(10, |m| usize::try_from(m).unwrap_or(usize::MAX));
    let p = platform(world);
    match args.get("board").and_then(Value::as_str) {
        Some(board) => {
            let entries = p.leaderboard(board, max);
            if entries.is_empty() {
                return Err(format!(
                    "classement « {board} » vide ou inconnu ; classements : {}",
                    list_or_none(&p.leaderboards())
                ));
            }
            let summary = format!("classement « {board} » : {} entrées", entries.len());
            reply(&json!({ "board": board, "entries": entries }), summary)
        }
        None => {
            let boards = p.leaderboards();
            let summary = format!("classements : {}", list_or_none(&boards));
            reply(&json!({ "boards": boards }), summary)
        }
    }
}

fn list_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "aucun (steam_submit_score en crée un)".to_owned()
    } else {
        items.join(", ")
    }
}

fn friends(world: &mut World) -> Out {
    let p = platform(world);
    let friends = p.friends();
    let summary = if p.is_steam() {
        format!("{} ami(s) Steam", friends.len())
    } else {
        format!("aucun ami : {}", p.status())
    };
    reply(
        &json!({ "friends": friends, "steam": p.is_steam(), "status": p.status() }),
        summary,
    )
}
