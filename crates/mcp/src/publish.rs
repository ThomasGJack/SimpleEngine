//! Phase 214 : publier un jeu en un clic. Page du jeu, vérification, envoi après le « oui » de la
//! personne, versions, visibilité, retrait, et dossier à héberger soi-même.
//!
//! Une IA prépare tout ; elle ne dit jamais oui à la place de la personne. Dans l'éditeur, la
//! demande s'affiche et seul un clic l'envoie.

use std::path::{Path, PathBuf};

use se_ecs::prelude::Resource;
use se_ecs::world::World;
use se_publish::{Desk, Engine, KeyLine, PageSheet, Published, State, Visibility, export};
use serde_json::{Map, Value, json};

use crate::creator::{project_of, reply};
use crate::dispatch::{Out, ToolContext, arg_str, confirmed};
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Outils de ce module (groupe « publier » du catalogue).
pub const TOOLS: &[&str] = &[
    "publish_page",
    "publish_prepare",
    "publish_game",
    "publish_status",
    "publish_version",
    "publish_visibility",
    "publish_remove",
    "publish_export",
];

/// Image de la page prise dans le jeu, à côté du `.seproj`.
pub const IMAGE_FILE: &str = "publication.png";

/// Bureau de publication, gardé dans le monde.
#[derive(Resource, Clone)]
pub struct PublishDesk(pub Desk);

/// Bureau de publication du monde, ouvert au premier besoin.
pub fn publish_desk(world: &mut World) -> Desk {
    world
        .get_resource_or_insert_with(|| {
            let dir = se_platform::paths::user_data_dir("SimpleEngine");
            PublishDesk(Desk::new(&dir, &se_build::default_workspace()))
        })
        .0
        .clone()
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Définitions des outils.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes};
    let project = json!({ "type": "string", "description": "Fichier .seproj relatif à la racine (facultatif s'il n'y en a qu'un)" });
    let visibility = json!({ "type": "string", "enum": Visibility::NAMES, "description": "private : seuls ceux qui ont le lien, impossible à deviner. unlisted : lien court à partager, dans aucune liste. public : aussi dans la liste des jeux, après relecture" });
    let confirm = json!({ "type": "boolean", "description": "true seulement si la personne vient de dire oui, avec ses mots" });
    vec![
        ToolDef {
            name: "publish_page",
            description: "Page du jeu publié : titre, présentation, âge, commandes et image, proposés d'après le projet. Sans rien changer, la rend telle quelle ; les champs donnés sont modifiés et gardés dans publication.toml. `capture`: true prend l'image de la page dans la scène ouverte (cadrage : ceux de screenshot).",
            schema: object(
                json!({
                    "project": project,
                    "title": { "type": "string" },
                    "description": { "type": "string", "description": "texte simple, 4000 caractères au plus" },
                    "age": { "type": "integer", "enum": se_publish::AGES },
                    "visibility": visibility,
                    "download": { "type": "boolean", "description": "propose aussi une version à télécharger" },
                    "keys": { "type": "array", "items": { "type": "object", "properties": { "keys": { "type": "string" }, "action": { "type": "string" } }, "required": ["keys", "action"] } },
                    "image": { "type": "string", "description": "PNG ou JPEG relatif au .seproj ; vide : aucune" },
                    "capture": { "type": "boolean" },
                    "eye": { "type": "array", "items": { "type": "number" } },
                    "look_at": { "type": "array", "items": { "type": "number" } },
                    "center": { "type": "array", "items": { "type": "number" } },
                    "view_height": { "type": "number" }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "publish_prepare",
            description: "Prépare la publication : emballe le jeu, le lance pour de vrai quelques secondes et cherche ce qui empêcherait d'y jouer (fichier absent, erreur de script, taille, licences, accessibilité). Rien ne part. Suivre avec publish_status, puis demander son accord à la personne. `service` : adresse https d'un service de publication ; défaut : celui du jeu, sinon un service d'essai sur ce PC.",
            schema: object(
                json!({ "project": project, "visibility": visibility, "service": { "type": "string" } }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "publish_game",
            description: "Envoie le jeu préparé par publish_prepare. Dans l'éditeur, c'est la personne qui répond dans la fenêtre « Publier » : l'outil le rappelle et n'envoie rien. Sans fenêtre, montrer `summary` à la personne, attendre son oui, puis rappeler avec `request` et confirm: true. Le lien arrive dans publish_status.",
            schema: object(
                json!({ "request": { "type": "string", "description": "numéro de la demande (publish_status)" }, "confirm": confirm }),
                &["request"],
            ),
            permission: Run,
            hints: ToolHints::OVERWRITE.online(),
        },
        ToolDef {
            name: "publish_status",
            description: "Où en est la publication : vérification et problèmes trouvés, demande en attente du oui, envoi, lien du jeu. `online`: true lit aussi le jeu sur son service (versions gardées, relecture, retrait et sa raison).",
            schema: object(
                json!({ "project": project, "online": { "type": "boolean" } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ.online(),
        },
        ToolDef {
            name: "publish_version",
            description: "Remet en ligne une version précédente du jeu, au même lien. Demande confirm: true.",
            schema: object(
                json!({ "project": project, "version": { "type": "integer", "minimum": 1 }, "confirm": confirm }),
                &["version"],
            ),
            permission: Run,
            hints: ToolHints::OVERWRITE.online(),
        },
        ToolDef {
            name: "publish_visibility",
            description: "Change qui peut trouver le jeu publié. Passer de privé à partagé, ou l'inverse, change le lien : l'ancien ne répond plus. Ouvrir le jeu à plus de monde demande le oui de la personne, dans la fenêtre « Publier » de l'éditeur ou avec confirm: true.",
            schema: object(
                json!({ "project": project, "visibility": visibility, "confirm": confirm }),
                &["visibility"],
            ),
            permission: Run,
            hints: ToolHints::OVERWRITE.online(),
        },
        ToolDef {
            name: "publish_remove",
            description: "Retire le jeu de son service, avec toutes ses versions : son lien ne répond plus. Le projet reste intact. Demande confirm: true.",
            schema: object(json!({ "project": project, "confirm": confirm }), &[]),
            permission: Run,
            hints: ToolHints::DESTROY.online(),
        },
        ToolDef {
            name: "publish_export",
            description: "Écrit dans dist/page le même jeu, prêt à déposer chez n'importe quel hébergeur de pages, sans service ni compte. `address` : son adresse future, pour l'image de partage et le code à photographier.",
            schema: object(
                json!({ "project": project, "address": { "type": "string" } }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Dossier du jeu à héberger soi-même, à côté du projet.
#[must_use]
pub fn page_dir(project: &Path) -> PathBuf {
    project.with_file_name("dist").join("page")
}

/// Écrit le dossier à héberger soi-même et rend un résumé.
///
/// # Errors
/// Projet, page ou moteur absents ; dossier déjà pris.
pub fn export_page(desk: &Desk, project: &Path, address: Option<&str>) -> Result<String, String> {
    let sheet = PageSheet::open(project).map_err(text)?;
    let engine = Engine::find(desk.root()).map_err(text)?;
    let out = page_dir(project);
    let report = export(project, &sheet, &engine, desk.root(), (&out, address)).map_err(text)?;
    Ok(format!(
        "{} : {} fichiers, {} à télécharger avant de jouer ; déposer tout le dossier chez \
         un hébergeur de pages",
        out.display(),
        report.files.len(),
        se_publish::size_text(report.download_bytes)
    ))
}

fn state_text(state: &State) -> String {
    match state {
        State::Idle => "aucune publication en cours".to_owned(),
        State::Checking => "vérification en cours : rappeler publish_status".to_owned(),
        State::Waiting { plan } if plan.check.ready() => plan.summary(),
        State::Waiting { plan } => format!("le jeu ne part pas : {}", plan.check.blockers()),
        State::Sending { .. } => "envoi en cours : rappeler publish_status".to_owned(),
        State::Done { game } => format!("« {} » est publié : {}", game.title, game.link),
        State::Failed { reason } => reason.clone(),
    }
}

fn state_value(desk: &Desk) -> Value {
    let state = desk.state();
    let mut value = serde_json::to_value(&state).unwrap_or(Value::Null);
    if let State::Waiting { plan } = &state {
        value["summary"] = json!(plan.summary());
        value["ready"] = json!(plan.check.ready());
        value["answer"] = json!(if desk.asks_in_window() {
            "la personne répond dans la fenêtre « Publier » de l'éditeur"
        } else {
            "montrer `summary` à la personne, puis publish_game avec `request` et confirm: true"
        });
    }
    value
}

fn describe(game: &Published) -> Out {
    let value = serde_json::to_value(game).map_err(text)?;
    reply(
        &value,
        format!("« {} » : {} ({})", game.title, game.link, game.state),
    )
}

impl ToolContext<'_> {
    /// Outils de publication ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_publish(&mut self, tool: &str, args: &Map<String, Value>) -> Option<Out> {
        Some(match tool {
            "publish_page" => self.publish_page(args),
            "publish_prepare" => self.publish_prepare(args),
            "publish_game" => self.publish_game(args),
            "publish_status" => self.publish_status(args),
            "publish_version" => self.publish_version(args),
            "publish_visibility" => self.publish_visibility(args),
            "publish_remove" => self.publish_remove(args),
            "publish_export" => self.publish_export(args),
            _ => return None,
        })
    }

    fn publish_page(&mut self, args: &Map<String, Value>) -> Out {
        let (path, _) = project_of(self.assets_root, args)?;
        let mut sheet = PageSheet::open(&path).map_err(text)?;
        let before = sheet.clone();
        let string = |name: &str| args.get(name).and_then(Value::as_str).map(str::to_owned);
        if let Some(title) = string("title") {
            sheet.title = title;
        }
        if let Some(description) = string("description") {
            sheet.description = description;
        }
        if let Some(age) = args.get("age").and_then(Value::as_u64) {
            sheet.age = u8::try_from(age).unwrap_or(u8::MAX);
        }
        if let Some(name) = string("visibility") {
            sheet.visibility = Visibility::parse(&name).map_err(text)?;
        }
        if let Some(download) = args.get("download").and_then(Value::as_bool) {
            sheet.download = download;
        }
        if let Some(keys) = args.get("keys") {
            sheet.keys = serde_json::from_value::<Vec<KeyLine>>(keys.clone()).map_err(text)?;
        }
        if let Some(image) = string("image") {
            sheet.image = image;
        }
        sheet.validate().map_err(text)?;
        let mut images = Vec::new();
        if args.get("capture").and_then(Value::as_bool) == Some(true) {
            let mut request = args.clone();
            request.insert("width".to_owned(), json!(1280));
            request.insert("height".to_owned(), json!(720));
            for content in self.screenshot(&request)?.0 {
                if let ToolContent::Png(png) = content {
                    let file = path.with_file_name(IMAGE_FILE);
                    std::fs::write(&file, &png)
                        .map_err(|e| format!("« {} » : {e}", file.display()))?;
                    IMAGE_FILE.clone_into(&mut sheet.image);
                    images.push(ToolContent::Png(png));
                }
            }
        }
        sheet.read_image(&path).map_err(text)?;
        if sheet != before {
            sheet.save(&path).map_err(text)?;
        }
        let value = serde_json::to_value(&sheet).map_err(text)?;
        let (page, summary) = reply(&value, format!("page de « {} »", sheet.title))?;
        images.extend(page);
        Ok((images, summary))
    }

    fn publish_prepare(&mut self, args: &Map<String, Value>) -> Out {
        let (path, _) = project_of(self.assets_root, args)?;
        let mut sheet = PageSheet::open(&path).map_err(text)?;
        if let Some(name) = args.get("visibility").and_then(Value::as_str) {
            sheet.visibility = Visibility::parse(name).map_err(text)?;
        }
        let desk = publish_desk(&mut self.engine.world);
        desk.prepare(&path, &sheet, args.get("service").and_then(Value::as_str))
            .map_err(text)?;
        reply(&state_value(&desk), state_text(&desk.state()))
    }

    fn publish_game(&mut self, args: &Map<String, Value>) -> Out {
        let desk = publish_desk(&mut self.engine.world);
        let request = arg_str(args, "request")?;
        let state = desk.state();
        if let State::Waiting { plan } = &state {
            if !plan.check.ready() {
                return Err(state_text(&state));
            }
            if desk.asks_in_window() {
                return Err(format!(
                    "rien n'est parti : la réponse appartient à la personne, dans la fenêtre \
                     « Publier » de l'éditeur. Lui dire : {}",
                    plan.summary()
                ));
            }
            if !confirmed(args) {
                return Err(format!(
                    "confirmation requise. Montrer ceci à la personne et attendre son oui, puis \
                     rappeler publish_game avec \"confirm\": true : {}",
                    plan.summary()
                ));
            }
        }
        desk.confirm(request).map_err(text)?;
        reply(&state_value(&desk), state_text(&desk.state()))
    }

    fn publish_status(&mut self, args: &Map<String, Value>) -> Out {
        let desk = publish_desk(&mut self.engine.world);
        let mut value = state_value(&desk);
        let mut summary = state_text(&desk.state());
        if args.get("online").and_then(Value::as_bool) == Some(true) {
            let (path, _) = project_of(self.assets_root, args)?;
            let (_, game) = desk.published(&path).map_err(text)?;
            summary = format!(
                "{summary} ; « {} » : {} ({})",
                game.title, game.link, game.state
            );
            value["published"] = serde_json::to_value(&game).map_err(text)?;
        }
        reply(&value, summary)
    }

    fn publish_version(&mut self, args: &Map<String, Value>) -> Out {
        let (path, _) = project_of(self.assets_root, args)?;
        let desk = publish_desk(&mut self.engine.world);
        let (service, game) = desk.published(&path).map_err(text)?;
        let wanted = args
            .get("version")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("« version » doit être un numéro de version")?;
        if !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {} » passe de la version {} à la version {wanted} pour \
                 tous ses joueurs. Rappelez publish_version avec \"confirm\": true",
                game.title, game.live
            ));
        }
        describe(&service.roll_back(&game.game, wanted).map_err(text)?)
    }

    fn publish_visibility(&mut self, args: &Map<String, Value>) -> Out {
        let (path, _) = project_of(self.assets_root, args)?;
        let wanted = Visibility::parse(arg_str(args, "visibility")?).map_err(text)?;
        let desk = publish_desk(&mut self.engine.world);
        let (service, game) = desk.published(&path).map_err(text)?;
        let wider = wanted > game.visibility;
        if wider && desk.asks_in_window() {
            return Err(
                "rien n'a changé : ouvrir le jeu à plus de monde se décide dans la fenêtre \
                 « Publier » de l'éditeur. Régler `visibility` avec publish_prepare y affiche la \
                 demande"
                    .to_owned(),
            );
        }
        if !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {} » devient « {} ». Rappelez publish_visibility avec \
                 \"confirm\": true",
                game.title,
                wanted.label()
            ));
        }
        let changed = service.set_visibility(&game.game, wanted).map_err(text)?;
        let mut sheet = PageSheet::open(&path).map_err(text)?;
        sheet.visibility = wanted;
        sheet.save(&path).map_err(text)?;
        describe(&changed)
    }

    fn publish_remove(&mut self, args: &Map<String, Value>) -> Out {
        let (path, _) = project_of(self.assets_root, args)?;
        let desk = publish_desk(&mut self.engine.world);
        if !confirmed(args) {
            let (_, game) = desk.published(&path).map_err(text)?;
            return Err(format!(
                "confirmation requise : « {} » et ses {} version(s) quittent {}. Rappelez \
                 publish_remove avec \"confirm\": true",
                game.title,
                game.versions.len(),
                game.link
            ));
        }
        let game = desk.unpublish(&path).map_err(text)?;
        reply(
            &json!({ "removed": game.game, "link": game.link }),
            format!("« {} » n'est plus en ligne", game.title),
        )
    }

    fn publish_export(&mut self, args: &Map<String, Value>) -> Out {
        let (path, _) = project_of(self.assets_root, args)?;
        let desk = publish_desk(&mut self.engine.world);
        let address = args.get("address").and_then(Value::as_str);
        let summary = export_page(&desk, &path, address)?;
        reply(&json!({ "folder": page_dir(&path) }), summary)
    }
}
