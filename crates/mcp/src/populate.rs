//! Outils MCP de la phase 28 (remplir le monde) : `city_generate`, `vegetation_scatter`,
//! `vegetation_brush`.
//!
//! Tout passe par un seul `Command::Batch` par appel (annulable d'un undo) : fichiers du kit
//! (`.sekit` + modèles `.glb` générés) écrits par `Command::WriteFile` s'ils manquent, puis
//! entités créées / supprimées.

use std::path::Path;

use glam::Vec2;
use se_command::{Command, EntityId, assign_ids};
use se_core::Engine;
use se_ecs::world::World;
use se_ecs::{SerializedComponents, Transform3d};
use se_nav::{Footprint, Ground, NavGroundSource, Rng, collect_obstacles};
use se_populate::{
    Brush, City, CityParams, CityPiece, DEFAULT_KIT_DIR, Instance, Kit, Landmark, ScatterRules,
    Species, Vegetation, brush_add, brush_remove, default_kit, default_kit_models, default_species,
    register_populate_components, scatter,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, confirmed, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Kit utilisé quand l'appel n'en nomme pas.
pub const DEFAULT_KIT_PATH: &str = "models/kit/ville_simple.sekit";
/// Plafond d'entités créées par un appel.
const MAX_CREATED: usize = 60_000;

/// Installe navigation et peuplement dans un moteur : composants (`NavAgent`, `NavWander`,
/// `NavObstacle`, `CityPiece`, `Landmark`, `Vegetation`) et systèmes à pas fixe.
/// Sans effet la seconde fois.
///
/// # Errors
/// Erreur du registre.
pub fn install_populate(engine: &mut Engine) -> Result<(), se_ecs::EcsError> {
    se_nav::install_nav(engine)?;
    register_populate_components(&mut engine.registry)
}

pub(crate) fn defs() -> Vec<ToolDef> {
    let mut defs = vec![
        ToolDef {
            name: "city_generate",
            description: "Génère une ville procédurale : rues et avenues, îlots, parcelles, bâtiments assemblés depuis un kit modulaire .sekit (murs, fenêtres, portes, toits), places avec fontaine, parcs arborés, lampadaires, bancs, arbres d'alignement, lieux remarquables (Landmark, cibles des foules) et soleil. Chaque bâtiment a un NavObstacle. `params` : seed, size [x, z] (m, défaut 300×300), center, block_size, road_width, avenue_width, avenue_every, sidewalk, max_parcel, setback, density (0-1), floors [min, max], plaza_ratio, park_ratio, style (« plaster », « brick » ou « mixed »), vegetation (0-1), lamp_spacing, street_tree_spacing. `kit` : chemin d'un .sekit (défaut models/kit/ville_simple.sekit, créé avec ses .glb s'il manque). Remplacer une ville existante demande `confirm: true`. Ensuite : nav_build puis crowd_spawn. Annulable d'un undo.",
            schema: object(
                json!({
                    "params": { "type": "object" },
                    "kit": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "vegetation_scatter",
            description: "Placement procédural de végétation dans le rectangle `min` [x, z] – `max` [x, z] : échantillonnage de Poisson (espacement par espèce), mélange pondéré d'espèces filtrées par pente et altitude, à distance `clearance` des routes, trottoirs, places et obstacles. `species` (facultatif) : liste {name, model, weight, spacing, scale [min, max], max_slope, altitude [min, max], obstacle_radius} ; défaut : arbres, sapins, buissons et rochers du kit. `density` 0-1 (défaut 0,7), `seed`. Crée des entités Vegetation (+ NavObstacle pour les troncs et rochers). Annulable d'un undo.",
            schema: object(
                json!({
                    "min": vec2_schema(),
                    "max": vec2_schema(),
                    "species": { "type": "array", "items": { "type": "object" } },
                    "density": { "type": "number", "minimum": 0, "maximum": 1 },
                    "clearance": { "type": "number", "minimum": 0 },
                    "seed": { "type": "integer", "minimum": 0 },
                    "kit": { "type": "string" }
                }),
                &["min", "max"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "vegetation_brush",
            description: "Pinceau de végétation sur le disque `center` [x, z] / `radius` (m). `mode` « add » : environ `density` plantes pour 100 m² (défaut 4) en respectant l'espacement avec les plantes existantes et les règles des espèces ; `species` (noms) limite le mélange. `mode` « remove » : supprime les plantes du disque (seulement celles de `species` si donné), demande `confirm: true`. Annulable d'un undo.",
            schema: object(
                json!({
                    "mode": { "type": "string", "enum": ["add", "remove"] },
                    "center": vec2_schema(),
                    "radius": { "type": "number", "exclusiveMinimum": 0, "maximum": 500 },
                    "density": { "type": "number", "minimum": 0 },
                    "species": { "type": "array", "items": { "type": "string" } },
                    "seed": { "type": "integer", "minimum": 0 },
                    "kit": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["mode", "center", "radius"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::DESTROY,
        },
    ];
    defs.extend(crate::nav::defs());
    defs.extend(crate::nav_levels::defs());
    defs.extend(crate::action::defs());
    defs
}

pub(crate) fn vec2_schema() -> Value {
    json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 })
}

/// Lit `[x, z]` (ou `[x, y, z]`, y ignoré) dans `args[key]`.
pub(crate) fn arg_xz(args: &Map<String, Value>, key: &str) -> Result<Option<Vec2>, String> {
    let Some(v) = args.get(key).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let nums: Option<Vec<f32>> = v
        .as_array()
        .map(|a| a.iter().map(|x| x.as_f64().map(|f| f as f32)).collect())
        .unwrap_or(None);
    match nums.as_deref() {
        Some([x, z]) | Some([x, _, z]) => Ok(Some(Vec2::new(*x, *z))),
        _ => Err(format!(
            "argument « {key} » : [x, z] (ou [x, y, z]) attendu, reçu {v}"
        )),
    }
}

pub(crate) fn require_xz(args: &Map<String, Value>, key: &str) -> Result<Vec2, String> {
    arg_xz(args, key)?.ok_or_else(|| format!("argument « {key} » manquant ([x, z] attendu)"))
}

pub(crate) fn arg_f32(args: &Map<String, Value>, key: &str, default: f32) -> f32 {
    args.get(key)
        .and_then(Value::as_f64)
        .map_or(default, |v| v as f32)
}

/// Écrit un fichier seulement s'il manque.
fn write_if_missing(root: &Path, rel: &str, bytes: impl FnOnce() -> Vec<u8>) -> Option<Command> {
    let path = root.join(rel);
    (!path.exists()).then(|| Command::WriteFile {
        path: path.to_string_lossy().into_owned(),
        contents: Some(bytes()),
    })
}

/// Modèles du kit par défaut qui manquent sur le disque.
pub(crate) fn missing_default_models(root: &Path) -> Vec<Command> {
    default_kit_models()
        .into_iter()
        .filter_map(|(rel, bytes)| write_if_missing(root, &rel, || bytes))
        .collect()
}

/// Kit à utiliser et fichiers à écrire (kit par défaut et ses modèles s'ils manquent).
pub(crate) fn load_kit(
    root: &Path,
    args: &Map<String, Value>,
) -> Result<(Kit, String, Vec<Command>), String> {
    let rel = args
        .get("kit")
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_KIT_PATH)
        .to_owned();
    let path = safe_path(root, &rel, se_populate::KIT_EXTENSION)?;
    let mut files = missing_default_models(root);
    let kit = if path.exists() {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("lecture de « {rel} » impossible : {e}"))?;
        Kit::from_json(&text, &rel).map_err(|e| e.to_string())?
    } else if rel == DEFAULT_KIT_PATH {
        let kit = default_kit();
        files.extend(write_if_missing(root, &rel, || kit.to_json().into_bytes()));
        kit
    } else {
        return Err(format!(
            "kit « {rel} » introuvable ; le kit par défaut est « {DEFAULT_KIT_PATH} » (modèles dans {DEFAULT_KIT_DIR}/)"
        ));
    };
    Ok((kit, rel, files))
}

fn create(components: SerializedComponents) -> Command {
    Command::CreateEntity {
        id: None,
        components,
        scene_order: None,
    }
}

fn ground_of(world: &World) -> std::sync::Arc<dyn Ground> {
    world.get_resource::<NavGroundSource>().map_or_else(
        || std::sync::Arc::new(se_nav::FlatGround::new(0.0)) as std::sync::Arc<dyn Ground>,
        |g| g.0.clone(),
    )
}

/// Zones sans végétation : obstacles de navigation et dalles de la ville (rues, trottoirs,
/// places).
fn exclusions(world: &mut World) -> Vec<Footprint> {
    let mut out: Vec<Footprint> = collect_obstacles(world)
        .into_iter()
        .map(|(_, f)| f)
        .collect();
    let mut q = world.query::<(&CityPiece, &Transform3d)>();
    for (piece, t) in q.iter(world) {
        if matches!(piece.kind.as_str(), "road" | "trottoir" | "place") {
            out.push(Footprint::rect(
                Vec2::new(t.translation.x, t.translation.z),
                Vec2::new(t.scale.x.abs(), t.scale.z.abs()) * 0.5,
            ));
        }
    }
    out
}

/// Plantes existantes (entités `Vegetation`) : `(id, instance)`.
fn existing_plants(world: &mut World) -> Vec<(EntityId, Instance)> {
    let mut q = world.query::<(&EntityId, &Vegetation, &Transform3d)>();
    let mut out: Vec<(EntityId, Instance)> = q
        .iter(world)
        .map(|(id, v, t)| {
            (
                *id,
                Instance {
                    species: v.species.clone(),
                    position: t.translation,
                    yaw_degrees: t.rotation.y,
                    scale: t.scale.x,
                },
            )
        })
        .collect();
    out.sort_by_key(|(id, _)| *id);
    out
}

fn plant_entity(instance: &Instance, species: &[Species], index: usize) -> SerializedComponents {
    let s = species.iter().find(|s| s.name == instance.species);
    let mut c = SerializedComponents::new();
    c.insert(
        "Name".into(),
        json!(format!("{} {index}", instance.species)),
    );
    c.insert(
        "Transform3d".into(),
        json!({
            "translation": instance.position.to_array(),
            "rotation": [0.0, instance.yaw_degrees, 0.0],
            "scale": [instance.scale, instance.scale, instance.scale]
        }),
    );
    if let Some(s) = s {
        let model = crate::tree::in_family(&s.model, index);
        c.insert("Model3d".into(), json!({ "model": model }));
        if let Some(r) = s.obstacle_radius {
            c.insert(
                "NavObstacle".into(),
                json!({"shape": {"circle": {"radius": r / instance.scale.max(0.01)}}}),
            );
        }
    }
    c.insert("Vegetation".into(), json!({ "species": instance.species }));
    c
}

fn species_arg(args: &Map<String, Value>, kit: &Kit) -> Result<Vec<Species>, String> {
    match args.get("species") {
        Some(Value::Array(items)) if items.iter().all(Value::is_object) && !items.is_empty() => {
            serde_json::from_value(Value::Array(items.clone())).map_err(|e| {
                format!(
                    "argument « species » invalide ({e}) ; champs : name, model, weight, spacing, scale, max_slope, altitude, obstacle_radius"
                )
            })
        }
        _ => Ok(default_species(kit)),
    }
}

impl ToolContext<'_> {
    fn populate_ready(&mut self) -> Result<(), String> {
        install_populate(self.engine).map_err(|e| e.to_string())?;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        Ok(())
    }

    fn city_generate(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.populate_ready()?;
        let params: CityParams = match args.get("params") {
            None | Some(Value::Null) => CityParams::default(),
            Some(v) => serde_json::from_value(v.clone()).map_err(|e| {
                format!(
                    "argument « params » invalide : {e} ; champs : seed, size, center, block_size, jitter, road_width, avenue_width, avenue_every, sidewalk, max_parcel, setback, density, floors, plaza_ratio, park_ratio, style, vegetation, lamp_spacing, street_tree_spacing"
                )
            })?,
        };
        let (kit, kit_rel, files) = load_kit(self.assets_root, args)?;
        let city = City::generate(&params, &kit).map_err(|e| e.to_string())?;
        let entities = city.entities(&kit).map_err(|e| e.to_string())?;
        if entities.len() > MAX_CREATED {
            return Err(format!(
                "ville trop grande : {} entités (maximum {MAX_CREATED}) ; réduisez « size » ou « density »",
                entities.len()
            ));
        }
        // Ville précédente (pièces, lieux, végétation) : remplacée après confirmation.
        let mut old: Vec<EntityId> = {
            let world = &mut self.engine.world;
            let mut q = world.query::<(
                &EntityId,
                Option<&CityPiece>,
                Option<&Landmark>,
                Option<&Vegetation>,
            )>();
            q.iter(world)
                .filter(|(_, c, l, v)| c.is_some() || l.is_some() || v.is_some())
                .map(|(id, ..)| *id)
                .collect()
        };
        old.sort();
        if !old.is_empty() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : une ville existe déjà ({} entités CityPiece / Landmark / Vegetation), elle sera remplacée. Rappelez city_generate avec \"confirm\": true",
                old.len()
            ));
        }
        let (removed, written) = (old.len(), files.len());
        let created = entities.len();
        let mut commands = files;
        commands.extend(old.into_iter().map(|id| Command::DeleteEntity { id }));
        commands.extend(entities.into_iter().map(create));
        self.execute(
            client,
            "city_generate",
            Command::Batch {
                label: format!("ville procédurale (graine {})", params.seed),
                commands,
            },
        )?;
        let mut summary_json = city.summary();
        if let Value::Object(m) = &mut summary_json {
            m.insert("entities_created".into(), json!(created));
            m.insert("entities_removed".into(), json!(removed));
            m.insert("files_written".into(), json!(written));
            m.insert("kit".into(), json!(kit_rel));
            m.insert("seed".into(), json!(params.seed));
        }
        let b = city.bounds;
        let s = format!(
            "ville générée : {} bâtiments, {} rues, {} îlots, {} lieux remarquables, {created} entités (zone x {:.0}..{:.0}, z {:.0}..{:.0}). Suite : nav_build puis crowd_spawn",
            city.buildings.len(),
            city.roads.len(),
            city.blocks.len(),
            city.landmarks.len(),
            b.min.x,
            b.max.x,
            b.min.y,
            b.max.y
        );
        Ok((
            vec![json_text(&summary_json), ToolContent::Text(s.clone())],
            s,
        ))
    }

    fn vegetation_scatter(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.populate_ready()?;
        let (kit, _, files) = load_kit(self.assets_root, args)?;
        let species = species_arg(args, &kit)?;
        let (min, max) = (require_xz(args, "min")?, require_xz(args, "max")?);
        let rules = ScatterRules {
            species: species.clone(),
            min: min.to_array(),
            max: max.to_array(),
            density: arg_f32(args, "density", 0.7),
            clearance: arg_f32(args, "clearance", 1.0),
            seed: args.get("seed").and_then(Value::as_u64).unwrap_or(1),
        };
        let ground = ground_of(&self.engine.world);
        let excl = exclusions(&mut self.engine.world);
        let mut plants = scatter(&rules, ground.as_ref(), &excl).map_err(|e| e.to_string())?;
        // Pas de doublon avec la végétation existante (espacement de l'espèce).
        let existing = existing_plants(&mut self.engine.world);
        if !existing.is_empty() {
            let spacing = |name: &str| {
                species
                    .iter()
                    .find(|s| s.name == name)
                    .map_or(1.0, |s| s.spacing)
            };
            plants.retain(|p| {
                existing.iter().all(|(_, e)| {
                    e.position.distance(p.position) >= spacing(&p.species).min(spacing(&e.species))
                })
            });
        }
        if plants.len() > MAX_CREATED {
            return Err(format!(
                "{} plantes (maximum {MAX_CREATED}) : réduisez la zone ou « density »",
                plants.len()
            ));
        }
        let mut by_species: std::collections::BTreeMap<&str, usize> = Default::default();
        for p in &plants {
            *by_species.entry(p.species.as_str()).or_default() += 1;
        }
        let count = plants.len();
        let counts = json!(by_species);
        let mut commands = files;
        commands.extend(
            plants
                .iter()
                .enumerate()
                .map(|(i, p)| create(plant_entity(p, &species, i))),
        );
        self.execute(
            client,
            "vegetation_scatter",
            Command::Batch {
                label: format!("végétation : {count} plantes"),
                commands,
            },
        )?;
        let s = format!(
            "{count} plantes placées dans x {:.0}..{:.0}, z {:.0}..{:.0}",
            min.x, max.x, min.y, max.y
        );
        Ok((
            vec![
                json_text(&json!({"created": count, "by_species": counts})),
                ToolContent::Text(s.clone()),
            ],
            s,
        ))
    }

    fn vegetation_brush(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.populate_ready()?;
        let center = require_xz(args, "center")?;
        let radius = arg_f32(args, "radius", 0.0);
        if !(radius > 0.0 && radius <= 500.0) {
            return Err(format!(
                "argument « radius » : entre 0 et 500 m attendu, reçu {radius}"
            ));
        }
        let only: Option<Vec<String>> = match args.get("species") {
            Some(Value::Array(a)) => Some(
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
            ),
            _ => None,
        };
        let existing = existing_plants(&mut self.engine.world);
        let instances: Vec<Instance> = existing.iter().map(|(_, i)| i.clone()).collect();
        match args.get("mode").and_then(Value::as_str) {
            Some("remove") => {
                let mut hit: Vec<usize> = Vec::new();
                match &only {
                    Some(names) => {
                        for n in names {
                            hit.extend(brush_remove(&instances, center, radius, Some(n)));
                        }
                        hit.sort_unstable();
                        hit.dedup();
                    }
                    None => hit = brush_remove(&instances, center, radius, None),
                }
                if hit.is_empty() {
                    let s = format!(
                        "aucune plante dans le disque ({:.1}, {:.1}) r = {radius} m ({} plantes dans la scène)",
                        center.x,
                        center.y,
                        instances.len()
                    );
                    return Ok((vec![ToolContent::Text(s.clone())], s));
                }
                if !confirmed(args) {
                    return Err(format!(
                        "confirmation requise : {} plante(s) seront supprimées. Rappelez vegetation_brush avec \"confirm\": true",
                        hit.len()
                    ));
                }
                let count = hit.len();
                self.execute(
                    client,
                    "vegetation_brush",
                    Command::Batch {
                        label: format!("pinceau : {count} plantes retirées"),
                        commands: hit
                            .into_iter()
                            .map(|i| Command::DeleteEntity { id: existing[i].0 })
                            .collect(),
                    },
                )?;
                let s = format!("{count} plante(s) retirée(s)");
                Ok((
                    vec![
                        json_text(&json!({"removed": count})),
                        ToolContent::Text(s.clone()),
                    ],
                    s,
                ))
            }
            Some("add") => {
                let (kit, _, files) = load_kit(self.assets_root, args)?;
                let mut species = species_arg(&Map::new(), &kit)?;
                if let Some(names) = &only {
                    let all: Vec<String> = species.iter().map(|s| s.name.clone()).collect();
                    species.retain(|s| names.contains(&s.name));
                    if species.is_empty() {
                        return Err(format!(
                            "aucune espèce parmi {names:?} ; espèces du kit : {}",
                            all.join(", ")
                        ));
                    }
                }
                let ground = ground_of(&self.engine.world);
                let excl = exclusions(&mut self.engine.world);
                let seed = args.get("seed").and_then(Value::as_u64).unwrap_or_else(|| {
                    // Déterministe : dépend du coup de pinceau et du nombre de plantes.
                    (center.x.to_bits() as u64) << 32
                        ^ u64::from(center.y.to_bits())
                        ^ instances.len() as u64
                });
                let mut rng = Rng::new(seed);
                let brush = Brush {
                    center,
                    radius,
                    per_100m2: arg_f32(args, "density", 4.0),
                };
                let plants = brush_add(
                    &species,
                    ground.as_ref(),
                    &instances,
                    &excl,
                    brush,
                    &mut rng,
                )
                .map_err(|e| e.to_string())?;
                let count = plants.len();
                if count == 0 {
                    let s = "aucune place libre dans le disque (espacement, pente, routes ou obstacles)".to_owned();
                    return Ok((vec![ToolContent::Text(s.clone())], s));
                }
                let mut commands = files;
                commands.extend(
                    plants
                        .iter()
                        .enumerate()
                        .map(|(i, p)| create(plant_entity(p, &species, instances.len() + i))),
                );
                self.execute(
                    client,
                    "vegetation_brush",
                    Command::Batch {
                        label: format!("pinceau : {count} plantes"),
                        commands,
                    },
                )?;
                let s = format!(
                    "{count} plante(s) ajoutée(s) autour de ({:.1}, {:.1})",
                    center.x, center.y
                );
                Ok((
                    vec![
                        json_text(&json!({"added": count})),
                        ToolContent::Text(s.clone()),
                    ],
                    s,
                ))
            }
            other => Err(format!(
                "argument « mode » : « add » ou « remove » attendu, reçu {other:?}"
            )),
        }
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_populate(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "city_generate" => self.city_generate(client, args),
            "vegetation_scatter" => self.vegetation_scatter(client, args),
            "vegetation_brush" => self.vegetation_brush(client, args),
            other => return self.call_nav(client, other, args),
        })
    }
}
