//! Phase 152 : outils MCP des matériaux réels et du tableau périodique.
//!
//! `matter_apply` règle d'un coup poids, frottement, rebond, son et aspect ; tout passe par
//! `Command` (un seul lot, annulable). Les fiches citent unité, marge et source, et disent
//! ce qui est inconnu.

use std::collections::BTreeMap;

use se_command::{Command, EntityId, MatterLibrary, MatterRequest, matter_command};
use se_matter::{CustomMaterial, Library, Property, Surface, describe_element, describe_material};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "matter_list",
    "matter_info",
    "matter_element",
    "matter_contact",
    "matter_apply",
    "matter_define",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let properties: Vec<String> = Property::ALL
        .iter()
        .map(|p| format!("{} ({})", p.key(), p.unit()))
        .collect();
    let properties = format!("grandeurs mesurées : {}", properties.join(", "));
    vec![
        ToolDef {
            name: "matter_list",
            description: "Cherche dans la bibliothèque de matériaux réels (plus de 730 : métaux, pierres, bétons, bois, verres, céramiques, plastiques, caoutchoucs, textiles, papiers, cuirs, sols, neige, glace, tissus vivants, liquides, gaz, et ceux du projet). `query` : partie d'un nom français, anglais ou latin ; `family` : metal, wood, stone, glass… Renvoie identifiant, noms, famille et densité.",
            schema: object(
                json!({
                    "query": { "type": "string" },
                    "family": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 1000 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "matter_info",
            description: "Fiche complète d'un matériau (« acier », « chêne », « verre », « granite ») : chaque grandeur avec unité, température, marge, source et confirmation éventuelle par une seconde source ; frottement, rebond, absorption du son, couleur ; et la liste des propriétés inconnues, jamais inventées.",
            schema: object(json!({ "material": { "type": "string" } }), &["material"]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "matter_element",
            description: "Fiche d'un des 118 éléments du tableau périodique, par symbole (Fe), nom (fer, iron) ou numéro atomique : masse atomique, densité, état, fusion, ébullition, conductivités… Une propriété jamais mesurée est listée dans `unknown`.",
            schema: object(json!({ "element": { "type": "string" } }), &["element"]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "matter_contact",
            description: "Frottement statique et dynamique, et rebond, entre deux matériaux. `surface` : dry (défaut), wet ou lubricated ; `speed` : vitesse d'impact en m/s (défaut 1). Chaque nombre dit s'il est mesuré, calculé, estimé ou pris par défaut, et d'où il vient.",
            schema: object(
                json!({
                    "a": { "type": "string" },
                    "b": { "type": "string" },
                    "surface": { "type": "string", "enum": ["dry", "wet", "lubricated"] },
                    "speed": { "type": "number", "exclusiveMinimum": 0 }
                }),
                &["a", "b"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "matter_apply",
            description: "« Mets cette caisse en chêne » : donne une matière réelle à une entité (`id`) ou à plusieurs (`ids`) et règle d'un coup son poids, son frottement, son rebond (Collider3d ou Collider), le son qui la traverse (AudioOccluder) et son aspect (Material3d d'un Model3d). `finish` : raw, polished, brushed, planed, cast, rusted (ou brut, poli, brossé, raboté, rouillé) ; `wet` : mouillé. Annulable en une fois. `assumptions` liste ce qui n'a jamais été mesuré et ce que le moteur prend à la place.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "ids": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 1 },
                    "material": { "type": "string" },
                    "finish": { "type": "string" },
                    "wet": { "type": "boolean" }
                }),
                &["material"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "matter_define",
            description: "Crée un matériau du projet dans `materials/<id>.semat` (texte lisible, annulable). `base` : matériau de départ dont les valeurs non remplacées sont gardées avec leur source ; sans `base`, `family` est obligatoire. `source` dit d'où viennent les nombres donnés (« essais de l'atelier », « inventé pour le jeu »). Remplacer un fichier existant demande `confirm: true`.",
            schema: object(
                json!({
                    "id": { "type": "string", "pattern": "^[a-z0-9_]+$" },
                    "name": { "type": "string" },
                    "base": { "type": "string" },
                    "family": { "type": "string" },
                    "source": { "type": "string" },
                    "properties": { "type": "object", "additionalProperties": { "type": "number" }, "description": properties },
                    "color": { "type": "array", "items": { "type": "number", "minimum": 0, "maximum": 1 }, "minItems": 3, "maxItems": 3, "description": "RGB linéaire" },
                    "confirm": { "type": "boolean" }
                }),
                &["id", "name", "source"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

fn text_error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn optional<'a>(args: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn targets(args: &Map<String, Value>) -> Result<Vec<EntityId>, String> {
    let ids: Vec<EntityId> = match (args.get("id"), args.get("ids")) {
        (Some(id), None) => id.as_u64().into_iter().map(EntityId).collect(),
        (None, Some(Value::Array(ids))) => {
            ids.iter().filter_map(Value::as_u64).map(EntityId).collect()
        }
        _ => Vec::new(),
    };
    if ids.is_empty() {
        Err("donnez « id » (une entité) ou « ids » (plusieurs)".to_owned())
    } else {
        Ok(ids)
    }
}

impl ToolContext<'_> {
    /// Relit les matériaux du projet : un `.semat` modifié à la main est pris tout de suite.
    fn matter_library(&mut self) -> Result<Library, String> {
        MatterLibrary::load(&mut self.engine.world, self.assets_root).map_err(text_error)?;
        MatterLibrary::of(&self.engine.world).map_err(text_error)
    }

    fn matter_list(&mut self, args: &Map<String, Value>) -> Out {
        let library = self.matter_library()?;
        let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
        let query = optional(args, "query").unwrap_or_default();
        let found = library.search(query, optional(args, "family"));
        let shown: Vec<Value> = found
            .iter()
            .take(limit)
            .map(|m| {
                json!({ "id": m.id, "name_fr": m.name_fr, "name_en": m.name_en, "family": m.family,
                        "density": m.value(Property::Density) })
            })
            .collect();
        let finishes: Vec<&str> = library.finishes().iter().map(|f| f.id.as_str()).collect();
        let out = json!({ "count": found.len(), "materials": shown, "families": library.families(),
                          "finishes": finishes });
        Ok((
            vec![json_text(&out)],
            format!("{} matériau(x)", found.len()),
        ))
    }

    fn matter_info(&mut self, args: &Map<String, Value>) -> Out {
        let library = self.matter_library()?;
        let material = library
            .material(arg_str(args, "material")?)
            .map_err(text_error)?;
        let summary = format!("fiche de « {} »", material.name_fr);
        Ok((
            vec![json_text(&describe_material(&library, material))],
            summary,
        ))
    }

    fn matter_element(&mut self, args: &Map<String, Value>) -> Out {
        let library = self.matter_library()?;
        let element = library
            .element(arg_str(args, "element")?)
            .map_err(text_error)?;
        let summary = format!("élément {} : {}", element.number, element.name_fr);
        Ok((
            vec![json_text(&describe_element(&library, element))],
            summary,
        ))
    }

    fn matter_contact(&mut self, args: &Map<String, Value>) -> Out {
        let library = self.matter_library()?;
        let find = |key: &str| library.material(arg_str(args, key)?).map_err(text_error);
        let (a, b) = (find("a")?, find("b")?);
        let surface = match optional(args, "surface") {
            None => Surface::Dry,
            Some(name) => Surface::parse(name).ok_or_else(|| {
                format!("« surface » : « {name} » inconnu ; possibles : dry, wet, lubricated")
            })?,
        };
        let speed = args.get("speed").and_then(Value::as_f64).unwrap_or(1.0);
        let contact = library.contact_at(a, b, surface, speed);
        let summary = format!(
            "{} sur {} : frottement {:.2}, rebond {:.2}",
            a.name_fr, b.name_fr, contact.static_friction.value, contact.restitution.value
        );
        Ok((
            vec![json_text(
                &json!({ "a": a.id, "b": b.id, "contact": contact }),
            )],
            summary,
        ))
    }

    fn matter_apply(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let library = self.matter_library()?;
        let ids = targets(args)?;
        let request = MatterRequest {
            material: arg_str(args, "material")?,
            finish: optional(args, "finish"),
            wet: args.get("wet").and_then(Value::as_bool).unwrap_or(false),
        };
        let mut commands = Vec::new();
        let mut entities = Vec::new();
        let mut last = None;
        for id in &ids {
            let (command, plan) = matter_command(
                &mut self.engine.world,
                &self.engine.registry,
                &library,
                *id,
                request,
            )
            .map_err(text_error)?;
            commands.push(command);
            let changed: Vec<&str> = plan.components.iter().map(|(name, _)| *name).collect();
            entities.push(json!({ "id": id.0, "components": changed }));
            last = Some(plan);
        }
        let Some(plan) = last else {
            return Err("aucune entité".to_owned());
        };
        let summary = format!(
            "matière « {} » ({}) sur {} entité(s)",
            plan.material,
            plan.finish,
            ids.len()
        );
        self.execute(
            client,
            "matter_apply",
            Command::Batch {
                label: summary.clone(),
                commands,
            },
        )?;
        let out = json!({ "material": plan.material, "finish": plan.finish, "wet": plan.wet,
                          "entities": entities, "physics": plan.physics, "appearance": plan.appearance,
                          "assumptions": plan.assumptions });
        Ok((vec![json_text(&out)], summary))
    }

    fn matter_define(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let library = self.matter_library()?;
        let mut properties = BTreeMap::new();
        if let Some(given) = args.get("properties") {
            let given = given
                .as_object()
                .ok_or("« properties » : objet {propriété: nombre} attendu")?;
            for (key, value) in given {
                let value = value
                    .as_f64()
                    .ok_or_else(|| format!("« {key} » : nombre attendu, reçu {value}"))?;
                properties.insert(key.clone(), value);
            }
        }
        let color = args
            .get("color")
            .map(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|_| format!("« color » : 3 nombres attendus, reçu {v}"))
            })
            .transpose()?;
        let custom = CustomMaterial {
            id: arg_str(args, "id")?.to_owned(),
            name: arg_str(args, "name")?.to_owned(),
            base: optional(args, "base").map(str::to_owned),
            family: optional(args, "family").map(str::to_owned),
            source: arg_str(args, "source")?.to_owned(),
            properties,
            color,
        };
        // L'identifiant est vérifié par `to_semat` : il ne peut pas sortir du dossier.
        let text = custom.to_semat(&library).map_err(text_error)?;
        let relative = format!("materials/{}.semat", custom.id);
        let path = self.assets_root.join(&relative);
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "« {relative} » existe déjà : relancez avec confirm: true pour le remplacer"
            ));
        }
        self.execute(
            client,
            "matter_define",
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(text.into_bytes()),
            },
        )?;
        let library = self.matter_library()?;
        let material = library.material(&custom.id).map_err(text_error)?;
        let out = json!({ "path": relative, "material": describe_material(&library, material) });
        Ok((
            vec![json_text(&out)],
            format!("matériau « {} » écrit dans {relative}", custom.name),
        ))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_matter(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "matter_list" => self.matter_list(args),
            "matter_info" => self.matter_info(args),
            "matter_element" => self.matter_element(args),
            "matter_contact" => self.matter_contact(args),
            "matter_apply" => self.matter_apply(client, args),
            "matter_define" => self.matter_define(client, args),
            _ => return None,
        })
    }
}
