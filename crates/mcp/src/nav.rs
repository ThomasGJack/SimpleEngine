//! Outils MCP de la navigation (phase 28) : `nav_build`, `nav_path`, `nav_add_obstacle`,
//! `crowd_spawn`, `crowd_status`.
//!
//! Le navmesh et les flow fields sont des caches recalculés depuis l'ECS (sol, entités
//! `NavObstacle`) : `nav_build` ne modifie pas la scène. Obstacles et PNJ sont des entités
//! créées par `Command` (annulables) ; le navmesh suit les obstacles tuile par tuile.

use std::time::Instant;

use glam::{Vec2, Vec3};
use se_command::{Command, EntityId};
use se_ecs::{SerializedComponents, Transform3d};
use se_nav::{
    CrowdSettings, NavAgent, NavConfig, NavMode, NavObstacle, NavState, NavWander, NavWorld, Rng,
    build_nav_world, nav_sync_obstacles,
};
use se_populate::{CityPiece, Landmark};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::populate::{arg_f32, arg_xz, missing_default_models, require_xz, vec2_schema};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef};

/// Modèle des PNJ par défaut (kit par défaut).
const NPC_MODEL: &str = "models/kit/pnj.glb";
/// Modèle des barrières par défaut (kit par défaut).
const BARRIER_MODEL: &str = "models/kit/barriere.glb";
/// Plafond de PNJ créés par appel.
const MAX_SPAWN: u64 = 5000;

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "nav_build",
            description: "Construit le navmesh automatique depuis le sol et les entités NavObstacle (bâtiments, troncs, barrières) : grille marchable (rayon des agents, pente max), régions convexes, portails ; sert à A* et aux flow fields. `min` / `max` [x, z] : zone couverte (défaut : emprise de la ville / des obstacles + 8 m). Réglages : cell_size (m, défaut 0,5), agent_radius (0,4), tile_cells (32), max_slope_degrees (35), flow_factor (2). Ne modifie pas la scène (cache recalculable) ; ensuite les obstacles ajoutés, déplacés ou supprimés ne reconstruisent que leurs tuiles.",
            schema: object(
                json!({
                    "min": vec2_schema(),
                    "max": vec2_schema(),
                    "cell_size": { "type": "number", "exclusiveMinimum": 0 },
                    "agent_radius": { "type": "number", "minimum": 0 },
                    "tile_cells": { "type": "integer", "minimum": 4, "maximum": 45 },
                    "max_slope_degrees": { "type": "number", "minimum": 0, "maximum": 89 },
                    "flow_factor": { "type": "integer", "minimum": 1, "maximum": 8 }
                }),
                &[],
            ),
            permission: Permission::Run,
        },
        ToolDef {
            name: "nav_path",
            description: "Chemin le plus court sur le navmesh de `from` à `to` ([x, z] ou [x, y, z]) : A* sur les régions puis entonnoir. Renvoie les points [x, y, z], la longueur et les régions traversées, ou une erreur claire (hors zone, dans un obstacle, non relié). Lecture seule.",
            schema: object(
                json!({ "from": vec2_schema(), "to": vec2_schema() }),
                &["from", "to"],
            ),
            permission: Permission::Read,
        },
        ToolDef {
            name: "nav_add_obstacle",
            description: "Pose un obstacle dynamique (entité NavObstacle + barrière visible) en `position` [x, z] ou [x, y, z] : `half_extents` [x, z] (rectangle, défaut [1, 1]) ou `radius` (disque), `yaw` en degrés. Le navmesh est réparé tout de suite sur les tuiles touchées ; les PNJ dont le chemin les traverse recalculent. `visible: false` : sans modèle. Annulable (undo retire l'obstacle et répare le navmesh).",
            schema: object(
                json!({
                    "position": vec2_schema(),
                    "half_extents": vec2_schema(),
                    "radius": { "type": "number", "exclusiveMinimum": 0 },
                    "yaw": { "type": "number" },
                    "visible": { "type": "boolean" },
                    "name": { "type": "string" }
                }),
                &["position"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "crowd_spawn",
            description: "Fait apparaître `count` PNJ (1 à 5000) sur les rues de la ville (ou dans `min`/`max` [x, z]), qui marchent seuls à 20 Hz : `mode` « path » (A* individuel), « flow » (flow fields partagés par destination, pour les foules) ou « mixed » (moitié-moitié, défaut). Destinations : lieux remarquables (Landmark) les plus proches (`nearest`, défaut 3) si la scène en a, sinon promenade dans un rayon `wander_radius` (défaut 60 m). `speed` [min, max] m/s (défaut [1,2, 1,8]), `seed`, `model` (.glb, défaut le PNJ du kit). Demande un navmesh (nav_build). Annulable d'un undo.",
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
                    "model": { "type": "string" }
                }),
                &["count"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "crowd_status",
            description: "État de la foule : PNJ par état (moving, waiting, arrived, unreachable, idle) et par mode, bloqués (sans avancer depuis plus de 30 ticks), arrivées cumulées, chemins calculés / invalidés, abandons, durée du dernier pas de foule (ms), flow fields en cache, statistiques du navmesh. Lecture seule.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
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
        let world = &mut self.engine.world;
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
                if lo.x > hi.x {
                    return Err("zone du navmesh inconnue : aucune entité CityPiece ni NavObstacle ; donnez « min » et « max » [x, z]".to_owned());
                }
                (lo - Vec2::splat(8.0), hi + Vec2::splat(8.0))
            }
            _ => return Err("donnez « min » ET « max » [x, z], ou aucun des deux".to_owned()),
        };
        let d = NavConfig::default();
        let config = NavConfig {
            cell_size: arg_f32(args, "cell_size", d.cell_size),
            agent_radius: arg_f32(args, "agent_radius", d.agent_radius),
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
        let stats = build_nav_world(world, config, settings).map_err(|e| e.to_string())?;
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        let s = format!(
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
        let value = json!({
            "stats": serde_json::to_value(stats).unwrap_or_default(),
            "config": serde_json::to_value(config).unwrap_or_default(),
            "build_ms": ms,
        });
        Ok((vec![json_text(&value), ToolContent::Text(s.clone())], s))
    }

    fn nav_path(&mut self, args: &Map<String, Value>) -> Out {
        let (from, to) = (require_xz(args, "from")?, require_xz(args, "to")?);
        let nav = self
            .engine
            .world
            .get_resource::<NavWorld>()
            .ok_or_else(no_navmesh)?;
        let route = nav.mesh.find_path(from, to).map_err(|e| e.to_string())?;
        let points: Vec<[f32; 3]> = route
            .points
            .iter()
            .map(|p| [p.x, nav.mesh.height(*p), p.y])
            .collect();
        let length = route.length();
        let s = format!(
            "chemin de {length:.1} m, {} points, {} régions traversées",
            points.len(),
            route.polys.len()
        );
        let value = json!({
            "points": points,
            "length": length,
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
        c.insert("NavObstacle".into(), json!({ "shape": shape }));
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
        let mut rng = Rng::new(seed);
        let mut spawns = Vec::new();
        let mut tries = 0;
        while (spawns.len() as u64) < count && tries < count * 50 {
            tries += 1;
            let (lo, hi) = zones[rng.below(zones.len())];
            let p = lo + Vec2::new(rng.next_f32(), rng.next_f32()) * (hi - lo);
            if mesh.is_walkable(p) {
                spawns.push(p);
            }
        }
        if spawns.is_empty() {
            return Err("aucun point marchable trouvé pour faire apparaître les PNJ : vérifiez la zone (min/max) et le navmesh (nav_build)".to_owned());
        }
        let heights: Vec<f32> = spawns.iter().map(|p| mesh.height(*p)).collect();
        let first_id = self
            .engine
            .world
            .query::<&NavAgent>()
            .iter(&self.engine.world)
            .count();
        let mut commands = missing_default_models(self.assets_root);
        let created = spawns.len();
        for (i, (p, y)) in spawns.iter().zip(heights).enumerate() {
            let flow = match mode {
                "flow" => true,
                "path" => false,
                _ => i % 2 == 1,
            };
            let agent = NavAgent {
                mode: if flow { NavMode::Flow } else { NavMode::Path },
                speed: rng.range(speed.x, speed.y.max(speed.x)),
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
                json!({"translation": [p.x, y, p.y], "rotation": [0.0, rng.range(0.0, 360.0), 0.0]}),
            );
            c.insert(
                "Model3d".into(),
                json!({ "model": model, "tint": tint(&mut rng) }),
            );
            c.insert(
                "NavAgent".into(),
                serde_json::to_value(&agent).unwrap_or_default(),
            );
            c.insert(
                "NavWander".into(),
                serde_json::to_value(&wander).unwrap_or_default(),
            );
            commands.push(Command::CreateEntity {
                id: None,
                components: c,
                scene_order: None,
            });
        }
        self.execute(
            client,
            "crowd_spawn",
            Command::Batch {
                label: format!("foule : {created} PNJ"),
                commands,
            },
        )?;
        let dest = if targets.is_empty() {
            format!("promenade à moins de {wander_radius:.0} m")
        } else {
            format!("{} lieux remarquables", targets.len())
        };
        let s = format!(
            "{created} PNJ créés (mode {mode}, destinations : {dest}) ; lancez la simulation (run / step) puis crowd_status"
        );
        Ok((
            vec![
                json_text(&json!({"created": created, "mode": mode, "targets": targets.len()})),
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
        let mut q = world.query::<&NavAgent>();
        for a in q.iter(world) {
            let state = match a.state {
                NavState::Idle => "idle",
                NavState::Moving => "moving",
                NavState::Waiting => "waiting",
                NavState::Arrived => "arrived",
                NavState::Unreachable => "unreachable",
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
        let nav = world.get_resource::<NavWorld>();
        let value = json!({
            "agents": total,
            "by_state": by_state,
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
            _ => return None,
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
