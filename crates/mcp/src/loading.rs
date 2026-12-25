//! Outils MCP de l'écran de chargement (phase 180) : le créer et le régler (`loading.toml`),
//! le voir à n'importe quel moment de l'attente, lire l'avancement réel et répondre à un échec.

use std::path::Path;

use se_loading::{
    Answer, CONFIG_FILE, Loading, LoadingConfig, LoadingLook, LoadingOrder, LoadingOrders,
    LoadingPreview, Style, screen,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{FileChange, Out, arg_str, confirmed, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolContext, ToolDef, ToolHints};

/// Noms des outils de ce module (groupe « écran de chargement » du catalogue).
pub(crate) const TOOLS: &[&str] = &[
    "loading_screen_set",
    "loading_screen_get",
    "loading_screen_export",
    "loading_preview",
    "loading_status",
    "loading_answer",
];

/// Écran du projet qui remplace celui du moteur.
const OWN_SCREEN: &str = "ui/loading.seui";

pub(crate) fn defs() -> Vec<ToolDef> {
    let color =
        |what: &str| json!({ "type": "string", "description": format!("{what}, en #rrggbb") });
    let maybe = |what: &str| json!({ "type": ["string", "null"], "description": what });
    vec![
        ToolDef {
            name: "loading_screen_set",
            description: "Crée ou règle l'écran de chargement du jeu (fichier loading.toml). Tout jeu en a déjà un, propre, dont la barre suit le travail réel (téléchargement, modèles, images, sons, shaders, étapes des scripts) ; seuls les champs donnés changent, null remet le réglage du moteur. Exemple pour « mon logo, une barre orange et des astuces » : {\"logo\": \"ui/logo.png\", \"accent\": \"#ff8c1a\", \"tips\": [\"Cours avec Maj.\"]}. `style` : bar (barre), ring (anneau), steps (liste d'étapes cochées), image (image plein écran et astuces). Images : PNG du dossier d'assets. L'écran se montre au lancement, au changement de scène, à l'entrée sur un serveur et par loading.show() dans un script. Vérifier avec loading_preview. Annulable.",
            schema: object(
                json!({
                    "style": { "type": "string", "enum": Style::NAMES },
                    "background": color("Fond"),
                    "accent": color("Barre et repères"),
                    "text": color("Textes"),
                    "logo": maybe("Image PNG du logo, relative aux assets"),
                    "image": maybe("Image PNG plein écran, relative aux assets"),
                    "title": maybe("Titre, ou @clé d'une traduction ; vide : aucun ; null : le nom du jeu"),
                    "tips": { "type": "array", "items": { "type": "string" }, "description": "Astuces, l'une après l'autre ; texte ou @clé d'une traduction" },
                    "tip_seconds": { "type": "number", "minimum": 1, "description": "Durée d'une astuce (défaut 6)" },
                    "music": maybe("Son OGG joué pendant l'attente, relatif aux assets"),
                    "transition": { "type": "string", "enum": ["none", "fade", "slide_left", "slide_right", "slide_up", "slide_down"], "description": "Disparition de l'écran" },
                    "min_seconds": { "type": "number", "minimum": 0, "description": "Durée minimale (défaut 0 : le jeu commence dès qu'il est prêt)" },
                    "press_to_play": { "type": "boolean", "description": "Attend un appui du joueur pour commencer (défaut false)" },
                    "on_scene_change": { "type": "boolean", "description": "Aussi au changement de scène (défaut true)" },
                    "wait": { "type": "string", "enum": ["all", "essential"], "description": "all : tout attendre ; essential : les modèles arrivent pendant le jeu" },
                    "missing": { "type": "string", "enum": ["ask", "continue"], "description": "Fichier absent : ask le dit au joueur (Réessayer, Continuer), continue joue sans" },
                    "steps": { "type": "array", "items": object(json!({ "id": { "type": "string" }, "text": { "type": "string" } }), &["id", "text"]), "description": "Nom des étapes que les scripts font avancer avec loading.step(id, fait, total)" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "loading_screen_get",
            description: "Réglages de l'écran de chargement (loading.toml complété par ceux du moteur) et écran utilisé : celui du moteur, ou ui/loading.seui du projet.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "loading_screen_export",
            description: "Écrit l'écran de chargement actuel dans ui/loading.seui, pour le redessiner librement avec les outils d'interface : il remplace alors celui du moteur, tant qu'il garde une liaison @loading.progress. Liaisons : @loading.progress (0 à 100), percent, step, detail, tip, steps.N.text/detail/done, failed, message, ready. Remplacer un fichier existant demande `confirm: true`. Annulable.",
            schema: object(json!({ "confirm": { "type": "boolean" } }), &[]),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "loading_preview",
            description: "Image PNG de l'écran de chargement à un moment de l'attente, sans relancer le jeu : `progress` de 0 à 1 (défaut 0.5), `failure` pour voir un échec (missing : modèle absent, unreachable : serveur injoignable, cut : téléchargement coupé, stuck : étape d'un script bloquée). Regarder au moins le début, le milieu et la fin (0.1, 0.5, 1) après un réglage. `live: true` : l'écran réellement affiché en ce moment.",
            schema: object(
                json!({
                    "progress": { "type": "number", "minimum": 0, "maximum": 1 },
                    "failure": { "type": "string", "enum": LoadingPreview::FAILURES },
                    "live": { "type": "boolean" },
                    "width": { "type": "integer", "minimum": 16, "maximum": 4096 },
                    "height": { "type": "integer", "minimum": 16, "maximum": 4096 }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "loading_status",
            description: "Chargement en cours, ou le dernier : avancement (0 à 1), secondes écoulées et attendues, chaque étape avec ce qui est fait, le total et sa durée, et l'échec montré au joueur (fichiers absents, serveur…). Répond aussi pendant le chargement, alors que les autres outils attendent sa fin.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "loading_answer",
            description: "Répond à l'écran de chargement à la place du joueur : retry (réessayer), continue (jouer sans les fichiers absents), menu (revenir à la première scène), play (« Appuyer pour jouer »).",
            schema: object(
                json!({ "answer": { "type": "string", "enum": ["retry", "continue", "menu", "play"] } }),
                &["answer"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
    ]
}

/// Un fichier cité doit exister ; sinon, dit ceux du même genre.
fn check_file(assets: &Path, what: &str, rel: &str, ext: &str) -> Result<(), String> {
    if assets.join(rel).is_file() {
        return Ok(());
    }
    let mut found = Vec::new();
    list(assets, assets, ext, &mut found);
    found.sort_unstable();
    let more = found.len().saturating_sub(20);
    found.truncate(20);
    Err(format!(
        "« {what} » : « {rel} » introuvable dans les assets ; fichiers .{ext} : {}{}",
        if found.is_empty() {
            "aucun".to_owned()
        } else {
            found.join(", ")
        },
        if more > 0 {
            format!(" et {more} autres")
        } else {
            String::new()
        }
    ))
}

fn list(root: &Path, dir: &Path, ext: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.is_dir() {
            list(root, &path, ext, out);
        } else if path.extension().is_some_and(|e| e == ext)
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Réglages du projet, changés par `args`.
pub(crate) fn set(assets: &Path, args: &Map<String, Value>) -> Result<FileChange, String> {
    let before = LoadingConfig::load(assets).map_err(|e| e.to_string())?;
    let mut value = serde_json::to_value(&before).map_err(|e| e.to_string())?;
    if let Some(fields) = value.as_object_mut() {
        for (name, new) in args {
            if new.is_null() {
                fields.remove(name);
            } else {
                fields.insert(name.clone(), new.clone());
            }
        }
    }
    let config: LoadingConfig =
        serde_json::from_value(value).map_err(|e| format!("réglage refusé : {e}"))?;
    config.validate().map_err(|e| e.to_string())?;
    for (what, file, ext) in [
        ("logo", &config.logo, "png"),
        ("image", &config.image, "png"),
        ("music", &config.music, "ogg"),
    ] {
        if let Some(rel) = file.as_ref().filter(|_| args.contains_key(what)) {
            check_file(assets, what, rel, ext)?;
        }
    }
    let contents = config.to_toml().map_err(|e| e.to_string())?.into_bytes();
    let answer = json!({ "file": CONFIG_FILE, "settings": config });
    Ok(FileChange {
        path: assets.join(CONFIG_FILE),
        contents,
        answer: (
            vec![json_text(&answer)],
            format!(
                "écran de chargement réglé ({}) ; le voir : loading_preview",
                config.style.name()
            ),
        ),
    })
}

/// Écrit l'écran actuel dans le projet.
pub(crate) fn export(assets: &Path, args: &Map<String, Value>) -> Result<FileChange, String> {
    let path = assets.join(OWN_SCREEN);
    if path.exists() && !confirmed(args) {
        return Err(format!(
            "« {OWN_SCREEN} » existe déjà : `confirm: true` pour le remplacer"
        ));
    }
    let config = LoadingConfig::load(assets).map_err(|e| e.to_string())?;
    let doc = screen::describe(&config, &game_name(assets));
    let mut contents = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
    contents.push(b'\n');
    Ok(FileChange {
        path,
        contents,
        answer: (
            Vec::new(),
            format!("écran écrit dans « {OWN_SCREEN} » : il remplace celui du moteur"),
        ),
    })
}

/// Nom du jeu de `assets` (son `.seproj`), montré en titre du chargement.
#[must_use]
pub fn game_name(assets: &Path) -> String {
    let root = assets.parent().unwrap_or(assets);
    crate::mods::find_project(root, &Map::new())
        .or_else(|_| crate::mods::find_project(assets, &Map::new()))
        .and_then(|path| se_build::ProjectFile::load(&path).map_err(|e| e.to_string()))
        .map_or_else(|_| "SimpleEngine".to_owned(), |p| p.name)
}

impl ToolContext<'_> {
    pub(crate) fn call_loading(&mut self, tool: &str, args: &Map<String, Value>) -> Option<Out> {
        Some(match tool {
            "loading_screen_get" => self.loading_screen(),
            "loading_preview" => self.loading_preview(args),
            "loading_status" => Ok(self.loading_status()),
            "loading_answer" => self.loading_answer(args),
            _ => return None,
        })
    }

    fn loading_screen(&self) -> Out {
        let config = LoadingConfig::load(self.assets_root).map_err(|e| e.to_string())?;
        let own = self.assets_root.join(OWN_SCREEN).is_file();
        let value = json!({
            "file": self.assets_root.join(CONFIG_FILE).is_file().then_some(CONFIG_FILE),
            "screen": own.then_some(OWN_SCREEN),
            "settings": config,
        });
        let summary = format!(
            "écran de chargement « {} »{}",
            config.style.name(),
            if own {
                ", redessiné par le projet"
            } else {
                ""
            }
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn loading_preview(&mut self, args: &Map<String, Value>) -> Out {
        let live = args.get("live").and_then(Value::as_bool) == Some(true);
        let failure = args.get("failure").and_then(Value::as_str);
        if let Some(name) = failure.filter(|f| !LoadingPreview::FAILURES.contains(f)) {
            return Err(format!(
                "échec « {name} » inconnu ; valeurs : {}",
                LoadingPreview::FAILURES.join(", ")
            ));
        }
        let share = args.get("progress").and_then(Value::as_f64);
        let share = share.unwrap_or(0.5).clamp(0.0, 1.0);
        let what = if live {
            let world = &self.engine.world;
            let loading = world.get_resource::<Loading>().filter(|l| l.active());
            let Some(loading) = loading else {
                return Err(
                    "aucun chargement en cours : `progress` montre un moment choisi de l'attente"
                        .to_owned(),
                );
            };
            format!("à l'écran, {:.0} %", loading.progress() * 100.0)
        } else {
            let look = LoadingLook {
                config: LoadingConfig::load(self.assets_root).map_err(|e| e.to_string())?,
                name: game_name(self.assets_root),
            };
            let preview = LoadingPreview::sample(look, share, failure);
            self.engine.world.insert_resource(preview);
            failure.map_or_else(
                || format!("aperçu à {:.0} %", share * 100.0),
                |f| format!("aperçu de l'échec « {f} »"),
            )
        };
        let mut size = Map::new();
        for name in ["width", "height"] {
            if let Some(v) = args.get(name) {
                size.insert(name.to_owned(), v.clone());
            }
        }
        let out = self.capture_png(&size);
        self.engine.world.remove_resource::<LoadingPreview>();
        Ok((
            vec![crate::ToolContent::Png(out?)],
            format!("écran de chargement, {what}"),
        ))
    }

    fn loading_status(&self) -> (Vec<crate::ToolContent>, String) {
        let Some(loading) = self.engine.world.get_resource::<Loading>() else {
            let value = json!({ "loading": false });
            return (
                vec![json_text(&value)],
                "aucun chargement : l'écran n'existe que dans la fenêtre du jeu (client, Jouer)"
                    .to_owned(),
            );
        };
        let state = match (loading.active(), loading.failure()) {
            (true, Some(failure)) => format!("arrêté à l'étape « {} »", failure.step),
            (true, None) => "en cours".to_owned(),
            (false, _) => "fini".to_owned(),
        };
        let summary = format!(
            "chargement « {} » {state} : {:.0} %, {:.1} s",
            loading.key(),
            loading.progress() * 100.0,
            loading.elapsed()
        );
        (vec![json_text(&loading.snapshot())], summary)
    }

    fn loading_answer(&mut self, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "answer")?;
        let answer = Answer::from_action(&format!("loading:{name}")).ok_or_else(|| {
            format!("réponse « {name} » inconnue ; valeurs : retry, continue, menu, play")
        })?;
        let world = &mut self.engine.world;
        let loading = world.get_resource::<Loading>().filter(|l| l.active());
        let Some(loading) = loading else {
            return Err("aucun chargement en cours : rien à répondre".to_owned());
        };
        let possible: Vec<&str> = match loading.failure() {
            Some(f) => [
                Some("retry"),
                f.can_continue.then_some("continue"),
                f.can_menu.then_some("menu"),
            ]
            .into_iter()
            .flatten()
            .collect(),
            None if loading.is_complete() => vec!["play"],
            None => Vec::new(),
        };
        if !possible.contains(&name) {
            return Err(format!(
                "« {name} » n'est pas proposé maintenant ; possible : {}",
                if possible.is_empty() {
                    "rien, le chargement avance".to_owned()
                } else {
                    possible.join(", ")
                }
            ));
        }
        world
            .get_resource_or_insert_with(LoadingOrders::default)
            .0
            .push(LoadingOrder::Answer(answer));
        let summary = format!("réponse « {name} » donnée à l'écran ; suivre avec loading_status");
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }
}
