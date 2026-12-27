//! Outils MCP de la navigation (phase 28) : `nav_build`, `nav_path`, `nav_add_obstacle`,
//! `crowd_spawn`, `crowd_status` ; étages, échelles, portes et ascenseurs : `nav_levels`.
//!
//! Le navmesh et les flow fields sont des caches recalculés depuis l'ECS (sol, entités
//! `NavObstacle`) : `nav_build` ne modifie pas la scène. Obstacles et PNJ sont des entités
//! créées par `Command` (annulables) ; le navmesh suit les obstacles tuile par tuile.

use std::time::Instant;

use glam::{Vec2, Vec3};
use se_command::{Command, EntityId};
use se_ecs::{SerializedComponents, Transform3d};
use se_nav::{
    AgentSize, CrowdSettings, LinkMask, NavAgent, NavConfig, NavElevator, NavLinkKind, NavMode,
    NavObstacle, NavState, NavWander, NavWorld, Rng, build_nav_world_sizes, nav_sync_obstacles,
};
use se_populate::{CityPiece, Landmark};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::nav_levels::{arg_position, position_schema};
use crate::populate::{arg_f32, arg_xz, missing_default_models, require_xz, vec2_schema};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Modèle des PNJ par défaut (kit par défaut).
pub(crate) const NPC_MODEL: &str = "models/kit/pnj.glb";
/// Modèle des barrières par défaut (kit par défaut).
const BARRIER_MODEL: &str = "models/kit/barriere.glb";
/// Plafond de PNJ créés par appel.
const MAX_SPAWN: u64 = 5000;

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "nav_build",
            description: "Construit le navmesh automatique depuis le sol et les entités NavObstacle (bâtiments, troncs, barrières) : grille marchable (rayon des agents, pente max), régions convexes, portails ; sert à A* et aux flow fields. `min` / `max` [x, z] : zone couverte (défaut : emprise de la ville / des obstacles + 8 m). Les colliders fixes (dalles, marches, rampes, murs) et les NavSurface donnent les étages ; échelles, sauts et ascenseurs (nav_link_add, nav_elevator_add) les relient. Réglages : cell_size (m, défaut 0,5 ; 0,25 si la scène a des étages), agent_radius (0,4 ; 0,3 avec des étages), agent_height (1,8), max_step (plus haute marche, 0,4), tile_cells (32), max_slope_degrees (35), flow_factor (2). `sizes` : autres tailles d'agent [{name, radius, height, max_step, max_slope_degrees}], à reprendre dans NavAgent.size (une grosse créature ne passe pas les portes). Ne modifie pas la scène (cache recalculable) ; ensuite les obstacles ajoutés, déplacés ou supprimés ne reconstruisent que leurs tuiles.",
            schema: object(
                json!({
                    "min": vec2_schema(),
                    "max": vec2_schema(),
                    "cell_size": { "type": "number", "exclusiveMinimum": 0 },
                    "agent_radius": { "type": "number", "minimum": 0 },
                    "agent_height": { "type": "number", "exclusiveMinimum": 0 },
                    "max_step": { "type": "number", "minimum": 0 },
                    "sizes": { "type": "array", "items": { "type": "object" } },
                    "tile_cells": { "type": "integer", "minimum": 4, "maximum": 45 },
                    "max_slope_degrees": { "type": "number", "minimum": 0, "maximum": 89 },
                    "flow_factor": { "type": "integer", "minimum": 1, "maximum": 8 }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "nav_path",
            description: "Chemin le plus court sur le navmesh de `from` à `to` ([x, z] ou [x, y, z]) : A* sur les régions puis entonnoir ; `y` choisit l'étage. Renvoie les points [x, y, z], la longueur, le coût, les régions traversées et les passages empruntés (échelle, saut, ascenseur), ou une erreur claire (hors zone, dans un obstacle, non relié). Lecture seule.",
            schema: object(
                json!({
                    "from": position_schema(),
                    "to": position_schema(),
                    "elevators": { "type": "boolean" }
                }),
                &["from", "to"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "nav_add_obstacle",
            description: "Pose un obstacle dynamique (entité NavObstacle + barrière visible) en `position` [x, z] ou [x, y, z] : `half_extents` [x, z] (rectangle, défaut [1, 1]) ou `radius` (disque), `yaw` en degrés. Le navmesh est réparé tout de suite sur les tuiles touchées ; les PNJ dont le chemin les traverse recalculent. `visible: false` : sans modèle. `height` (m) : ne bloque que son étage (défaut : 2 m si `position` a un y et que la scène a des étages, sinon toute la hauteur). Annulable (undo retire l'obstacle et répare le navmesh).",
            schema: object(
                json!({
                    "position": position_schema(),
                    "height": { "type": "number", "minimum": 0 },
                    "half_extents": vec2_schema(),
                    "radius": { "type": "number", "exclusiveMinimum": 0 },
                    "yaw": { "type": "number" },
                    "visible": { "type": "boolean" },
                    "name": { "type": "string" }
                }),
                &["position"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "crowd_spawn",
            description: "Fait apparaître `count` PNJ (1 à 5000) sur les rues de la ville (ou dans `min`/`max` [x, z]), qui marchent seuls à 20 Hz : `mode` « path » (A* individuel), « flow » (flow fields partagés par destination, pour les foules) ou « mixed » (moitié-moitié, défaut). Destinations : lieux remarquables (Landmark) les plus proches (`nearest`, défaut 3) si la scène en a, sinon promenade dans un rayon `wander_radius` (défaut 60 m). `speed` [min, max] m/s (défaut [1,2, 1,8]), `seed`, `model` (.glb, défaut le PNJ du kit, sans animation) : un modèle qui a un clip de marche (ex. models/personnage_lod0.glb) marche vraiment (Animator, CrowdGait) et chaque PNJ reçoit sa propre apparence (CrowdLook). `y` : étage où ils apparaissent (hauteur du sol). `wander: false` : ils attendent sur place un crowd_goto. `size` : taille d'agent donnée à nav_build. Renvoie leurs `ids`, à donner à crowd_goto, crowd_join ou crowd_group. Demande un navmesh (nav_build). Annulable d'un undo.",
            schema: object(
                json!({
                    "count": { "type": "integer", "minimum": 1, "maximum": MAX_SPAWN },
                    "mode": { "type": "string", "enum": ["path", "flow", "mixed"] },
                    "min": vec2_schema(),
                    "max": vec2_schema(),
                    "nearest": { "type": "integer", "minimum": 0 },
                    "wander_radius": { "type": "number", "exclusiveMinimum": 0 },
                    "speed": vec2_schema(),
                    "seed": { "type": "integer", "minimum": 0 },
                    "y": { "type": "number" },
                    "wander": { "type": "boolean" },
                    "size": { "type": "string" },
                    "model": { "type": "string" }
                }),
                &["count"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "crowd_status",
            description: "État de la foule : PNJ par état (moving, waiting, arrived, unreachable, idle, climbing, jumping, queuing, riding, opening), par hauteur (`by_height`), ascenseurs (étage, phase, passagers transportés) et par mode, bloqués (sans avancer depuis plus de 30 ticks), arrivées cumulées, chemins calculés / invalidés, abandons, écart entre les deux PNJ les plus proches (`closest_m`) et paires qui se chevauchent (`overlaps`), files, groupes, abris, durée du dernier pas de foule (ms), flow fields en cache, statistiques du navmesh. Lecture seule.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn no_navmesh() -> String {
    "navmesh absent : appelez d'abord nav_build (après city_generate ou la pose des obstacles)"
        .to_owned()
}

impl ToolContext<'_> {
    fn nav_build(&mut self, args: &Map<String, Value>) -> Out {
        crate::populate::install_populate(self.engine).map_err(|e| e.to_string())?;
        se_command::assign_ids(&mut self.engine.world, &self.engine.registry);
        let sizes: Vec<AgentSize> = args
            .get("sizes")
            .cloned()
            .map(|v| serde_json::from_value(v).map_err(|e| format!("argument « sizes » : {e}")))
            .transpose()?
            .unwrap_or_default();
        let world = &mut self.engine.world;
        let solids = se_nav::collect_solids(world);
        let (min, max) = match (arg_xz(args, "min")?, arg_xz(args, "max")?) {
            (Some(a), Some(b)) => (a, b),
            (None, None) => {
                // Emprise de la ville et des obstacles.
                let mut lo = Vec2::splat(f32::MAX);
                let mut hi = Vec2::splat(f32::MIN);
                let mut q =
                    world.query::<(&Transform3d, Option<&CityPiece>, Option<&NavObstacle>)>();
                for (t, c, o) in q.iter(world) {
                    if c.is_none() && o.is_none() {
                        continue;
                    }
                    // Les dalles (sol, rues) sont étirées par leur échelle.
                    let half = if c.is_some_and(|c| c.kind != "ground") && o.is_none() {
                        Vec2::new(t.scale.x.abs(), t.scale.z.abs()) * 0.5
                    } else {
                        Vec2::ZERO
                    };
                    let p = Vec2::new(t.translation.x, t.translation.z);
                    lo = lo.min(p - half);
                    hi = hi.max(p + half);
                }
                for (_, solid) in &solids {
                    let (a, b) = solid.aabb();
                    lo = lo.min(Vec2::new(a.x, a.z));
                    hi = hi.max(Vec2::new(b.x, b.z));
                }
                if lo.x > hi.x {
                    return Err("zone du navmesh inconnue : aucune entité CityPiece, NavObstacle ni collider fixe ; donnez « min » et « max » [x, z]".to_owned());
                }
                (lo - Vec2::splat(8.0), hi + Vec2::splat(8.0))
            }
            _ => return Err("donnez « min » ET « max » [x, z], ou aucun des deux".to_owned()),
        };
        // Escaliers et portes demandent une grille fine : par défaut dès que la scène a des
        // solides, tant que la carte reste raisonnable.
        let mut d = NavConfig::default();
        let area = (max - min).element_product();
        if !solids.is_empty() && area / (0.25 * 0.25) <= 4_000_000.0 {
            d.cell_size = 0.25;
            d.agent_radius = 0.3;
        }
        let config = NavConfig {
            cell_size: arg_f32(args, "cell_size", d.cell_size),
            agent_radius: arg_f32(args, "agent_radius", d.agent_radius),
            agent_height: arg_f32(args, "agent_height", d.agent_height),
            max_step: arg_f32(args, "max_step", d.max_step),
            tile_cells: args
                .get("tile_cells")
                .and_then(Value::as_u64)
                .map_or(d.tile_cells, |v| v as u32),
            max_slope_degrees: arg_f32(args, "max_slope_degrees", d.max_slope_degrees),
            min: min.to_array(),
            max: max.to_array(),
            flow_factor: args
                .get("flow_factor")
                .and_then(Value::as_u64)
                .map_or(d.flow_factor, |v| v as u32),
        };
        let settings = world
            .get_resource::<NavWorld>()
            .map_or_else(CrowdSettings::default, |n| n.settings);
        let started = Instant::now();
        let stats =
            build_nav_world_sizes(world, config, &sizes, settings).map_err(|e| e.to_string())?;
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        let broken: Vec<Value> = world
            .get_resource::<NavWorld>()
            .map(|n| n.mesh.broken_links())
            .unwrap_or_default()
            .iter()
            .map(|l| json!({"id": l.key, "from": l.from, "to": l.to}))
            .collect();
        let mut s = format!(
            "navmesh construit en {ms:.0} ms : {} régions convexes, {} tuiles, {} obstacles, {:.0} % marchable (x {:.0}..{:.0}, z {:.0}..{:.0})",
            stats.regions,
            stats.tiles,
            stats.obstacles,
            stats.walkable_cells as f32 * 100.0 / stats.cells.max(1) as f32,
            min.x,
            max.x,
            min.y,
            max.y
        );
        if stats.solids > 0 {
            s = format!(
                "{s} ; étages : {} régions sur {} solides, {} passages utilisables",
                stats.level_regions, stats.solids, stats.links
            );
        }
        if !broken.is_empty() {
            s = format!(
                "{s} ; {} passage(s) sans sol à un bout (voir broken_links)",
                broken.len()
            );
        }
        let value = json!({
            "broken_links": broken,
            "sizes": sizes,
            "stats": serde_json::to_value(stats).unwrap_or_default(),
            "config": serde_json::to_value(config).unwrap_or_default(),
            "build_ms": ms,
        });
        Ok((vec![json_text(&value), ToolContent::Text(s.clone())], s))
    }

    fn nav_path(&mut self, args: &Map<String, Value>) -> Out {
        let position = |key: &str| {
            arg_position(args, key)?
                .ok_or_else(|| format!("argument « {key} » manquant ([x, y, z] attendu)"))
        };
        let (from, to) = (position("from")?, position("to")?);
        let nav = self
            .engine
            .world
            .get_resource::<NavWorld>()
            .ok_or_else(no_navmesh)?;
        let mesh = &nav.mesh;
        let ground = |(p, has_y): (Vec3, bool)| {
            let y = if has_y {
                p.y
            } else {
                mesh.height(Vec2::new(p.x, p.z))
            };
            Vec3::new(p.x, y, p.z)
        };
        let allowed = if args.get("elevators").and_then(Value::as_bool) == Some(false) {
            LinkMask::ALL.without(NavLinkKind::Elevator)
        } else {
            LinkMask::ALL
        };
        let route = mesh
            .find_path_3d(ground(from), ground(to), allowed)
            .map_err(|e| e.to_string())?;
        let points: Vec<[f32; 3]> = route
            .points
            .iter()
            .zip(&route.heights)
            .map(|(p, y)| [p.x, *y, p.y])
            .collect();
        let length = route.length();
        let links: Vec<Value> = route
            .links
            .iter()
            .map(|l| json!({"kind": l.link.kind, "id": l.link.key, "from": l.link.from, "to": l.link.to}))
            .collect();
        let s = format!(
            "chemin de {length:.1} m, {} points, {} régions traversées, {} passage(s)",
            points.len(),
            route.polys.len(),
            links.len()
        );
        let value = json!({
            "points": points,
            "length": length,
            "cost": route.cost,
            "links": links,
            "regions": route.polys.len(),
            "tiles": route.tiles(),
        });
        Ok((vec![json_text(&value), ToolContent::Text(s.clone())], s))
    }

    fn nav_add_obstacle(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        crate::populate::install_populate(self.engine).map_err(|e| e.to_string())?;
        let pos = require_xz(args, "position")?;
        let y = args
            .get("position")
            .and_then(Value::as_array)
            .filter(|a| a.len() == 3)
            .and_then(|a| a[1].as_f64())
            .map_or_else(
                || {
                    self.engine
                        .world
                        .get_resource::<NavWorld>()
                        .map_or(0.0, |n| n.mesh.height(pos))
                },
                |y| y as f32,
            );
        let yaw = arg_f32(args, "yaw", 0.0);
        let on_floor = arg_position(args, "position")?.is_some_and(|(_, has_y)| has_y)
            && self
                .engine
                .world
                .get_resource::<NavWorld>()
                .is_some_and(|n| n.mesh.has_levels());
        let height = arg_f32(args, "height", if on_floor { 2.0 } else { 0.0 });
        let (shape, scale) = if let Some(r) = args.get("radius").and_then(Value::as_f64) {
            let r = r as f32;
            (json!({"circle": {"radius": 0.5}}), [r * 2.0, 1.0, r * 2.0])
        } else {
            let h = arg_xz(args, "half_extents")?.unwrap_or(Vec2::ONE);
            if !(h.x > 0.0 && h.y > 0.0) {
                return Err(format!(
                    "« half_extents » doivent être > 0, reçu [{}, {}]",
                    h.x, h.y
                ));
            }
            (
                json!({"box": {"half_extents": [0.5, 0.5]}}),
                [h.x * 2.0, 1.0, h.y * 2.0],
            )
        };
        let visible = args.get("visible").and_then(Value::as_bool) != Some(false);
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("obstacle")
            .to_owned();
        let mut c = SerializedComponents::new();
        c.insert("Name".into(), json!(name));
        c.insert(
            "Transform3d".into(),
            json!({"translation": [pos.x, y, pos.y], "rotation": [0.0, yaw, 0.0], "scale": scale}),
        );
        c.insert(
            "NavObstacle".into(),
            json!({ "shape": shape, "height": height }),
        );
        let mut commands = Vec::new();
        if visible {
            c.insert("Model3d".into(), json!({ "model": BARRIER_MODEL }));
            commands.extend(missing_default_models(self.assets_root));
        }
        commands.push(Command::CreateEntity {
            id: None,
            components: c,
            scene_order: None,
        });
        let out = self.execute(
            client,
            "nav_add_obstacle",
            Command::Batch {
                label: format!("obstacle « {name} »"),
                commands,
            },
        )?;
        // Réparation immédiate du navmesh (sans attendre le prochain tick).
        let before = self
            .engine
            .world
            .get_resource::<NavWorld>()
            .map(|n| n.mesh.stats().tiles_rebuilt);
        nav_sync_obstacles(&mut self.engine.world);
        let rebuilt = match (before, self.engine.world.get_resource::<NavWorld>()) {
            (Some(b), Some(n)) => Some(n.mesh.stats().tiles_rebuilt - b),
            _ => None,
        };
        let id = out["id"].as_u64();
        let s = match rebuilt {
            Some(t) => format!(
                "obstacle {} posé en ({:.1}, {:.1}) ; {t} tuile(s) du navmesh reconstruite(s)",
                id.unwrap_or_default(),
                pos.x,
                pos.y
            ),
            None => format!(
                "obstacle {} posé en ({:.1}, {:.1}) ; pas encore de navmesh (nav_build)",
                id.unwrap_or_default(),
                pos.x,
                pos.y
            ),
        };
        Ok((
            vec![
                json_text(&json!({"id": id, "tiles_rebuilt": rebuilt})),
                ToolContent::Text(s.clone()),
            ],
            s,
        ))
    }

    #[allow(clippy::too_many_lines)]
    fn crowd_spawn(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        crate::populate::install_populate(self.engine).map_err(|e| e.to_string())?;
        let count = args.get("count").and_then(Value::as_u64).unwrap_or(0);
        if !(1..=MAX_SPAWN).contains(&count) {
            return Err(format!(
                "argument « count » : entre 1 et {MAX_SPAWN} attendu, reçu {count}"
            ));
        }
        let mode = args.get("mode").and_then(Value::as_str).unwrap_or("mixed");
        if !matches!(mode, "path" | "flow" | "mixed") {
            return Err(format!(
                "argument « mode » : « path », « flow » ou « mixed » attendu, reçu « {mode} »"
            ));
        }
        let seed = args.get("seed").and_then(Value::as_u64).unwrap_or(1);
        let speed = arg_xz(args, "speed")?.unwrap_or(Vec2::new(1.2, 1.8));
        let nearest = args.get("nearest").and_then(Value::as_u64).unwrap_or(3) as u32;
        let wander_radius = arg_f32(args, "wander_radius", 60.0);
        let model = args
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or(NPC_MODEL)
            .to_owned();
        let area = match (arg_xz(args, "min")?, arg_xz(args, "max")?) {
            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
            (None, None) => None,
            _ => return Err("donnez « min » ET « max » [x, z], ou aucun des deux".to_owned()),
        };
        let gait = self.walking_gait(&model)?;
        let world = &mut self.engine.world;
        if world.get_resource::<NavWorld>().is_none() {
            return Err(no_navmesh());
        }
        // Zones d'apparition : la zone demandée, sinon les rues, sinon tout le navmesh.
        let mut zones: Vec<(Vec2, Vec2)> = Vec::new();
        if let Some(a) = area {
            zones.push(a);
        } else {
            let mut q = world.query::<(&CityPiece, &Transform3d)>();
            for (c, t) in q.iter(world) {
                if c.kind == "road" {
                    let p = Vec2::new(t.translation.x, t.translation.z);
                    let h = Vec2::new(t.scale.x.abs(), t.scale.z.abs()) * 0.5;
                    zones.push((p - h, p + h));
                }
            }
            zones.sort_by(|a, b| {
                (a.0.x, a.0.y, a.1.x, a.1.y)
                    .partial_cmp(&(b.0.x, b.0.y, b.1.x, b.1.y))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        let mut targets: Vec<Vec3> = {
            let mut q = world.query::<(&EntityId, &Landmark, &Transform3d)>();
            let mut v: Vec<(EntityId, Vec3)> = q
                .iter(world)
                .map(|(id, _, t)| (*id, t.translation))
                .collect();
            v.sort_by_key(|(id, _)| *id);
            v.into_iter().map(|(_, p)| p).collect()
        };
        let Some(nav) = world.get_resource::<NavWorld>() else {
            return Err(no_navmesh());
        };
        let mesh = &nav.mesh;
        if zones.is_empty() {
            let c = mesh.config();
            zones.push((Vec2::from(c.min), Vec2::from(c.max)));
        }
        if let Some((lo, hi)) = area {
            targets.retain(|t| {
                let p = Vec2::new(t.x, t.z);
                p.cmpge(lo - Vec2::splat(wander_radius)).all()
                    && p.cmple(hi + Vec2::splat(wander_radius)).all()
            });
        }
        let level = args.get("y").and_then(Value::as_f64).map(|y| y as f32);
        let size = args.get("size").and_then(Value::as_str).unwrap_or("");
        let Some(mesh) = nav.mesh_for(size) else {
            let names: Vec<&str> = nav.sizes.iter().map(|(s, _)| s.name.as_str()).collect();
            return Err(format!(
                "taille d'agent « {size} » inconnue ; tailles du navmesh : {names:?} (nav_build, argument « sizes »)"
            ));
        };
        let mut rng = Rng::new(seed);
        let mut spawns = Vec::new();
        let mut tries = 0;
        while (spawns.len() as u64) < count && tries < count * 50 {
            tries += 1;
            let (lo, hi) = zones[rng.below(zones.len())];
            let p = lo + Vec2::new(rng.next_f32(), rng.next_f32()) * (hi - lo);
            let y = match level {
                Some(level) => mesh.floors(p).into_iter().find(|y| (y - level).abs() < 1.0),
                None => mesh.is_walkable(p).then(|| mesh.height(p)),
            };
            if let Some(y) = y {
                spawns.push(Vec3::new(p.x, y, p.y));
            }
        }
        if spawns.is_empty() {
            return Err("aucun point marchable trouvé pour faire apparaître les PNJ : vérifiez la zone (min/max) et le navmesh (nav_build)".to_owned());
        }
        let first_id = self
            .engine
            .world
            .query::<&NavAgent>()
            .iter(&self.engine.world)
            .count();
        let mut commands = missing_default_models(self.assets_root);
        let wanders = args.get("wander").and_then(Value::as_bool) != Some(false);
        let created = spawns.len();
        for (i, p) in spawns.iter().enumerate() {
            let flow = match mode {
                "flow" => true,
                "path" => false,
                _ => i % 2 == 1,
            };
            let agent = NavAgent {
                mode: if flow { NavMode::Flow } else { NavMode::Path },
                speed: rng.range(speed.x, speed.y.max(speed.x)),
                size: size.to_owned(),
                ..NavAgent::default()
            };
            let wander = NavWander {
                targets: targets.clone(),
                radius: wander_radius,
                nearest,
                rng: Rng::new(seed.wrapping_mul(7919).wrapping_add(i as u64)),
            };
            let mut c = SerializedComponents::new();
            c.insert("Name".into(), json!(format!("pnj {}", first_id + i)));
            c.insert(
                "Transform3d".into(),
                json!({"translation": p, "rotation": [0.0, rng.range(0.0, 360.0), 0.0]}),
            );
            let tint = tint(&mut rng);
            if let Some(gait) = &gait {
                let own = seed.wrapping_add(i as u64 * 7919);
                c.insert("Model3d".into(), json!({ "model": model }));
                c.extend(crate::crowd::walker_components(gait, own));
            } else {
                c.insert("Model3d".into(), json!({ "model": model, "tint": tint }));
            }
            c.insert(
                "NavAgent".into(),
                serde_json::to_value(&agent).unwrap_or_default(),
            );
            if wanders {
                c.insert(
                    "NavWander".into(),
                    serde_json::to_value(&wander).unwrap_or_default(),
                );
            }
            commands.push(Command::CreateEntity {
                id: None,
                components: c,
                scene_order: None,
            });
        }
        let ids_of = |world: &mut se_ecs::world::World| -> std::collections::BTreeSet<u64> {
            let mut q = world.query_filtered::<&EntityId, se_ecs::query::With<NavAgent>>();
            q.iter(world).map(|id| id.0).collect()
        };
        let before = ids_of(&mut self.engine.world);
        self.execute(
            client,
            "crowd_spawn",
            Command::Batch {
                label: format!("foule : {created} PNJ"),
                commands,
            },
        )?;
        // Pour leur donner un ordre ensuite (crowd_goto, crowd_join, crowd_group…).
        let after = ids_of(&mut self.engine.world);
        let ids: Vec<u64> = after.difference(&before).copied().collect();
        let dest = if !wanders {
            "aucune, ils attendent crowd_goto".to_owned()
        } else if targets.is_empty() {
            format!("promenade à moins de {wander_radius:.0} m")
        } else {
            format!("{} lieux remarquables", targets.len())
        };
        let s = format!(
            "{created} PNJ créés (mode {mode}, destinations : {dest}) ; lancez la simulation (run / step) puis crowd_status"
        );
        Ok((
            vec![
                json_text(
                    &json!({"created": created, "ids": ids, "mode": mode, "targets": targets.len()}),
                ),
                ToolContent::Text(s.clone()),
            ],
            s,
        ))
    }

    fn crowd_status(&mut self) -> Out {
        let world = &mut self.engine.world;
        let mut by_state: std::collections::BTreeMap<&str, usize> = Default::default();
        let (mut path, mut flow, mut arrived_once) = (0, 0, 0);
        let stuck_limit = world
            .get_resource::<NavWorld>()
            .map_or(30, |n| n.settings.stuck_repath_ticks);
        let mut stuck = 0;
        let mut max_stuck = 0;
        let mut by_height: std::collections::BTreeMap<i32, usize> = Default::default();
        let mut q = world.query::<(&NavAgent, Option<&Transform3d>)>();
        for (a, t) in q.iter(world) {
            if let Some(t) = t {
                // Par demi-mètre : assez fin pour séparer les étages.
                *by_height
                    .entry((t.translation.y * 2.0).round() as i32)
                    .or_default() += 1;
            }
            let state = match a.state {
                NavState::Idle => "idle",
                NavState::Moving => "moving",
                NavState::Waiting => "waiting",
                NavState::Arrived => "arrived",
                NavState::Unreachable => "unreachable",
                NavState::Climbing => "climbing",
                NavState::Swimming => "swimming",
                NavState::Jumping => "jumping",
                NavState::Queuing => "queuing",
                NavState::Riding => "riding",
                NavState::Opening => "opening",
            };
            *by_state.entry(state).or_default() += 1;
            match a.mode {
                NavMode::Path => path += 1,
                NavMode::Flow => flow += 1,
            }
            if a.arrivals > 0 {
                arrived_once += 1;
            }
            if a.stuck_ticks > stuck_limit {
                stuck += 1;
            }
            max_stuck = max_stuck.max(a.stuck_ticks);
        }
        let total = path + flow;
        let mut elevators: Vec<(u64, Value)> = world
            .query::<(&EntityId, &NavElevator)>()
            .iter(world)
            .map(|(id, e)| {
                let v = json!({
                    "id": id.0, "stop": e.stop, "target": e.target,
                    "phase": e.phase, "carried": e.carried,
                });
                (id.0, v)
            })
            .collect();
        elevators.sort_by_key(|(id, _)| *id);
        let elevators: Vec<Value> = elevators.into_iter().map(|(_, v)| v).collect();
        let by_height: Vec<Value> = by_height
            .into_iter()
            .map(|(y, n)| json!({"y": y as f32 * 0.5, "agents": n}))
            .collect();
        let (closest, overlaps) = se_nav::crowd_gaps(world);
        let mut covers: std::collections::BTreeMap<String, usize> = Default::default();
        for c in world.query::<&se_nav::NavCover>().iter(world) {
            let state = json!(c.state).as_str().unwrap_or_default().to_owned();
            *covers.entry(state).or_default() += 1;
        }
        let queues: Vec<Value> = world
            .query::<(&EntityId, &se_nav::NavQueue)>()
            .iter(world)
            .map(|(id, q)| json!({ "id": id.0, "served": q.served }))
            .collect();
        let in_queue = world.query::<&se_nav::NavQueueTicket>().iter(world).count();
        let in_groups = world.query::<&se_nav::NavGroup>().iter(world).count();
        let nav = world.get_resource::<NavWorld>();
        let value = json!({
            "agents": total,
            "closest_m": closest,
            "overlaps": overlaps,
            "queues": queues,
            "in_queue": in_queue,
            "in_groups": in_groups,
            "covers": covers,
            "by_state": by_state,
            "by_height": by_height,
            "elevators": elevators,
            "by_mode": {"path": path, "flow": flow},
            "arrived_at_least_once": arrived_once,
            "stuck": stuck,
            "max_stuck_ticks": max_stuck,
            "crowd": nav.map(|n| serde_json::to_value(n.stats).unwrap_or_default()),
            "flow_fields_cached": nav.map(|n| n.flows.len()),
            "navmesh": nav.map(|n| serde_json::to_value(n.mesh.stats()).unwrap_or_default()),
        });
        let s = match nav {
            None => format!("{total} PNJ ; navmesh absent (nav_build)"),
            Some(n) => format!(
                "{total} PNJ : {} en route, {} arrivées cumulées, {arrived_once} arrivés au moins une fois, {stuck} bloqués ; pas de foule {:.2} ms",
                n.stats.moving, n.stats.arrivals, n.stats.last_step_ms
            ),
        };
        Ok((vec![json_text(&value), ToolContent::Text(s.clone())], s))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_nav(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "nav_build" => self.nav_build(args),
            "nav_path" => self.nav_path(args),
            "nav_add_obstacle" => self.nav_add_obstacle(client, args),
            "crowd_spawn" => self.crowd_spawn(client, args),
            "crowd_status" => self.crowd_status(),
            other => return self.call_nav_levels(client, other, args),
        })
    }
}

/// Teinte de vêtements variée (déterministe).
fn tint(rng: &mut Rng) -> [f32; 4] {
    const TINTS: [[f32; 4]; 6] = [
        [1.0, 1.0, 1.0, 1.0],
        [1.0, 0.75, 0.7, 1.0],
        [0.7, 0.85, 1.0, 1.0],
        [0.8, 1.0, 0.75, 1.0],
        [1.0, 0.95, 0.65, 1.0],
        [0.9, 0.75, 1.0, 1.0],
    ];
    TINTS[rng.below(TINTS.len())]
}
