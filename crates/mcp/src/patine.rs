//! Outils MCP de Patine (phase 172) : matières par graphes de nœuds.
//!
//! `patine_from_text` part d'une phrase, `patine_import` d'un fichier de Material Maker ;
//! `patine_nodes`, `patine_read` et `patine_edit` cherchent, montrent et modifient les nœuds ;
//! `patine_apply` pose la matière sur des objets, `patine_preview` la montre, `patine_export`
//! l'écrit en `.ptex`.
//!
//! Le fichier `.sepatine` passe par `Command` (annulable). Ses images PNG, qui s'en déduisent,
//! sont écrites à côté, et refaites par le jeu si le fichier change.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use se_command::{Command, EntityId, entity_by_id};
use se_ecs::{Material3d, Patine, PatinePlacement, is_patine_file, patine_folder};
use se_patine::document::{Control, Document, find};
use se_patine::files::{self, Baked};
use se_patine::graph::{Graph, Port};
use se_patine::library::library;
use se_patine::program::{Map as Picture, Program};
use se_patine::{preview, recipes};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Outils de ce module (pour le catalogue).
pub(crate) const TOOLS: &[&str] = &[
    "patine_from_text",
    "patine_import",
    "patine_nodes",
    "patine_read",
    "patine_edit",
    "patine_apply",
    "patine_preview",
    "patine_export",
];

/// Modèles intégrés arrondis, dont les coordonnées de texture conviennent mieux.
const ROUND: [&str; 3] = ["@sphere", "@planete_bleue", "@planete_grise"];
/// Côté de l'aperçu renvoyé.
const PREVIEW: u32 = 512;

#[allow(clippy::too_many_lines)]
pub(crate) fn defs() -> Vec<ToolDef> {
    let ids = || json!({ "type": "array", "items": { "type": "integer" }, "description": "Entités (Model3d) qui portent la matière" });
    let file = || json!({ "type": "string", "description": "Fichier .sepatine, relatif aux assets (ex. matieres/mur.sepatine)" });
    let values = || json!({ "type": "object", "additionalProperties": { "type": "number" }, "description": "Réglages simples, de 0 à 1 : wet (humidité), dirt (saleté), wear (usure), rust (rouille), moss (mousse), snow (neige)…" });
    vec![
        ToolDef {
            name: "patine_from_text",
            description: "Patine : crée une matière réaliste (couleur, relief, rugosité, métal, ombres) à partir d'une phrase FR ou EN : « mur de briques mouillé », « vieux pavés moussus », « toit de tuiles enneigé », « rusty spaceship panels ». Matières : briques, pierres, pavés, galets, carrelage, planches, parquet, béton, crépi, goudron, marbre, roche, métal, panneaux, or, cuivre, tuiles, ardoise, écailles, herbe, paille, terre, sable, neige, glace, lave, tissu, jean, cuir. États : mouillé, sale, usé, rouillé, moussu, enneigé (« très », « un peu »), couleurs, clair/foncé, grand/petit, brillant/mat. Avec `ids`, la pose sur ces objets à sa taille réelle. Renvoie un aperçu éclairé. Annulable.",
            schema: object(
                json!({
                    "text": { "type": "string" },
                    "file": { "type": "string", "description": "Fichier à créer ; défaut : matieres/<phrase>.sepatine" },
                    "ids": ids(),
                    "resolution": { "type": "integer", "enum": [256, 512, 1024, 2048, 4096], "description": "Pixels par côté (défaut 1024)" },
                    "meters": { "type": "number", "description": "Côté réel couvert par l'image, en mètres" },
                    "depth": { "type": "number", "minimum": 0, "description": "Vrai creux, en mètres, entre le haut des pierres et le fond des joints (défaut : celui de la matière, ex. 0.03 pour des pavés ; 0 : aucun)" },
                    "confirm": { "type": "boolean", "description": "Obligatoire pour remplacer un fichier existant" }
                }),
                &["text"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "patine_import",
            description: "Patine : ouvre une matière de Material Maker (.ptex) et l'enregistre en .sepatine. Donner `source` (fichier .ptex dans les assets) ou `content` (texte JSON du .ptex). Les réglages mis en avant par son auteur deviennent des réglages simples. Vérifier la licence de la matière avant de la distribuer dans un jeu. Renvoie l'aperçu et ce qui n'a pas pu être calculé. Annulable.",
            schema: object(
                json!({
                    "file": file(),
                    "source": { "type": "string" },
                    "content": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["file"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "patine_nodes",
            description: "Patine : catalogue des nœuds. Avec `search` (mots FR ou EN : « brique », « bruit », « mélanger », « noise »), liste les nœuds proches ; avec `name`, donne ses entrées, sorties et réglages (type, limites, choix). Sans rien : tous les noms rangés par famille.",
            schema: object(
                json!({
                    "search": { "type": "string" },
                    "name": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "patine_read",
            description: "Patine : contenu d'une matière : réglages simples, nœuds (type, réglages), liens, taille réelle. `inside` : contenu d'un sous-graphe.",
            schema: object(
                json!({ "file": file(), "inside": { "type": "string" } }),
                &["file"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "patine_edit",
            description: "Patine : modifie une matière par une liste d'actions, toutes appliquées ou aucune, puis renvoie l'aperçu. `file` absent du disque : une matière vide (nœud « Material ») est créée. Actions (`do`) : add {type, name?, params?, position?, inside?} ; remove {node} ; move {node, position: [x, y]} (place dans le dessin) ; connect {from, from_port?, to, to_port?} (port : numéro ou nom, ex. to: \"Material\", to_port: \"albedo\") ; disconnect {node, port} ; set {node, params} ; value {name, value} (réglage simple) ; control {name, label?, value?, min?, max?, targets: [{node, param, from, to}]} (crée ou remplace un réglage simple) ; remove_control {name} ; settings {meters?, depth?, resolution?, description?} (depth : vrai creux en mètres, vu de près, tiré de l'entrée depth du nœud Material ; 0 : aucun). Entrées du nœud Material : albedo, metallic, roughness, emission, normal, ao, depth, opacity. Relief : relier une hauteur à normal_map2 puis à normal ; pour un vrai creux, relier aussi son inverse (nœud math, A-B avec A = 1) à depth. Un seul undo.",
            schema: object(
                json!({
                    "file": file(),
                    "actions": { "type": "array", "minItems": 1, "maxItems": 200, "items": {
                        "type": "object",
                        "properties": { "do": { "type": "string", "enum": ["add", "remove", "move", "connect", "disconnect", "set", "value", "control", "remove_control", "settings"] } },
                        "required": ["do"]
                    } }
                }),
                &["file", "actions"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "patine_apply",
            description: "Patine : pose une matière sur des objets 3D (Material3d.patine), à sa taille réelle : une brique garde sa taille sur un petit mur comme sur un grand. `values` change ses réglages simples pour ces objets seulement ; un script peut aussi les changer pendant la partie (la pluie mouille le mur). `meters` : taille réelle de l'image. `placement` : meters (défaut) ou model (coordonnées de texture du modèle, pour un objet arrondi ; défaut de @sphere). `part` : nom du seul matériau du modèle à remplacer. `file: null` retire la matière. Annulable.",
            schema: object(
                json!({
                    "ids": ids(),
                    "file": { "type": ["string", "null"], "description": "Fichier .sepatine ou .ptex" },
                    "values": values(),
                    "meters": { "type": "number", "minimum": 0 },
                    "placement": { "type": "string", "enum": ["meters", "model"] },
                    "part": { "type": "string" }
                }),
                &["ids", "file"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "patine_preview",
            description: "Patine : image d'une matière. Par défaut une plaque éclairée ; `map` montre une carte seule (color, normal, surface = occlusion/rugosité/métal, emission, height) ; `node` (et `output`) montre la sortie d'un nœud, pour comprendre ou mettre au point un graphe. `values` essaie des réglages simples sans rien écrire.",
            schema: object(
                json!({
                    "file": file(),
                    "map": { "type": "string", "enum": ["lit", "color", "normal", "surface", "emission", "height"] },
                    "node": { "type": "string" },
                    "output": { "type": "integer", "minimum": 0 },
                    "values": values(),
                    "size": { "type": "integer", "minimum": 64, "maximum": 1024 }
                }),
                &["file"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "patine_export",
            description: "Patine : écrit une matière en .ptex, pour l'ouvrir dans Material Maker. Annulable.",
            schema: object(
                json!({
                    "file": file(),
                    "to": { "type": "string", "description": "Fichier .ptex à écrire, relatif aux assets" },
                    "confirm": { "type": "boolean" }
                }),
                &["file", "to"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

fn text_of(e: &se_patine::PatineError) -> String {
    e.to_string()
}

/// Nom de fichier tiré d'une phrase.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        match c {
            'à' | 'â' | 'ä' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'î' | 'ï' => out.push('i'),
            'ô' | 'ö' => out.push('o'),
            'ù' | 'û' | 'ü' => out.push('u'),
            'ç' => out.push('c'),
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ if out.ends_with('-') || out.is_empty() => {}
            _ => out.push('-'),
        }
        if out.len() >= 48 {
            break;
        }
    }
    let out = out.trim_matches('-');
    if out.is_empty() { "matiere" } else { out }.to_owned()
}

fn ports(list: &[Port]) -> Value {
    (list.iter().enumerate())
        .map(|(i, p)| {
            let mut out = json!({ "port": i, "type": p.kind });
            for (key, text) in [("name", &p.name), ("description", &p.shortdesc)] {
                if !text.is_empty() {
                    out[key] = json!(text);
                }
            }
            out
        })
        .collect()
}

fn params(graph: &Graph, id: usize) -> Value {
    (graph.params(id).into_iter())
        .map(|p| {
            let mut out =
                json!({ "name": p.name, "type": p.kind, "value": graph.value(id, &p.name) });
            if !p.label.is_empty() {
                out["label"] = json!(p.label);
            }
            for (key, limit) in [("min", p.min), ("max", p.max)] {
                if let Some(limit) = limit {
                    out[key] = json!(limit);
                }
            }
            if !p.values.is_empty() {
                out["choices"] = (p.values.iter()).map(|c| json!(c.name)).collect();
            }
            out
        })
        .collect()
}

fn details(name: &str) -> Result<Value, String> {
    let found = (library().describe(name)).ok_or_else(|| library().missing(name))?;
    let graph = Graph::single(&json!({ "type": name, "name": name })).map_err(|e| text_of(&e))?;
    Ok(json!({
        "name": found.name,
        "label": found.label,
        "place": found.place,
        "description": found.description,
        "inputs": ports(&graph.inputs(0)),
        "outputs": ports(&graph.outputs(0)),
        "params": params(&graph, 0),
    }))
}

fn control_list(controls: &[Control]) -> Value {
    (controls.iter())
        .map(|c| json!({ "name": c.name, "label": c.label, "value": c.value, "min": c.min, "max": c.max }))
        .collect()
}

fn read_values(
    args: &Map<String, Value>,
    document: &Document,
) -> Result<BTreeMap<String, f32>, String> {
    let mut out = BTreeMap::new();
    for (name, value) in args
        .get("values")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        document.control(name).map_err(|e| text_of(&e))?;
        let value =
            (value.as_f64()).ok_or_else(|| format!("« values.{name} » : nombre attendu"))?;
        out.insert(name.clone(), value as f32);
    }
    Ok(out)
}

/// Applique une action de `patine_edit`.
fn act(document: &mut Document, action: &Map<String, Value>) -> Result<String, String> {
    let port = |key: &str| action.get(key).cloned().unwrap_or(Value::Null);
    let empty = Map::new();
    let given = action
        .get("params")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let number = |key: &str| action.get(key).and_then(Value::as_f64).map(|v| v as f32);
    let position = match action.get("position") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            serde_json::from_value::<[f64; 2]>(v.clone())
                .map_err(|_| format!("« position » : [x, y] attendu, reçu {v}"))?,
        ),
    };
    match arg_str(action, "do")? {
        "add" => {
            let name = document
                .add_node(
                    action.get("inside").and_then(Value::as_str).unwrap_or(""),
                    arg_str(action, "type")?,
                    action.get("name").and_then(Value::as_str),
                    given,
                    position,
                )
                .map_err(|e| text_of(&e))?;
            Ok(format!("nœud « {name} » ajouté"))
        }
        "remove" => {
            let node = arg_str(action, "node")?;
            document.remove_node(node).map_err(|e| text_of(&e))?;
            Ok(format!("nœud « {node} » retiré"))
        }
        "move" => {
            let node = arg_str(action, "node")?;
            let position = position.ok_or("« position » : [x, y] manquant")?;
            document
                .move_node(node, position)
                .map_err(|e| text_of(&e))?;
            Ok(format!("nœud « {node} » déplacé"))
        }
        "connect" => {
            let (from, to) = (arg_str(action, "from")?, arg_str(action, "to")?);
            document
                .connect((from, &port("from_port")), (to, &port("to_port")))
                .map_err(|e| text_of(&e))?;
            Ok(format!("« {from} » relié à « {to} »"))
        }
        "disconnect" => {
            let node = arg_str(action, "node")?;
            document
                .disconnect(node, &port("port"))
                .map_err(|e| text_of(&e))?;
            Ok(format!("entrée de « {node} » débranchée"))
        }
        "set" => {
            let node = arg_str(action, "node")?;
            if given.is_empty() {
                return Err("« params » manquant : {\"réglage\": valeur}".to_owned());
            }
            for (param, value) in given {
                document
                    .set_param(node, param, value.clone())
                    .map_err(|e| text_of(&e))?;
            }
            Ok(format!("« {node} » réglé"))
        }
        "value" => {
            let name = arg_str(action, "name")?;
            let value = number("value").ok_or("« value » (nombre) manquant")?;
            let known = document.control(name).map_err(|e| text_of(&e))?;
            if !(known.min..=known.max).contains(&value) {
                return Err(format!(
                    "« {name} » : {value} reçu, entre {} et {} attendu",
                    known.min, known.max
                ));
            }
            for control in document.controls.iter_mut().filter(|c| c.name == name) {
                control.value = value;
            }
            Ok(format!("réglage « {name} » à {value}"))
        }
        "control" => {
            let mut data = action.clone();
            data.remove("do");
            let control: Control = serde_json::from_value(Value::Object(data))
                .map_err(|e| format!("réglage simple invalide : {e}"))?;
            let name = control.name.clone();
            document.controls.retain(|c| c.name != name);
            document.controls.push(control);
            Ok(format!("réglage simple « {name} » défini"))
        }
        "remove_control" => {
            let name = arg_str(action, "name")?;
            document.control(name).map_err(|e| text_of(&e))?;
            document.controls.retain(|c| c.name != name);
            Ok(format!("réglage simple « {name} » retiré"))
        }
        "settings" => {
            if let Some(meters) = number("meters") {
                // Le creux garde ses proportions.
                if document.meters > 0.0 {
                    document.depth *= meters / document.meters;
                }
                document.meters = meters;
            }
            if let Some(depth) = number("depth") {
                document.depth = depth;
            }
            if let Some(resolution) = action.get("resolution").and_then(Value::as_u64) {
                document.resolution = u32::try_from(resolution).unwrap_or(u32::MAX);
            }
            if let Some(text) = action.get("description").and_then(Value::as_str) {
                text.clone_into(&mut document.description);
            }
            Ok("matière réglée".to_owned())
        }
        other => Err(format!(
            "action « {other} » inconnue ; actions : add, remove, move, connect, disconnect, set, value, control, remove_control, settings"
        )),
    }
}

impl ToolContext<'_> {
    /// Exécute un outil Patine ; `None` si `name` n'en est pas un.
    pub(crate) fn call_patine(
        &mut self,
        client: &str,
        name: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match name {
            "patine_from_text" => self.patine_from_text(client, args),
            "patine_import" => self.patine_import(client, args),
            "patine_nodes" => patine_nodes(args),
            "patine_read" => self.patine_read(args),
            "patine_edit" => self.patine_edit(client, args),
            "patine_apply" => self.patine_apply(client, args),
            "patine_preview" => self.patine_preview(args),
            "patine_export" => self.patine_export(client, args),
            _ => return None,
        })
    }

    /// Chemin complet d'un fichier de matière existant.
    fn patine_path(&self, file: &str) -> Result<PathBuf, String> {
        if !is_patine_file(file) {
            return Err(format!("« {file} » : fichier .sepatine ou .ptex attendu"));
        }
        let extension = file.rsplit_once('.').map_or("", |f| f.1);
        let path = safe_path(self.assets_root, file, extension)?;
        if path.is_file() {
            return Ok(path);
        }
        let known = files::list(self.assets_root);
        Err(format!(
            "matière « {file} » introuvable ; matières du projet : {}",
            if known.is_empty() {
                "aucune (en créer une avec patine_from_text)".to_owned()
            } else {
                known.join(", ")
            }
        ))
    }

    fn patine_document(&self, file: &str) -> Result<Document, String> {
        files::read(&self.patine_path(file)?).map_err(|e| text_of(&e))
    }

    /// Commandes qui posent une matière sur ces objets. `chosen` : la façon de la poser est donnée.
    fn wear(
        &mut self,
        ids: &[EntityId],
        chosen: bool,
        change: impl Fn(&mut Material3d),
    ) -> Result<Vec<Command>, String> {
        se_command::assign_ids(&mut self.engine.world, &self.engine.registry);
        let world = &mut self.engine.world;
        ids.iter()
            .map(|id| {
                let entity = entity_by_id(world, *id).map_err(|e| e.to_string())?;
                let Some(model) = world.get::<se_ecs::Model3d>(entity) else {
                    return Err(format!(
                        "l'entité {id} n'a pas de Model3d : une matière se pose sur un objet 3D"
                    ));
                };
                // Face par face, une boule montrerait les limites des faces.
                let round = !chosen && ROUND.contains(&model.model.as_str());
                let mut material = world.get::<Material3d>(entity).cloned().unwrap_or_default();
                change(&mut material);
                if let Some(patine) = material.patine.as_mut().filter(|_| round) {
                    patine.placement = PatinePlacement::Model;
                }
                material.validate()?;
                Ok(Command::SetComponent {
                    id: *id,
                    name: "Material3d".into(),
                    value: serde_json::to_value(&material).map_err(|e| e.to_string())?,
                })
            })
            .collect()
    }

    /// Écrit la matière et ses images ; renvoie l'aperçu et les avertissements.
    fn save_patine(
        &mut self,
        client: &str,
        tool: &str,
        (file, document): (&str, &Document),
        mut commands: Vec<Command>,
    ) -> Result<(Option<Arc<Baked>>, Vec<String>), String> {
        document.check().map_err(|e| text_of(&e))?;
        let path = safe_path(self.assets_root, file, "sepatine")?;
        // Calculée d'abord : un graphe refusé par la carte graphique ne remplace pas le fichier.
        let baked = files::bake(document, &BTreeMap::new(), self.assets_root);
        let (baked, mut warnings) = match baked {
            Ok(baked) => {
                let warnings = baked.warnings.clone();
                (Some(baked), warnings)
            }
            Err(e @ se_patine::PatineError::Gpu(_)) => (None, vec![text_of(&e)]),
            Err(e) => return Err(text_of(&e)),
        };
        commands.insert(
            0,
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(document.write().map_err(|e| text_of(&e))?.into_bytes()),
            },
        );
        self.execute(
            client,
            tool,
            Command::Batch {
                label: format!("matière {file}"),
                commands,
            },
        )?;
        let folder = files::folder(&path);
        if let Some(baked) = &baked
            && files::sheet(&folder).as_ref() != Some(&baked.sheet)
            && let Err(e) = files::write(&folder, baked)
        {
            warnings.push(format!("images non enregistrées : {e}"));
        }
        Ok((baked, warnings))
    }

    fn ids(args: &Map<String, Value>) -> Result<Vec<EntityId>, String> {
        match args.get("ids") {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(v) => serde_json::from_value::<Vec<u64>>(v.clone())
                .map(|ids| ids.into_iter().map(EntityId).collect())
                .map_err(|_| format!("« ids » : liste d'entiers attendue, reçu {v}")),
        }
    }

    fn patine_from_text(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = arg_str(args, "text")?;
        let mut made = recipes::from_text(text).map_err(|e| text_of(&e))?;
        if let Some(meters) = args.get("meters").and_then(Value::as_f64) {
            // Le creux garde ses proportions.
            made.document.depth *= meters as f32 / made.document.meters;
            made.document.meters = meters as f32;
        }
        if let Some(depth) = args.get("depth").and_then(Value::as_f64) {
            made.document.depth = depth as f32;
        }
        if let Some(resolution) = args.get("resolution").and_then(Value::as_u64) {
            made.document.resolution = u32::try_from(resolution).unwrap_or(u32::MAX);
        }
        let file = match args.get("file").and_then(Value::as_str) {
            Some(file) => file.to_owned(),
            None => format!("matieres/{}.sepatine", slug(text)),
        };
        self.new_file(&file, "sepatine", "patine_from_text", args)?;
        let commands = self.wear(&Self::ids(args)?, false, |m| {
            m.patine = Some(Patine {
                file: file.clone(),
                ..Patine::default()
            });
        })?;
        let count = commands.len();
        let (baked, warnings) = self.save_patine(
            client,
            "patine_from_text",
            (&file, &made.document),
            commands,
        )?;
        let out = json!({
            "file": file,
            "images": patine_folder(&file),
            "recipe": made.label,
            "understood": made.understood,
            "meters": made.document.meters,
            "depth": made.document.depth,
            "controls": control_list(&made.document.controls),
            "applied_to": count,
            "warnings": warnings,
            "next": "patine_apply pour la poser, patine_edit pour la régler, screenshot pour la voir dans la scène",
        });
        shown(
            baked.as_deref(),
            &out,
            format!(
                "matière « {} » écrite dans {file}, posée sur {count} objet(s)",
                made.label
            ),
        )
    }

    fn new_file(
        &self,
        file: &str,
        extension: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Result<PathBuf, String> {
        let path = safe_path(self.assets_root, file, extension)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {file} » existe déjà. Rappeler {tool} avec \"confirm\": true pour le remplacer, ou donner un autre fichier"
            ));
        }
        Ok(path)
    }

    fn patine_import(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let file = arg_str(args, "file")?;
        self.new_file(file, "sepatine", "patine_import", args)?;
        let document = match (args.get("source"), args.get("content")) {
            (Some(Value::String(source)), None) => self.patine_document(source)?,
            (None, Some(Value::String(content))) => {
                Document::read(content).map_err(|e| text_of(&e))?
            }
            _ => {
                return Err(
                    "donner « source » (fichier .ptex des assets) ou « content » (son texte), pas les deux"
                        .to_owned(),
                );
            }
        };
        let (baked, warnings) =
            self.save_patine(client, "patine_import", (file, &document), Vec::new())?;
        let out = json!({
            "file": file,
            "images": patine_folder(file),
            "controls": control_list(&document.controls),
            "warnings": warnings,
        });
        shown(
            baked.as_deref(),
            &out,
            format!("matière importée dans {file}"),
        )
    }

    fn patine_read(&mut self, args: &Map<String, Value>) -> Out {
        let file = arg_str(args, "file")?;
        let inside = args.get("inside").and_then(Value::as_str).unwrap_or("");
        let document = self.patine_document(file)?;
        let graph = document.graph(&BTreeMap::new()).map_err(|e| text_of(&e))?;
        let at = if inside.is_empty() {
            0
        } else {
            find(&graph, inside).map_err(|e| text_of(&e))?
        };
        let links = graph
            .links(at)
            .ok_or_else(|| format!("« {inside} » n'est pas un sous-graphe"))?;
        let nodes: Vec<Value> = (links.order.iter())
            .map(|id| {
                let node = &graph.nodes[*id];
                let set: Map<String, Value> = (graph.params(*id).into_iter())
                    .map(|p| (p.name.clone(), graph.value(*id, &p.name)))
                    .collect();
                json!({
                    "name": node.name,
                    "type": if node.library.is_empty() { node.label.as_str() } else { node.library.as_str() },
                    "params": set,
                })
            })
            .collect();
        let mut wires: Vec<String> = (links.sources.iter())
            .map(|((to, b), (from, a))| format!("{from}:{a} -> {to}:{b}"))
            .collect();
        wires.sort();
        let count = nodes.len();
        let out = json!({
            "file": file,
            "description": document.description,
            "meters": document.meters,
            "depth": document.depth,
            "resolution": document.resolution,
            "controls": document.controls,
            "nodes": nodes,
            "links": wires,
        });
        Ok((vec![json_text(&out)], format!("{file} : {count} nœud(s)")))
    }

    fn patine_edit(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let file = arg_str(args, "file")?;
        let actions = (args.get("actions").and_then(Value::as_array))
            .filter(|a| !a.is_empty())
            .ok_or("« actions » : liste d'actions attendue, ex. [{\"do\": \"value\", \"name\": \"wet\", \"value\": 0.8}]")?;
        let mut document = if safe_path(self.assets_root, file, "sepatine")?.is_file() {
            self.patine_document(file)?
        } else {
            Document::empty()
        };
        let mut done = Vec::new();
        for (i, action) in actions.iter().enumerate() {
            let action = (action.as_object())
                .ok_or_else(|| format!("action {} : un objet est attendu, reçu {action}", i + 1))?;
            done.push(
                act(&mut document, action)
                    .map_err(|e| format!("action {} : {e}. Rien n'a été modifié", i + 1))?,
            );
        }
        let (baked, warnings) =
            self.save_patine(client, "patine_edit", (file, &document), Vec::new())?;
        let out = json!({ "file": file, "done": done, "warnings": warnings,
                          "controls": control_list(&document.controls) });
        shown(
            baked.as_deref(),
            &out,
            format!("{file} : {} action(s) appliquée(s)", done.len()),
        )
    }

    fn patine_apply(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let ids = Self::ids(args)?;
        if ids.is_empty() {
            return Err("« ids » : au moins une entité".to_owned());
        }
        let file = args.get("file").and_then(Value::as_str);
        let patine = match file {
            None => None,
            Some(file) => {
                let document = self.patine_document(file)?;
                let values = read_values(args, &document)?;
                Some((
                    Patine {
                        file: file.to_owned(),
                        meters: (args.get("meters").and_then(Value::as_f64)).unwrap_or(0.0) as f32,
                        values,
                        placement: match args.get("placement").and_then(Value::as_str) {
                            None | Some("meters") => PatinePlacement::Meters,
                            Some("model") => PatinePlacement::Model,
                            Some(other) => {
                                return Err(format!(
                                    "placement « {other} » inconnu ; choix : meters, model"
                                ));
                            }
                        },
                        part: (args.get("part").and_then(Value::as_str))
                            .unwrap_or("")
                            .to_owned(),
                    },
                    document,
                ))
            }
        };
        let commands = self.wear(&ids, args.contains_key("placement"), |m| {
            m.patine = patine.as_ref().map(|p| p.0.clone());
        })?;
        let count = commands.len();
        self.execute(
            client,
            "patine_apply",
            Command::Batch {
                label: format!("matière sur {count} objet(s)"),
                commands,
            },
        )?;
        let Some((patine, document)) = patine else {
            return Ok((
                vec![json_text(&json!({ "applied_to": count, "file": null }))],
                format!("matière retirée de {count} objet(s)"),
            ));
        };
        // Images prêtes pour la prochaine capture.
        let baked = files::bake(&document, &patine.values, self.assets_root);
        let warnings: Vec<String> = match &baked {
            Ok(b) => b.warnings.clone(),
            Err(e) => vec![text_of(e)],
        };
        let out = json!({ "applied_to": count, "patine": patine, "warnings": warnings });
        shown(
            baked.ok().as_deref(),
            &out,
            format!("matière {} posée sur {count} objet(s)", patine.file),
        )
    }

    fn patine_preview(&mut self, args: &Map<String, Value>) -> Out {
        let file = arg_str(args, "file")?;
        let document = self.patine_document(file)?;
        let values = read_values(args, &document)?;
        let size = args
            .get("size")
            .and_then(Value::as_u64)
            .unwrap_or(u64::from(PREVIEW));
        let size = u32::try_from(size).unwrap_or(PREVIEW).clamp(64, 1024);
        let (image, what) = if let Some(node) = args.get("node").and_then(Value::as_str) {
            let graph = document.graph(&values).map_err(|e| text_of(&e))?;
            let id = find(&graph, node).map_err(|e| text_of(&e))?;
            let output = args.get("output").and_then(Value::as_u64).unwrap_or(0) as usize;
            let outputs = graph.outputs(id);
            if output >= outputs.len() {
                return Err(format!(
                    "« {node} » n'a pas de sortie {output} ; sorties : {}",
                    ports(&outputs)
                ));
            }
            let program = Program::preview(&graph, (id, output)).map_err(|e| text_of(&e))?;
            let assets = self.assets_root;
            let mut maps = files::with_gpu(|b| {
                b.run(&program, size, &|path| files::project_image(assets, path))
            })
            .map_err(|e| text_of(&e))?;
            let image = (maps.remove(&Picture::Color)).ok_or("aperçu vide")?;
            (image, format!("sortie {output} de « {node} »"))
        } else {
            let baked =
                files::bake(&document, &values, self.assets_root).map_err(|e| text_of(&e))?;
            let wanted = args.get("map").and_then(Value::as_str).unwrap_or("lit");
            let image = if wanted == "lit" {
                preview::lit(&baked, size)
            } else {
                let image = (baked.maps.iter())
                    .find(|(m, _)| m.name() == wanted)
                    .map(|(_, image)| image)
                    .ok_or_else(|| {
                        format!(
                            "carte « {wanted} » absente ; cartes de cette matière : lit, {}",
                            baked.sheet.maps.join(", ")
                        )
                    })?;
                let mut small = image::imageops::resize(
                    image,
                    size,
                    size,
                    image::imageops::FilterType::Triangle,
                );
                for p in small.pixels_mut() {
                    if wanted == "height" {
                        p.0 = [p.0[0], p.0[0], p.0[0], 255];
                    }
                    p.0[3] = 255;
                }
                small
            };
            (image, wanted.to_owned())
        };
        let png = preview::png(&image).map_err(|e| text_of(&e))?;
        let summary = format!("aperçu de {file} ({what})");
        Ok((
            vec![ToolContent::Png(png), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn patine_export(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (file, to) = (arg_str(args, "file")?, arg_str(args, "to")?);
        let document = self.patine_document(file)?;
        let path = self.new_file(to, "ptex", "patine_export", args)?;
        let text = serde_json::to_string_pretty(&document.to_ptex()).map_err(|e| e.to_string())?;
        self.execute(
            client,
            "patine_export",
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(text.into_bytes()),
            },
        )?;
        Ok((
            vec![json_text(&json!({ "ok": true, "file": to }))],
            format!("{file} exporté dans {to}"),
        ))
    }
}

fn patine_nodes(args: &Map<String, Value>) -> Out {
    if let Some(name) = args.get("name").and_then(Value::as_str) {
        return Ok((vec![json_text(&details(name)?)], format!("nœud « {name} »")));
    }
    let query = args.get("search").and_then(Value::as_str).unwrap_or("");
    if query.trim().is_empty() {
        let mut places: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for node in library().search("", usize::MAX) {
            let place = node.place.split('/').next().unwrap_or("").to_owned();
            places.entry(place).or_default().push(node.name);
        }
        let count: usize = places.values().map(Vec::len).sum();
        return Ok((vec![json_text(&json!(places))], format!("{count} nœuds")));
    }
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(15) as usize;
    let found: Vec<Value> = (library().search(query, limit).into_iter())
        .map(|n| json!({ "name": n.name, "label": n.label, "place": n.place, "description": n.description }))
        .collect();
    if found.is_empty() {
        return Err(library().missing(query));
    }
    let summary = format!("{} nœud(s) pour « {query} »", found.len());
    Ok((vec![json_text(&json!(found))], summary))
}

fn shown(baked: Option<&Baked>, out: &Value, summary: String) -> Out {
    let mut content = Vec::new();
    if let Some(baked) = baked {
        content.push(ToolContent::Png(
            preview::png(&preview::lit(baked, PREVIEW)).map_err(|e| text_of(&e))?,
        ));
    }
    content.push(json_text(out));
    Ok((content, summary))
}
