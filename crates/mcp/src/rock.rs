//! Outils MCP des pays de roche (phase 198) : `rock_create`, `rock_check`.
//!
//! Une phrase suffit : le sous-sol, la forme que l'eau, la mer ou le vent lui donnent, les
//! éboulis, les blocs posés et solides arrivent en un seul lot annulable.

use std::path::Path;

use glam::Vec2;
use se_ecs::Environment;
use se_terrain::rock::blocks::{Boulder, Quarry};
use se_terrain::rock::land::Landscape;
use se_terrain::rock::surveys::{REAL_BASINS, SURVEYS, basins, measure};
use se_terrain::{
    Feature, Terrain, TerrainComponent, recipe_from_text, stem_of, terrain_colliders,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, confirmed, json_text};
use crate::terrain::preview_png;
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Terrain de roche quand rien n'est nommé.
const USUAL_PATH: &str = "terrains/roches.seterrain";

/// Définitions des outils.
pub(crate) fn defs() -> Vec<ToolDef> {
    let path = json!({ "type": "string", "description": "Fichier .seterrain relatif aux assets (défaut : le pays de roche de la scène, sinon terrains/roches.seterrain)" });
    vec![
        ToolDef {
            name: "rock_create",
            description: "Crée d'une phrase un pays de roche où l'on marche et roule aussitôt : « falaise de calcaire sur la mer », « orgues de basalte », « éboulis sous un sommet de granite », « une vallée de montagne avec une falaise en strates », « un canyon », « des dunes ». La roche est dessous, en couches ; l'eau, le gel, la mer ou le vent lui donnent sa forme. Éboulis et blocs tombent vraiment et sont solides ; mousse au nord, lichen, coulures, neige sur les replats. Formes : montagnes, canyon, buttes (mesas), côte à falaises, falaise, dômes, dunes. Roches : granite, basalte, calcaire, craie, grès, schiste ; ajoutez « en strates » pour des couches. `seed` change de pays, `relief` la hauteur (m), `size` le côté de la carte (m, 200 à 8000), `blocks` les blocs au plus (0 à 12 000). Renvoie la recette modifiable, une vue de dessus et trois points de vue (5 m, 100 m, 5 km) pour `screenshot`. Vérifiez avec `rock_check`. Remplacer un terrain demande `confirm: true`. Annulable d'un coup.",
            schema: object(
                json!({
                    "description": { "type": "string" },
                    "path": path,
                    "seed": { "type": "integer", "minimum": 0 },
                    "relief": { "type": "number", "minimum": 5, "maximum": 4000 },
                    "size": { "type": "number", "minimum": 200, "maximum": 8000 },
                    "blocks": { "type": "integer", "minimum": 0, "maximum": 12_000 },
                    "confirm": { "type": "boolean" }
                }),
                &["description"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "rock_check",
            description: "Vérifie un pays de roche : pentes, creux et rugosité comparés au relevé réel du même genre (Écrins, Grand Canyon, Namib), bassins versants (exposant de Hack : 0,385 à 0,464 dans les vraies Écrins, 0,50 à 0,57 pour une rivière moyenne), roches et couches, et blocs : combien flottent, combien bougent quand la physique les reprend pendant `seconds` (défaut 5).",
            schema: object(
                json!({
                    "path": path,
                    "seconds": { "type": "number", "minimum": 0.5, "maximum": 60 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Trois points de vue sur la plus belle face : 5 m, 100 m et 5 km.
fn views(terrain: &Terrain, sun: Vec2) -> Value {
    let map = &terrain.heights;
    let (from, size) = (map.origin(), map.size());
    let height = |p: Vec2| terrain.height_at(p.x, p.y).max(terrain.water_level);
    let downhill = |p: Vec2| {
        let n = map.normal_at(p.x, p.y);
        Vec2::new(n.x, n.z).normalize_or(Vec2::Y)
    };
    // La face la plus haute sur 60 m, loin des bords et vue d'un sol dégagé.
    let mut best = (f32::MIN, from + size * 0.5);
    for j in 0..72 {
        for i in 0..72 {
            let p = from + size * (Vec2::new(i as f32, j as f32) / 71.0 * 0.7 + 0.15);
            let down = downhill(p);
            let drop = height(p - down * 30.0) - height(p + down * 30.0);
            let open = (height(p + down * 100.0) - height(p + down * 30.0)).max(0.0);
            // Au soleil, plutôt de biais : à contre-jour une paroi ne montre rien, de face elle s'aplatit.
            let score = drop * (0.55 + 0.45 * down.dot(sun).min(0.6)) - open * 2.0;
            if score > best.0 {
                best = (score, p);
            }
        }
    }
    let at = best.1;
    let down = downhill(at);
    let side = down.perp();
    let face = |up: f32| [at.x, height(at) + up, at.y];
    let eye = |far: f32, aside: f32, up: f32| {
        let p = (at + down * far + side * aside).clamp(from, from + size);
        [p.x, height(p) + up, p.y]
    };
    let foot = (1..40)
        .map(|k| at + down * k as f32 * 3.0)
        .find(|p| map.slope_at(p.x, p.y) < 42.0)
        .unwrap_or(at);
    let near = foot + down * 5.0;
    let mut close = (
        [near.x, height(near) + 1.7, near.y],
        [
            foot.x - down.x * 4.0,
            height(foot) + 4.0,
            foot.y - down.y * 4.0,
        ],
    );
    // Un éboulis se reconnaît à ses blocs : la vue de près se met devant un gros, la paroi derrière.
    // Un bloc seul ne dit rien du pays : la paroi reste.
    let group = |b: &Boulder| {
        let here = Vec2::new(b.at.x, b.at.z);
        (terrain.rocks.iter())
            .filter(|o| here.distance_squared(Vec2::new(o.at.x, o.at.z)) < 144.0)
            .fold((0, b.size), |(count, sum), o| (count + 1, sum + o.size))
    };
    let block = (terrain.rocks.iter())
        .filter(|b| foot.distance(Vec2::new(b.at.x, b.at.z)) < 250.0)
        .map(|b| (group(b), b))
        .filter(|((count, _), _)| *count >= 5)
        .max_by(|((_, a), _), ((_, b), _)| a.total_cmp(b));
    if let Some((_, b)) = block {
        let here = Vec2::new(b.at.x, b.at.z);
        let stand = (here + downhill(here) * (b.size + 6.0)).clamp(from, from + size);
        close = (
            [stand.x, height(stand) + 1.7, stand.y],
            [b.at.x, b.at.y + 1.0, b.at.z],
        );
    }
    let (low, high) = map.min_max();
    let wide = (size.max_element() * 1.1).min(5000.0);
    let off = at + (down + side * 0.35).normalize() * wide;
    json!([
        {
            "name": "5 m",
            "eye": close.0,
            "look_at": close.1,
        },
        { "name": "100 m", "eye": eye(100.0, 45.0, 14.0), "look_at": face(0.0) },
        {
            "name": "5 km",
            "eye": [off.x, high + (high - low) * 0.35 + size.max_element() * 0.12, off.y],
            "look_at": [at.x * 0.5, low + (high - low) * 0.3, at.y * 0.5],
        }
    ])
}

fn survey_of(landscape: Landscape) -> Option<usize> {
    match landscape {
        Landscape::Peaks => Some(0),
        Landscape::Canyon => Some(1),
        Landscape::Dunes => Some(2),
        _ => None,
    }
}

/// Mesures d'un pays de roche.
fn measures(terrain: &Terrain) -> Result<Value, String> {
    let land = (terrain.recipe.as_ref())
        .and_then(se_terrain::TerrainRecipe::rockland)
        .ok_or("ce terrain n'est pas un pays de roche : créez-en un avec rock_create")?;
    let seen = measure(&terrain.heights);
    let compared = survey_of(land.landscape).map(|k| {
        let survey = &SURVEYS[k];
        json!({
            "place": survey.place,
            "outside": survey.misses(&seen).iter()
                .map(|(what, value, low, high)| json!({ "what": what, "value": value, "expected": [low, high] }))
                .collect::<Vec<_>>(),
        })
    });
    let hack = matches!(land.landscape, Landscape::Peaks).then(|| {
        json!({
            "value": basins(&terrain.heights),
            "real_high_mountain": [REAL_BASINS.0, REAL_BASINS.1],
            "law_of_hack": [0.50, 0.57],
        })
    });
    Ok(json!({
        "landscape": land.landscape.label(),
        "rocks": land.subsoil.beds.iter()
            .map(|b| json!({ "rock": b.rock.label(), "thickness_meters": b.thickness }))
            .collect::<Vec<_>>(),
        "relief_meters": seen.relief,
        "middle_slope_degrees": seen.slope,
        "steep_slope_degrees": seen.steep,
        "hollows_meters": seen.hollow,
        "roughness_meters": seen.rough,
        "compared_with_real_survey": compared,
        "hack_exponent": hack,
        "blocks": terrain.rocks.len(),
        "caves": terrain.caves.len(),
    }))
}

impl ToolContext<'_> {
    /// Outils de roche ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_rock(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "rock_create" => self.rock_create(client, args),
            "rock_check" => self.rock_check(args),
            _ => return None,
        })
    }

    fn rock_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = args
            .get("description")
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
            .ok_or(
                "« description » : une phrase est attendue, par exemple « falaise de calcaire sur la mer », « orgues de basalte », « un canyon », « des dunes »",
            )?;
        let rel = match args.get("path") {
            Some(_) => self.terrain_path(args)?.0,
            None => USUAL_PATH.to_owned(),
        };
        if self.assets_root.join(&rel).exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez rock_create avec \"confirm\": true pour le remplacer, ou donnez un autre « path »"
            ));
        }
        // La taille et la hauteur changent aussi l'épaisseur des couches : elles passent par la
        // phrase, comme si la personne les avait dites.
        let mut said = text.to_owned();
        if let Some(size) = args.get("size").and_then(Value::as_f64) {
            said = format!("{said}. Région de {size} m × {size} m");
        }
        if let Some(relief) = args.get("relief").and_then(Value::as_f64) {
            said = format!("{said}. hauteur de {relief} m");
        }
        if let Some(seed) = args.get("seed").and_then(Value::as_u64) {
            let seed = u32::try_from(seed).map_err(|_| "« seed » : au plus 4 294 967 295")?;
            said = format!("{said}. graine {seed}");
        }
        let mut read = recipe_from_text(&said);
        let recipe = &mut read.recipe;
        let Some(land) =
            (recipe.features.iter_mut()).find(|f| matches!(f, Feature::Rockland { .. }))
        else {
            return Err(format!(
                "« {text} » ne nomme ni roche ni forme de roche. Roches : granite, basalte, calcaire, craie, grès, schiste. Formes : montagne, canyon, buttes, falaise, côte à falaises, orgues, dômes, dunes. Pour un autre terrain : terrain_create"
            ));
        };
        if let (Feature::Rockland { blocks, .. }, Some(most)) =
            (land, args.get("blocks").and_then(Value::as_u64))
        {
            *blocks = most as u32;
        }
        recipe.name = stem_of(Path::new(&rel)).map_err(|e| e.to_string())?;
        let start = std::time::Instant::now();
        let mut terrain = recipe.generate().map_err(|e| e.to_string())?;
        let laid = self.lay_river(client, "rock_create", &rel, &mut terrain)?;
        let took = start.elapsed().as_secs_f32();
        let rock = measures(&terrain)?;
        let value = json!({
            "path": rel,
            "understood": read.notes,
            "ignored": read.ignored,
            "recipe": read.recipe,
            "scene": laid,
            "seconds": took,
            "rock": rock,
            "suggested_screenshots": views(&terrain, self.sunny_side()),
            "next": "screenshot aux points de vue renvoyés, puis rock_check ; ajouter un soleil si la scène n'en a pas",
        });
        let summary = format!(
            "{} : {:.0} m de relief, {} bloc(s) solide(s), {} grotte(s), en {took:.0} s",
            rock["landscape"].as_str().unwrap_or("pays de roche"),
            rock["relief_meters"].as_f64().unwrap_or(0.0),
            terrain.rocks.len(),
            terrain.caves.len(),
        );
        let preview = preview_png(&terrain, 512)?;
        Ok((
            vec![
                json_text(&value),
                ToolContent::Png(preview),
                ToolContent::Text(summary.clone()),
            ],
            summary,
        ))
    }

    /// Côté du ciel (x, z) où se trouve le soleil de la scène.
    fn sunny_side(&mut self) -> Vec2 {
        let world = &mut self.engine.world;
        let sky = (world.query::<&Environment>().iter(world).next().cloned()).unwrap_or_default();
        let [x, _, z] = sky.sun_direction();
        -Vec2::new(x, z).normalize_or_zero()
    }

    fn rock_check(&mut self, args: &Map<String, Value>) -> Out {
        let rel = if args.contains_key("path") {
            self.terrain_path(args)?.0
        } else {
            let mut paths: Vec<String> = (self.engine.world.query::<&TerrainComponent>())
                .iter(&self.engine.world)
                .map(|t| t.path.clone())
                .filter(|p| p.ends_with(".seterrain"))
                .collect();
            paths.sort();
            (paths.into_iter())
                .find(|rel| {
                    let path = self.assets_root.join(rel);
                    (self.load_terrain(rel, &path)).is_ok_and(|t| t.rock_paint().is_some())
                })
                .unwrap_or_else(|| USUAL_PATH.to_owned())
        };
        let path = self.assets_root.join(&rel);
        let terrain = self.load_terrain(&rel, &path)?;
        let mut value = measures(&terrain)?;
        // La physique reprend chaque bloc : celui qui flottait tombe, celui qui tremblait bouge.
        let mut floating = 0;
        let seconds = (args.get("seconds").and_then(Value::as_f64)).unwrap_or(5.0) as f32;
        let mut moved = 0;
        let mut farthest = 0.0f32;
        if !terrain.rocks.is_empty() {
            let mut bare = terrain.clone();
            bare.rocks.clear();
            let mut quarry = Quarry::new(&terrain_colliders(&bare), &terrain.rocks)?;
            quarry.run(seconds.clamp(0.5, 60.0));
            for (k, b) in terrain.rocks.iter().enumerate() {
                let now = quarry.read(k).map(|(at, ..)| at);
                let far = now.map_or(f32::INFINITY, |at| at.distance(b.at));
                floating += usize::from(now.is_none_or(|at| b.at.y - at.y > 0.05));
                moved += usize::from(far > 0.02);
                farthest = farthest.max(far);
            }
        }
        value["path"] = json!(rel);
        value["blocks_floating"] = json!(floating);
        value["blocks_that_moved"] = json!({
            "count": moved, "farthest_meters": farthest, "seconds": seconds
        });
        value["suggested_screenshots"] = views(&terrain, self.sunny_side());
        let summary = format!(
            "{} bloc(s) : {floating} en l'air, {moved} qui bougent en {seconds:.0} s",
            terrain.rocks.len()
        );
        Ok((vec![json_text(&value)], summary))
    }
}
