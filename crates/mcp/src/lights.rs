//! Phase 42 : outils MCP des lumières et réglage fin des matériaux.
//!
//! - `light_list` : toutes les lumières de la scène (soleil, ponctuelles, 2D) ;
//! - `light_add` : ajoute une lumière à une position (`point`, `spot`, `panel`, `tube`, `sun` ou
//!   `2d`), en lumens, en lux, avec un profil IES au besoin (phase 121) ;
//! - `light_set` : modifie seulement les champs donnés de la lumière d'une entité ;
//! - `light_measure` : luxmètre et luminancemètre (phase 186, [`crate::light_meter`]) ;
//! - `light_bake` : lumière précalculée du décor fixe ([`crate::light_bake`]) ;
//! - `material_set` : modifie seulement les champs donnés du `Material3d` d'une entité
//!   (complément de `material_from_text`).
//!
//! Toute modification passe par `Command` (annulable, notée au journal IA). Les champs
//! inconnus sont refusés par le registre de composants, avec la liste des champs valides.

use std::path::Path;

use glam::Vec3;
use se_command::{Command, EntityId, entity_by_id, existing_ids};
use se_ecs::LampKind;
use se_render::{LampShape, LightProfile};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_id, arg_str, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module (groupe « lumières » du catalogue).
pub(crate) const TOOLS: &[&str] = &[
    "light_list",
    "light_add",
    "light_set",
    "light_measure",
    "light_bake",
    "material_set",
];

/// Composants de lumière, avec le nom court accepté par `light_add`.
const LIGHTS: &[(&str, &str)] = &[
    ("point", "PointLight"),
    ("sun", "DirectionalLight"),
    ("2d", "Light2d"),
    ("spot", "PointLight"),
    ("panel", "PointLight"),
    ("tube", "PointLight"),
];

/// Champs de `PointLight` acceptés tels quels par `light_add` et `lights_add`.
const LAMP_FIELDS: &[&str] = &[
    "color",
    "intensity",
    "range",
    "shadows",
    "lumens",
    "angle",
    "blend",
    "size",
    "ies",
    "visible",
];

/// Éclairement (lux) jugé négligeable : la portée d'une lampe donnée en lumens s'arrête là.
const FAINT_LUX: f32 = 1.0;

/// Trois nombres finis non tous nuls.
fn direction_of(v: &Value) -> Result<Vec3, String> {
    serde_json::from_value::<[f32; 3]>(v.clone())
        .ok()
        .map(Vec3::from)
        .filter(|d| d.is_finite() && d.length_squared() > 1e-12)
        .map(Vec3::normalize)
        .ok_or_else(|| format!("« direction » : [x, y, z] non nul attendu, reçu {v}"))
}

/// Rotation (degrés) d'une entité dont l'avant (−Z), ou l'axe X pour un tube, suit `d`.
fn rotation_toward(d: Vec3, tube: bool) -> [f32; 3] {
    let up = d.y.clamp(-1.0, 1.0).asin().to_degrees();
    if tube {
        [0.0, (-d.z).atan2(d.x).to_degrees(), up]
    } else {
        let flat = d.x.abs() + d.z.abs() > 1e-6;
        let turn = if flat { (-d.x).atan2(-d.z) } else { 0.0 };
        [up, turn.to_degrees(), 0.0]
    }
}

/// Lumière d'une ampoule LED pour un watt (lm).
const LED_LUMENS_PER_WATT: f64 = 100.0;
/// Ampoule de salon : ce que donne une lampe sans puissance dans une scène à la vraie échelle.
const ROOM_BULB_LUMENS: f64 = 800.0;

/// Composants `PointLight` et `Transform3d` d'une lampe décrite par `args`. `real` : la scène
/// suit la vraie échelle de lumière.
pub(crate) fn lamp_components(
    assets: &Path,
    kind: &str,
    position: [f64; 3],
    args: &Map<String, Value>,
    real: bool,
) -> Result<(Value, Value), String> {
    let mut lamp = Map::new();
    if kind != "point" {
        lamp.insert("kind".into(), json!(kind));
    }
    for key in LAMP_FIELDS {
        if let Some(v) = args.get(*key).filter(|v| !v.is_null()) {
            lamp.insert((*key).to_owned(), v.clone());
        }
    }
    let powered = ["intensity", "lumens", "ies"]
        .iter()
        .any(|k| lamp.contains_key(*k));
    if let Some(v) = args.get("watts").filter(|v| !v.is_null()) {
        let watts = v
            .as_f64()
            .filter(|w| w.is_finite() && *w >= 0.0)
            .ok_or_else(|| format!("« watts » : nombre positif attendu, reçu {v}"))?;
        if powered {
            return Err("« watts » : à donner seul, sans lumens, intensity ni ies".to_owned());
        }
        lamp.insert("lumens".into(), json!(watts * LED_LUMENS_PER_WATT));
    } else if real && !powered {
        lamp.insert("lumens".into(), json!(ROOM_BULB_LUMENS));
    }
    let light: se_ecs::PointLight = serde_json::from_value(Value::Object(lamp.clone()))
        .map_err(|e| format!("{e} ; champs valides : {}", fields_of("PointLight")))?;
    let profile = match light.ies.as_str() {
        "" => None,
        rel => Some(read_profile(assets, rel)?),
    };
    // Portée d'une lampe donnée en lumens : jusqu'à ce qu'elle n'éclaire presque plus.
    if !lamp.contains_key("range") && (light.lumens.is_some() || profile.is_some()) {
        let candela = match (&profile, light.lumens) {
            (Some(p), Some(lumens)) => lumens / p.lumens_per_candela().max(1e-4),
            (Some(p), None) => p.candela,
            (None, lumens) => {
                let [a, b] = light.size_or_default();
                let shape = match light.kind {
                    LampKind::Point => LampShape::default(),
                    LampKind::Spot => {
                        LampShape::spot(light.angle * (1.0 - light.blend), light.angle)
                    }
                    LampKind::Panel => LampShape::panel(a, b),
                    LampKind::Tube => LampShape::tube(a, b * 0.5),
                };
                lumens.unwrap_or(0.0) / shape.lumens_per_candela(None)
            }
        };
        let range = (candela / FAINT_LUX).sqrt().clamp(2.0, 200.0);
        lamp.insert("range".into(), json!((range * 10.0).round() / 10.0));
    }
    let tube = light.kind == LampKind::Tube;
    let direction = match args.get("direction").filter(|v| !v.is_null()) {
        Some(v) => Some(direction_of(v)?),
        // Sans indication : un projecteur, un panneau et un luminaire éclairent vers le bas.
        None if tube || (kind == "point" && light.ies.is_empty()) => None,
        None => Some(Vec3::NEG_Y),
    };
    let mut transform = json!({ "translation": position });
    if let Some(d) = direction {
        transform["rotation"] = json!(rotation_toward(d, tube));
    }
    Ok((Value::Object(lamp), transform))
}

/// Profil IES `rel` des assets.
fn read_profile(assets: &Path, rel: &str) -> Result<LightProfile, String> {
    let path = se_core::asset_path(assets, rel);
    let bytes = std::fs::read(&path).map_err(|e| {
        format!(
            "profil IES « {rel} » illisible dans {} : {e} (déposer le fichier .ies du fabricant dans les assets)",
            assets.display()
        )
    })?;
    LightProfile::parse(&String::from_utf8_lossy(&bytes)).map_err(|e| format!("« {rel} » : {e}"))
}

/// Champs modifiables de chaque composant (pour les messages d'erreur).
fn fields_of(component: &str) -> &'static str {
    match component {
        "PointLight" => {
            "kind (point | spot | panel | tube), color, intensity, lumens, range, shadows, angle, blend, size, ies, visible"
        }
        "DirectionalLight" => "direction, color, intensity, lux, ambient, shadows",
        "Light2d" => {
            "kind (point | spot), color, intensity, radius, height, direction, angle, shadows"
        }
        _ => "base_color, metallic, roughness, emissive, opacity, shader… (voir get_component)",
    }
}

pub(crate) fn defs() -> Vec<ToolDef> {
    let kinds: Vec<&str> = LIGHTS.iter().map(|(k, _)| *k).collect();
    vec![
        crate::light_meter::def(),
        crate::light_bake::def(),
        ToolDef {
            name: "light_list",
            description: "Liste les lumières de la scène : soleil (DirectionalLight), lampes 3D (PointLight : ampoules, projecteurs, panneaux, tubes) et lumières 2D (Light2d). Pour chacune : id, nom, type, position et réglages.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "light_add",
            description: "Ajoute une lumière. `kind` : point (ampoule, torche ; Transform3d à `position` [x, y, z]), spot (projecteur, phare, lampe torche : `angle` du cône en degrés, `blend` 0 à 1 pour un bord doux), panel (dalle lumineuse : `size` [largeur, hauteur] en m), tube (néon : `size` [longueur, diamètre] en m), sun (soleil ; pour modifier le soleil existant, utiliser plutôt light_set) ou 2d (Transform à `position` [x, y]). Réglages facultatifs : `color` [r, g, b] linéaire, `lumens` (flux réel d'une lampe : ampoule de salon 800, dalle de bureau 3600, phare 1500, lampadaire 10000 ; la portée est alors calculée), `watts` (ampoule LED : 10 W donnent 1000 lumens) ou `intensity`, `lux` (sun : plein soleil 100000, ciel couvert 10000, pleine lune 0.25), `range` (lampe) ou `radius` (2d), `shadows`, `ies` (fichier .ies d'un vrai luminaire dans les assets, kind point), `visible` (panel, tube : montrer la surface lumineuse), `direction` ([x, y, z] ; vers le bas par défaut pour spot, panel et ies ; axe du tube ; degrés pour 2d). Renvoie l'id. Annulable.",
            schema: object(
                json!({
                    "kind": { "type": "string", "enum": kinds },
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3 },
                    "name": { "type": "string" },
                    "color": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "intensity": { "type": "number", "minimum": 0 },
                    "lumens": { "type": "number", "minimum": 0 },
                    "watts": { "type": "number", "minimum": 0 },
                    "lux": { "type": "number", "minimum": 0 },
                    "angle": { "type": "number", "minimum": 0.5, "maximum": 179 },
                    "blend": { "type": "number", "minimum": 0, "maximum": 1 },
                    "size": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "ies": { "type": "string" },
                    "visible": { "type": "boolean" },
                    "range": { "type": "number", "minimum": 0 },
                    "radius": { "type": "number", "minimum": 0 },
                    "shadows": { "type": "boolean" },
                    "direction": {}
                }),
                &["kind"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "light_set",
            description: "Modifie la lumière de l'entité `id` : seuls les champs de `values` changent, les autres sont gardés. PointLight : kind (point, spot, panel, tube), color, intensity, lumens, range, shadows, angle, blend, size, ies, visible, et direction [x, y, z] qui tourne l'entité ; DirectionalLight : direction, color, intensity, lux, ambient, shadows ; Light2d : kind, color, intensity, radius, height, direction, angle, shadows. Annulable.",
            schema: object(
                json!({ "id": { "type": "integer", "minimum": 1 }, "values": { "type": "object" } }),
                &["id", "values"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "material_set",
            description: "Modifie le matériau (Material3d) de l'entité `id` : seuls les champs de `values` changent (ex. {\"roughness\": 0.2, \"metallic\": 1}). Sans matériau, part du matériau par défaut. Lire les champs avec get_component (name: Material3d). Annulable.",
            schema: object(
                json!({ "id": { "type": "integer", "minimum": 1 }, "values": { "type": "object" } }),
                &["id", "values"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
    ]
}

/// Copie les champs de `values` dans `base` (objet JSON).
fn merge(base: &mut Value, values: &Map<String, Value>) {
    if !base.is_object() {
        *base = Value::Object(Map::new());
    }
    if let Some(obj) = base.as_object_mut() {
        for (k, v) in values {
            obj.insert(k.clone(), v.clone());
        }
    }
}

fn arg_values(args: &Map<String, Value>) -> Result<&Map<String, Value>, String> {
    args.get("values")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            "argument « values » manquant (objet attendu, ex. {\"intensity\": 4})".to_owned()
        })
}

impl ToolContext<'_> {
    /// Composants de l'entité `id` (sérialisés).
    fn components_of(&mut self, id: EntityId) -> Result<Map<String, Value>, String> {
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        let all = self
            .engine
            .registry
            .serialize_entity(world, entity)
            .map_err(|e| e.to_string())?;
        Ok(all.into_iter().collect())
    }

    /// La scène ouverte suit-elle la vraie échelle de lumière ?
    pub(crate) fn real_light(&mut self) -> bool {
        let world = &mut self.engine.world;
        let path = se_core::asset_path(self.assets_root, se_ecs::RENDER_FILE);
        se_ecs::ProjectRender::load(world, &path);
        se_ecs::real_light(world)
    }

    fn light_list(&mut self) -> Out {
        let mut rows = Vec::new();
        for id in existing_ids(&mut self.engine.world) {
            let Ok(components) = self.components_of(id) else {
                continue;
            };
            for (kind, component) in &LIGHTS[..3] {
                if let Some(value) = components.get(*component) {
                    let lamp = value.get("kind").and_then(Value::as_str);
                    let kind = lamp.filter(|_| *component == "PointLight").unwrap_or(kind);
                    let position = components
                        .get("Transform3d")
                        .or_else(|| components.get("Transform"))
                        .and_then(|t| t.get("translation"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    rows.push(json!({
                        "id": id.0,
                        "name": components.get("Name").cloned().unwrap_or(Value::Null),
                        "kind": kind,
                        "component": component,
                        "position": position,
                        "values": value,
                    }));
                }
            }
        }
        let summary = format!("{} lumière(s)", rows.len());
        Ok((vec![json_text(&json!({ "lights": rows }))], summary))
    }

    fn light_add(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let kind = arg_str(args, "kind")?;
        let Some((kind, component)) = LIGHTS.iter().find(|(k, _)| *k == kind) else {
            let known: Vec<&str> = LIGHTS.iter().map(|(k, _)| *k).collect();
            return Err(format!(
                "type de lumière « {kind} » inconnu ; types existants : {}",
                known.join(", ")
            ));
        };
        let is_2d = *kind == "2d";
        let dims = if is_2d { 2 } else { 3 };
        let position: Vec<f64> = match args.get("position") {
            None | Some(Value::Null) => vec![0.0; dims],
            Some(v) => serde_json::from_value::<Vec<f64>>(v.clone())
                .ok()
                .filter(|p| p.len() == dims)
                .ok_or_else(|| format!("« position » : {dims} nombres attendus, reçu {v}"))?,
        };
        let real = self.real_light();
        let (value, transform) = if *component == "PointLight" {
            lamp_components(
                self.assets_root,
                kind,
                [position[0], position[1], position[2]],
                args,
                real,
            )?
        } else {
            let mut settings = Map::new();
            for key in [
                "color",
                "intensity",
                "lux",
                "radius",
                "shadows",
                "direction",
            ] {
                if let Some(v) = args.get(key).filter(|v| !v.is_null()) {
                    settings.insert(key.to_owned(), v.clone());
                }
            }
            (Value::Object(settings), json!({ "translation": position }))
        };
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map_or_else(|| format!("lumière {kind}"), str::to_owned);
        let place = if is_2d { "Transform" } else { "Transform3d" };
        let mut components: Vec<(String, Value)> = vec![
            ("Name".to_owned(), json!(name)),
            ((*component).to_owned(), value.clone()),
        ];
        if *kind != "sun" {
            components.push((place.to_owned(), transform));
        }
        let res = self
            .execute(
                client,
                "light_add",
                Command::CreateEntity {
                    id: None,
                    components: components.into_iter().collect(),
                    scene_order: None,
                },
            )
            .map_err(|e| {
                format!(
                    "{e} ; champs valides de {component} : {}",
                    fields_of(component)
                )
            })?;
        let summary = format!("lumière {kind} ajoutée (entité {})", res["id"]);
        Ok((
            vec![json_text(
                &json!({ "id": res["id"], "component": component, "values": value }),
            )],
            summary,
        ))
    }

    /// Fusionne `values` dans le composant `component` de `id` et l'applique.
    fn merge_component(
        &mut self,
        client: &str,
        tool: &str,
        id: EntityId,
        component: &str,
        current: Value,
        values: &Map<String, Value>,
    ) -> Out {
        let mut value = current;
        merge(&mut value, values);
        self.execute(
            client,
            tool,
            Command::SetComponent {
                id,
                name: component.to_owned(),
                value: value.clone(),
            },
        )
        .map_err(|e| {
            format!(
                "{e} ; champs valides de {component} : {}",
                fields_of(component)
            )
        })?;
        // Relit la valeur complète, valeurs par défaut comprises.
        let stored = self
            .components_of(id)?
            .get(component)
            .cloned()
            .unwrap_or(value);
        let keys: Vec<&str> = values.keys().map(String::as_str).collect();
        let summary = format!(
            "{component} de l'entité {} : {} modifié(s)",
            id.0,
            keys.join(", ")
        );
        Ok((
            vec![json_text(
                &json!({ "id": id.0, "component": component, "values": stored }),
            )],
            summary,
        ))
    }

    fn light_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let values = arg_values(args)?;
        let components = self.components_of(id)?;
        let Some((component, current)) = LIGHTS
            .iter()
            .find_map(|(_, c)| components.get(*c).map(|v| (*c, v.clone())))
        else {
            let present: Vec<&str> = components.keys().map(String::as_str).collect();
            return Err(format!(
                "l'entité {} n'a pas de lumière (PointLight, DirectionalLight ou Light2d) ; composants présents : {}. Ajouter une lumière : light_add",
                id.0,
                present.join(", ")
            ));
        };
        // La direction d'une lampe est celle de son entité.
        if component == "PointLight"
            && let Some(direction) = values.get("direction")
        {
            let direction = direction_of(direction)?;
            let mut values = values.clone();
            values.remove("direction");
            let kind = values.get("kind").or_else(|| current.get("kind"));
            let tube = kind.and_then(Value::as_str) == Some("tube");
            let place = components
                .get("Transform3d")
                .cloned()
                .unwrap_or_else(|| json!({ "translation": [0, 0, 0] }));
            let turn = json!({ "rotation": rotation_toward(direction, tube) });
            let turn = turn.as_object().cloned().unwrap_or_default();
            let turned =
                self.merge_component(client, "light_set", id, "Transform3d", place, &turn)?;
            if values.is_empty() {
                return Ok(turned);
            }
            return self.merge_component(client, "light_set", id, component, current, &values);
        }
        self.merge_component(client, "light_set", id, component, current, values)
    }

    fn material_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let values = arg_values(args)?;
        let components = self.components_of(id)?;
        let current = components
            .get("Material3d")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        self.merge_component(client, "material_set", id, "Material3d", current, values)
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_lights(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "light_list" => self.light_list(),
            "light_add" => self.light_add(client, args),
            "light_set" => self.light_set(client, args),
            "light_measure" => self.light_measure(args),
            "light_bake" => self.light_bake(client, args),
            "material_set" => self.material_set(client, args),
            _ => return None,
        })
    }
}
