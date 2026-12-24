//! Phase 47 : outils MCP « un jeu en une conversation » (`se_gamegen`).
//!
//! Les jeux sont créés dans `<racine du projet>/games/<nom>/` (racine = dossier parent des
//! assets). Les données JSON de `data/` sont la source de vérité : chaque outil les relit,
//! les modifie, réécrit le projet et régénère le script serveur `coeur.luau`.
//! Tout est local et déterministe (graine) : aucun service payant.

use std::path::{Path, PathBuf};

use se_gamegen::{
    GameProject, GameSpec, GameTemplate, PLAYER_SPRITE, ROLES, Setting, load_project, safe_slug,
    write_project,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Dossier des jeux générés, relatif à la racine du projet.
pub const GAMES_DIR: &str = "games";

/// Définitions des outils.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let game = json!({ "type": "string", "description": "Nom technique du jeu (dossier games/<nom>), donné par create_game ou list_games" });
    let seed = json!({ "type": "integer", "minimum": 0, "description": "Graine : même graine = même résultat" });
    let confirm =
        json!({ "type": "boolean", "description": "true pour remplacer des fichiers existants" });
    vec![
        ToolDef {
            name: "list_game_templates",
            description: "Modèles de projets (MMO, survie, RP, life, ferme), décors et métiers connus, à utiliser avec create_game. Pour un jeu de voiture (course, dérapage, poursuite) : race_create.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "create_game",
            description: "Une phrase → un jeu multijoueur complet dans games/<nom>/ : .seproj, niveau, PNJ employeurs, quêtes, économie équilibrée, serveur .seserver et script serveur Luau. Ex. « un serveur RP sur la côte avec policier, médecin et pêcheur ». Renvoie le résumé et la commande pour lancer le serveur. Pour un jeu de voiture : race_create.",
            schema: object(
                json!({ "description": { "type": "string", "description": "Le jeu en une phrase (genre, lieu, métiers, nombre de joueurs)" }, "template": { "type": "string", "description": "Force le modèle : mmo, survie, rp, life, ferme" }, "seed": seed, "confirm": confirm }),
                &["description"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "list_games",
            description: "Jeux générés dans games/ : nom, titre, modèle, nombre de PNJ et de quêtes.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "get_game",
            description: "Détail d'un jeu généré : lieux, PNJ (métier, position, dialogue), quêtes et étapes, économie, problèmes de cohérence.",
            schema: object(json!({ "game": game }), &["game"]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "generate_level",
            description: "Régénère le niveau d'un jeu (routes, bâtiments, décor) avec un autre décor ou une autre graine ; les PNJ sont replacés devant leur bâtiment. Remplace la scène : confirm requis.",
            schema: object(
                json!({ "game": game, "setting": { "type": "string", "description": "ville, cote, foret ou desert" }, "seed": seed, "zones": { "type": "array", "items": { "type": "string" }, "description": "Lieux en plus (ex. [\"port\", \"garage\"])" }, "confirm": confirm }),
                &["game"],
            ),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "create_npc",
            description: "Ajoute un PNJ décrit en une phrase (« Malik le pêcheur », « un médecin à l'hôpital ») : métier proposé, dialogue, placé devant son lieu, salaire ajouté à l'économie, script serveur régénéré.",
            schema: object(
                json!({ "game": game, "description": { "type": "string" } }),
                &["game", "description"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "create_quest",
            description: "Ajoute une quête décrite en une phrase (« parler au pêcheur puis aller au marché ») : étapes déduites des PNJ et lieux cités, vérifiées, récompense équilibrée, script serveur régénéré.",
            schema: object(
                json!({ "game": game, "description": { "type": "string" }, "giver": { "type": "string", "description": "Id du PNJ qui donne la quête (ex. pnj_policier) ; défaut : le guide" } }),
                &["game", "description"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "balance_game",
            description: "Équilibre l'économie d'un jeu : salaires, argent de départ, prix, récompenses des quêtes ; réglages optionnels (intervalle de paie, minutes par heure de jeu). Renvoie les changements et les avertissements.",
            schema: object(
                json!({ "game": game, "pay_interval_secs": { "type": "integer", "minimum": 1 }, "game_hour_secs": { "type": "integer", "minimum": 1 }, "quest_reward_per_step": { "type": "integer", "minimum": 1 } }),
                &["game"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
    ]
}

fn games_root(assets: &Path) -> PathBuf {
    assets
        .parent()
        .map_or_else(|| PathBuf::from(GAMES_DIR), |p| p.join(GAMES_DIR))
}

fn game_names(assets: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(games_root(assets))
        .map(|d| {
            d.flatten()
                .filter(|e| e.path().join("data/spec.json").exists())
                .filter_map(|e| e.file_name().to_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn game_dir(assets: &Path, args: &Map<String, Value>) -> Result<PathBuf, String> {
    let name = arg_str(args, "game")?;
    let names = game_names(assets);
    if safe_slug(name) != name || !names.iter().any(|n| n == name) {
        let list = if names.is_empty() {
            "aucun (créez-en un avec create_game)".to_owned()
        } else {
            names.join(", ")
        };
        return Err(format!(
            "jeu « {name} » introuvable ; jeux existants : {list}"
        ));
    }
    Ok(games_root(assets).join(name))
}

/// Dossier où prendre les images de base du jeu : les assets du projet, sinon ceux du moteur.
fn engine_assets(assets: &Path) -> Option<PathBuf> {
    [assets.to_path_buf(), se_starter::engine_assets()]
        .into_iter()
        .find(|dir| {
            ["test/box_16.png", "test/circle_32.png", PLAYER_SPRITE]
                .iter()
                .all(|r| dir.join(r).exists())
        })
}

fn summary(project: &GameProject, dir: &Path) -> Value {
    json!({
        "game": project.spec.name,
        "title": project.spec.title,
        "template": project.spec.template.as_str(),
        "setting": project.spec.setting.as_str(),
        "slots": project.spec.slots,
        "dir": dir.display().to_string(),
        "zones": project.level.zones.iter().map(|z| &z.name).collect::<Vec<_>>(),
        "npcs": project.npcs.iter().map(|n| json!({ "id": n.id, "name": n.name, "role": n.role, "zone": n.zone, "position": n.position, "job_offer": n.job_offer })).collect::<Vec<_>>(),
        "quests": project.quests.iter().map(|q| json!({ "id": q.id, "title": q.title, "giver": q.giver, "steps": q.steps, "reward": q.reward })).collect::<Vec<_>>(),
        "economy": project.economy,
        "issues": project.issues(),
        "run": format!(
            "cargo run -p server -- --headless --config {} --resources {}",
            dir.join("assets/server.seserver").display(),
            dir.join("resources").display()
        ),
    })
}

fn save(assets: &Path, project: &GameProject, dir: &Path, note: &str) -> Out {
    let issues = project.issues();
    if !issues.is_empty() {
        return Err(format!(
            "jeu incohérent, rien n'est écrit : {}",
            issues.join(" ; ")
        ));
    }
    let written =
        write_project(project, dir, engine_assets(assets).as_deref()).map_err(|e| e.to_string())?;
    let mut value = summary(project, dir);
    value["files"] = json!(written.files.len());
    value["balance"] = json!(project.balance);
    Ok((
        vec![json_text(&value)],
        format!(
            "{note} ; relancez la ressource avec restart_resource « {} » si le serveur tourne",
            project.spec.name
        ),
    ))
}

/// Exécute un outil de ce module, `None` si l'outil n'en fait pas partie.
pub fn call(assets: &Path, tool: &str, args: &Map<String, Value>) -> Option<Out> {
    let out = match tool {
        "list_game_templates" => Ok((
            vec![json_text(&json!({
                "templates": GameTemplate::ALL.iter().map(|t| json!({ "name": t.as_str(), "summary": t.summary(), "default_roles": t.default_roles() })).collect::<Vec<_>>(),
                "settings": Setting::ALL.map(Setting::as_str),
                "roles": ROLES.iter().map(|r| json!({ "role": r.0, "zone": r.2, "wage": r.3 })).collect::<Vec<_>>(),
            }))],
            format!(
                "{} modèles, {} métiers",
                GameTemplate::ALL.len(),
                ROLES.len()
            ),
        )),
        "create_game" => (|| {
            let description = arg_str(args, "description")?;
            let seed = args.get("seed").and_then(Value::as_u64).unwrap_or(0);
            let mut spec = GameSpec::from_description(description, seed)?;
            if let Some(t) = args.get("template").and_then(Value::as_str) {
                spec = spec.with_template(GameTemplate::parse(t)?);
            }
            let dir = games_root(assets).join(&spec.name);
            if dir.exists() && !confirmed(args) {
                return Err(format!(
                    "confirmation requise : le jeu « {} » existe déjà dans {} ; rappelez avec \"confirm\": true pour le remplacer",
                    spec.name,
                    dir.display()
                ));
            }
            let project = GameProject::from_spec(spec);
            let note = format!(
                "jeu « {} » créé ({}, {} PNJ, {} quêtes)",
                project.spec.title,
                project.spec.template.as_str(),
                project.npcs.len(),
                project.quests.len()
            );
            save(assets, &project, &dir, &note)
        })(),
        "list_games" => {
            let root = games_root(assets);
            let games: Vec<Value> = game_names(assets)
                .iter()
                .filter_map(|n| load_project(&root.join(n)).ok())
                .map(|p| json!({ "game": p.spec.name, "title": p.spec.title, "template": p.spec.template.as_str(), "npcs": p.npcs.len(), "quests": p.quests.len() }))
                .collect();
            let n = games.len();
            Ok((
                vec![json_text(&json!({ "games": games }))],
                format!("{n} jeu(x) dans {}", root.display()),
            ))
        }
        "get_game" => (|| {
            let dir = game_dir(assets, args)?;
            let project = load_project(&dir).map_err(|e| e.to_string())?;
            let note = format!("jeu « {} »", project.spec.title);
            Ok((vec![json_text(&summary(&project, &dir))], note))
        })(),
        "generate_level" => (|| {
            let dir = game_dir(assets, args)?;
            if !confirmed(args) {
                return Err("confirmation requise : generate_level remplace la scène du jeu ; rappelez avec \"confirm\": true".to_owned());
            }
            let mut project = load_project(&dir).map_err(|e| e.to_string())?;
            let setting = args
                .get("setting")
                .and_then(Value::as_str)
                .map(Setting::parse)
                .transpose()?;
            let seed = args
                .get("seed")
                .and_then(Value::as_u64)
                .unwrap_or(project.spec.seed.wrapping_add(1));
            let zones: Vec<String> = args
                .get("zones")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            project.regenerate_level(setting, seed, &zones);
            let note = format!(
                "niveau régénéré ({}, graine {seed}, {} lieux)",
                project.spec.setting.as_str(),
                project.level.zones.len()
            );
            save(assets, &project, &dir, &note)
        })(),
        "create_npc" => (|| {
            let dir = game_dir(assets, args)?;
            let description = arg_str(args, "description")?;
            if description.trim().is_empty() {
                return Err("description vide : ex. « Malik le pêcheur »".to_owned());
            }
            let mut project = load_project(&dir).map_err(|e| e.to_string())?;
            let npc = project.add_npc(description);
            let note = format!("PNJ « {} » ({}, {}) ajouté", npc.id, npc.name, npc.role);
            save(assets, &project, &dir, &note)
        })(),
        "create_quest" => (|| {
            let dir = game_dir(assets, args)?;
            let description = arg_str(args, "description")?;
            let mut project = load_project(&dir).map_err(|e| e.to_string())?;
            let giver = args.get("giver").and_then(Value::as_str);
            let quest = project.add_quest(description, giver)?;
            let note = format!(
                "quête « {} » ajoutée ({} étapes, récompense {})",
                quest.id,
                quest.steps.len(),
                quest.reward
            );
            save(assets, &project, &dir, &note)
        })(),
        "balance_game" => (|| {
            let dir = game_dir(assets, args)?;
            let mut project = load_project(&dir).map_err(|e| e.to_string())?;
            let get = |k: &str| {
                args.get(k)
                    .and_then(Value::as_u64)
                    .filter(|v| *v >= 1)
                    .map(|v| u32::try_from(v).unwrap_or(u32::MAX))
            };
            if let Some(v) = get("pay_interval_secs") {
                project.economy.pay_interval_secs = v;
            }
            if let Some(v) = get("game_hour_secs") {
                project.economy.game_hour_secs = v;
            }
            if let Some(v) = get("quest_reward_per_step") {
                project.economy.quest_reward_per_step = v;
            }
            let report = project.rebalance();
            let note = format!(
                "économie équilibrée : {} changement(s), {} avertissement(s)",
                report.changes.len(),
                report.warnings.len()
            );
            save(assets, &project, &dir, &note)
        })(),
        _ => return None,
    };
    Some(out)
}
