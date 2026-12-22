//! Atelier de véhicules par MCP (phase 166) : `vehicle_design` crée un véhicule d'une
//! phrase, d'un exemple ou d'une liste de pièces ; `vehicle_catalog` montre pièces, réglages
//! et exemples ; `vehicle_part` change une pièce ; `vehicle_repair` répare ;
//! `vehicle_convert` traduit un ancien véhicule. Le banc est `vehicle_bench`.

use std::sync::Arc;

use se_command::{Command, EntityId};
use se_ecs::Model3d;
use se_vehicle::machine::bench::trial;
use se_vehicle::seats::vehicle_of;
use se_vehicle::workshop::{self, Design, EXAMPLES, Part, PartKind};
use se_vehicle::{
    Built, VEHICLE_TYPE_EXTENSION, VEHICLE_TYPE_VERSION, VehicleKind, VehicleParams, VehicleState,
    VehicleType,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::vehicle::{VEHICLE_TYPES_DIR, arg_between, arg_entity, leak, round2, to_value};
use crate::{Permission, ToolContent, ToolContext};

/// Définitions des outils de l'atelier.
#[must_use]
pub fn workshop_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let examples = EXAMPLES.iter().map(|e| e.name).collect::<Vec<_>>();
    let kinds = PartKind::ALL.map(PartKind::name);
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    vec![
        ToolDef {
            name: "vehicle_design",
            description: leak(format!(
                "Crée un véhicule fait de pièces et l'écrit dans vehicles/<name>.sevehicle avec son modèle 3D : le plus simple est `text`, une phrase (« une berline de 1 500 kg à traction », « un hélicoptère de 2 tonnes », « un bateau de 8 m et 300 ch »). Sinon `example` ({}), ou `parts` seul avec `family` pour partir de rien. `parts` change l'exemple pièce par pièce : {{\"moteur\": {{\"power_kw\": 200}}, \"coffre\": {{\"kind\": \"load\", \"position\": [0, 0.3, 1.6], \"size\": [1, 0.4, 0.6], \"mass\": 80}}, \"aileron\": null}} (vehicle_catalog liste pièces et réglages). Repère : x à droite, y en haut, −z vers l'avant, mètres et kilogrammes. Masse, centre de gravité et inertie viennent des pièces et de leurs matériaux. `assist` de 1 (facile, défaut) à 0 (commandes directes). `wear` : vitesse d'usure (1 réelle, 0 jamais). `position` le pose aussi dans la scène (mêmes options que vehicle_spawn : yaw, bot, area). Renvoie le bilan des masses, les conseils et le banc d'essai. Écraser un véhicule existant demande `confirm: true`. Annulable.",
                examples.join(", ")
            )),
            schema: object(
                json!({
                    "name": { "type": "string" },
                    "text": { "type": "string" },
                    "example": { "type": "string", "enum": examples },
                    "family": { "type": "string", "enum": VehicleKind::ALL.map(VehicleKind::name) },
                    "parts": { "type": "object" },
                    "assist": { "type": "number", "minimum": 0, "maximum": 1 },
                    "wear": { "type": "number", "minimum": 0 },
                    "seats": { "type": "integer", "minimum": 1, "maximum": 16 },
                    "position": vec3,
                    "yaw": { "type": "number" },
                    "bot": { "type": "boolean" },
                    "area": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "confirm": { "type": "boolean" }
                }),
                &["name"],
            ),
            permission: Scenes,
        },
        ToolDef {
            name: "vehicle_catalog",
            description: "Atelier de véhicules : exemples, sortes de pièces avec leurs réglages (valeur de départ, bornes, unité). Avec `id` (véhicule de la scène) ou `type` (.sevehicle) : ses pièces, leur place, leur masse et leur état.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "type": { "type": "string" },
                    "kind": { "type": "string", "enum": kinds }
                }),
                &[],
            ),
            permission: Read,
        },
        ToolDef {
            name: "vehicle_part",
            description: "Change, ajoute ou retire une pièce du véhicule `id` de la scène, même pendant la partie : `part` = nom, `set` = champs et réglages ({\"power_kw\": 200}, {\"position\": [0, 0.1, -1.2]}, {\"material\": \"cfrp\"}) ; un nom nouveau avec `kind` et `size` ajoute la pièce ; `remove: true` la retire. Le véhicule est recalculé et son modèle 3D redessiné. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "part": { "type": "string" },
                    "set": { "type": "object" },
                    "remove": { "type": "boolean" }
                }),
                &["id", "part"],
            ),
            permission: Scenes,
        },
        ToolDef {
            name: "vehicle_repair",
            description: "Répare le véhicule `id` : toutes ses pièces et le plein, ou seulement `part`. Les pièces s'usent en servant et cassent dans les chocs ; vehicle_status donne leur état en %. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "part": { "type": "string" }
                }),
                &["id"],
            ),
            permission: Scenes,
        },
        ToolDef {
            name: "vehicle_convert",
            description: "Traduit un ancien véhicule en pièces, avec les mêmes dimensions, la même masse et la même allure : `id` (véhicule de la scène, changé sur place) ou `type` (.sevehicle, réécrit sous `name`, ou sur lui-même avec `confirm: true`). Les anciens véhicules marchent aussi sans conversion. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "type": { "type": "string" },
                    "name": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Scenes,
        },
    ]
}

fn round3(v: glam::Vec3) -> [f64; 3] {
    v.to_array()
        .map(|c| (f64::from(c) * 1000.0).round() / 1000.0)
}

/// État de chaque pièce (%).
pub(crate) fn parts_health(b: &Built, state: &VehicleState) -> Value {
    b.fitted
        .iter()
        .zip(state.machine.health)
        .map(|(p, h)| json!({ "part": p.name, "kind": p.kind.name(), "state_percent": h }))
        .collect()
}

fn masses(b: &Built) -> Value {
    let m = &b.masses;
    json!({
        "mass_kg": round2(m.mass),
        "fuel_kg": round2(m.fuel),
        "center_of_gravity": round3(m.center),
        "inertia_kg_m2": m.inertia.to_array().map(round2),
        "size_m": round3(b.size),
        "top_speed_kmh": round2(b.top_speed() * 3.6),
    })
}

/// Résultat du banc d'un véhicule fait de pièces.
pub(crate) fn bench_out(name: &str, b: &Built, kmh: f32) -> Out {
    let t = trial(b, kmh);
    let good = t.checks.iter().filter(|c| c.ok).count();
    let summary = format!(
        "{name} ({}, {:.0} kg) : {good} mesures sur {} conformes aux lois du mouvement",
        b.family.name(),
        t.mass,
        t.checks.len()
    );
    let mut value = to_value(&t)?;
    value["vehicle"] = json!(name);
    value["passed"] = json!(t.passed());
    value["lines"] = json!(t.lines());
    value["summary"] = json!(summary);
    Ok((vec![json_text(&value)], summary))
}

fn catalog_of(kind: PartKind) -> Value {
    let (material, solid) = kind.default_matter();
    json!({
        "kind": kind.name(),
        "label": kind.label(),
        "material": material,
        "solid": solid,
        "life_hours": kind.life_hours(),
        "settings": kind.settings().iter().map(|s| json!({
            "name": s.name,
            "default": s.default,
            "min": s.range.0,
            "max": s.range.1,
            "help": s.help,
        })).collect::<Vec<_>>(),
    })
}

/// Plan de `params`, ou comment l'obtenir.
fn design_of<'a>(params: &'a VehicleParams, who: &str) -> Result<&'a Built, String> {
    params.built().ok_or_else(|| {
        format!("{who} n'est pas fait de pièces : vehicle_convert le traduit d'abord")
    })
}

fn checked_name(args: &Map<String, Value>) -> Result<String, String> {
    let name = arg_str(args, "name")?.trim().to_owned();
    let fine = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if name.is_empty() || !name.chars().all(fine) {
        return Err(format!(
            "nom « {name} » refusé : lettres sans accent, chiffres, « _ » et « - » seulement"
        ));
    }
    Ok(name)
}

impl ToolContext<'_> {
    pub(crate) fn call_workshop(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "vehicle_design" => self.vehicle_design(client, args),
            "vehicle_catalog" => self.vehicle_catalog(args),
            "vehicle_part" => self.vehicle_part(client, args),
            "vehicle_repair" => self.vehicle_repair(client, args),
            "vehicle_convert" => self.vehicle_convert(client, args),
            _ => return None,
        })
    }

    /// Commandes qui écrivent le type et son modèle 3D.
    fn design_files(&self, ty: &VehicleType, confirm: bool) -> Result<Vec<Command>, String> {
        let rel = format!("{VEHICLE_TYPES_DIR}/{}.{VEHICLE_TYPE_EXTENSION}", ty.name);
        let path = safe_path(self.assets_root, &rel, VEHICLE_TYPE_EXTENSION)?;
        if path.exists() && !confirm {
            return Err(format!(
                "« {rel} » existe déjà : rappeler avec \"confirm\": true pour l'écraser, ou choisir un autre `name`"
            ));
        }
        let text = ty.to_toml();
        // Relecture : le fichier écrit doit être valide.
        VehicleType::from_toml(&text, &rel).map_err(|e| e.to_string())?;
        let model = safe_path(
            self.assets_root,
            ty.model.as_deref().unwrap_or_default(),
            "glb",
        )?;
        Ok(vec![
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(text.into_bytes()),
            },
            Command::WriteFile {
                path: model.display().to_string(),
                contents: Some(ty.default_glb()),
            },
        ])
    }

    fn vehicle_design(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = checked_name(args)?;
        let text = args.get("text").and_then(Value::as_str);
        let example = args.get("example").and_then(Value::as_str);
        let (mut design, understood) = match (text, example) {
            (Some(text), _) => {
                let d = workshop::describe(text)?;
                (d.design, d.understood)
            }
            (None, Some(name)) => (workshop::example(name)?, vec![format!("exemple : {name}")]),
            (None, None) => {
                let family = args.get("family").and_then(Value::as_str).ok_or(
                    "dire quoi construire : `text` (une phrase), `example`, ou `family` et `parts`",
                )?;
                let family = VehicleKind::parse(family)?;
                (Design::new(family, Vec::new()), Vec::new())
            }
        };
        let mut patch = Map::new();
        for key in ["parts", "assist", "wear"] {
            if let Some(v) = args.get(key) {
                patch.insert(key.into(), v.clone());
            }
        }
        design = design.merged(&patch)?;
        let built = Arc::new(design.assemble()?);
        let ty = VehicleType {
            version: VEHICLE_TYPE_VERSION,
            name: name.clone(),
            model: Some(format!("models/vehicles/{name}.glb")),
            seats: arg_between(args, "seats", 0.0, 1.0..=16.0)? as u8,
            params: VehicleParams::Built(built.clone()),
        };
        let files = self.design_files(&ty, confirmed(args))?;
        let bench = trial(&built, 0.0);
        let mut value = json!({
            "name": name,
            "type": format!("{VEHICLE_TYPES_DIR}/{name}.{VEHICLE_TYPE_EXTENSION}"),
            "model": ty.model,
            "family": built.family.name(),
            "understood": understood,
            "masses": masses(&built),
            "advice": built.warnings,
            "bench": bench.lines(),
            "bench_passed": bench.passed(),
            "parts": built.design.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        });
        if args.contains_key("position") {
            let mut spawn = args.clone();
            // `name` nomme aussi l'entité.
            spawn.insert("name".into(), json!(name));
            let (content, _) = self.spawn_type(client, "vehicle_design", &ty, &spawn, files)?;
            if let Some(ToolContent::Text(text)) = content.first() {
                let placed: Value = serde_json::from_str(text).unwrap_or_default();
                value["id"] = placed["id"].clone();
                value["position"] = placed["position"].clone();
            }
        } else {
            self.execute(
                client,
                "vehicle_design",
                Command::Batch {
                    label: format!("véhicule « {name} » conçu"),
                    commands: files,
                },
            )?;
        }
        let summary = format!(
            "« {name} » ({}) : {:.0} kg, {} pièces, {:.0} km/h{}",
            built.family.name(),
            built.masses.mass,
            built.fitted.len(),
            built.top_speed() * 3.6,
            if bench.passed() {
                ", banc réussi"
            } else {
                ", des mesures du banc sortent de l'attendu"
            }
        );
        value["summary"] = json!(summary);
        Ok((vec![json_text(&value)], summary))
    }

    fn vehicle_catalog(&mut self, args: &Map<String, Value>) -> Out {
        if args.contains_key("id") || args.contains_key("type") {
            let (who, params, state) = if args.contains_key("id") {
                let id = arg_entity(args, "id")?;
                let (_, vehicle, state, _) =
                    vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
                (format!("véhicule {id}"), vehicle.params, state)
            } else {
                let rel = arg_str(args, "type")?;
                let path = safe_path(self.assets_root, rel, VEHICLE_TYPE_EXTENSION)?;
                let ty = VehicleType::load(&path).map_err(|e| e.to_string())?;
                (ty.name, ty.params, VehicleState::default())
            };
            let b = design_of(&params, &who)?;
            let value = json!({
                "vehicle": who,
                "family": b.family.name(),
                "assist": b.design.assist,
                "wear": b.design.wear,
                "masses": masses(b),
                "advice": b.warnings,
                "parts": to_value(&b.design.parts)?,
                "state": parts_health(b, &state),
            });
            return Ok((
                vec![json_text(&value)],
                format!("{who} : {} pièces", b.fitted.len()),
            ));
        }
        let only = match args.get("kind").and_then(Value::as_str) {
            Some(kind) => Some(PartKind::parse(kind)?),
            None => None,
        };
        let parts: Vec<Value> = PartKind::ALL
            .into_iter()
            .filter(|k| only.is_none_or(|o| o == *k))
            .map(catalog_of)
            .collect();
        let value = json!({
            "examples": EXAMPLES.iter().map(|e| json!({
                "name": e.name, "family": e.family.name(), "help": e.help,
            })).collect::<Vec<_>>(),
            "part_fields": "kind, position [x, y, z], rotation [x, y, z] en degrés, size [largeur, hauteur, longueur], mirror (deuxième exemplaire symétrique), mass (kg) ou material et solid (part de matière pleine)",
            "parts": parts,
        });
        Ok((
            vec![json_text(&value)],
            format!(
                "{} exemples, {} sortes de pièces",
                EXAMPLES.len(),
                PartKind::ALL.len()
            ),
        ))
    }

    /// Remplace le plan du véhicule `id` : composant, état des pièces gardées, modèle.
    fn refit(
        &mut self,
        client: &str,
        tool: &str,
        id: EntityId,
        built: Arc<Built>,
        label: String,
    ) -> Result<Value, String> {
        let (entity, mut vehicle, mut state, _) =
            vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        // L'état suit la pièce par son nom ; une pièce nouvelle est neuve.
        let mut health = [100u8; se_vehicle::MAX_PARTS];
        if let Some(old) = vehicle.params.built() {
            for (part, h) in built.fitted.iter().zip(&mut health) {
                if let Some(i) = old.fitted.iter().position(|p| p.name == part.name) {
                    *h = state.machine.health[i];
                }
            }
        }
        state.machine.health = health;
        let model = format!("models/vehicles/atelier-{}.glb", id.0);
        let path = safe_path(self.assets_root, &model, "glb")?;
        let mut shown = self
            .engine
            .world
            .get::<Model3d>(entity)
            .cloned()
            .unwrap_or_else(|| Model3d::new(model.clone()));
        shown.model.clone_from(&model);
        vehicle.params = VehicleParams::Built(built.clone());
        let set = |name: &str, value: Value| Command::SetComponent {
            id,
            name: name.into(),
            value,
        };
        let commands = vec![
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(workshop::glb(&vehicle.type_name, &built.design)),
            },
            set("Vehicle", to_value(&vehicle)?),
            set("VehicleState", to_value(&state)?),
            set("Model3d", to_value(&shown)?),
        ];
        let out = self.execute(client, tool, Command::Batch { label, commands })?;
        Ok(json!({
            "id": id.0,
            "masses": masses(&built),
            "advice": built.warnings,
            "parts": parts_health(&built, &state),
            "model": model,
            "summary": out["summary"],
        }))
    }

    fn vehicle_part(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let part = arg_str(args, "part")?.to_owned();
        let remove = args.get("remove").and_then(Value::as_bool) == Some(true);
        let patch = match args.get("set") {
            _ if remove => Value::Null,
            Some(v) if v.is_object() => v.clone(),
            Some(v) => {
                return Err(format!(
                    "argument « set » invalide : objet attendu, reçu {v}"
                ));
            }
            None => return Err("rien à changer : donner « set » ou « remove »: true".into()),
        };
        let (_, vehicle, _, _) =
            vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let mut design = design_of(&vehicle.params, &format!("le véhicule {id}"))?
            .design
            .clone();
        design.edit(&part, &patch)?;
        let built = Arc::new(design.assemble()?);
        let label = format!("pièce « {part} » du véhicule {id}");
        let mut value = self.refit(client, "vehicle_part", id, built.clone(), label)?;
        let now: Option<&Part> = built.design.parts.iter().find(|p| p.name == part);
        value["part"] = to_value(&now)?;
        let summary = format!(
            "véhicule {id} : pièce « {part} » {}, {:.0} kg au total",
            if remove { "retirée" } else { "réglée" },
            built.masses.mass
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn vehicle_repair(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let (_, vehicle, mut state, _) =
            vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let b = design_of(&vehicle.params, &format!("le véhicule {id}"))?;
        let repaired = b.repair(&mut state, args.get("part").and_then(Value::as_str))?;
        let out = self.execute(
            client,
            "vehicle_repair",
            Command::SetComponent {
                id,
                name: "VehicleState".into(),
                value: to_value(&state)?,
            },
        )?;
        let value = json!({
            "id": id.0,
            "repaired": repaired,
            "parts": parts_health(b, &state),
            "summary": out["summary"],
        });
        Ok((
            vec![json_text(&value)],
            format!("véhicule {id} : {} pièces réparées", repaired.len()),
        ))
    }

    fn vehicle_convert(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        if args.contains_key("id") {
            let id = arg_entity(args, "id")?;
            let (_, vehicle, _, _) =
                vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
            let built = Arc::new(workshop::convert(&vehicle.params)?.assemble()?);
            let label = format!("véhicule {id} traduit en pièces");
            let value = self.refit(client, "vehicle_convert", id, built.clone(), label)?;
            return Ok((
                vec![json_text(&value)],
                format!("véhicule {id} fait de {} pièces", built.fitted.len()),
            ));
        }
        let rel = arg_str(args, "type").map_err(|e| format!("{e} ; ou « id »"))?;
        let path = safe_path(self.assets_root, rel, VEHICLE_TYPE_EXTENSION)?;
        let mut ty = VehicleType::load(&path).map_err(|e| e.to_string())?;
        let built = Arc::new(workshop::convert(&ty.params)?.assemble()?);
        ty.params = VehicleParams::Built(built.clone());
        if args.contains_key("name") {
            ty.name = checked_name(args)?;
        }
        ty.model = Some(format!("models/vehicles/{}.glb", ty.name));
        let files = self.design_files(&ty, confirmed(args))?;
        let out = self.execute(
            client,
            "vehicle_convert",
            Command::Batch {
                label: format!("véhicule « {} » traduit en pièces", ty.name),
                commands: files,
            },
        )?;
        let value = json!({
            "name": ty.name,
            "type": format!("{VEHICLE_TYPES_DIR}/{}.{VEHICLE_TYPE_EXTENSION}", ty.name),
            "masses": masses(&built),
            "advice": built.warnings,
            "summary": out["summary"],
        });
        Ok((
            vec![json_text(&value)],
            format!("« {} » fait de {} pièces", ty.name, built.fitted.len()),
        ))
    }
}
