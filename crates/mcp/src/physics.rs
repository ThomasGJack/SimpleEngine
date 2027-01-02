//! Phase 114 : outils MCP du monde physique commun (terrain, bâtiments, personnages,
//! véhicules, ragdolls, objets).
//!
//! - `physics_raycast` : premier objet touché par un rayon.
//! - `physics_sweep` : premier contact d'une forme déplacée d'un point à un autre.
//! - `physics_world` : ce que contient le monde physique, et ce qui y manque.
//! - `physics_reference` (phase 150) : le moteur comparé aux formules, avec les vraies
//!   matières de la bibliothèque.
//! - `physics_trials` (phase 179) : dix essais comparés image par image à leur référence.
//! - `physics_load` (phase 117) : combien de corps cette machine peut simuler.

use glam::{Quat, Vec3};
use se_command::MatterLibrary;
use se_command::{EntityId, entity_by_id};
use se_ecs::Name;
use se_ecs::world::Mut;
use se_matter::Surface;
use se_physics::load::{self, LoadScene};
use se_physics::reference::{self, HEAVY_LOAD, ReferenceMatter, SCENES};
use se_physics::{
    ColliderShape3d, CollisionLayer, CollisionMask, CollisionView, Physics3d, Physics3dConfig,
    PhysicsBudget, QueryFilter3d, RayQuery3d, SolverKind,
};
use se_trials::{GAME_RATE, REFERENCE_RATE, TRIALS};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Portée (m) d'un rayon donné par une direction, sans `max_distance`.
const DEFAULT_REACH: f32 = 1000.0;
/// Valeurs de l'argument `solver` (phase 174).
const SOLVERS: [&str; 4] = ["rapier", "simple", "auto", "both"];
/// Corps au plus dans `physics_load`.
const MAX_LOAD: usize = 20_000;

pub(crate) fn defs() -> Vec<ToolDef> {
    let point = |what: &str| {
        json!({
            "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3,
            "description": what
        })
    };
    let layers = json!({
        "type": "array",
        "items": { "type": "string", "enum": CollisionLayer::ALL.map(CollisionLayer::name) },
        "description": "Couches testées (toutes par défaut)"
    });
    let fixed = json!({ "type": "boolean", "description": "Seulement le décor immobile" });
    let ignore =
        json!({ "type": "integer", "minimum": 1, "description": "ID d'une entité ignorée" });
    let solver = json!({ "type": "string", "enum": SOLVERS,
        "description": "Solveur à essayer : `rapier`, `simple` (celui de SimpleEngine : objets lourds sur objets légers, articulations fermes, grandes foules d'objets), `auto` (le plus rapide des deux selon la scène), ou `both` pour les comparer dans la même séance. Sans ce champ : celui du projet" });
    vec![
        ToolDef {
            name: "physics_raycast",
            description: "Lance un rayon dans le monde physique 3D (terrain, bâtiments, personnages, véhicules, ragdolls, objets) de `from` vers `to`, ou dans la direction `dir` sur `max_distance` mètres (1000 par défaut). Renvoie le premier objet touché : distance, point, normale, couche, ID et nom de l'entité ; `hit: null` si rien. Sert à trouver le sol sous un point, à vérifier une ligne de vue ou qu'un mur est solide.",
            schema: object(
                json!({
                    "from": point("Départ [x, y, z] (m)"),
                    "to": point("Arrivée [x, y, z] (m)"),
                    "dir": point("Direction, à la place de `to`"),
                    "max_distance": { "type": "number", "exclusiveMinimum": 0 },
                    "layers": layers, "fixed_only": fixed, "ignore": ignore
                }),
                &["from"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "physics_sweep",
            description: "Déplace une forme de `from` à `to` dans le monde physique 3D et renvoie le premier contact : part du trajet parcourue (0 à 1), position atteinte, point, normale, couche et entité ; `hit: null` si le passage est libre. `shape` comme dans Collider3d : {\"capsule\": {\"half_height\": 0.6, \"radius\": 0.3}} (un personnage), {\"sphere\": {\"radius\": 0.5}} {\"box\": {\"half_extents\": [1, 1, 1]}} ou {\"convex\": {\"points\": [[x, y, z], …]}}. Sert à vérifier qu'un personnage ou un véhicule passe.",
            schema: object(
                json!({
                    "shape": { "type": "object" },
                    "from": point("Centre de la forme au départ (m)"),
                    "to": point("Centre de la forme à l'arrivée (m)"),
                    "layers": layers, "fixed_only": fixed, "ignore": ignore
                }),
                &["shape", "from", "to"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "physics_world",
            description: "État du monde physique 3D commun : nombre de corps (dont éveillés), morceaux de décor fixe (terrain, ville), sous-pas par tick, temps de calcul, fils employés, entités ignorées avec la raison et fichiers de terrain illisibles. `reduced: true` : trop de corps bougent (plus que `full_detail_bodies`), la physique fait moins de sous-pas pour tenir la cadence ; ce seuil se règle avec le composant PhysicsBudget {\"full_detail_bodies\": 10000} posé sur une entité de la scène (0 : jamais). `solver` : le solveur de cette scène, `auto` (par défaut : `simple` dans une foule de plus de mille objets éveillés en plusieurs groupes, `rapier` sinon), `rapier` ou `simple` ; `solver_now` : celui du dernier tick. Il se choisit avec le même composant, PhysicsBudget {\"solver\": \"simple\"}, et se compare avec `physics_reference`, `physics_trials` et `physics_load`.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "physics_reference",
            description: "Banc de physique de référence : simule des scènes dont le résultat est connu par la formule (chute, pendule, rebond, plan incliné, choc, pile de 10 caisses pendant 60 s, corps articulé) avec le moteur et les réglages du projet, puis compare. `object` et `support` sont deux matériaux de la bibliothèque (voir matter_list) : densité, frottement et rebond réels du couple, chêne sur chêne par défaut. Renvoie chaque mesure (énergie, quantité de mouvement, pénétration, tremblement, angle de glissement…), la valeur juste, l'écart et la marge. Dure quelques secondes et ne touche pas à la scène. Sert à vérifier que des réglages physiques restent justes.",
            schema: object(
                json!({
                    "scene": { "type": "string",
                        "enum": std::iter::once("all").chain(SCENES).chain([HEAVY_LOAD]).collect::<Vec<_>>(),
                        "description": "Une scène, ou `all` (par défaut). `heavy_load`, une tonne sur cinq caisses d'un kilo, n'est dans `all` que pour le solveur `simple`" },
                    "solver": solver.clone(),
                    "object": { "type": "string", "description": "Matériau de l'objet : « chêne », « acier », id…" },
                    "support": { "type": "string", "description": "Matériau du sol ou de la pente ; celui de l'objet par défaut" },
                    "surface": { "type": "string", "enum": ["dry", "wet", "lubricated"] }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "physics_trials",
            description: "Vérifie la physique du moteur : rejoue dix essais de référence (chute dans le vide et dans l'air, rebonds, saut sur quatre mondes, frottement, pente et inertie, tir freiné par l'air, choc contre un mur de caisses, flottaison, décollage, décrochage) et les compare image par image. Renvoie un tableau lisible, et pour chaque objet la valeur mesurée, la valeur attendue, l'écart, la tolérance et l'instant du plus grand écart. Les mêmes scènes s'ouvrent dans l'éditeur : projet `demos/essais-physique`. Dure une seconde environ et ne touche pas à la scène.",
            schema: object(
                json!({
                    "trial": { "type": "string",
                        "enum": std::iter::once("all").chain(TRIALS.iter().map(|t| t.id)).collect::<Vec<_>>(),
                        "description": "Un essai, ou `all` (par défaut)" },
                    "rate": { "type": "integer", "enum": [REFERENCE_RATE, GAME_RATE],
                        "description": "Ticks par seconde : 60, comme la référence (par défaut), ou 20, comme un jeu" },
                    "solver": solver.clone()
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "physics_load",
            description: "Mesure ce que cette machine peut simuler : `bodies` caisses dont `active` brassées sans arrêt (les autres dorment en piles), sur un seul fil puis sur plusieurs, avec les réglages du projet. Renvoie la durée d'un tick (médiane, 95e centile, maximum), le nombre de fils, le gain, et vérifie que le résultat est identique au bit près. Un tick doit tenir en 50 ms à 20 Hz. Ne touche pas à la scène, dure quelques secondes.",
            schema: object(
                json!({
                    "bodies": { "type": "integer", "minimum": 1, "maximum": MAX_LOAD, "description": "Corps en tout (4000 par défaut)" },
                    "active": { "type": "integer", "minimum": 0, "maximum": MAX_LOAD, "description": "Dont en mouvement (le quart par défaut)" },
                    "threads": { "type": "integer", "minimum": 0, "maximum": 256, "description": "Fils du second essai (0, par défaut : automatique)" },
                    "sounds": { "type": "boolean", "description": "Relever aussi les chocs et les frottements, comme dans un jeu qui a du son (défaut : false)" },
                    "solver": solver
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "physics_show",
            description: "Dessine les formes de collision par-dessus les modèles, ou les cache (touche F9 en jeu et dans l'éditeur) : bleu le décor, orange les véhicules, vert ce qui bouge, violet les zones traversables, rouge les glissières et obstacles d'une course. Prendre ensuite un `screenshot` pour voir si une forme colle à son modèle. Sans `on` : bascule. Ne change rien à la scène.",
            schema: object(
                json!({ "on": { "type": "boolean", "description": "true : montrer, false : cacher" } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::CHANGE,
        },
    ]
}

fn point(args: &Map<String, Value>, name: &str) -> Result<Option<Vec3>, String> {
    let Some(value) = args.get(name).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    serde_json::from_value::<[f32; 3]>(value.clone())
        .map(|p| Some(Vec3::from(p)))
        .map_err(|_| format!("argument « {name} » invalide : [x, y, z] en mètres attendu"))
}

fn required_point(args: &Map<String, Value>, name: &str) -> Result<Vec3, String> {
    point(args, name)?.ok_or_else(|| format!("argument « {name} » manquant ([x, y, z] en mètres)"))
}

impl ToolContext<'_> {
    fn query_filter(&mut self, args: &Map<String, Value>) -> Result<QueryFilter3d, String> {
        let layers = match args.get("layers") {
            None | Some(Value::Null) => CollisionMask::ALL,
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("argument « layers » invalide : {e}"))?,
        };
        let exclude = match args.get("ignore") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let id = v
                    .as_u64()
                    .ok_or("argument « ignore » invalide (ID d'entité attendu)")?;
                Some(
                    entity_by_id(&mut self.engine.world, EntityId(id))
                        .map_err(|e| e.to_string())?,
                )
            }
        };
        Ok(QueryFilter3d {
            layers,
            fixed_only: args.get("fixed_only").and_then(Value::as_bool) == Some(true),
            exclude,
            ..QueryFilter3d::default()
        })
    }

    /// Monde physique à jour avec la scène, même en pause.
    fn with_physics<R>(&mut self, read: impl FnOnce(&Physics3d) -> R) -> R {
        let world = &mut self.engine.world;
        world.get_resource_or_insert_with(Physics3d::default);
        world.resource_scope(|world, mut physics: Mut<Physics3d>| {
            physics.mirror(world);
            read(&physics)
        })
    }

    fn describe(&self, entity: se_ecs::entity::Entity) -> (Value, String) {
        let world = &self.engine.world;
        let id = world.get::<EntityId>(entity).map(|id| id.0);
        let name = world.get::<Name>(entity).map(|n| n.0.clone());
        let label = match (&name, id) {
            (Some(name), Some(id)) => format!("« {name} » ({id})"),
            (Some(name), None) => format!("« {name} »"),
            (None, Some(id)) => format!("entité {id}"),
            (None, None) => "décor sans ID".to_owned(),
        };
        (json!({ "id": id, "name": name }), label)
    }

    fn physics_raycast(&mut self, args: &Map<String, Value>) -> Out {
        let from = required_point(args, "from")?;
        let (dir, reach) = match (point(args, "to")?, point(args, "dir")?) {
            (Some(to), _) => (to - from, from.distance(to)),
            (None, Some(dir)) => {
                let reach = args.get("max_distance").and_then(Value::as_f64);
                (dir, reach.map_or(DEFAULT_REACH, |d| d as f32))
            }
            (None, None) => return Err("donner `to` (arrivée) ou `dir` (direction)".into()),
        };
        if dir.length_squared() < 1e-12 {
            return Err("rayon de longueur nulle : `to` ou `dir` doit s'écarter de `from`".into());
        }
        let filter = self.query_filter(args)?;
        let query = RayQuery3d {
            origin: from,
            dir,
            max_distance: reach,
        };
        let Some(hit) = self.with_physics(|p| p.cast_ray(&query, &filter)) else {
            let summary = format!("rien sur {reach:.1} m");
            return Ok((vec![json_text(&json!({ "hit": null }))], summary));
        };
        let (entity, label) = self.describe(hit.entity);
        let value = json!({ "hit": {
            "entity": entity,
            "distance": hit.distance,
            "point": hit.point.to_array(),
            "normal": hit.normal.to_array(),
            "layer": hit.layer.name(),
        }});
        let summary = format!(
            "{label} touché à {:.2} m (couche « {} »)",
            hit.distance,
            hit.layer.name()
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn physics_sweep(&mut self, args: &Map<String, Value>) -> Out {
        let shape: ColliderShape3d = serde_json::from_value(
            args.get("shape").cloned().unwrap_or_default(),
        )
        .map_err(|e| {
            format!(
                "argument « shape » invalide : {e} ; exemple : \
                         {{\"capsule\": {{\"half_height\": 0.6, \"radius\": 0.3}}}}"
            )
        })?;
        shape
            .validate()
            .map_err(|e| format!("argument « shape » invalide : {e}"))?;
        let (from, to) = (required_point(args, "from")?, required_point(args, "to")?);
        let filter = self.query_filter(args)?;
        let hit = self.with_physics(|p| p.sweep(&shape, from, Quat::IDENTITY, to - from, &filter));
        let Some(hit) = hit else {
            let summary = format!("passage libre sur {:.1} m", from.distance(to));
            return Ok((vec![json_text(&json!({ "hit": null }))], summary));
        };
        let (entity, label) = self.describe(hit.entity);
        let value = json!({ "hit": {
            "entity": entity,
            "fraction": hit.fraction,
            "position": (from + (to - from) * hit.fraction).to_array(),
            "point": hit.point.to_array(),
            "normal": hit.normal.to_array(),
            "layer": hit.layer.name(),
        }});
        let summary = format!(
            "arrêté par {label} après {:.2} m",
            from.distance(to) * hit.fraction
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn physics_world(&mut self) -> Out {
        let terrain: Vec<String> = self
            .engine
            .world
            .get_resource::<se_terrain::TerrainSolids>()
            .map(|t| t.errors().to_vec())
            .unwrap_or_default();
        let project = self.physics_config().solver;
        let chosen = self
            .engine
            .world
            .query::<&PhysicsBudget>()
            .iter(&self.engine.world)
            .find_map(|b| b.solver);
        let value = self.with_physics(|p| {
            let s = p.stats();
            json!({
                "solver": chosen.unwrap_or(project),
                "solver_now": if s.own_solver { "simple" } else { "rapier" },
                "bodies": p.body_count(),
                "active_bodies": p.active_body_count(),
                "static_parts": p.static_count(),
                "substeps_per_tick": s.substeps,
                "step_ms": s.step_ms,
                "sync_ms": s.sync_ms,
                "threads": s.threads,
                "reduced": s.reduced,
                "skipped_entities": p.warnings().iter().map(ToString::to_string).collect::<Vec<_>>(),
                "terrain_errors": terrain,
            })
        });
        let summary = format!(
            "{} corps, {} morceaux de décor",
            value["bodies"], value["static_parts"]
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn physics_config(&self) -> Physics3dConfig {
        let config = self.engine.world.get_resource::<Physics3dConfig>();
        config.copied().unwrap_or_default()
    }

    /// Réglages à essayer, un par solveur demandé.
    fn solvers(&self, args: &Map<String, Value>) -> Result<Vec<Physics3dConfig>, String> {
        let config = self.physics_config();
        let with = |solver| Physics3dConfig { solver, ..config };
        match args.get("solver").filter(|v| !v.is_null()) {
            None => Ok(vec![config]),
            Some(v) => match v.as_str() {
                Some("rapier") => Ok(vec![with(SolverKind::Rapier)]),
                Some("simple") => Ok(vec![with(SolverKind::Simple)]),
                Some("auto") => Ok(vec![with(SolverKind::Auto)]),
                Some("both") => Ok([SolverKind::Rapier, SolverKind::Simple].map(with).to_vec()),
                _ => Err(format!(
                    "« solver » : {v} inconnu ; possibles : {}",
                    SOLVERS.join(", ")
                )),
            },
        }
    }

    /// Lance `try_one` pour chaque solveur demandé et range les résultats côte à côte.
    fn compare(
        &self,
        args: &Map<String, Value>,
        try_one: impl Fn(&Physics3dConfig) -> Result<(Value, String), String>,
    ) -> Out {
        let configs = self.solvers(args)?;
        let mut tried = Vec::new();
        for config in &configs {
            let (mut value, summary) = try_one(config)?;
            value["solver"] = json!(config.solver);
            tried.push((value, summary));
        }
        if let [(value, summary)] = tried.as_slice() {
            return Ok((vec![json_text(value)], summary.clone()));
        }
        let summary = (tried.iter().zip(SOLVERS))
            .map(|((_, summary), name)| format!("{name} : {summary}"))
            .collect::<Vec<_>>()
            .join(" ; ");
        let values: Vec<Value> = tried.into_iter().map(|(value, _)| value).collect();
        Ok((vec![json_text(&json!({ "solvers": values }))], summary))
    }

    fn physics_reference(&mut self, args: &Map<String, Value>) -> Out {
        let text = |key: &str| args.get(key).and_then(Value::as_str);
        MatterLibrary::load(&mut self.engine.world, self.assets_root).map_err(|e| e.to_string())?;
        let library = MatterLibrary::of(&self.engine.world).map_err(|e| e.to_string())?;
        let object = text("object").unwrap_or("chêne");
        let find = |name: &str| library.material(name).map_err(|e| e.to_string());
        let (object, support) = (find(object)?, find(text("support").unwrap_or(object))?);
        let surface = match text("surface") {
            None => Surface::Dry,
            Some(name) => Surface::parse(name).ok_or_else(|| {
                format!("« surface » : « {name} » inconnu ; possibles : dry, wet, lubricated")
            })?,
        };
        let contact = library.contact(object, support, surface);
        let density = library.physics(object, surface == Surface::Wet).density;
        #[allow(clippy::cast_possible_truncation)]
        let matter = ReferenceMatter {
            density: density.value as f32,
            friction: contact.static_friction.value as f32,
            restitution: contact.restitution.value as f32,
        };
        self.compare(args, |config| {
            let measures = reference::run(text("scene").unwrap_or("all"), &matter, config)?;
            let good = measures.iter().filter(|m| m.ok).count();
            let summary = format!(
                "{} sur {} : {good} mesures justes sur {}",
                object.name_fr,
                support.name_fr,
                measures.len()
            );
            let value = json!({
                "object": object.id, "support": support.id,
                "density": density, "friction": contact.static_friction,
                "restitution": contact.restitution,
                "ok": good == measures.len(), "measures": measures,
            });
            Ok((value, summary))
        })
    }

    fn physics_trials(&mut self, args: &Map<String, Value>) -> Out {
        let rate = match args.get("rate") {
            None => REFERENCE_RATE,
            Some(v) => v
                .as_u64()
                .and_then(|r| u32::try_from(r).ok())
                .ok_or_else(|| {
                    format!("« rate » : {v} refusé ; possibles : {REFERENCE_RATE}, {GAME_RATE}")
                })?,
        };
        let trial = args.get("trial").and_then(Value::as_str).unwrap_or("all");
        self.compare(args, |config| {
            let reports = se_trials::run(trial, rate, config)?;
            let good = reports.iter().filter(|r| r.ok).count();
            let summary = format!("{good} essais justes sur {}", reports.len());
            let value = json!({
                "ok": good == reports.len(),
                "table": se_trials::table(&reports),
                "trials": reports,
            });
            Ok((value, summary))
        })
    }

    fn physics_load(&mut self, args: &Map<String, Value>) -> Out {
        let count = |key: &str, default: usize, range: std::ops::RangeInclusive<usize>| match args
            .get(key)
        {
            None | Some(Value::Null) => Ok(default),
            Some(v) => v
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| range.contains(n))
                .ok_or_else(|| {
                    format!(
                        "argument « {key} » invalide : entier de {} à {} attendu",
                        range.start(),
                        range.end()
                    )
                }),
        };
        let bodies = count("bodies", 4000, 1..=MAX_LOAD)?;
        let active = count("active", bodies / 4, 0..=MAX_LOAD)?;
        if active > bodies {
            return Err(format!(
                "« active » ({active}) dépasse « bodies » ({bodies}) : ce sont les corps en mouvement parmi eux"
            ));
        }
        let threads = count("threads", 0, 0..=256)?;
        let scene = LoadScene {
            bodies,
            active,
            warmup: 40,
            ticks: 20,
            sounds: args.get("sounds").and_then(Value::as_bool).unwrap_or(false),
        };
        self.compare(args, |config| {
            let run = |threads| {
                let config = Physics3dConfig { threads, ..*config };
                load::run(&scene, &config)
            };
            let (one, many) = (run(1), run(threads));
            let gain = one.median_ms / many.median_ms.max(1e-3);
            let identical = one.fingerprint == many.fingerprint;
            let summary = format!(
                "{} corps dont {} en mouvement : {:.1} ms par tick sur un fil, {:.1} ms sur {} (× {gain:.1}), {}",
                one.bodies,
                one.active_bodies,
                one.median_ms,
                many.median_ms,
                many.threads_used,
                if identical {
                    "même résultat"
                } else {
                    "RÉSULTAT DIFFÉRENT"
                }
            );
            let value = json!({
                "one_thread": one, "many_threads": many, "gain": gain, "identical": identical,
            });
            Ok((value, summary))
        })
    }

    fn physics_show(&mut self, args: &Map<String, Value>) -> Out {
        let on = match args.get("on").filter(|v| !v.is_null()) {
            Some(v) => v
                .as_bool()
                .ok_or("argument « on » invalide : true ou false attendu")?,
            None => !CollisionView::is_on(&self.engine.world),
        };
        self.engine.world.insert_resource(CollisionView(on));
        let what = if on { "affichées" } else { "cachées" };
        Ok((
            vec![json_text(&json!({ "on": on }))],
            format!("collisions {what}"),
        ))
    }

    pub(crate) fn call_physics(&mut self, tool: &str, args: &Map<String, Value>) -> Option<Out> {
        Some(match tool {
            "physics_raycast" => self.physics_raycast(args),
            "physics_sweep" => self.physics_sweep(args),
            "physics_world" => self.physics_world(),
            "physics_reference" => self.physics_reference(args),
            "physics_trials" => self.physics_trials(args),
            "physics_load" => self.physics_load(args),
            "physics_show" => self.physics_show(args),
            _ => return None,
        })
    }
}
