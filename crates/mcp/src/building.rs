//! Phase 29 : outils MCP du monde modifiable (construction, meubles, sol, plantes, arbres,
//! propriétés, clés). Chaque outil construit une [`BuildRequest`], la fait **valider** par
//! `se_building::plan` (mêmes règles que pour un joueur : soutien, collisions, permissions,
//! coûts) puis exécute la [`se_command::Command`] obtenue via l'historique : tout est
//! annulable (`undo`) et journalisé. `as` (facultatif) agit au nom d'un joueur pour tester
//! ses droits ; sans `as`, l'IA agit comme le serveur (tous les droits).

use se_building::{Actor, BuildRequest, ObjectKind, WorldObjects};
use se_command::Command;
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, confirmed, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

const AS_PROP: &str = "Nom du joueur au nom duquel agir (droits vérifiés comme pour lui) ; absent = le serveur (tous les droits).";

fn def(
    name: &'static str,
    hints: ToolHints,
    description: &'static str,
    props: Value,
    req: &[&str],
) -> ToolDef {
    let mut props = props;
    if let Value::Object(map) = &mut props {
        map.insert(
            "as".to_owned(),
            json!({ "type": "string", "description": AS_PROP }),
        );
    }
    ToolDef {
        name,
        description,
        schema: object(props, req),
        permission: Permission::Scenes,
        hints,
    }
}

/// Définitions des outils du monde modifiable.
pub(crate) fn defs() -> Vec<ToolDef> {
    let uid = json!({ "type": "integer", "minimum": 1 });
    vec![
        def(
            "build_place",
            ToolHints::CHANGE,
            "Pose une pièce de construction sur la grille de 3 m (niveaux de 3 m). `kind` : foundation (niveau 0), floor / roof (niveau ≥ 1, portés par un mur en dessous ou prolongeant d'une case un sol porté), wall / door / window (sur un bord de case : `rotation` = côté, 0 = +Z, 1 = +X, 2 = −Z, 3 = −X ; posés sur une fondation/un sol ou sur un mur), stairs (sur une fondation/un sol). `cell` = [x, niveau, z] ; la case couvre [3x, 3x+3[ × [3z, 3z+3[. Refus lisible si non soutenu, occupé ou interdit. Annulable.",
            json!({
                "kind": { "type": "string", "enum": ["foundation", "floor", "wall", "door", "window", "roof", "stairs"] },
                "cell": { "type": "array", "items": { "type": "integer" }, "minItems": 3, "maxItems": 3 },
                "rotation": { "type": "integer", "minimum": 0, "maximum": 3 }
            }),
            &["kind", "cell"],
        ),
        def(
            "build_remove",
            ToolHints::OVERWRITE,
            "Démolit une pièce (`uid`, voir building_list). Refusé si d'autres pièces ou des meubles reposent dessus (liste donnée). Demande `confirm: true`. Annulable.",
            json!({ "uid": uid, "confirm": { "type": "boolean" } }),
            &["uid"],
        ),
        def(
            "furniture_place",
            ToolHints::CHANGE,
            "Pose un meuble (`kind` : bed, table, chair, chest, lamp, shelf, sofa) à `position` [x, y, z] en mètres (`y` choisit le niveau), `rotation` en degrés. Accroché à la grille de 0,5 m et au quart de tour si `snap` (vrai par défaut). Doit être entièrement sur une fondation ou un sol, sans traverser de mur ni chevaucher un meuble. Annulable.",
            json!({
                "kind": { "type": "string" },
                "position": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                "rotation": { "type": "number" },
                "snap": { "type": "boolean" }
            }),
            &["kind", "position"],
        ),
        def(
            "ground_dig",
            ToolHints::CHANGE,
            "Creuse (`depth` > 0) ou remblaie (`depth` < 0) le sol en (x, z) sur un rayon `radius` (m), profil en cloche. Interdit sous une fondation. La modification est un objet persistant rejoué sur le terrain. Annulable.",
            json!({
                "x": { "type": "number" }, "z": { "type": "number" },
                "radius": { "type": "number" }, "depth": { "type": "number" }
            }),
            &["x", "z", "radius", "depth"],
        ),
        def(
            "plant_seed",
            ToolHints::CHANGE,
            "Sème une graine (`species` : radis, carotte, ble) en (x, z). Croissance déterministe au rythme des ticks (graine → pousse → mûre), puis plant_harvest. Annulable.",
            json!({ "species": { "type": "string" }, "x": { "type": "number" }, "z": { "type": "number" } }),
            &["species", "x", "z"],
        ),
        def(
            "plant_harvest",
            ToolHints::OVERWRITE,
            "Récolte une plante mûre (`uid`) ; refus avec le temps restant si elle ne l'est pas. Annulable.",
            json!({ "uid": uid }),
            &["uid"],
        ),
        def(
            "tree_spawn",
            ToolHints::CHANGE,
            "Plante un arbre adulte (`species` : oak, beech, birch, maple, pine, spruce, fir, apple, palm) en (x, z). Annulable.",
            json!({ "species": { "type": "string" }, "x": { "type": "number" }, "z": { "type": "number" } }),
            &["species", "x", "z"],
        ),
        def(
            "tree_chop",
            ToolHints::OVERWRITE,
            "Donne un coup de hache à un arbre (`uid`) : dégâts fixés par le serveur ; à 0 PV il devient une souche qui repousse après un temps. Annulable.",
            json!({ "uid": uid }),
            &["uid"],
        ),
        def(
            "property_create",
            ToolHints::CHANGE,
            "Crée une parcelle (serveur uniquement) : cases [x, z] de `min` à `max` inclus, `owner` facultatif. Les joueurs ne construisent que dans une parcelle où ils ont le droit. Annulable.",
            json!({
                "name": { "type": "string" },
                "min": { "type": "array", "items": { "type": "integer" }, "minItems": 2, "maxItems": 2 },
                "max": { "type": "array", "items": { "type": "integer" }, "minItems": 2, "maxItems": 2 },
                "owner": { "type": "string" }
            }),
            &["name", "min", "max"],
        ),
        def(
            "property_set_owner",
            ToolHints::OVERWRITE,
            "Change le propriétaire d'une propriété (`property` = uid ; `owner` absent ou vide = la libérer). Seul le propriétaire actuel (ou le serveur) le peut ; un joueur peut prendre une parcelle libre. Demande `confirm: true` si un propriétaire est remplacé. Annulable.",
            json!({ "property": uid, "owner": { "type": "string" }, "confirm": { "type": "boolean" } }),
            &["property"],
        ),
        def(
            "property_add_roommate",
            ToolHints::SET,
            "Ajoute (ou met à jour) un colocataire `name` à une propriété, avec ses droits `rights` {build, furnish, open} (tous vrais par défaut). Seul le propriétaire (ou le serveur). Annulable.",
            json!({
                "property": uid,
                "name": { "type": "string" },
                "rights": {
                    "type": "object",
                    "properties": {
                        "build": { "type": "boolean" },
                        "furnish": { "type": "boolean" },
                        "open": { "type": "boolean" }
                    }
                }
            }),
            &["property", "name"],
        ),
        def(
            "key_give",
            ToolHints::SET,
            "Donne au joueur `to` une clé de la porte `door` (uid) : il pourra l'ouvrir même verrouillée. Seul le propriétaire (ou le serveur). Annulable.",
            json!({ "door": uid, "to": { "type": "string" } }),
            &["door", "to"],
        ),
        ToolDef {
            name: "building_list",
            description: "Liste les objets du monde modifiable (uid, nature, composants) : pièces, meubles, sol creusé, plantes, arbres, propriétés, clés. Filtres : `kind` (piece, furniture, ground_edit, plant, tree, property, key, ledger), `limit` (200 par défaut). Donne aussi les totaux par nature.",
            schema: object(
                json!({
                    "kind": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Calcule l'apparence des objets constructibles arrivés par un autre chemin que ces outils
/// (autre éditeur d'une session partagée). Sans effet dans une scène qui n'en a pas.
///
/// # Errors
/// Un autre composant porte déjà un nom du monde modifiable, ou projet protégé en écriture.
pub fn show_buildings(
    world: &mut World,
    registry: &mut ComponentRegistry,
    assets: &std::path::Path,
) -> Result<(), String> {
    let mut objects = world.query::<&se_building::WorldObject>();
    if objects.iter(world).next().is_none() && !se_building::is_installed(world) {
        return Ok(());
    }
    // Les fichiers ne voyagent pas entre éditeurs : le modèle commun est fourni ici aussi.
    crate::dispatch::bring(assets, se_building::CUBE_MODEL)?;
    se_building::install(world, registry).map_err(|e| e.to_string())
}

impl ToolContext<'_> {
    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_building(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        let action = match tool {
            "build_place" => "place",
            "build_remove" => "remove",
            "furniture_place" => "place_furniture",
            "ground_dig" => "dig",
            "plant_seed" => "plant",
            "plant_harvest" => "harvest",
            "tree_spawn" => "spawn_tree",
            "tree_chop" => "chop",
            "property_create" => "create_property",
            "property_set_owner" => "set_owner",
            "property_add_roommate" => "add_roommate",
            "key_give" => "give_key",
            "building_list" => return Some(self.building_list(args)),
            _ => return None,
        };
        Some(self.building_request(client, tool, action, args))
    }

    fn ensure_building(&mut self) -> Result<(), String> {
        se_building::install_engine(self.engine).map_err(|e| e.to_string())?;
        se_building::sync(&mut self.engine.world);
        Ok(())
    }

    fn building_request(
        &mut self,
        client: &str,
        tool: &str,
        action: &str,
        args: &Map<String, Value>,
    ) -> Out {
        self.ensure_building()?;
        let actor = Actor::from_name(args.get("as").and_then(Value::as_str));
        let mut fields = args.clone();
        fields.remove("as");
        fields.remove("confirm");
        if tool == "build_remove" && !confirmed(args) {
            return Err(
                "confirmation requise : build_remove démolit une pièce. Rappelez-le avec \"confirm\": true (annulable avec undo)".to_owned(),
            );
        }
        if tool == "property_set_owner" {
            if let Some(Value::String(s)) = fields.get("owner")
                && s.trim().is_empty()
            {
                fields.insert("owner".to_owned(), Value::Null);
            }
            let replaced = self.current_owner(args.get("property").and_then(Value::as_u64));
            let new = fields.get("owner").and_then(Value::as_str);
            if let Some(old) = replaced
                && new != Some(old.as_str())
                && !confirmed(args)
            {
                return Err(format!(
                    "confirmation requise : la propriété appartient à « {old} » et serait remplacée. Rappelez property_set_owner avec \"confirm\": true"
                ));
            }
        }
        fields.insert("action".to_owned(), Value::String(action.to_owned()));
        let request: BuildRequest = serde_json::from_value(Value::Object(fields))
            .map_err(|e| format!("arguments de {tool} invalides : {e}"))?;
        let planned = se_building::plan(&mut self.engine.world, &actor, &request)
            .map_err(|e| e.to_string())?;
        // Un projet neuf n'a pas le modèle des constructions : il vient avec la première.
        let command = match crate::nav_levels::cube_if_missing(self.assets_root) {
            Some(file) => Command::Batch {
                label: planned.summary.clone(),
                commands: vec![file, planned.command.clone()],
            },
            None => planned.command.clone(),
        };
        let out = self.execute(client, tool, command);
        se_building::after_command(&mut self.engine.world, &planned);
        let out = out?;
        let result = json!({
            "uid": planned.uid,
            "entity": out.get("id"),
            "actor": actor.name(),
            "summary": planned.summary,
        });
        Ok((vec![json_text(&result)], planned.summary))
    }

    fn current_owner(&self, property: Option<u64>) -> Option<String> {
        let idx = self.engine.world.get_resource::<WorldObjects>()?;
        let entity = idx.entity(property?)?;
        self.engine
            .world
            .get::<se_building::Property>(entity)?
            .owner
            .clone()
    }

    fn building_list(&mut self, args: &Map<String, Value>) -> Out {
        self.ensure_building()?;
        let filter = match args.get("kind").and_then(Value::as_str) {
            Some(k) => Some(ObjectKind::from_id(k).ok_or_else(|| {
                let kinds: Vec<&str> = ObjectKind::ALL.iter().map(|k| k.id()).collect();
                format!("nature « {k} » inconnue ; natures : {}", kinds.join(", "))
            })?),
            None => None,
        };
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map_or(200, |l| usize::try_from(l).unwrap_or(usize::MAX));
        let snapshot = se_building::snapshot(&mut self.engine.world, &self.engine.registry);
        let mut totals = Map::new();
        let mut objects = Vec::new();
        let mut matching = 0usize;
        for o in snapshot
            .into_iter()
            .filter(|o| o.uid != se_building::META_UID)
        {
            let n = totals.get(&o.kind).and_then(Value::as_u64).unwrap_or(0);
            totals.insert(o.kind.clone(), json!(n + 1));
            if filter.is_some_and(|f| f.id() != o.kind) {
                continue;
            }
            matching += 1;
            if objects.len() < limit {
                objects.push(json!({ "uid": o.uid, "kind": o.kind, "data": o.data }));
            }
        }
        let clock = self
            .engine
            .world
            .get_resource::<se_building::BuildClock>()
            .map_or(0, |c| c.tick);
        let summary = format!(
            "{matching} objet(s){} ; {} affiché(s) ; horloge du monde : {clock} ticks",
            filter.map_or(String::new(), |f| format!(" de nature {}", f.id())),
            objects.len()
        );
        let result = json!({
            "totals": totals,
            "clock": clock,
            "objects": objects,
            "summary": summary,
        });
        Ok((
            vec![json_text(&result), ToolContent::Text(summary.clone())],
            summary,
        ))
    }
}
