//! Phase 164 : outils pour les créateurs. Réglage de la section `[creator]`, serveur d'essai
//! sur ce PC, tableau de bord, fiches de plantage, et parties enregistrées du jeu en cours.
//!
//! Rien ne part vers un serveur en ligne sans que le créateur en ait donné l'adresse, ni sans
//! l'accord de chaque joueur.

use std::path::{Path, PathBuf};

use se_build::ProjectFile;
use se_core::SceneFile;
use se_creator::studio::{LOCAL_PORT, Studio};
use se_creator::{CreatorApi, CreatorConfig};
use se_ecs::prelude::Resource;
use se_ecs::world::World;
use se_script_api::creator::{PlayerData, resume, write_save};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, confirmed};
use crate::mods::{find_project, write_section};
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Outils de ce module (groupe « créateur » du catalogue).
pub const TOOLS: &[&str] = &[
    "creator_setup",
    "creator_dashboard",
    "creator_crashes",
    "creator_crash",
    "creator_crash_fixed",
    "save_list",
    "save_write",
    "save_load",
    "save_delete",
];

/// Accès du créateur, gardé dans le monde.
#[derive(Resource)]
pub struct CreatorStudio(pub Studio);

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Définitions des outils.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes};
    let project = json!({ "type": "string", "description": "Fichier .seproj relatif à la racine (facultatif s'il n'y en a qu'un)" });
    let slot = json!({ "type": "string", "description": "minuscules, chiffres, « - » et « _ », ex. partie-1" });
    vec![
        ToolDef {
            name: "creator_setup",
            description: "Relie le jeu à son créateur (section [creator] du .seproj) : plantages réunis en fiches, tableau de bord, sauvegardes en ligne sans Steam. `local`: true démarre un serveur d'essai sur ce PC, joignable de lui seul : le plus simple pour commencer. Sinon `url` (https) du serveur `se_creator` du créateur et `token` donné par « se_creator --add <jeu> » (gardé hors du projet). `cloud_saves` propose les parties en ligne au joueur. `off`: true retire tout. Chaque joueur doit accepter dans le jeu : sans accord, rien ne part.",
            schema: object(
                json!({
                    "project": project,
                    "local": { "type": "boolean" },
                    "port": { "type": "integer", "minimum": 0, "maximum": 65535, "description": "port du serveur d'essai (défaut 7950, 0 = libre)" },
                    "url": { "type": "string" },
                    "token": { "type": "string" },
                    "game": { "type": "string", "description": "nom du jeu sur le serveur (défaut : nom de l'exécutable)" },
                    "cloud_saves": { "type": "boolean", "description": "défaut true" },
                    "off": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE.online(),
        },
        ToolDef {
            name: "creator_dashboard",
            description: "Tableau de bord des joueurs qui ont accepté : joueurs, parties, durée médiane, niveaux du plus abandonné au moins abandonné (`worst_level` : celui où le plus de joueurs arrêtent), images par seconde par machine, activité par jour, versions. Un niveau est abandonné quand un joueur s'y arrête sans revenir pendant `inactive_days` jours.",
            schema: object(
                json!({
                    "project": project,
                    "days": { "type": "integer", "minimum": 1, "maximum": 365, "description": "défaut 30" },
                    "inactive_days": { "type": "integer", "minimum": 0, "maximum": 365, "description": "défaut 7" }
                }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ.online(),
        },
        ToolDef {
            name: "creator_crashes",
            description: "Fiches de plantage reçues des joueurs, la plus fréquente d'abord : les rapports identiques sont réunis, avec le fichier et la ligne en cause, le nombre de plantages et de joueurs, les versions et les systèmes. `all`: true montre aussi les fiches corrigées.",
            schema: object(
                json!({ "project": project, "all": { "type": "boolean" } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ.online(),
        },
        ToolDef {
            name: "creator_crash",
            description: "Une fiche de plantage complète, avec sa pile d'appels. `id` : celui de creator_crashes.",
            schema: object(
                json!({ "project": project, "id": { "type": "string" } }),
                &["id"],
            ),
            permission: Read,
            hints: ToolHints::READ.online(),
        },
        ToolDef {
            name: "creator_crash_fixed",
            description: "Marque une fiche de plantage corrigée (`fixed`: false pour revenir en arrière). Elle se rouvre d'elle-même si le plantage arrive dans une version plus récente.",
            schema: object(
                json!({ "project": project, "id": { "type": "string" }, "fixed": { "type": "boolean", "description": "défaut true" } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET.online(),
        },
        ToolDef {
            name: "save_list",
            description: "Parties enregistrées sur ce PC pour le jeu ouvert : emplacement, titre, date, temps de jeu.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "save_write",
            description: "Enregistre la partie en cours (scène, état des scripts, `data`) dans `slot`, comme save.write en Luau. Écraser une partie demande confirm: true.",
            schema: object(
                json!({ "slot": slot, "title": { "type": "string" }, "data": {}, "confirm": { "type": "boolean" } }),
                &["slot"],
            ),
            permission: Run,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "save_load",
            description: "Reprend une partie enregistrée : toute la scène est remplacée (annulable par undo) et les scripts abonnés reçoivent le message « save_loaded ».",
            schema: object(json!({ "slot": slot }), &["slot"]),
            permission: Run,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "save_delete",
            description: "Efface une partie de ce PC. Demande confirm: true.",
            schema: object(
                json!({ "slot": slot, "confirm": { "type": "boolean" } }),
                &["slot"],
            ),
            permission: Run,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

pub(crate) fn reply(value: &Value, summary: String) -> Out {
    Ok((
        vec![ToolContent::Text(
            serde_json::to_string_pretty(value).unwrap_or_default(),
        )],
        summary,
    ))
}

/// Projet `project` des arguments, ou le seul du dossier.
pub(crate) fn project_of(
    assets: &Path,
    args: &Map<String, Value>,
) -> Result<(PathBuf, ProjectFile), String> {
    let root = assets.parent().unwrap_or(Path::new("."));
    let path = find_project(root, args)?;
    let project = ProjectFile::load(&path).map_err(|e| e.to_string())?;
    Ok((path, project))
}

fn studio(world: &mut World) -> se_ecs::world::Mut<'_, CreatorStudio> {
    world.get_resource_or_insert_with(|| {
        CreatorStudio(Studio::new(&se_platform::paths::user_data_dir("createur")))
    })
}

/// Accès du créateur au serveur du projet ouvert (éditeur et outils MCP).
///
/// # Errors
/// Projet introuvable, section `[creator]` absente ou jeton inconnu.
pub fn creator_api(world: &mut World, assets: &Path) -> Result<CreatorApi, String> {
    let (_, project) = project_of(assets, &Map::new())?;
    studio(world)
        .0
        .api(&project.creator)
        .map_err(|e| e.to_string())
}

/// Démarre le serveur d'essai de ce PC et y relie le projet ouvert (bouton de l'éditeur).
///
/// # Errors
/// Projet introuvable ou port déjà pris.
pub fn creator_local(world: &mut World, assets: &Path) -> Result<String, String> {
    let args = json!({ "local": true });
    let config = setup(world, assets, args.as_object().unwrap_or(&Map::new()))?;
    Ok(config.url)
}

/// Donne un dossier de parties au monde s'il n'en a pas : celui de l'éditeur est à part de
/// celui du joueur.
pub fn prepare_saves(world: &mut World, assets: &Path) {
    let mut player = world.get_resource_or_insert_with(PlayerData::default);
    if player.saves().is_err() {
        let name = project_of(assets, &Map::new())
            .map_or_else(|_| "essai".to_owned(), |(_, p)| p.executable_name());
        let dir = se_platform::paths::user_data_dir(&format!("{name}-editeur"));
        player.set_dir(dir.join("saves"));
    }
}

fn setup(
    world: &mut World,
    assets: &Path,
    args: &Map<String, Value>,
) -> Result<CreatorConfig, String> {
    let (path, project) = project_of(assets, args)?;
    let flag = |name: &str| args.get(name).and_then(Value::as_bool);
    let text = |name: &str| args.get(name).and_then(Value::as_str);
    let mut config = project.creator.clone();
    if flag("off") == Some(true) {
        config = CreatorConfig::default();
    } else {
        if let Some(game) = text("game") {
            game.clone_into(&mut config.game);
        } else if config.game.is_empty() {
            config.game = game_name(&project.executable_name());
        }
        se_creator::check_game(&config.game).map_err(|e| e.to_string())?;
        if flag("local") == Some(true) {
            let port = args
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .unwrap_or(LOCAL_PORT);
            config.url = studio(world)
                .0
                .start_local(&config.game, port)
                .map_err(|e| e.to_string())?;
        } else if let Some(url) = text("url") {
            config.url = se_creator::check_url(url).map_err(|e| e.to_string())?;
        } else if config.url.is_empty() {
            return Err(
                "donner `local`: true (serveur d'essai sur ce PC) ou `url` et `token`".to_owned(),
            );
        }
        if let Some(token) = text("token") {
            studio(world)
                .0
                .keep_token(&config.url, &config.game, token)
                .map_err(|e| e.to_string())?;
        }
        config.cloud_saves =
            flag("cloud_saves").unwrap_or(config.cloud_saves || project.creator.is_empty());
    }
    let body = if config.is_empty() {
        None
    } else {
        Some(toml::to_string_pretty(&config).map_err(|e| e.to_string())?)
    };
    write_section(&path, "creator", body.as_deref())?;
    Ok(config)
}

/// Nom de jeu accepté par le serveur, d'après celui de l'exécutable.
fn game_name(executable: &str) -> String {
    let name: String = executable
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if name.is_empty() {
        "jeu".to_owned()
    } else {
        name
    }
}

fn dashboard_summary(board: &Value) -> String {
    let players = &board["players"];
    let worst = board["worst_level"].as_str().and_then(|name| {
        let level = board["levels"]
            .as_array()?
            .iter()
            .find(|l| l["name"] == name)?;
        Some(format!(
            "niveau le plus abandonné : « {name} » ({} joueur(s) sur {})",
            level["abandoned"], level["players"]
        ))
    });
    format!(
        "{players} joueur(s), {} partie(s) ; {}",
        board["sessions"],
        worst.unwrap_or_else(|| "aucun niveau abandonné".to_owned())
    )
}

impl ToolContext<'_> {
    /// Outils pour les créateurs ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_creator(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if tool.starts_with("save_") && TOOLS.contains(&tool) {
            prepare_saves(&mut self.engine.world, self.assets_root);
        }
        Some(match tool {
            "creator_setup" => self.creator_setup(args),
            "creator_dashboard" => self.creator_dashboard(args),
            "creator_crashes" => self.creator_crashes(args),
            "creator_crash" => self.with_creator(args, |api| {
                let card = api.crash(arg_str(args, "id")?).map_err(|e| e.to_string())?;
                let summary = format!("{} : {}", card["line"], card["message"]);
                reply(&card, summary)
            }),
            "creator_crash_fixed" => self.with_creator(args, |api| {
                let fixed = args.get("fixed").and_then(Value::as_bool).unwrap_or(true);
                let id = arg_str(args, "id")?;
                let card = api.set_fixed(id, fixed).map_err(|e| e.to_string())?;
                let state = if fixed { "corrigée" } else { "à corriger" };
                reply(&card, format!("fiche {id} {state}"))
            }),
            "save_list" => self.save_list(),
            "save_write" => self.save_write(args),
            "save_load" => self.save_load(client, args),
            "save_delete" => self.save_delete(args),
            _ => return None,
        })
    }

    fn with_creator(
        &mut self,
        args: &Map<String, Value>,
        f: impl FnOnce(&CreatorApi) -> Out,
    ) -> Out {
        let (_, project) = project_of(self.assets_root, args)?;
        let api = studio(&mut self.engine.world)
            .0
            .api(&project.creator)
            .map_err(|e| e.to_string())?;
        f(&api)
    }

    fn creator_setup(&mut self, args: &Map<String, Value>) -> Out {
        let config = setup(&mut self.engine.world, self.assets_root, args)?;
        let summary = if config.url.is_empty() {
            "le jeu n'envoie plus rien".to_owned()
        } else {
            format!("jeu « {} » relié à {}", config.game, config.url)
        };
        let next = "au premier lancement, le jeu demande l'accord du joueur (écran creator.consent) ; \
                    actions de bouton : « privacy » rouvre la question, « saves » ouvre les parties";
        reply(&json!({ "creator": config, "next": next }), summary)
    }

    fn creator_dashboard(&mut self, args: &Map<String, Value>) -> Out {
        let days = |name: &str, default: u32| {
            args.get(name)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(default)
        };
        self.with_creator(args, |api| {
            let board = api
                .dashboard(days("days", 30), days("inactive_days", 7))
                .map_err(|e| e.to_string())?;
            let summary = dashboard_summary(&board);
            reply(&board, summary)
        })
    }

    fn creator_crashes(&mut self, args: &Map<String, Value>) -> Out {
        let all = args.get("all").and_then(Value::as_bool) == Some(true);
        self.with_creator(args, |api| {
            let mut list = api.crashes().map_err(|e| e.to_string())?;
            let mut count = 0;
            if let Some(cards) = list["crashes"].as_array_mut() {
                cards.retain(|c| all || c["fixed"] != true);
                count = cards.len();
            }
            reply(&list, format!("{count} fiche(s) de plantage"))
        })
    }

    fn saves(&mut self) -> Result<se_creator::SaveStore, String> {
        self.engine
            .world
            .get_resource_or_insert_with(PlayerData::default)
            .saves()
    }

    fn save_list(&mut self) -> Out {
        let list: Vec<Value> = self
            .saves()?
            .list()
            .into_iter()
            .map(|(slot, meta)| json!({ "slot": slot, "meta": meta }))
            .collect();
        let summary = format!("{} partie(s)", list.len());
        reply(&json!({ "saves": list }), summary)
    }

    fn save_write(&mut self, args: &Map<String, Value>) -> Out {
        let slot = arg_str(args, "slot")?;
        let exists = self.saves()?.list().iter().any(|(name, _)| name == slot);
        if exists && !confirmed(args) {
            return Err(format!(
                "confirmation requise : la partie « {slot} » existe déjà. Rappelez save_write avec \"confirm\": true pour l'écraser"
            ));
        }
        let title = args
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let data = args.get("data").cloned().unwrap_or_default();
        let engine = &mut *self.engine;
        let meta = write_save(&mut engine.world, &engine.registry, slot, title, data)?;
        reply(
            &json!({ "slot": slot, "meta": meta }),
            format!("partie « {slot} » enregistrée"),
        )
    }

    fn save_load(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let slot = arg_str(args, "slot")?;
        let file = self.saves()?.load(slot).map_err(|e| e.to_string())?;
        let origin = format!("partie « {slot} »");
        let scene = SceneFile::from_json(&file.world["scene"].to_string(), &origin)
            .map_err(|e| e.to_string())?;
        let count = self.replace_scene(client, "save_load", &origin, scene, true)?;
        resume(&mut self.engine.world, &file, &origin)?;
        reply(
            &json!({ "slot": slot, "meta": file.meta, "data": file.data, "entities": count }),
            format!("{origin} reprise : {}", se_command::count(count, "entité")),
        )
    }

    fn save_delete(&mut self, args: &Map<String, Value>) -> Out {
        let slot = arg_str(args, "slot")?;
        let saves = self.saves()?;
        saves.load(slot).map_err(|e| e.to_string())?;
        if !confirmed(args) {
            return Err(format!(
                "confirmation requise : rappelez save_delete avec \"confirm\": true pour effacer « {slot} »"
            ));
        }
        saves.delete(slot, None).map_err(|e| e.to_string())?;
        reply(
            &json!({ "deleted": slot }),
            format!("partie « {slot} » effacée"),
        )
    }
}
