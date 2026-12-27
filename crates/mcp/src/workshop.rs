//! Atelier de véhicules par MCP (phase 166) : `vehicle_design` crée un véhicule d'une
//! phrase, d'un exemple ou d'une liste de pièces ; `vehicle_catalog` montre pièces, réglages
//! et exemples ; `vehicle_part` change une pièce ; `vehicle_repair` répare ;
//! `vehicle_convert` traduit un ancien véhicule. Phase 167 : `vehicle_trailers` attelle,
//! `vehicle_arm` bouge un bras hydraulique, `vehicle_rails` trace une voie ferrée. Le banc est
//! `vehicle_bench`.

use std::sync::Arc;

use se_command::{Command, EntityId};
use se_vehicle::damage::tools::repair_command;
use se_vehicle::land::trailer::{Tower, critical_speed};
use se_vehicle::machine::Core;
use se_vehicle::machine::bench::trial;
use se_vehicle::seats::vehicle_of;
use se_vehicle::workshop::{self, EXAMPLES, Part, PartKind, Wish, edit};
use se_vehicle::{
    Built, VEHICLE_TYPE_EXTENSION, VEHICLE_TYPE_VERSION, VehicleKind, VehicleParams, VehicleState,
    VehicleType,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::vehicle::{VEHICLE_TYPES_DIR, arg_between, arg_entity, leak, round2, rounded, to_value};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Définitions des outils de l'atelier.
#[must_use]
pub fn workshop_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let examples = EXAMPLES.iter().map(|e| e.name).collect::<Vec<_>>();
    let trailers = workshop::TRAILERS.iter().map(|t| t.0).collect::<Vec<_>>();
    let kinds = PartKind::ALL.map(PartKind::name);
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    vec![
        ToolDef {
            name: "vehicle_design",
            description: leak(format!(
                "Crée un véhicule fait de pièces et l'écrit dans vehicles/<name>.sevehicle avec son modèle 3D : le plus simple est `text`, une phrase (« une berline de 1 500 kg à traction », « un hélicoptère de 2 tonnes », « un planeur de 18 m », « une montgolfière », « un bateau de 8 m et 300 ch », « un camion avec remorque », « un train »). Sinon `example` ({}), `id` pour enregistrer un véhicule réglé dans la scène, ou `parts` seul avec `family` pour partir de rien. `parts` change l'exemple pièce par pièce : {{\"moteur\": {{\"power_kw\": 200}}, \"coffre\": {{\"kind\": \"load\", \"position\": [0, 0.3, 1.6], \"size\": [1, 0.4, 0.6], \"mass\": 80}}, \"aileron\": null}} (vehicle_catalog liste pièces et réglages). Repère : x à droite, y en haut, −z vers l'avant, mètres et kilogrammes. Masse, centre de gravité et inertie viennent des pièces et de leurs matériaux. `trailers` attelle des remorques ({}) : [\"caravane\"] ou [{{\"example\": \"wagon\", \"count\": 10, \"parts\": {{\"chargement\": {{\"mass\": 20000}}}}}}]. Un train se pose sur la voie la plus proche ; sans voie à moins de 30 m, une voie en ovale est créée (vehicle_rails trace les autres). `assist` de 1 (facile, défaut) à 0 (commandes directes). `wear` : vitesse d'usure (1 réelle, 0 jamais). `instruments: false` cache le tableau de bord d'un aéronef (vitesse, altitude, horizon, alertes), affiché par défaut à son pilote. `position` le pose aussi dans la scène (mêmes options que vehicle_spawn : yaw, bot, area). Renvoie le bilan des masses (et la stabilité d'une coque), les conseils et le banc d'essai. Écraser un véhicule existant demande `confirm: true`. Annulable.",
                examples.join(", "),
                trailers.join(", ")
            )),
            schema: object(
                json!({
                    "name": { "type": "string" },
                    "text": { "type": "string" },
                    "id": { "type": "integer", "minimum": 1 },
                    "example": { "type": "string", "enum": examples },
                    "family": { "type": "string", "enum": VehicleKind::ALL.map(VehicleKind::name) },
                    "parts": { "type": "object" },
                    "trailers": { "type": "array" },
                    "assist": { "type": "number", "minimum": 0, "maximum": 1 },
                    "wear": { "type": "number", "minimum": 0 },
                    "instruments": { "type": "boolean" },
                    "color": { "type": "string", "description": "Carrosserie : rouge, bleu… ou #rrggbb" },
                    "seats": { "type": "integer", "minimum": 1, "maximum": 16 },
                    "model": { "type": "string", "description": "Ton propre modèle .glb (relatif aux assets, avant vers −z, à la place exacte des pièces) au lieu de celui dessiné d'après les pièces" },
                    "position": vec3,
                    "yaw": { "type": "number" },
                    "bot": { "type": "boolean" },
                    "area": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "confirm": { "type": "boolean" }
                }),
                &["name"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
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
            hints: ToolHints::READ,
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
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "vehicle_repair",
            description: "Répare le véhicule `id` : toutes ses pièces, sa tôle et le plein, ou seulement `part` : une pièce de l'atelier (« moteur ») ou de carrosserie, en anglais ou en français (hood, door_fl, « portière avant gauche », « vitres », body pour la tôle). Une réparation complète enlève aussi ses pièces tombées de la route. vehicle_status donne l'usure en %, vehicle_damage l'état de la carrosserie. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "part": { "type": "string" }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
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
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "vehicle_trailers",
            description: leak(format!(
                "Attelle au véhicule `id` les remorques ou wagons de `trailers`, à la place de ceux qu'il a, même pendant la partie : noms ({}) ou objets {{\"example\": \"caravane\", \"count\": 1, \"parts\": {{\"chargement\": {{\"position\": [0, 0.2, 1.5], \"mass\": 300}}}}}}. Sans `example`, `parts` change la remorque déjà à ce rang ; `null` la laisse telle quelle ; une liste vide dételle. 4 remorques ou 31 wagons au plus. Renvoie les masses, le poids sur l'attelage (5 à 15 % : stable ; moins : elle oscille) et la vitesse où elle se met à osciller. Annulable.",
                trailers.join(", ")
            )),
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "trailers": { "type": "array" }
                }),
                &["id", "trailers"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "vehicle_arm",
            description: "Bras hydraulique et tourelle du véhicule `id` (pelleteuse, chargeuse, bulldozer, ou toute pièce « arm » et « turret ») : `angles` en degrés par nom de pièce ({\"flèche\": 15, \"tourelle\": 90}, 0 = pose du plan), `payload` = charge au bout (kg). Le poids agit là où il est : trop loin ou trop lourd, l'engin bascule. Renvoie le bout du bras et la charge que les vérins lèvent encore. En conduite : frein à main serré, avancer et diriger bougent flèche et tourelle, gaz + et - le balancier, pivoter le godet. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "angles": { "type": "object", "additionalProperties": { "type": "number" } },
                    "payload": { "type": "number", "minimum": 0 }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "vehicle_rails",
            description: "Trace une voie ferrée courbe et lisse par `points` : [x, z] posés sur le terrain (bosses adoucies, ballast compris) ou [x, y, z] avec y = dessus du rail. `closed: true` boucle la voie. Un bout posé à moins de 6 m d'une autre voie s'y raccorde par un aiguillage ; `siding_of` = id d'une voie trace seul un évitement le long d'elle (`position` [x, z] du départ, `length`, `right`). `switches` liste les aiguillages, que vehicle_switch manœuvre ; `gauge` = écartement (1,435 m par défaut) ; `id` retrace une voie existante. Rails, traverses et ballast sont dessinés seuls. Renvoie la longueur, le plus petit rayon et la vitesse où un train y basculerait. vehicle_design avec `example: \"train\"` y pose un train ; delete_entity la retire. Annulable.",
            schema: object(
                json!({
                    "points": {
                        "type": "array",
                        "minItems": 2,
                        "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3 }
                    },
                    "closed": { "type": "boolean" },
                    "gauge": { "type": "number", "minimum": 0.3, "maximum": 3 },
                    "name": { "type": "string" },
                    "id": { "type": "integer", "minimum": 1 },
                    "siding_of": { "type": "integer", "minimum": 1 },
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "length": { "type": "number", "minimum": 260 },
                    "right": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "vehicle_switch",
            description: "Manœuvre les aiguillages qui mènent à la voie `id` : `open: true` envoie les trains vers elle, `false` tout droit ; sans `open`, ils basculent. Un conducteur choisit aussi son côté en braquant à gauche ou à droite à l'approche. Renvoie tous les aiguillages de la scène. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "open": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
    ]
}

/// Aiguillages de la scène.
fn switches_of(world: &mut se_ecs::world::World) -> Vec<Value> {
    edit::switches(world)
        .iter()
        .map(|s| {
            json!({
                "branch": s.branch.0,
                "main": s.main.0,
                "position": s.position.map(round2),
                "side": s.side,
                "open": s.open,
            })
        })
        .collect()
}

/// Arguments qui décrivent le véhicule voulu.
const WISH: [&str; 9] = [
    "text",
    "example",
    "family",
    "parts",
    "trailers",
    "assist",
    "wear",
    "instruments",
    "color",
];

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
    let mut value = json!({
        "mass_kg": round2(m.mass),
        "fuel_kg": round2(m.fuel),
        "center_of_gravity": round3(m.center),
        "inertia_kg_m2": m.inertia.to_array().map(round2),
        "size_m": round3(b.size),
        "top_speed_kmh": round2(b.top_speed() * 3.6),
    });
    if let Some(s) = se_vehicle::naval::stability(b) {
        value["stability"] = rounded(json!(s));
    }
    value
}

/// Remorques et wagons d'un véhicule, avec ce qui décide de leur stabilité.
fn trailers_of(b: &Built) -> Value {
    let sway = match &b.core {
        Core::Car(p) => b.land.trailers.first().and_then(|t| {
            critical_speed(&Tower::of_car(p, b.land.hook), t, 70.0).map(|v| round2(v * 3.6))
        }),
        Core::Machine(_) => None,
    };
    let wagons = b.land.train.as_ref().map_or(&[][..], |t| &t.cars);
    if let Some(train) = b.land.train.as_ref().filter(|_| wagons.len() > 1) {
        return json!({
            "wagons": wagons.len() - 1,
            "mass_kg": round2(train.mass()),
            "length_m": round2(train.length()),
            "stop_from_80_kmh_m": round2(train.stopping_distance(80.0 / 3.6)),
            "overturn_wind_kmh": (train.overturn_wind(0.0, 1.435) * 3.6).round(),
            "overturn_wind_at_80_kmh": (train.overturn_wind(80.0 / 3.6, 1.435) * 3.6).round(),
        });
    }
    b.land
        .trailers
        .iter()
        .enumerate()
        .map(|(i, t)| {
            json!({
                "rank": i + 1,
                "mass_kg": round2(t.mass),
                "weight_on_hitch_percent": round2(t.nose_weight() * 100.0),
                "sway_speed_kmh": if i == 0 { sway } else { None },
                "overturn_wind_kmh": (t.overturn_wind() * 3.6).round(),
            })
        })
        .collect()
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
            "vehicle_leak" => self.vehicle_leak(client, args),
            "vehicle_sonar" => self.vehicle_sonar(args),
            "vehicle_engine" => self.vehicle_engine(client, args),
            "vehicle_sound" => self.vehicle_sound(client, args),
            "vehicle_compare" => self.vehicle_compare(args),
            "vehicle_tyres" => self.vehicle_tyres(client, args),
            "vehicle_trailers" => self.vehicle_trailers(client, args),
            "vehicle_arm" => self.vehicle_arm(client, args),
            "vehicle_rails" => self.vehicle_rails(client, args),
            "vehicle_switch" => self.vehicle_switch(client, args),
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
        let wish: Map<String, Value> = args
            .iter()
            .filter(|(k, _)| WISH.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let wish: Wish = serde_json::from_value(Value::Object(wish)).map_err(|e| e.to_string())?;
        let (design, understood) = if args.contains_key("id") {
            // Un véhicule de la scène devient un modèle réutilisable.
            let id = arg_entity(args, "id")?;
            let (built, _) = edit::built_of(&mut self.engine.world, id)?;
            let mut base =
                Map::from_iter([("parts".to_owned(), wish.parts.clone().unwrap_or(json!({})))]);
            if let Some(trailers) = &wish.trailers {
                base.insert("trailers".to_owned(), trailers.clone());
            }
            if let Some(color) = &wish.color {
                base.insert("color".to_owned(), json!(color));
            }
            (
                built.design.merged(&base)?,
                vec![format!("véhicule {id} de la scène")],
            )
        } else {
            wish.design()?
        };
        let built = Arc::new(design.assemble()?);
        let own = args.get("model").and_then(Value::as_str);
        if let Some(model) = own
            && !safe_path(self.assets_root, model, "glb")?.is_file()
        {
            return Err(format!(
                "modèle « {model} » introuvable dans les assets : l'y copier d'abord, ou retirer `model` pour dessiner le véhicule d'après ses pièces"
            ));
        }
        let ty = VehicleType {
            cabin: Default::default(),
            version: VEHICLE_TYPE_VERSION,
            name: name.clone(),
            model: Some(own.map_or_else(|| format!("models/vehicles/{name}.glb"), str::to_owned)),
            seats: match arg_between(args, "seats", 0.0, 1.0..=16.0)? as u8 {
                0 => wish.seats(),
                seats => seats,
            },
            params: VehicleParams::Built(built.clone()),
        };
        let mut files = self.design_files(&ty, confirmed(args))?;
        if own.is_some() {
            // Le modèle est à l'auteur : seul le fichier du véhicule s'écrit.
            files.truncate(1);
        }
        let bench = trial(&built, 0.0);
        let mut value = json!({
            "name": name,
            "type": format!("{VEHICLE_TYPES_DIR}/{name}.{VEHICLE_TYPE_EXTENSION}"),
            "model": ty.model,
            "family": built.family.name(),
            "understood": understood,
            "masses": masses(&built),
            "advice": built.warnings,
            "trailers": trailers_of(&built),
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
                if let Some(wear) = placed.get("wear") {
                    value["wear"] = wear.clone();
                }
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
                "trailers": to_value(&b.design.trailers)?,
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
            "trailers": workshop::TRAILERS.iter().map(|(name, help)| json!({ "name": name, "help": help })).collect::<Vec<_>>(),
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

    /// Exécute un changement de plan et décrit le véhicule obtenu.
    fn refit(
        &mut self,
        client: &str,
        tool: &str,
        id: EntityId,
        command: Command,
        built: &Built,
    ) -> Result<Value, String> {
        let out = self.execute(client, tool, command)?;
        let (_, state) = edit::built_of(&mut self.engine.world, id)?;
        Ok(json!({
            "id": id.0,
            "masses": masses(built),
            "advice": built.warnings,
            "parts": parts_health(built, &state),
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
        let (command, built) = edit::part_command(&mut self.engine.world, id, &part, &patch)?;
        let mut value = self.refit(client, "vehicle_part", id, command, &built)?;
        let now: Option<&Part> = built.design.parts.iter().find(|p| p.name == part);
        value["part"] = to_value(&now)?;
        let summary = format!(
            "véhicule {id} : pièce « {part} » {}, {:.0} kg au total",
            if remove { "retirée" } else { "réglée" },
            built.masses.mass
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn vehicle_trailers(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let list = args
            .get("trailers")
            .filter(|v| v.is_array())
            .ok_or("argument « trailers » : liste attendue, ex. [\"caravane\"] ; [] dételle")?;
        let (command, built) = edit::trailers_command(&mut self.engine.world, id, list)?;
        let mut value = self.refit(client, "vehicle_trailers", id, command, &built)?;
        value["trailers"] = trailers_of(&built);
        let count: usize = built
            .design
            .trailers
            .iter()
            .map(|t| usize::from(t.count))
            .sum();
        let summary = format!("véhicule {id} : {count} remorque(s) ou wagon(s) attelé(s)");
        Ok((vec![json_text(&value)], summary))
    }

    fn vehicle_arm(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let empty = Map::new();
        let angles = match args.get("angles") {
            None => &empty,
            Some(v) => v.as_object().ok_or(
                "argument « angles » : objet {\"nom de pièce\": degrés} attendu, ex. {\"flèche\": 15}",
            )?,
        };
        let payload = args
            .contains_key("payload")
            .then(|| arg_between(args, "payload", 0.0, 0.0..=1e6))
            .transpose()?;
        let (command, report) = edit::arm_command(&mut self.engine.world, id, angles, payload)?;
        let out = self.execute(client, "vehicle_arm", command)?;
        let value = json!({
            "id": id.0,
            "tip": report.tip.map(round2),
            "payload_kg": round2(report.payload),
            "lift_limit_kg": round2(report.lift_limit),
            "summary": out["summary"],
        });
        let summary = format!(
            "bras du véhicule {id} : {:.0} kg portés, {:.0} kg au plus dans cette pose",
            report.payload, report.lift_limit
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn vehicle_rails(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let mut wish = args.clone();
        let id = wish
            .remove("id")
            .is_some()
            .then(|| arg_entity(args, "id"))
            .transpose()?;
        let wish: edit::RailWish =
            serde_json::from_value(Value::Object(wish)).map_err(|e| e.to_string())?;
        let (command, id, rail) = edit::rails_command(&mut self.engine.world, id, &wish)?;
        let out = self.execute(client, "vehicle_rails", command)?;
        let steps = (rail.length / 5.0).ceil().max(1.0);
        let tight = (0..steps as u32)
            .map(|i| rail.curvature(rail.length * i as f32 / steps).abs())
            .fold(1e-5, f32::max);
        // Basculement : v² ÷ R × hauteur du centre de gravité = g × demi-voie.
        let limit = (se_vehicle::GRAVITY * 0.5 * rail.gauge / 1.6 / tight).sqrt() * 3.6;
        let value = json!({
            "id": id.0,
            "length_m": round2(rail.length),
            "closed": rail.closed,
            "gauge_m": round2(rail.gauge),
            "smallest_radius_m": (tight > 2e-5).then(|| round2(1.0 / tight)),
            "overturn_speed_kmh": (tight > 2e-5).then(|| limit.round()),
            "switches": switches_of(&mut self.engine.world),
            "summary": out["summary"],
        });
        let summary = format!("voie ferrée {id} : {:.0} m", rail.length);
        Ok((vec![json_text(&value)], summary))
    }

    fn vehicle_switch(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let open = match args.get("open") {
            None => None,
            Some(v) => Some(
                v.as_bool()
                    .ok_or("argument « open » : true ou false attendu")?,
            ),
        };
        let (command, open) = edit::switch_command(&mut self.engine.world, id, open)?;
        let out = self.execute(client, "vehicle_switch", command)?;
        let value = json!({
            "id": id.0,
            "open": open,
            "switches": switches_of(&mut self.engine.world),
            "summary": out["summary"],
        });
        let to = if open { "vers elle" } else { "tout droit" };
        Ok((
            vec![json_text(&value)],
            format!("aiguillages de la voie {id} : {to}"),
        ))
    }

    fn vehicle_repair(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let part = args.get("part").and_then(Value::as_str);
        let (command, repaired) = repair_command(&mut self.engine.world, id, part)?;
        let out = self.execute(client, "vehicle_repair", command)?;
        let (_, vehicle, state, _) =
            vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let mut value = json!({
            "id": id.0,
            "repaired": repaired,
            "summary": out["summary"],
        });
        if let Some(b) = vehicle.params.built() {
            value["parts"] = parts_health(b, &state);
        }
        Ok((
            vec![json_text(&value)],
            format!("véhicule {id} : {} pièces réparées", repaired.len()),
        ))
    }

    fn vehicle_convert(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        if args.contains_key("id") {
            let id = arg_entity(args, "id")?;
            let (command, built) = edit::convert_command(&mut self.engine.world, id)?;
            let value = self.refit(client, "vehicle_convert", id, command, &built)?;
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
