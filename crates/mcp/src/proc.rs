//! Outils MCP de Semis (phase 82) : génération procédurale par graphes.
//!
//! `proc_terrain`, `proc_forest`, `proc_maze`, `proc_dungeon`, `proc_caves`,
//! `proc_rivers_roads`, `proc_village`, `proc_level_2d` et `proc_graph_run`.
//!
//! Chaque **zone** a son graphe `semis/<zone>.seproc` (source de vérité, JSON lisible). Un
//! outil `proc_*` ajoute ou remplace un nœud de ce graphe puis rejoue tout le graphe (même
//! graine → mêmes résultats pour les nœuds déjà là) ; `proc_graph_run` remplace le graphe
//! entier (objet JSON, fichier `.seproc` ou texte libre). Le monde produit est posé par un seul
//! `Command::Batch` (un undo) : graphe, terrain `semis/<zone>.seterrain` cuit en morceaux,
//! modèles `.glb` des labyrinthes et donjons, plantes, village, tilemaps et repères, tous nommés
//! `semis <zone> / …` et remplacés à chaque exécution. Chaque appel renvoie un aperçu de
//! dessus (PNG) et des points de vue suggérés pour `screenshot`.

use se_command::{Command, assign_ids};
use se_ecs::{Name, SerializedComponents};
use se_populate::{Instance, Species};
use se_proc::{
    GRAPH_EXTENSION, GRAPH_VERSION, ProcGraph, ProcNode, ProcOp, ProcWorld, StructurePlan,
    graph_from_text, preview_png, run_graph, tileset_png,
};
use se_terrain::{BakeOptions, Terrain, bake, register_terrain_components};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, confirmed, json_text, safe_path};
use crate::populate::{install_populate, load_kit};
use crate::terrain::{bake_commands, baked_entities, terrain_files};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Outils de ce module (pour le catalogue).
pub(crate) const TOOLS: &[&str] = &[
    "proc_terrain",
    "proc_forest",
    "proc_maze",
    "proc_dungeon",
    "proc_caves",
    "proc_rivers_roads",
    "proc_village",
    "proc_level_2d",
    "proc_graph_run",
];

/// Plafond d'entités créées par une exécution.
const MAX_CREATED: usize = 60_000;

/// Clés communes, retirées des réglages d'un nœud.
const META: &[&str] = &[
    "zone", "id", "seed", "terrain", "dry_run", "confirm", "bake",
];

fn common() -> Map<String, Value> {
    let v = json!({
        "zone": { "type": "string", "description": "Zone (lettres, chiffres, - et _) ; défaut « semis ». Graphe dans semis/<zone>.seproc, entités nommées « semis <zone> / … »" },
        "id": { "type": "string", "description": "Identifiant du nœud dans le graphe de la zone (défaut : nom de l'opération). Réutiliser un id remplace ce nœud (confirm: true)" },
        "seed": { "type": "integer", "minimum": 0, "description": "Graine : la même graine redonne le même résultat" },
        "terrain": { "type": "string", "description": "Terrain de départ .seterrain (lu, jamais modifié) si la zone n'a pas de nœud terrain" },
        "dry_run": { "type": "boolean", "description": "Calcule et renvoie l'aperçu sans rien écrire" },
        "confirm": { "type": "boolean", "description": "Obligatoire pour remplacer un nœud ou un graphe existant" },
        "bake": { "type": "boolean", "description": "Recuire le terrain modifié (défaut true)" }
    });
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn with_common(extra: Value) -> Value {
    let mut m = common();
    if let Value::Object(e) = extra {
        m.extend(e);
    }
    Value::Object(m)
}

macro_rules! after {
    () => {
        "Rejoue tout le graphe de la zone (même graine, mêmes résultats) et remplace ses entités en un seul Command annulable. Renvoie le compte rendu de chaque nœud, les repères (entrées, sorties, clés, boss…), l'empreinte du monde, un aperçu de dessus PNG et des points de vue `suggested_screenshots` pour vérifier avec screenshot."
    };
}

#[allow(clippy::too_many_lines)]
pub(crate) fn defs() -> Vec<ToolDef> {
    let tool = |name: &'static str, description: &'static str, extra: Value| ToolDef {
        name,
        description,
        schema: object(with_common(extra), &[]),
        permission: Permission::Scenes,
        // Recrée les entités de la zone : mêmes objets, nouveaux identifiants.
        hints: ToolHints::DESTROY,
    };
    vec![
        tool(
            "proc_terrain",
            concat!(
                "Semis : terrain procédural. `kind` island (île, montagne centrale, plages), mountains (chaîne enneigée), canyon (plateau entaillé + rivière) ou plains ; `size` (m, 128-4096, défaut 1024), `resolution` (m par échantillon, défaut 2), `height` (échelle 0,2-4), `mountain`, `lake`. Ou `recipe` (recette terrain_create) ou `description` (texte). Repères posés : coast (plage au sud), peak (sommet).",
                " ",
                after!()
            ),
            json!({
                "kind": { "type": "string", "enum": ["island", "mountains", "canyon", "plains"] },
                "size": { "type": "number" },
                "resolution": { "type": "number" },
                "height": { "type": "number" },
                "mountain": { "type": "boolean" },
                "lake": { "type": "boolean" },
                "recipe": { "type": "object" },
                "description": { "type": "string" }
            }),
        ),
        tool(
            "proc_forest",
            concat!(
                "Semis : forêt. `essence` broadleaf (feuillus), conifer (sapins) ou mixed, ou `trees` : les arbres voulus en mots, ex. [\"un vieux chêne en automne\", \"un jeune bouleau\"] ; `density` 0-1 ; `clearings` (nombre de clairières) et `clearing_radius` (m) ; `edge` (m) : lisière où les arbres s'éclaircissent au profit des buissons (bords, clairières, rivage, labyrinthes, villages, routes) ; `min`/`max` [x, z] (défaut : tout le terrain) ; `shore` (m au-dessus de l'eau), `max_altitude`. Évite tout ce que les nœuds précédents ont posé.",
                " ",
                after!()
            ),
            json!({
                "essence": { "type": "string", "enum": ["broadleaf", "conifer", "mixed"] },
                "trees": { "type": "array", "items": { "type": "string" }, "description": "arbres voulus, en mots ; à la place de `essence`" },
                "density": { "type": "number", "minimum": 0, "maximum": 1 },
                "clearings": { "type": "integer", "minimum": 0, "maximum": 30 },
                "clearing_radius": { "type": "number" },
                "edge": { "type": "number", "minimum": 0 },
                "min": { "type": "array", "items": { "type": "number" } },
                "max": { "type": "array", "items": { "type": "number" } },
                "shore": { "type": "number" },
                "max_altitude": { "type": "number" }
            }),
        ),
        tool(
            "proc_maze",
            concat!(
                "Semis : labyrinthe 2D ou 3D (`levels` étages reliés par des escaliers). `width`/`height` en cellules (2-200), `difficulty` 0 (boucles, facile) à 1 (un seul long chemin), `exits` 1-4, `style` hedge (haies) ou stone, `corridor`/`wall`/`wall_height` en m, `at` [x, z] ou \"auto\" (endroit plat et sec, terrain aplani dessous). Repères : <id>.entrance, <id>.exit0…, <id>.center, maze.entrance.",
                " ",
                after!()
            ),
            json!({
                "width": { "type": "integer", "minimum": 2, "maximum": 200 },
                "height": { "type": "integer", "minimum": 2, "maximum": 200 },
                "levels": { "type": "integer", "minimum": 1, "maximum": 8 },
                "difficulty": { "type": "number", "minimum": 0, "maximum": 1 },
                "exits": { "type": "integer", "minimum": 1, "maximum": 4 },
                "style": { "type": "string", "enum": ["hedge", "stone"] },
                "corridor": { "type": "number" },
                "wall": { "type": "number" },
                "wall_height": { "type": "number" },
                "at": {}
            }),
        ),
        tool(
            "proc_dungeon",
            concat!(
                "Semis : donjon. Salles et couloirs (`rooms` par étage, `room_min`/`room_max` en tuiles, `loops` 0-1), `floors` étages reliés par des escaliers (1-6), `keys` portes verrouillées sur des passages obligés avec leurs clés en amont (toujours soluble), `width`/`depth` en tuiles (16-160), `tile` (m). `at` [x, z], \"auto\" ou \"under_mountain\" (sous le sommet, avec un tunnel d'accès en pente douce depuis la surface) ; `depth_below` (m de roche au-dessus). Repères : <id>.entrance (bouche du tunnel), <id>.hall, <id>.key0…, <id>.lock0…, <id>.boss, dungeon.entrance.",
                " ",
                after!()
            ),
            json!({
                "width": { "type": "integer" },
                "depth": { "type": "integer" },
                "floors": { "type": "integer", "minimum": 1, "maximum": 6 },
                "rooms": { "type": "integer", "minimum": 2, "maximum": 40 },
                "room_min": { "type": "integer" },
                "room_max": { "type": "integer" },
                "keys": { "type": "integer", "minimum": 0, "maximum": 6 },
                "loops": { "type": "number", "minimum": 0, "maximum": 1 },
                "tile": { "type": "number" },
                "depth_below": { "type": "number" },
                "at": {}
            }),
        ),
        tool(
            "proc_caves",
            concat!(
                "Semis : grottes. `mode` network (défaut) : réseau de tunnels 3D sous le terrain, `count` entrées dans les pentes, `branches` ramifications, `length`, `radius`, `depth` (m sous la surface), `near` [x, z]. `mode` map : carte de grottes 2D en tilemap (`width`, `height` en cases, `difficulty`, `cell` m). Repères : <id>.mouth0…",
                " ",
                after!()
            ),
            json!({
                "mode": { "type": "string", "enum": ["network", "map"] },
                "count": { "type": "integer", "minimum": 1, "maximum": 12 },
                "branches": { "type": "integer", "minimum": 0, "maximum": 6 },
                "length": { "type": "number" },
                "radius": { "type": "number" },
                "depth": { "type": "number" },
                "near": { "type": "array", "items": { "type": "number" } },
                "width": { "type": "integer" },
                "height": { "type": "integer" },
                "difficulty": { "type": "number" },
                "cell": { "type": "number" }
            }),
        ),
        tool(
            "proc_rivers_roads",
            concat!(
                "Semis : rivières et routes. `rivers` : nombre de rivières qui descendent des hauteurs jusqu'à l'eau (lit creusé), `river_width`. `roads` : liste de routes, chacune une liste de points [x, z] ou de noms de repères posés avant (\"coast\", \"maze.entrance\", \"dungeon.entrance\", \"village.center\"…), reliés par le plus court chemin évitant l'eau et les fortes pentes (chaussée aplanie et peinte), `road_width`.",
                " ",
                after!()
            ),
            json!({
                "rivers": { "type": "integer", "minimum": 0, "maximum": 8 },
                "river_width": { "type": "number" },
                "roads": { "type": "array", "items": { "type": "array" } },
                "road_width": { "type": "number" }
            }),
        ),
        tool(
            "proc_village",
            concat!(
                "Semis : village (rues, maisons basses du kit, place, jardins) sur un terrain aplani. `at` [x, z] (défaut : endroit plat et sec), `radius` (m, 30-250), `density` 0-1, `floors` [min, max], `style` village, modern ou mixed. Repères : <id>.center, village.center.",
                " ",
                after!()
            ),
            json!({
                "at": { "type": "array", "items": { "type": "number" } },
                "radius": { "type": "number" },
                "density": { "type": "number" },
                "floors": { "type": "array", "items": { "type": "integer" } },
                "style": { "type": "string", "enum": ["village", "modern", "mixed"] }
            }),
        ),
        tool(
            "proc_level_2d",
            concat!(
                "Semis : niveau 2D en tilemap (composant Tilemap + tileset généré). `kind` platformer (vue de côté : sol, trous, plateformes, pics, départ, arrivée), dungeon (salles, portes, clés), maze ou caves (vue de dessus) ; `width`/`height` en cases, `difficulty` 0-1, `cell` (m par case).",
                " ",
                after!()
            ),
            json!({
                "kind": { "type": "string", "enum": ["platformer", "dungeon", "maze", "caves"] },
                "width": { "type": "integer" },
                "height": { "type": "integer" },
                "difficulty": { "type": "number" },
                "cell": { "type": "number" }
            }),
        ),
        ToolDef {
            name: "proc_graph_run",
            description: "Semis : exécute un graphe procédural complet et remplace celui de la zone. Donner `text` (texte libre FR/EN : « île avec forêt, un labyrinthe et un donjon sous la montagne », « niveau de plateforme 2D difficile »…), OU `graph` (objet {\"version\": 1, \"seed\": 42, \"nodes\": [{\"id\": \"ile\", \"op\": \"terrain\", \"params\": {\"kind\": \"island\"}}, {\"id\": \"lab\", \"op\": \"maze\", \"params\": {\"width\": 15}}, …]} ; op : terrain, forest, maze, dungeon, caves, rivers_roads, village, level_2d ; params = ceux de l'outil proc_<op> ; `inputs` facultatif), OU `path` (fichier .seproc). `seed` remplace la graine du graphe. Renvoie le graphe utilisé (à corriger et renvoyer) et ce qui a été compris du texte. Remplacer un autre graphe demande `confirm: true`. Même graine → même monde (`fingerprint`). Un seul Command annulable.",
            schema: object(
                with_common(json!({
                    "text": { "type": "string" },
                    "graph": { "type": "object" },
                    "path": { "type": "string" }
                })),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::DESTROY,
        },
    ]
}

fn op_of(tool: &str) -> Option<(ProcOp, &'static str)> {
    Some(match tool {
        "proc_terrain" => (ProcOp::Terrain, "terrain"),
        "proc_forest" => (ProcOp::Forest, "foret"),
        "proc_maze" => (ProcOp::Maze, "labyrinthe"),
        "proc_dungeon" => (ProcOp::Dungeon, "donjon"),
        "proc_caves" => (ProcOp::Caves, "grottes"),
        "proc_rivers_roads" => (ProcOp::RiversRoads, "routes"),
        "proc_village" => (ProcOp::Village, "village"),
        "proc_level_2d" => (ProcOp::Level2d, "niveau"),
        _ => return None,
    })
}

fn zone_of(args: &Map<String, Value>) -> Result<String, String> {
    let z = args.get("zone").and_then(Value::as_str).unwrap_or("semis");
    if z.is_empty()
        || z.len() > 48
        || !z
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "zone « {z} » refusée : lettres, chiffres, - et _ (48 au plus)"
        ));
    }
    Ok(z.to_owned())
}

fn create(components: SerializedComponents) -> Command {
    Command::CreateEntity {
        id: None,
        components,
        scene_order: None,
    }
}

fn named(name: String, transform: Value) -> SerializedComponents {
    let mut c = SerializedComponents::new();
    c.insert("Name".into(), json!(name));
    c.insert("Transform3d".into(), transform);
    c
}

fn plant(prefix: &str, i: usize, p: &Instance, species: &[Species]) -> SerializedComponents {
    let mut c = named(
        format!("{prefix}{} {i}", p.species),
        json!({
            "translation": p.position.to_array(),
            "rotation": [0.0, p.yaw_degrees, 0.0],
            "scale": [p.scale, p.scale, p.scale]
        }),
    );
    if let Some(s) = species.iter().find(|s| s.name == p.species) {
        let model = crate::tree::in_family(&s.model, i);
        c.insert("Model3d".into(), json!({ "model": model }));
        if let Some(r) = s.obstacle_radius {
            c.insert(
                "NavObstacle".into(),
                json!({"shape": {"circle": {"radius": r / p.scale.max(0.01)}}}),
            );
        }
    }
    c.insert("Vegetation".into(), json!({ "species": p.species }));
    c
}

/// Points de vue pour `screenshot` : vue aérienne, labyrinthe, intérieur du donjon.
fn suggested_views(world: &ProcWorld) -> Value {
    let mut views = Vec::new();
    if let Some(t) = &world.terrain {
        let (lo, hi) = t.heights.min_max();
        let size = t.heights.size();
        let c = t.heights.origin() + size * 0.5;
        let d = size.max_element();
        views.push(json!({ "name": "vue aérienne", "eye": [c.x, hi + d * 0.45, c.y + d * 0.7], "look_at": [c.x, (lo.max(t.water_level) + hi) * 0.3, c.y] }));
    }
    for s in &world.structures {
        match &s.plan {
            StructurePlan::Maze(m, dims) => {
                let (fx, fz) = dims.footprint(m);
                let c = s.origin + glam::Vec3::new(fx * 0.5, 0.0, fz * 0.5);
                let r = fx.max(fz);
                views.push(json!({ "name": format!("labyrinthe {}", s.node), "eye": [c.x - r * 0.35, c.y + r * 0.9, c.z + r * 0.75], "look_at": [c.x, c.y, c.z] }));
            }
            StructurePlan::Dungeon(d, dims) => {
                let (f, x, y) = d.entrance;
                let hall = s.origin + dims.tile_center(f, x, y);
                let boss = &d.rooms[d.boss_room];
                let (bx, by) = boss.center();
                let target =
                    s.origin + dims.tile_center(f, bx.min(d.width - 1), by.min(d.depth - 1));
                let dir = (target - hall).normalize_or(glam::Vec3::X);
                views.push(json!({ "name": format!("intérieur du donjon {}", s.node), "eye": [hall.x - dir.x * 2.0, hall.y + 2.2, hall.z - dir.z * 2.0], "look_at": [hall.x + dir.x * 10.0, hall.y + 1.0, hall.z + dir.z * 10.0] }));
            }
        }
    }
    json!(views)
}

impl ToolContext<'_> {
    /// Outils Semis ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_proc(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if tool == "proc_graph_run" {
            return Some(self.proc_graph_run(client, args));
        }
        let (op, default_id) = op_of(tool)?;
        Some(self.proc_node(client, tool, op, default_id, args))
    }

    fn zone_graph(&self, zone: &str) -> Result<(String, Option<ProcGraph>), String> {
        let rel = format!("semis/{zone}.{GRAPH_EXTENSION}");
        let path = safe_path(self.assets_root, &rel, GRAPH_EXTENSION)?;
        if !path.exists() {
            return Ok((rel, None));
        }
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("lecture de « {rel} » : {e}"))?;
        let g = ProcGraph::from_json(&text).map_err(|e| format!("« {rel} » : {e}"))?;
        Ok((rel, Some(g)))
    }

    fn proc_node(
        &mut self,
        client: &str,
        tool: &str,
        op: ProcOp,
        default_id: &str,
        args: &Map<String, Value>,
    ) -> Out {
        let zone = zone_of(args)?;
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or(default_id)
            .to_owned();
        let (_, existing) = self.zone_graph(&zone)?;
        let mut graph = existing.unwrap_or(ProcGraph {
            version: GRAPH_VERSION,
            name: zone.clone(),
            seed: 1,
            base_terrain: None,
            nodes: Vec::new(),
        });
        let mut params = args.clone();
        for k in META {
            params.remove(*k);
        }
        let node = ProcNode {
            id: id.clone(),
            op,
            inputs: Vec::new(),
            params: Value::Object(params),
            seed: args.get("seed").and_then(Value::as_u64),
            editor_pos: None,
        };
        let replaced = match graph.nodes.iter().position(|n| n.id == id) {
            Some(i) => {
                let changed = graph.nodes[i].op != node.op
                    || graph.nodes[i].params != node.params
                    || graph.nodes[i].seed != node.seed;
                if changed
                    && !confirmed(args)
                    && args.get("dry_run").and_then(Value::as_bool) != Some(true)
                {
                    return Err(format!(
                        "confirmation requise : le nœud « {id} » existe déjà dans la zone « {zone} » ({}) ; rappelez {tool} avec \"confirm\": true pour le remplacer, ou donnez un autre « id ». Nœuds : {}",
                        graph.nodes[i].op.tool(),
                        graph
                            .nodes
                            .iter()
                            .map(|n| n.id.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                let mut node = node;
                node.editor_pos = graph.nodes[i].editor_pos;
                graph.nodes[i] = node;
                true
            }
            None => {
                graph.nodes.push(node);
                false
            }
        };
        if op == ProcOp::Terrain {
            // Le terrain passe en tête : les autres nœuds s'appuient dessus.
            if let Some(i) = graph.nodes.iter().position(|n| n.id == id) {
                let n = graph.nodes.remove(i);
                graph.nodes.insert(0, n);
            }
        }
        if let Some(t) = args.get("terrain").and_then(Value::as_str) {
            graph.base_terrain = Some(t.to_owned());
        }
        self.run_zone(
            client,
            tool,
            &zone,
            graph,
            json!({ "node": id, "replaced": replaced }),
            args,
        )
    }

    fn proc_graph_run(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let zone = zone_of(args)?;
        let seed = args.get("seed").and_then(Value::as_u64);
        let mut understood = Vec::new();
        let mut graph = if let Some(Value::String(text)) = args.get("text").filter(|v| !v.is_null())
        {
            let tg = graph_from_text(text, seed.unwrap_or(1));
            understood = tg.understood;
            tg.graph
        } else if let Some(g) = args.get("graph").filter(|v| !v.is_null()) {
            ProcGraph::from_json(&g.to_string()).map_err(|e| e.to_string())?
        } else if let Some(p) = args.get("path").and_then(Value::as_str) {
            let path = safe_path(self.assets_root, p, GRAPH_EXTENSION)?;
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("graphe « {p} » introuvable ({e})"))?;
            ProcGraph::from_json(&text).map_err(|e| format!("« {p} » : {e}"))?
        } else {
            return Err("argument « text » (texte libre), « graph » (objet JSON) ou « path » (.seproc) attendu".to_owned());
        };
        if let Some(s) = seed {
            graph.seed = s;
        }
        graph.name.clone_from(&zone);
        if let Some(t) = args.get("terrain").and_then(Value::as_str) {
            graph.base_terrain = Some(t.to_owned());
        }
        let (_, existing) = self.zone_graph(&zone)?;
        if let Some(old) = &existing
            && *old != graph
            && !confirmed(args)
            && args.get("dry_run").and_then(Value::as_bool) != Some(true)
        {
            return Err(format!(
                "confirmation requise : la zone « {zone} » a déjà un graphe ({} nœud(s) : {}), il sera remplacé avec tout ce qu'il a posé. Rappelez proc_graph_run avec \"confirm\": true, ou choisissez une autre « zone »",
                old.nodes.len(),
                old.nodes
                    .iter()
                    .map(|n| n.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        self.run_zone(
            client,
            "proc_graph_run",
            &zone,
            graph,
            json!({ "understood": understood }),
            args,
        )
    }

    #[allow(clippy::too_many_lines)]
    fn run_zone(
        &mut self,
        client: &str,
        tool: &str,
        zone: &str,
        graph: ProcGraph,
        extra: Value,
        args: &Map<String, Value>,
    ) -> Out {
        install_populate(self.engine).map_err(|e| e.to_string())?;
        register_terrain_components(&mut self.engine.registry).map_err(|e| e.to_string())?;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let (kit, _, kit_files) = load_kit(self.assets_root, args)?;
        let base: Option<Terrain> = match &graph.base_terrain {
            Some(rel) => {
                let path = safe_path(self.assets_root, rel, se_terrain::TERRAIN_EXTENSION)?;
                Some(self.load_terrain(rel, &path)?)
            }
            None => None,
        };
        let t0 = std::time::Instant::now();
        let world = run_graph(&graph, base, &kit).map_err(|e| e.to_string())?;
        let elapsed_ms = t0.elapsed().as_millis();
        let preview = preview_png(&world, 768);
        let fingerprint = world.fingerprint();
        let dry = args.get("dry_run").and_then(Value::as_bool) == Some(true);
        let prefix = format!("semis {zone} / ");
        let terrain_rel = format!("semis/{zone}.seterrain");
        let mut created = 0usize;
        let mut files = 0usize;
        if !dry {
            let mut commands: Vec<Command> = kit_files;
            let graph_rel = format!("semis/{zone}.{GRAPH_EXTENSION}");
            commands.push(Command::WriteFile {
                path: self
                    .assets_root
                    .join(&graph_rel)
                    .to_string_lossy()
                    .into_owned(),
                contents: Some(graph.to_json().into_bytes()),
            });
            // Anciennes entités de la zone.
            let old: Vec<u64> = {
                let w = &mut self.engine.world;
                let mut ids = Vec::new();
                for e in w.iter_entities() {
                    if let Some(name) = e.get::<Name>()
                        && name.0.starts_with(&prefix)
                        && let Some(id) = se_command::id_of(w, e.id())
                    {
                        ids.push(id.0);
                    }
                }
                ids.sort_unstable();
                ids
            };
            commands.extend(old.iter().map(|id| Command::DeleteEntity {
                id: se_command::EntityId(*id),
            }));
            // Terrain : fichiers + cuisson.
            if let Some(t) = &world.terrain
                && world.terrain_changed
            {
                let path = safe_path(
                    self.assets_root,
                    &terrain_rel,
                    se_terrain::TERRAIN_EXTENSION,
                )?;
                let mut t = t.clone();
                t.name = zone.to_owned();
                for (p, bytes) in terrain_files(&t, &path)? {
                    files += 1;
                    commands.push(Command::WriteFile {
                        path: p.to_string_lossy().into_owned(),
                        contents: Some(bytes),
                    });
                }
                if args.get("bake").and_then(Value::as_bool) != Some(false) {
                    let options = BakeOptions::default();
                    let out_dir = format!("semis/{zone}_baked");
                    let out = bake(&t, &out_dir, &options).map_err(|e| e.to_string())?;
                    let tprefix = format!("terrain {zone}");
                    let old_baked = baked_entities(&mut self.engine.world, &tprefix);
                    files += out.files.len();
                    let bc = bake_commands(
                        self.assets_root,
                        &terrain_rel,
                        &tprefix,
                        &out,
                        &options,
                        0,
                        &old_baked,
                    );
                    created += bc
                        .iter()
                        .filter(|c| matches!(c, Command::CreateEntity { .. }))
                        .count();
                    commands.extend(bc);
                }
            }
            let mut entities: Vec<SerializedComponents> = Vec::new();
            for s in &world.structures {
                let rel = format!("semis/{zone}/{}.glb", s.node);
                safe_path(self.assets_root, &rel, "glb")?;
                files += 1;
                commands.push(Command::WriteFile {
                    path: self.assets_root.join(&rel).to_string_lossy().into_owned(),
                    contents: Some(s.glb.clone()),
                });
                let mut c = named(
                    format!("{prefix}{}", s.node),
                    json!({ "translation": s.origin.to_array() }),
                );
                c.insert("Model3d".into(), json!({ "model": rel }));
                entities.push(c);
            }
            for (i, p) in world.plants.iter().enumerate() {
                entities.push(plant(&prefix, i, p, &world.species));
            }
            for v in &world.villages {
                for e in &v.entities {
                    let mut e = e.clone();
                    let base_name = e
                        .get("Name")
                        .and_then(Value::as_str)
                        .unwrap_or("pièce")
                        .to_owned();
                    e.insert(
                        "Name".into(),
                        json!(format!("{prefix}{} / {base_name}", v.node)),
                    );
                    entities.push(e);
                }
            }
            if !world.levels.is_empty() {
                let rel = format!("semis/{zone}/tileset.png");
                files += 1;
                commands.push(Command::WriteFile {
                    path: self.assets_root.join(&rel).to_string_lossy().into_owned(),
                    contents: Some(tileset_png()),
                });
                for (k, l) in world.levels.iter().enumerate() {
                    let tm = l.level.tilemap(&rel, l.cell);
                    let mut c = SerializedComponents::new();
                    c.insert("Name".into(), json!(format!("{prefix}{}", l.node)));
                    c.insert("Transform".into(), json!({ "translation": [0.0, k as f32 * (tm.height as f32 * l.cell + 4.0)] }));
                    c.insert(
                        "Tilemap".into(),
                        serde_json::to_value(&tm).map_err(|e| e.to_string())?,
                    );
                    entities.push(c);
                }
            }
            // Soleil si la scène n'en a pas (hors zone), pour que screenshot montre le relief.
            if world.terrain.is_some() {
                let w = &mut self.engine.world;
                let mut q = w.query::<(&se_ecs::DirectionalLight, Option<&Name>)>();
                let has_sun = q
                    .iter(w)
                    .any(|(_, n)| n.is_none_or(|n| !n.0.starts_with(&prefix)));
                if !has_sun {
                    let mut c = SerializedComponents::new();
                    c.insert("Name".into(), json!(format!("{prefix}soleil")));
                    c.insert(
                        "DirectionalLight".into(),
                        json!({"direction": [-0.4, -1.0, -0.3], "intensity": 3.2, "ambient": [0.38, 0.4, 0.45], "shadows": true}),
                    );
                    entities.push(c);
                }
            }
            for (k, (node, p, color)) in world.lights.iter().enumerate() {
                let mut c = named(
                    format!("{prefix}{node} / torche {k}"),
                    json!({ "translation": p.to_array() }),
                );
                c.insert(
                    "PointLight".into(),
                    json!({ "color": color, "intensity": 14.0, "range": 14.0, "shadows": false }),
                );
                entities.push(c);
            }
            for m in &world.markers {
                entities.push(named(
                    format!("{prefix}repère {}", m.name),
                    json!({ "translation": m.position }),
                ));
            }
            if entities.len() + created > MAX_CREATED {
                return Err(format!(
                    "{} entités à créer (maximum {MAX_CREATED}) ; baissez la densité de la forêt ou la taille du terrain",
                    entities.len() + created
                ));
            }
            created += entities.len();
            commands.extend(entities.into_iter().map(create));
            self.execute(
                client,
                tool,
                Command::Batch {
                    label: format!("Semis « {zone} » : {tool}"),
                    commands,
                },
            )?;
        }
        let reports: Vec<Value> = world
            .reports
            .iter()
            .map(|r| json!({ "id": r.id, "op": r.op, "tool": r.op.tool(), "seed": r.seed, "summary": r.summary, "details": r.details }))
            .collect();
        let markers: Map<String, Value> = world
            .markers
            .iter()
            .map(|m| (m.name.clone(), json!(m.position)))
            .collect();
        let summary = format!(
            "Semis « {zone} » {} en {elapsed_ms} ms : {} ; empreinte {fingerprint}",
            if dry {
                "simulé (rien écrit)"
            } else {
                "généré"
            },
            world
                .reports
                .iter()
                .map(|r| r.summary.as_str())
                .collect::<Vec<_>>()
                .join(" ; ")
        );
        let mut value = json!({
            "zone": zone,
            "written": !dry,
            "seed": graph.seed,
            "fingerprint": fingerprint,
            "graph": serde_json::from_str::<Value>(&graph.to_json()).unwrap_or_default(),
            "reports": reports,
            "markers": markers,
            "plants": world.plants.len(),
            "structures": world.structures.iter().map(|s| json!({ "node": s.node, "origin": s.origin.to_array(), "model": format!("semis/{zone}/{}.glb", s.node) })).collect::<Vec<_>>(),
            "terrain": world.terrain.as_ref().map(|_| terrain_rel.clone()),
            "entities_created": created,
            "files_written": files,
            "elapsed_ms": elapsed_ms,
            "suggested_screenshots": suggested_views(&world),
            "axes": "x = est, z = sud, y = haut, 1 unité = 1 m",
        });
        if let (Value::Object(v), Value::Object(e)) = (&mut value, extra) {
            v.extend(e);
        }
        Ok((
            vec![
                json_text(&value),
                ToolContent::Png(preview),
                ToolContent::Text(summary.clone()),
            ],
            summary,
        ))
    }
}
