//! Phase 42 : outils MCP propres à l'éditeur, pour que chaque action de l'éditeur ait son
//! outil (voir [`crate::actions`] et le test `tests/mcp_coverage.rs`).
//!
//! `stop` (restaure la scène d'avant Play), `select_entity`, `focus_view`, `clear_console` ;
//! phase 108 : projets (`create_project`, `open_project`…) et partie à plusieurs ; phase 109 :
//! tutoriel (`tutorial_start`…), scènes (`create_scene`, `set_start_scene`), `add_script` ;
//! phase 146 : parcours (`list_journeys`, `run_journey`).
//! Ils sont traités par [`EditorState`] avant les outils génériques de `se_mcp`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use se_command::{EntityId, entity_by_id};
use se_mcp::{McpRequest, Permission, ToolContent, ToolDef};
use serde_json::{Map, Value, json};

use crate::journey::{BUILTIN, Journey, Step};
use crate::state::{EditorState, PlayMode, Severity};

fn object(properties: Value) -> Value {
    json!({ "type": "object", "properties": properties, "required": [] })
}

/// Outils ajoutés par l'éditeur aux outils de `se_mcp`.
#[must_use]
pub fn editor_tool_defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "stop",
            description: "Arrête la simulation et restaure la scène d'avant Play/run (IDs compris), comme le bouton Stop de l'éditeur.",
            schema: object(json!({})),
            permission: Permission::Run,
        },
        ToolDef {
            name: "select_entity",
            description: "Sélectionne une entité dans l'éditeur (hiérarchie + inspecteur), pour montrer à l'utilisateur de quoi on parle. `id` absent ou null : désélectionne.",
            schema: object(json!({ "id": { "type": ["integer", "null"], "minimum": 1 } })),
            permission: Permission::Read,
        },
        ToolDef {
            name: "focus_view",
            description: "Cadre la vue de l'éditeur sur une entité (`id`, qui est aussi sélectionnée) ou sur toute la scène (sans `id`), comme Affichage > Cadrer la scène.",
            schema: object(json!({ "id": { "type": ["integer", "null"], "minimum": 1 } })),
            permission: Permission::Read,
        },
        ToolDef {
            name: "collab_host",
            description: "Héberge une session d'édition à plusieurs : d'autres éditeurs (humains ou IA) rejoignent cette scène et toutes les modifications sont partagées en direct. `port` (défaut 7979, 0 = libre), `lan` (true = réseau local, sinon 127.0.0.1), `name`. Renvoie l'adresse et le jeton à donner aux invités.",
            schema: object(json!({
                "port": { "type": "integer", "minimum": 0, "maximum": 65535 },
                "lan": { "type": "boolean" },
                "name": { "type": "string" }
            })),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "collab_join",
            description: "Rejoint la session d'édition à plusieurs de `address` (ex. 192.168.1.20:7979) avec son `token`. La scène de l'hôte remplace la scène ouverte. `kind` : \"human\" ou \"ai\" (affiché aux autres), `name`.",
            schema: json!({ "type": "object", "properties": {
                "address": { "type": "string" },
                "token": { "type": "string" },
                "name": { "type": "string" },
                "kind": { "type": "string", "enum": ["human", "ai"] }
            }, "required": ["address", "token"] }),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "collab_status",
            description: "État de la session d'édition à plusieurs : hôte ou invité, adresse, jeton (hôte), éditeurs présents (nom, humain/IA, entité sélectionnée, nombre de modifications).",
            schema: object(json!({})),
            permission: Permission::Read,
        },
        ToolDef {
            name: "collab_leave",
            description: "Quitte la session d'édition à plusieurs (l'hôte la ferme pour tous). La scène reste telle quelle.",
            schema: object(json!({})),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "restore_autosave",
            description: "Recharge la sauvegarde automatique de la scène ouverte (`<scène>.autosave`, écrite toutes les 2 min ou laissée par un plantage) à la place de la scène. La scène reste « non enregistrée » jusqu'à save_scene. Erreur si aucune sauvegarde automatique n'existe.",
            schema: object(json!({})),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "discard_autosave",
            description: "Supprime la sauvegarde automatique de la scène ouverte (`<scène>.autosave`). Ne touche pas à la scène elle-même.",
            schema: object(json!({})),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "list_project_templates",
            description: "Modèles de jeu disponibles pour create_project : `id`, titre, description, scène de départ, fichiers. Chacun est un petit jeu complet et jouable (2D, 3D, multijoueur).",
            schema: object(json!({})),
            permission: Permission::Read,
        },
        ToolDef {
            name: "create_project",
            description: "Crée un projet de jeu à partir d'un modèle et l'ouvre dans l'éditeur, comme « Créer le projet ». `name` : nom du jeu ; `template` : voir list_project_templates (défaut plateforme-2d) ; `folder` : dossier absolu qui contiendra le projet (défaut Documents/SimpleEngine). Refusé si la scène ouverte a des modifications non enregistrées, sauf `discard` = true. Ensuite : run pour jouer, explain_script pour comprendre un script, write_script pour le modifier.",
            schema: json!({ "type": "object", "properties": {
                "name": { "type": "string" },
                "template": { "type": "string", "enum": se_starter::TEMPLATES.map(|t| t.id) },
                "folder": { "type": "string" },
                "discard": { "type": "boolean" }
            }, "required": ["name"] }),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "list_projects",
            description: "Projet ouvert (nom, dossier, scène de départ, multijoueur ou non) et projets récents (nom, dossier).",
            schema: object(json!({})),
            permission: Permission::Read,
        },
        ToolDef {
            name: "open_project",
            description: "Ouvre un projet existant à la place du projet actuel. `path` : dossier du projet ou fichier .seproj (voir list_projects). Refusé si la scène ouverte a des modifications non enregistrées, sauf `discard` = true.",
            schema: json!({ "type": "object", "properties": {
                "path": { "type": "string" },
                "discard": { "type": "boolean" }
            }, "required": ["path"] }),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "list_examples",
            description: "Exemples livrés avec le moteur, à ouvrir avec open_example : `id`, nom, description.",
            schema: object(json!({})),
            permission: Permission::Read,
        },
        ToolDef {
            name: "open_example",
            description: "Copie un exemple du moteur dans `folder` (défaut Documents/SimpleEngine) et ouvre la copie. `id` : voir list_examples. Refusé si la scène ouverte a des modifications non enregistrées, sauf `discard` = true.",
            schema: json!({ "type": "object", "properties": {
                "id": { "type": "string" },
                "folder": { "type": "string" },
                "discard": { "type": "boolean" }
            }, "required": ["id"] }),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "create_scene",
            description: "Crée une scène vide `scenes/<name>.sescene` dans le projet et l'ouvre, comme Fichier > Nouvelle scène…. `start_scene` = true : le jeu démarre dessus. Refusé si la scène existe déjà, ou si la scène ouverte a des modifications non enregistrées, sauf `discard` = true.",
            schema: json!({ "type": "object", "properties": {
                "name": { "type": "string" },
                "start_scene": { "type": "boolean" },
                "discard": { "type": "boolean" }
            }, "required": ["name"] }),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "set_start_scene",
            description: "Choisit la scène sur laquelle le jeu démarre (ligne start_scene du .seproj). `scene` : chemin relatif aux assets, ex. scenes/niveau-2.sescene (défaut : la scène ouverte). Annulable.",
            schema: object(json!({ "scene": { "type": "string" } })),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "run_built_game",
            description: "Lance sur cet ordinateur le jeu produit par le dernier build_game réussi de la session. Suivre le build avec build_status.",
            schema: object(json!({})),
            permission: Permission::Run,
        },
        ToolDef {
            name: "add_script",
            description: "Crée un script de départ commenté (va-et-vient) et l'attache à l'entité `id`, comme « Ajouter un script » dans l'inspecteur. Renvoie son chemin dans scripts/, à modifier avec write_script.",
            schema: json!({ "type": "object", "properties": {
                "id": { "type": "integer", "minimum": 1 }
            }, "required": ["id"] }),
            permission: Permission::Scripts,
        },
        ToolDef {
            name: "tutorial_start",
            description: "Commence le tutoriel interactif de l'éditeur (premier objet, premier script, premier build) dans un nouveau projet. `folder` : dossier absolu qui contiendra le projet (défaut Documents/SimpleEngine) ; `resume` = true : reprend celui qui n'est pas terminé. Refusé si la scène ouverte a des modifications non enregistrées, sauf `discard` = true. Renvoie l'étape à faire ; les étapes avancent seules quand l'action est faite, à la souris ou par les outils.",
            schema: object(json!({
                "folder": { "type": "string" },
                "resume": { "type": "boolean" },
                "discard": { "type": "boolean" }
            })),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "tutorial_status",
            description: "Étape en cours du tutoriel : numéro, titre, consigne, projet ; ou s'il peut être repris.",
            schema: object(json!({})),
            permission: Permission::Read,
        },
        ToolDef {
            name: "tutorial_skip",
            description: "Passe l'étape en cours du tutoriel sans la faire.",
            schema: object(json!({})),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "tutorial_stop",
            description: "Quitte le tutoriel. L'avancement est gardé : tutorial_start avec `resume` = true pour reprendre.",
            schema: object(json!({})),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "play_multiplayer",
            description: "Essaie un jeu en ligne sur cet ordinateur : enregistre la scène, lance le serveur du projet (127.0.0.1 seulement) et ouvre `players` fenêtres de jeu (1 à 4, défaut 2). Les messages du serveur et des joueurs arrivent dans la console de l'éditeur. Le projet doit avoir une section [multiplayer] (modèle arene-multijoueur).",
            schema: object(json!({ "players": { "type": "integer", "minimum": 1, "maximum": 4 } })),
            permission: Permission::Run,
        },
        ToolDef {
            name: "stop_multiplayer",
            description: "Ferme les fenêtres de jeu et le serveur lancés par play_multiplayer.",
            schema: object(json!({})),
            permission: Permission::Run,
        },
        ToolDef {
            name: "read_console",
            description: "Dernières lignes de la console de l'éditeur (moteur, scripts, build, serveur et joueurs de play_multiplayer). `limit` : 1 à 200, défaut 50.",
            schema: object(json!({ "limit": { "type": "integer", "minimum": 1, "maximum": 200 } })),
            permission: Permission::Read,
        },
        ToolDef {
            name: "list_journeys",
            description: "Liste les parcours d'éditeur fournis (créer, annuler, jouer, sauver, builder…) : `id`, `description`, nombre d'étapes. run_journey les rejoue.",
            schema: object(json!({})),
            permission: Permission::Read,
        },
        ToolDef {
            name: "run_journey",
            description: "Rejoue un parcours dans un éditeur invisible, avec une souris et un clavier simulés, sur un projet temporaire : le projet ouvert n'est pas touché. `id` d'un parcours fourni (list_journeys), ou `steps` pour en essayer un nouveau, avec `project` (modèle : plateforme-2d, collecte-3d… ; absent : écran d'accueil) et `empty_scene`. Étapes : {\"click\": cible}, {\"double_click\": …}, {\"right_click\": …}, {\"drag\": {\"from\", \"to\"}}, {\"scroll\": {\"at\", \"by\"}}, {\"type\": texte}, {\"fill\": {\"field\", \"text\"}}, {\"key\": \"Ctrl+S\"}, {\"hold\": \"Maj\"}, {\"wait\": images}, {\"expect\": {\"entity\", \"no_entity\", \"entities\", \"component\", \"path\", \"value\", \"within\", \"selected\", \"mode\", \"unsaved\", \"console\", \"widget\", \"no_widget\", \"file\", \"seconds\"}}. Cible : libellé visible, {\"entity\": nom}, {\"world\": [x, y]} ou {\"field\": libellé}. Renvoie ok, étapes réussies, première erreur, et l'image finale (`screenshot` false pour s'en passer).",
            schema: object(json!({
                "id": { "type": "string" },
                "steps": { "type": "array", "items": { "type": "object" }, "minItems": 1, "maxItems": 500 },
                "project": { "type": "string" },
                "empty_scene": { "type": "boolean" },
                "allow_errors": { "type": "boolean" },
                "screenshot": { "type": "boolean" }
            })),
            permission: Permission::Run,
        },
        ToolDef {
            name: "clear_console",
            description: "Vide la console de l'éditeur (les logs restent lisibles par get_logs).",
            schema: object(json!({})),
            permission: Permission::Read,
        },
    ]
}

/// Un parcours demandé par `run_journey` est en cours.
static JOURNEY_RUNNING: AtomicBool = AtomicBool::new(false);

/// Libère [`JOURNEY_RUNNING`] à la fin du parcours, même s'il panique.
struct JourneyRunning;

impl Drop for JourneyRunning {
    fn drop(&mut self) {
        JOURNEY_RUNNING.store(false, Ordering::Release);
    }
}

/// Parcours décrit par les arguments de `run_journey`.
fn asked_journey(args: &Map<String, Value>) -> Result<Journey, String> {
    if let Some(id) = text(args, "id")? {
        return Journey::builtin(id);
    }
    if !args.contains_key("steps") {
        return Err("« id » (voir list_journeys) ou « steps » obligatoire".to_owned());
    }
    let mut asked = args.clone();
    asked.remove("screenshot");
    let journey = Journey::parse(&Value::Object(asked).to_string())?;
    // Un outil appelé depuis un parcours échapperait aux permissions du client.
    if journey.steps.iter().any(|s| matches!(s, Step::Tool { .. })) {
        return Err(
            "étape « tool » réservée aux parcours fournis : appeler l'outil directement".to_owned(),
        );
    }
    Ok(journey)
}

/// Rejoue `journey` sur un projet temporaire, supprimé ensuite.
fn play_journey(journey: &Journey, screenshot: bool) -> se_mcp::ToolReply {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "se_run_journey_{}_{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let result = journey.play(&dir).and_then(|(report, mut editor)| {
        let report = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        let mut content = vec![ToolContent::Json(report)];
        if screenshot {
            let image = editor.screenshot()?;
            content.push(ToolContent::Png(image.to_png().map_err(|e| e.to_string())?));
        }
        Ok(content)
    });
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn opt_id(args: &Map<String, Value>) -> Result<Option<EntityId>, String> {
    match args.get("id") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|id| *id >= 1)
            .map(|id| Some(EntityId(id)))
            .ok_or_else(|| "argument « id » invalide (entier ≥ 1 attendu)".to_owned()),
    }
}

fn text<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("argument « {key} » invalide (texte attendu)")),
    }
}

fn required<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    text(args, key)?.ok_or_else(|| format!("argument « {key} » requis"))
}

fn flag(args: &Map<String, Value>, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Dossier `folder` (absolu), ou le dossier de projets par défaut.
fn folder(args: &Map<String, Value>) -> Result<PathBuf, String> {
    match text(args, "folder")? {
        None => Ok(se_starter::default_projects_dir()),
        Some(f) if Path::new(f).is_absolute() => Ok(PathBuf::from(f)),
        Some(f) => Err(format!(
            "« folder » doit être un chemin absolu ; reçu « {f} », dossier par défaut : {}",
            se_starter::default_projects_dir().display()
        )),
    }
}

impl EditorState {
    /// Changer de projet sans perdre de travail : refuse s'il reste des modifications.
    fn check_saved(&self, args: &Map<String, Value>) -> Result<(), String> {
        if self.has_unsaved_changes() && !flag(args, "discard") {
            return Err(
                "la scène ouverte a des modifications non enregistrées : save_scene d'abord, ou \
                 « discard » = true pour les abandonner"
                    .to_owned(),
            );
        }
        Ok(())
    }

    fn project_json(&self) -> Value {
        self.project.as_ref().map_or(Value::Null, |p| {
            json!({
                "name": p.settings.name,
                "path": p.dir,
                "file": p.file,
                "start_scene": p.settings.start_scene,
                "multiplayer": p.settings.multiplayer.is_some(),
            })
        })
    }

    fn check_id(&mut self, id: EntityId) -> Result<(), String> {
        entity_by_id(&mut self.engine.world, id)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn editor_tool(&mut self, tool: &str, args: &Map<String, Value>) -> Result<String, String> {
        match tool {
            "stop" => {
                if self.mode() == PlayMode::Edit {
                    return Ok("déjà en mode édition : rien à restaurer".into());
                }
                self.stop();
                Ok("simulation arrêtée, scène restaurée".into())
            }
            "select_entity" => {
                let id = opt_id(args)?;
                if let Some(id) = id {
                    self.check_id(id)?;
                }
                self.selected = id;
                Ok(id.map_or("sélection vidée".into(), |id| {
                    format!("entité {id} sélectionnée")
                }))
            }
            "focus_view" => {
                let id = opt_id(args)?;
                if let Some(id) = id {
                    self.check_id(id)?;
                    self.selected = Some(id);
                }
                self.focus_request = Some(id);
                Ok(id.map_or("vue cadrée sur la scène".into(), |id| {
                    format!("vue cadrée sur l'entité {id}")
                }))
            }
            "collab_host" => {
                let port = args
                    .get("port")
                    .and_then(Value::as_u64)
                    .and_then(|p| u16::try_from(p).ok())
                    .unwrap_or(crate::collab::DEFAULT_PORT);
                let lan = args.get("lan").and_then(Value::as_bool).unwrap_or(false);
                let name = args.get("name").and_then(Value::as_str).unwrap_or("hôte");
                self.collab_host(port, lan, name)?;
                Ok(self.collab_status().to_string())
            }
            "collab_join" => {
                let field = |k: &str| {
                    args.get(k)
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("argument « {k} » requis"))
                };
                let address = field("address")?.to_owned();
                let token = field("token")?.to_owned();
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("invité")
                    .to_owned();
                let kind = match args.get("kind").and_then(Value::as_str) {
                    Some("ai") => se_collab::PeerKind::Ai,
                    None | Some("human") => se_collab::PeerKind::Human,
                    Some(other) => {
                        return Err(format!("« kind » invalide : {other} (human ou ai)"));
                    }
                };
                self.collab_join(&address, &token, &name, kind)?;
                Ok(self.collab_status().to_string())
            }
            "collab_status" => Ok(self.collab_status().to_string()),
            "collab_leave" => {
                if self.collab_leave() {
                    Ok("session de collaboration quittée".into())
                } else {
                    Err("aucune session de collaboration ouverte".into())
                }
            }
            "restore_autosave" => {
                let path = self.autosave_path();
                if !path.exists() {
                    return Err(format!(
                        "aucune sauvegarde automatique pour cette scène (« {} » absent)",
                        path.display()
                    ));
                }
                self.autosave_offer = Some(path.clone());
                self.restore_autosave();
                Ok(format!(
                    "sauvegarde automatique « {} » restaurée : save_scene pour la garder",
                    path.display()
                ))
            }
            "discard_autosave" => {
                let path = self.autosave_path();
                let existed = path.exists();
                self.discard_autosave();
                Ok(if existed {
                    format!("sauvegarde automatique « {} » supprimée", path.display())
                } else {
                    "aucune sauvegarde automatique à supprimer".to_owned()
                })
            }
            "list_project_templates" => Ok(json!(se_starter::TEMPLATES.map(|t| json!({
                "id": t.id,
                "title": t.title,
                "summary": t.summary,
                "start_scene": t.start_scene,
                "files": t.files.iter().map(|f| f.path).collect::<Vec<_>>(),
            })))
            .to_string()),
            "create_project" => {
                let name = required(args, "name")?.to_owned();
                let template = text(args, "template")?.unwrap_or(se_starter::TEMPLATES[0].id);
                let parent = folder(args)?;
                self.check_saved(args)?;
                self.create_project(&name, &parent, template)?;
                Ok(self.project_json().to_string())
            }
            "list_projects" => {
                let recent: Vec<Value> = se_starter::RecentProjects::load(&self.recent_file)
                    .projects
                    .iter()
                    .filter(|p| p.exists())
                    .map(|p| json!({ "name": p.name, "path": p.path }))
                    .collect();
                Ok(json!({ "open": self.project_json(), "recent": recent }).to_string())
            }
            "open_project" => {
                let path = PathBuf::from(required(args, "path")?);
                self.check_saved(args)?;
                self.open_project(&path)?;
                Ok(self.project_json().to_string())
            }
            "list_examples" => {
                let list: Vec<Value> = se_starter::engine_root()
                    .map(|root| se_starter::examples(&root))
                    .unwrap_or_default()
                    .iter()
                    .map(|e| json!({ "id": e.id, "name": e.name, "description": e.description }))
                    .collect();
                Ok(json!(list).to_string())
            }
            "open_example" => {
                let id = required(args, "id")?.to_owned();
                let parent = folder(args)?;
                self.check_saved(args)?;
                self.open_example(&id, &parent)?;
                Ok(self.project_json().to_string())
            }
            "create_scene" => {
                let name = required(args, "name")?.to_owned();
                self.check_saved(args)?;
                let start = flag(args, "start_scene");
                let path = self.create_scene(&name, start)?;
                Ok(format!("scène « {} » créée et ouverte", path.display()))
            }
            "set_start_scene" => {
                let scene = text(args, "scene")?.map(str::to_owned);
                self.set_start_scene(scene.as_deref())
                    .map(|scene| format!("le jeu démarre sur « {scene} »"))
            }
            "run_built_game" => self.run_built_game(),
            "add_script" => {
                let id = opt_id(args)?.ok_or("argument « id » requis")?;
                self.check_id(id)?;
                self.add_script(id)
                    .ok_or_else(|| "script impossible à créer : voir read_console".to_owned())
            }
            "tutorial_start" => {
                let parent = folder(args)?;
                self.check_saved(args)?;
                self.start_tutorial(&parent, flag(args, "resume"))?;
                Ok(self.tutorial_status().to_string())
            }
            "tutorial_status" => Ok(self.tutorial_status().to_string()),
            "tutorial_skip" | "tutorial_stop" if self.tutorial.is_none() => {
                Err("aucun tutoriel en cours : tutorial_start pour commencer".to_owned())
            }
            "tutorial_skip" => {
                self.skip_tutorial_step();
                Ok(self.tutorial_status().to_string())
            }
            "tutorial_stop" => {
                self.stop_tutorial();
                Ok("tutoriel quitté, avancement gardé".to_owned())
            }
            "play_multiplayer" => {
                let players = args
                    .get("players")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(crate::multiplayer::DEFAULT_PLAYERS);
                self.play_multiplayer(players)
            }
            "stop_multiplayer" => {
                if self.stop_multiplayer() {
                    Ok("partie arrêtée".into())
                } else {
                    Err("aucune partie à plusieurs en cours".into())
                }
            }
            "read_console" => {
                let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50);
                let limit = usize::try_from(limit).unwrap_or(50).clamp(1, 200);
                let skip = self.console.len().saturating_sub(limit);
                let lines: Vec<String> = self
                    .console
                    .iter()
                    .skip(skip)
                    .map(|l| {
                        let level = match l.severity {
                            Severity::Info => "info",
                            Severity::Warn => "avertissement",
                            Severity::Error => "erreur",
                        };
                        format!("[{level}] {}", l.text)
                    })
                    .collect();
                Ok(if lines.is_empty() {
                    "console vide".to_owned()
                } else {
                    lines.join("\n")
                })
            }
            "list_journeys" => {
                let journeys = BUILTIN
                    .iter()
                    .map(|(id, text)| {
                        let journey = Journey::parse(text)?;
                        Ok(json!({
                            "id": id,
                            "description": journey.description,
                            "project": journey.project,
                            "steps": journey.steps.len(),
                        }))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                Ok(Value::Array(journeys).to_string())
            }
            "clear_console" => {
                let n = self.console.len();
                self.console.clear();
                Ok(format!("console vidée ({n} lignes)"))
            }
            other => Err(format!("outil d'éditeur « {other} » inconnu")),
        }
    }

    /// Outil `run_journey` : le parcours tourne dans son propre fil et répond à la fin, sans
    /// figer l'éditeur ouvert. Un seul à la fois. Rend le texte du journal IA.
    fn run_journey(
        &self,
        args: &Map<String, Value>,
        reply: impl FnOnce(se_mcp::ToolReply) + Send + 'static,
    ) -> Result<String, String> {
        let journey = match asked_journey(args) {
            Ok(journey) => journey,
            Err(e) => {
                reply(Err(e.clone()));
                return Err(e);
            }
        };
        if JOURNEY_RUNNING.swap(true, Ordering::AcqRel) {
            let e = "un parcours est déjà en cours : attendre sa fin".to_owned();
            reply(Err(e.clone()));
            return Err(e);
        }
        let screenshot = args.get("screenshot").and_then(Value::as_bool) != Some(false);
        let steps = journey.steps.len();
        let thread = std::thread::Builder::new()
            .name("se-parcours".to_owned())
            .spawn(move || {
                let running = JourneyRunning;
                let result = play_journey(&journey, screenshot);
                drop(running);
                reply(result);
            });
        match thread {
            Ok(_) => Ok(format!("parcours de {steps} étapes lancé")),
            Err(e) => {
                JOURNEY_RUNNING.store(false, Ordering::Release);
                Err(format!("fil du parcours impossible à créer : {e}"))
            }
        }
    }

    /// Traite `request` si c'est un outil de l'éditeur ; sinon la rend.
    ///
    /// `run` et `step` mémorisent aussi la scène, comme Play, pour que `stop` la restaure.
    pub(crate) fn handle_editor_tool(&mut self, request: McpRequest) -> Option<McpRequest> {
        if matches!(request.tool.as_str(), "run" | "step") {
            self.remember_scene();
        }
        if self.mode() != PlayMode::Edit {
            match request.tool.as_str() {
                // Comme dans l'interface : changer de scène arrête d'abord la partie, sinon
                // Stop remettrait l'ancienne scène à la place de la nouvelle.
                "load_scene" | "new_scene" => self.stop(),
                "save_scene" => {
                    let message = "simulation en cours : la scène serait enregistrée en pleine partie. Appelez stop, puis save_scene".to_owned();
                    self.mcp_log.push(
                        &request.client,
                        &request.tool,
                        Value::Object(request.args),
                        Err(message.clone()),
                    );
                    let _ = request.reply.send(Err(message));
                    return None;
                }
                _ => {}
            }
        }
        if !editor_tool_defs().iter().any(|d| d.name == request.tool) {
            return Some(request);
        }
        let McpRequest {
            client,
            tool,
            args,
            reply,
        } = request;
        if tool == "run_journey" {
            let started = self.run_journey(&args, move |result| {
                let _ = reply.send(result);
            });
            self.mcp_log
                .push(&client, &tool, Value::Object(args), started);
            return None;
        }
        let result = self.editor_tool(&tool, &args);
        self.mcp_log
            .push(&client, &tool, Value::Object(args), result.clone());
        let _ = reply.send(result.map(|s| vec![se_mcp::ToolContent::Text(s)]));
        None
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn call(state: &mut EditorState, tool: &str, args: Value) -> Option<se_mcp::ToolReply> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        match state.handle_editor_tool(request) {
            Some(_) => None,
            None => Some(rx.try_recv().unwrap()),
        }
    }

    fn answer(state: &mut EditorState, tool: &str, args: Value) -> Result<String, String> {
        call(state, tool, args).unwrap().map(|parts| {
            parts
                .iter()
                .map(|p| match p {
                    se_mcp::ToolContent::Text(t) => t.as_str(),
                    _ => "",
                })
                .collect()
        })
    }

    /// Un parcours demandé par une IA, sans toucher à la scène ouverte.
    #[test]
    fn a_journey_runs_beside_the_open_editor() {
        let dir = std::env::temp_dir().join(format!("se_editor_parcours_{}", std::process::id()));
        let mut s = EditorState::new(&dir, dir.join("mcp.toml")).unwrap();
        let mut run = |args: Value| {
            let (request, rx) = McpRequest::new("test", "run_journey", args);
            assert!(s.handle_editor_tool(request).is_none());
            rx.blocking_recv().unwrap()
        };
        let parts = run(
            json!({ "project": "plateforme-2d", "empty_scene": true, "steps": [
            { "click": "+ Entité" },
            { "expect": { "entities": 1, "selected": "carré" } },
            { "key": "Ctrl+Z" },
            { "expect": { "entities": 1 } }
        ] }),
        )
        .unwrap();
        let [ToolContent::Json(report), ToolContent::Png(image)] = parts.as_slice() else {
            panic!("rapport et image attendus");
        };
        assert_eq!(report["ok"], false, "{report}");
        assert_eq!(report["done"], 3, "{report}");
        assert!(image.starts_with(b"\x89PNG"));

        let e = run(json!({ "steps": [{ "tool": { "name": "undo" } }] })).unwrap_err();
        assert!(e.contains("réservée"), "{e}");
        let e = run(json!({ "id": "inconnu" })).unwrap_err();
        assert!(e.contains("palette"), "{e}");
        assert!(!s.has_unsaved_changes());
    }

    #[test]
    fn projects_are_created_opened_and_listed_by_tools() {
        let dir = std::env::temp_dir().join(format!("se_editor_projets_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
        s.recent_file = dir.join("projets.json");
        let token = s.mcp_config.clients[0].token.clone();

        for template in se_starter::TEMPLATES {
            let name = format!("Essai {}", template.id);
            let made = answer(
                &mut s,
                "create_project",
                json!({ "name": name, "template": template.id, "folder": dir }),
            )
            .unwrap();
            assert!(made.contains(template.id), "{made}");
            let project = s.project.clone().unwrap();
            assert_eq!(project.settings.name, name);
            assert_eq!(s.assets_root, project.dir.join("assets"));
            assert_eq!(
                s.scene_path.as_deref(),
                Some(project.start_scene().as_path())
            );
            assert!(!s.has_unsaved_changes());
            // Le modèle tourne une seconde sans erreur de script.
            s.play();
            for _ in 0..20 {
                s.update(std::time::Duration::from_millis(50));
            }
            let errors: Vec<_> = s
                .console
                .iter()
                .filter(|l| l.severity == Severity::Error)
                .collect();
            assert!(errors.is_empty(), "{} : {errors:?}", template.id);
            s.stop();
        }
        // Même serveur MCP et mêmes jetons d'un projet à l'autre.
        assert_eq!(s.mcp_config.clients[0].token, token);
        assert_eq!(s.project_generation, 3);

        let list = answer(&mut s, "list_projects", json!({})).unwrap();
        for template in se_starter::TEMPLATES {
            assert!(list.contains(&format!("Essai {}", template.id)), "{list}");
        }

        // Rien n'est perdu sans accord.
        s.create_object(crate::state::ObjectKind::Text, glam::Vec3::ZERO);
        let first = dir.join("Essai plateforme-2d");
        let e = answer(&mut s, "open_project", json!({ "path": first })).unwrap_err();
        assert!(e.contains("save_scene"), "{e}");
        answer(
            &mut s,
            "open_project",
            json!({ "path": first, "discard": true }),
        )
        .unwrap();
        assert_eq!(s.project.as_ref().unwrap().dir, first);

        // Erreurs : ce qui manque et ce qui existe ; le projet ouvert reste.
        let e = answer(
            &mut s,
            "create_project",
            json!({ "name": "x", "template": "rpg", "folder": dir }),
        )
        .unwrap_err();
        assert!(e.contains("rpg") && e.contains("collecte-3d"), "{e}");
        let e = answer(&mut s, "open_project", json!({ "path": dir })).unwrap_err();
        assert!(e.contains(".seproj"), "{e}");
        let e = answer(&mut s, "play_multiplayer", json!({})).unwrap_err();
        assert!(e.contains("[multiplayer]"), "{e}");
        assert_eq!(s.project.as_ref().unwrap().dir, first);

        let made = answer(
            &mut s,
            "open_example",
            json!({ "id": "pong", "folder": dir }),
        )
        .unwrap();
        assert!(made.contains("Pong"), "{made}");
        assert!(
            answer(&mut s, "read_console", json!({}))
                .unwrap()
                .contains("Pong")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn editor_tools_select_focus_stop_clear() {
        let dir = std::env::temp_dir().join(format!("se_editor_tools_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
        s.create_entity("caisse", [1.0, 2.0]);
        let id = s.selected.unwrap();
        s.selected = None;

        // Outil générique : rendu à se_mcp, mais `run` mémorise la scène.
        assert!(call(&mut s, "run", json!({})).is_none());
        assert_eq!(s.mode(), PlayMode::Paused);

        call(&mut s, "select_entity", json!({ "id": id.0 }))
            .unwrap()
            .unwrap();
        assert_eq!(s.selected, Some(id));
        let err = call(&mut s, "select_entity", json!({ "id": 999 }))
            .unwrap()
            .unwrap_err();
        assert!(err.contains("999"), "{err}");
        call(&mut s, "focus_view", json!({})).unwrap().unwrap();
        assert_eq!(s.focus_request, Some(None));

        s.execute(se_command::Command::DeleteEntity { id });
        call(&mut s, "stop", json!({})).unwrap().unwrap();
        assert!(s.entity(id).is_some(), "stop restaure la scène d'avant run");
        call(&mut s, "clear_console", json!({})).unwrap().unwrap();
        assert!(s.console.is_empty());
        assert!(s.mcp_log.entries().count() >= 4);
    }
}
