//! Outils MCP des rivières nées du relief (phase 197) : `river_create`, `river_flood`,
//! `river_age`, `river_check`.
//!
//! Une phrase suffit : la montagne, le réseau de rivières, le terrain cuit et l'eau qui coule
//! arrivent en un seul lot annulable.

use std::path::Path;

use glam::Vec2;
use se_command::{Command, EntityId, id_of};
use se_ecs::entity::Entity;
use se_ecs::{LiquidSource, LiquidSurge, Name};
use se_liquid::{FlowField, river_cell};
use se_terrain::river::drain::Drainage;
use se_terrain::river::meander::{median, survey};
use se_terrain::river::net::{Role, USUAL};
use se_terrain::{
    BakeOptions, Feature, Terrain, TerrainComponent, TerrainWear, bake, recipe_from_text,
    register_terrain_components, stem_of,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, confirmed, json_text};
use crate::terrain::{
    TerrainCache, bake_commands, baked_entities, preview_png, river_commands, sea_at, terrain_files,
};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Phrase de la rivière demandée sans rien préciser.
const USUAL_WISH: &str = "une rivière qui descend de la montagne à la mer";
/// Terrain de la rivière quand rien n'est nommé.
const USUAL_PATH: &str = "terrains/riviere.seterrain";

/// Définitions des outils.
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let path = json!({ "type": "string", "description": "Fichier .seterrain relatif aux assets (défaut : le terrain de la scène qui a une rivière, sinon terrains/riviere.seterrain)" });
    vec![
        ToolDef {
            name: "river_create",
            description: "Crée d'une phrase un pays traversé par une rivière, prêt à jouer, sans placer un point : « une rivière qui descend de la montagne à la mer », « un petit torrent avec trois cascades », « un fleuve de 40 m, 3 km × 3 km ». La pluie creuse la montagne, les ruisseaux se rejoignent, le lit a la largeur de son débit, des cascades, des méandres, des bras morts et un delta. Le terrain est cuit et posé dans la scène, et l'eau coule en jeu : elle creuse l'extérieur des virages et dépose à l'intérieur. `seed` change de pays, `width` (m) fixe la largeur en bas, `age` les virages (0 presque droite, 7 défaut, 15 très sinueuse). `live: false` : eau dessinée seulement. Renvoie les mesures comparées aux lois connues, une vue de dessus et deux points de vue pour `screenshot`. Ensuite : `step` pour laisser couler, `river_flood` pour une crue, `river_age` pour mille ans. Remplacer un terrain demande `confirm: true`. Annulable d'un coup.",
            schema: object(
                json!({
                    "description": { "type": "string" },
                    "path": path,
                    "seed": { "type": "integer", "minimum": 0 },
                    "width": { "type": "number", "minimum": 2, "maximum": 200 },
                    "age": { "type": "number", "minimum": 0, "maximum": 30 },
                    "live": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "river_flood",
            description: "Fait une crue sur la rivière de la scène (créée par `river_create`) : le débit monte, l'eau se trouble, déborde, emporte des berges et déplace les gués, puis tout se calme. `strength` : débit au plus fort, en nombre de fois le débit à pleins bords (défaut 2 ; 1 remplit juste le lit, 5 inonde la vallée). `minutes` : durée de la montée et du plus fort (défaut 1,5). `wear` : combien de fois plus vite que nature les berges reculent (défaut 60, 1 = vitesse réelle). Avancez le jeu avec `step`, puis regardez avec `screenshot` (points de vue renvoyés) et mesurez avec `river_check`. Annulable.",
            schema: object(
                json!({
                    "path": path,
                    "strength": { "type": "number", "minimum": 0.3, "maximum": 20 },
                    "minutes": { "type": "number", "minimum": 0.1, "maximum": 120 },
                    "wear": { "type": "number", "minimum": 0, "maximum": 1000 }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "river_age",
            description: "Laisse passer `years` années (défaut 1000, de 1 à 100 000) sur la vallée : les méandres se déplacent et se coupent en bras morts, les cascades s'usent, les versants s'adoucissent, le delta avance. Même loi que l'eau du jeu, à plus grands pas ; ce que les crues ont usé en jeu est gardé. Renvoie le volume arraché, déposé et parti au large (rien ne se perd), les mesures et une vue de dessus. Annulable d'un coup.",
            schema: object(
                json!({
                    "path": path,
                    "years": { "type": "number", "minimum": 1, "maximum": 100_000 }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "river_check",
            description: "Mesure la rivière et la compare aux lois relevées sur de vraies rivières : longueur des méandres (10,9 fois la largeur), rayon des virages (2,7 largeurs), loi de Hack (exposant 0,50 à 0,57), pente toujours vers l'aval. En jeu : débit, profondeur, vitesse, part du lit en eau, volume creusé et déposé, matière perdue (moins de 1 %), et si la rivière est calme (elle ne coûte alors plus que son dessin).",
            schema: object(json!({ "path": path }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn number(args: &Map<String, Value>, name: &str, usual: f32) -> Result<f32, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(usual),
        Some(v) => (v.as_f64().map(|v| v as f32))
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("« {name} » : un nombre est attendu, reçu {v}")),
    }
}

/// Mesures de la rivière principale, à côté de ce que disent les relevés de terrain.
fn measures(terrain: &Terrain) -> Result<Value, String> {
    let rivers = terrain
        .rivers()
        .ok_or("ce terrain n'a pas de rivière née du relief")?;
    let main = rivers.main();
    let width = main.width();
    let bends = survey(main);
    let of =
        |f: fn(&se_terrain::river::meander::Bend) -> f32| median(bends.iter().map(f).collect());
    let count = |role: Role| rivers.list.iter().filter(|(r, _)| *r == role).count();
    let climbs = (rivers.list.iter())
        .flat_map(|(_, c)| c.levels.windows(2))
        .filter(|w| w[1] > w[0] + 1e-3)
        .count();
    let sea = terrain.water_level;
    let net = Drainage::new(&terrain.heights, |at| terrain.heights.data()[at] <= sea);
    let ratio = |value: Option<f32>, by: f32| value.map(|v| v / by);
    let falls: Vec<Value> = (main.falls().iter())
        .map(|f| json!({ "position": f.at, "height": f.height }))
        .collect();
    Ok(json!({
        "length_meters": main.length(),
        "source_altitude": main.levels.first(),
        "width_meters": width,
        "bankfull_cubic_meters_per_second": main.flow,
        "usual_cubic_meters_per_second": main.flow * USUAL,
        "tributaries": count(Role::Branch),
        "oxbow_lakes": count(Role::Oxbow),
        "delta_arms": count(Role::Arm),
        "waterfalls": falls,
        "years": rivers.years,
        "sinuosity": main.sinuosity(),
        "flows_uphill_at": climbs,
        "bends": bends.len(),
        "bend_length_over_width": { "value": ratio(of(|b| b.wavelength), width), "expected": [7.6, 14.2] },
        "bend_radius_over_width": { "value": ratio(of(|b| b.radius), width), "expected": [1.5, 4.3] },
        "hack_exponent": { "value": net.hack_exponent(8000.0), "expected": [0.50, 0.57] },
    }))
}

/// Deux points de vue : la vallée depuis l'aval, et un virage de près.
fn views(terrain: &Terrain) -> Value {
    let Some(rivers) = terrain.rivers() else {
        return json!([]);
    };
    let main = rivers.main();
    let last = main.line.len() - 1;
    let from = terrain.heights.origin();
    let to = from + terrain.heights.size();
    let above = |p: Vec2, up: f32| {
        let p = p.clamp(from, to);
        [
            p.x,
            terrain.height_at(p.x, p.y).max(terrain.water_level) + up,
            p.y,
        ]
    };
    // Le virage le plus marqué de la plaine.
    let turns = main.curvature();
    let bend = (last / 3..last * 4 / 5)
        .max_by(|a, b| turns[*a].abs().total_cmp(&turns[*b].abs()))
        .unwrap_or(last / 2);
    let (width, at) = (main.width(), main.line[bend]);
    let downstream = main.line[(bend + 12).min(last)];
    let away = (downstream - at).normalize_or(Vec2::X);
    let mouth = main.line[last];
    let inland = (main.line[last / 2] - mouth).normalize_or(Vec2::NEG_Y);
    json!([
        {
            "name": "vallée",
            "eye": above(mouth - inland * width * 6.0, 120.0 + width * 4.0),
            "look_at": above(main.line[last / 2], 0.0),
        },
        {
            "name": "virage",
            "eye": above(at + away * width * 5.0, 4.0 + width * 1.2),
            "look_at": above(at, 0.0),
        }
    ])
}

/// Rivière de la scène : ses sources et son étendue.
struct Playing {
    sources: Vec<(EntityId, LiquidSource)>,
    flow: Option<Entity>,
    ground: Option<Entity>,
}

impl ToolContext<'_> {
    /// Outils de rivière ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_river(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "river_create" => self.river_create(client, args),
            "river_flood" => self.river_flood(client, args),
            "river_age" => self.river_age(client, args),
            "river_check" => self.river_check(args),
            _ => return None,
        })
    }

    /// Terrain demandé, sinon celui de la scène qui a une rivière, sinon le chemin ordinaire.
    fn river_path(&mut self, args: &Map<String, Value>) -> Result<String, String> {
        if args.contains_key("path") {
            return self.terrain_path(args).map(|p| p.0);
        }
        let mut paths: Vec<String> = (self.engine.world.query::<&TerrainComponent>())
            .iter(&self.engine.world)
            .map(|t| t.path.clone())
            .collect();
        paths.sort();
        for rel in paths {
            let known = self.assets_root.join(&rel);
            if rel.ends_with(".seterrain")
                && self
                    .load_terrain(&rel, &known)
                    .is_ok_and(|t| t.rivers().is_some())
            {
                return Ok(rel);
            }
        }
        Ok(USUAL_PATH.to_owned())
    }

    fn playing(&mut self, rel: &str) -> Result<Playing, String> {
        let stem = stem_of(Path::new(rel)).map_err(|e| e.to_string())?;
        let prefix = format!("terrain {stem} /");
        let world = &mut self.engine.world;
        let mut out = Playing {
            sources: Vec::new(),
            flow: None,
            ground: None,
        };
        let mut query = world.query::<(Entity, &Name, Option<&LiquidSource>, Option<&FlowField>)>();
        let found: Vec<(Entity, Option<LiquidSource>, bool)> = (query.iter(world))
            .filter(|(_, name, ..)| name.0.starts_with(&prefix))
            .map(|(e, _, source, field)| (e, source.cloned(), field.is_some()))
            .collect();
        for (entity, source, flowing) in found {
            if flowing {
                out.flow = Some(entity);
            }
            if let (Some(source), Some(id)) = (source, id_of(world, entity)) {
                out.sources.push((id, source));
            }
        }
        out.sources.sort_by_key(|s| s.0);
        let mut grounds = world.query::<(Entity, &TerrainComponent)>();
        out.ground = (grounds.iter(world)).find_map(|(e, t)| (t.path == rel).then_some(e));
        Ok(out)
    }

    /// Écrit le terrain, le cuit et le pose dans la scène avec son eau : un seul lot.
    pub(crate) fn lay_river(
        &mut self,
        client: &str,
        tool: &str,
        rel: &str,
        terrain: &mut Terrain,
    ) -> Result<Value, String> {
        let path = self.assets_root.join(rel);
        let stem = stem_of(&path).map_err(|e| e.to_string())?;
        let folder = Path::new(rel)
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .filter(|p| !p.is_empty())
            .map_or(String::new(), |p| format!("{p}/"));
        let options = BakeOptions {
            sea: sea_at(&mut self.engine.world, terrain.water_level),
            ..BakeOptions::default()
        };
        let baked =
            bake(terrain, &format!("{folder}{stem}_baked"), &options).map_err(|e| e.to_string())?;
        let prefix = format!("terrain {stem}");
        let old = baked_entities(&mut self.engine.world, &prefix);
        register_terrain_components(&mut self.engine.registry).map_err(|e| e.to_string())?;
        let files = terrain_files(terrain, &path)?;
        let json = String::from_utf8_lossy(&files[0].1).into_owned();
        let mut commands: Vec<Command> = files
            .into_iter()
            .map(|(p, bytes)| Command::WriteFile {
                path: p.to_string_lossy().into_owned(),
                contents: Some(bytes),
            })
            .collect();
        commands.extend(bake_commands(
            self.assets_root,
            rel,
            &prefix,
            &baked,
            &options,
            0,
            &old,
        ));
        commands.extend(river_commands(terrain, &prefix)?);
        self.execute(
            client,
            tool,
            Command::Batch {
                label: format!("{tool} {rel}"),
                commands,
            },
        )?;
        let world = &mut self.engine.world;
        (world.get_resource_or_insert_with(TerrainCache::default).0)
            .insert(path, (json, terrain.clone()));
        let entities = baked_entities(world, &prefix);
        Ok(json!({ "pieces": baked.chunks.len(), "entities": entities.len() }))
    }

    fn river_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = match args.get("description") {
            None | Some(Value::Null) => USUAL_WISH,
            Some(Value::String(text)) if text.trim().is_empty() => USUAL_WISH,
            Some(Value::String(text)) => text,
            Some(other) => {
                return Err(format!(
                    "« description » : une phrase attendue, reçu {other}"
                ));
            }
        };
        let rel = match args.get("path") {
            Some(_) => self.terrain_path(args)?.0,
            None => USUAL_PATH.to_owned(),
        };
        if self.assets_root.join(&rel).exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez river_create avec \"confirm\": true pour le remplacer, ou donnez un autre « path »"
            ));
        }
        let mut read = recipe_from_text(text);
        let is_country = |f: &Feature| matches!(f, Feature::Watershed { .. });
        if !read.recipe.features.iter().any(is_country) {
            // « Un torrent », « une rivière dans la forêt » : la rivière amène sa montagne et sa mer.
            let whole = recipe_from_text(&format!("{text}, {USUAL_WISH}"));
            read.recipe.features = whole.recipe.features;
            read.notes = whole.notes;
        }
        let recipe = &mut read.recipe;
        recipe.name = stem_of(Path::new(&rel)).map_err(|e| e.to_string())?;
        if let Some(seed) = args.get("seed").and_then(Value::as_u64) {
            recipe.seed = u32::try_from(seed).map_err(|_| "« seed » : au plus 4 294 967 295")?;
        }
        let wanted = number(args, "width", 0.0)?;
        for feature in &mut recipe.features {
            if let Feature::Watershed { width, age, .. } = feature {
                if wanted > 0.0 {
                    *width = Some(wanted);
                }
                *age = number(args, "age", *age)?;
            }
        }
        let mut terrain = recipe.generate().map_err(|e| e.to_string())?;
        let mut notes = std::mem::take(&mut read.notes);
        if args.get("live").and_then(Value::as_bool) != Some(false) {
            let width = terrain.rivers().map_or(0.0, |r| r.main().width());
            if let Err(e) = terrain.make_live(river_cell(width)) {
                notes.push(format!("eau dessinée seulement : {e}"));
            }
        }
        let laid = self.lay_river(client, "river_create", &rel, &mut terrain)?;
        let river = measures(&terrain)?;
        let value = json!({
            "path": rel,
            "understood": notes,
            "ignored": read.ignored,
            "recipe": read.recipe,
            "scene": laid,
            "flows_in_game": terrain.live.is_some(),
            "river": river,
            "suggested_screenshots": views(&terrain),
            "next": "step {\"ticks\": 100} pour laisser couler, river_flood pour une crue, river_age pour mille ans ; ajouter un soleil si la scène n'en a pas",
        });
        let summary = format!(
            "rivière de {:.1} km et {:.0} m de large, de {:.0} m d'altitude à la mer, {} affluent(s), {} cascade(s)",
            river["length_meters"].as_f64().unwrap_or(0.0) / 1000.0,
            river["width_meters"].as_f64().unwrap_or(0.0),
            river["source_altitude"].as_f64().unwrap_or(0.0),
            river["tributaries"],
            river["waterfalls"].as_array().map_or(0, Vec::len),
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

    fn river_flood(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.river_path(args)?;
        let playing = self.playing(&rel)?;
        if playing.sources.is_empty() {
            return Err(format!(
                "pas de rivière calculée en jeu dans la scène pour « {rel} » : créez-la avec river_create"
            ));
        }
        let strength = number(args, "strength", 2.0)?;
        let seconds = number(args, "minutes", 1.5)? * 60.0;
        let wear = number(args, "wear", 60.0)?;
        let mut peak = 0.0;
        let mut commands = Vec::new();
        for (id, source) in &playing.sources {
            let mut surge = LiquidSurge::new(source.rate / USUAL * strength);
            (surge.rise, surge.hold, surge.fall) = (seconds * 0.25, seconds * 0.75, seconds * 0.5);
            surge.wear = wear;
            peak += surge.peak;
            commands.push(Command::SetComponent {
                id: *id,
                name: "LiquidSurge".to_owned(),
                value: serde_json::to_value(surge).map_err(|e| e.to_string())?,
            });
        }
        self.execute(
            client,
            "river_flood",
            Command::Batch {
                label: format!("river_flood {rel}"),
                commands,
            },
        )?;
        let path = self.assets_root.join(&rel);
        let terrain = self.load_terrain(&rel, &path)?;
        let ticks = (seconds / self.engine.step().as_secs_f32()).ceil();
        let value = json!({
            "path": rel,
            "peak_cubic_meters_per_second": peak,
            "seconds_to_the_end_of_the_peak": seconds,
            "suggested_screenshots": views(&terrain),
            "next": format!("step {{\"ticks\": {ticks}}} mène à la fin du plus fort ; screenshot avant et après, puis river_check"),
        });
        let summary = format!("crue de {peak:.0} m³/s pendant {seconds:.0} s");
        Ok((vec![json_text(&value)], summary))
    }

    fn river_age(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.river_path(args)?;
        let path = self.assets_root.join(&rel);
        let mut terrain = self.load_terrain(&rel, &path)?;
        let years = number(args, "years", 1000.0)?;
        let playing = self.playing(&rel)?;
        let wear = playing
            .ground
            .and_then(|e| self.engine.world.get::<TerrainWear>(e).cloned());
        if let Some(wear) = &wear {
            terrain.keep_wear(wear);
        }
        let live = terrain.live.is_some();
        let start = std::time::Instant::now();
        let ledger = terrain.age(years).map_err(|e| e.to_string())?;
        let took = start.elapsed().as_secs_f32();
        if live {
            let width = terrain.rivers().map_or(0.0, |r| r.main().width());
            terrain
                .make_live(river_cell(width))
                .map_err(|e| e.to_string())?;
        }
        terrain.revision += 1;
        self.lay_river(client, "river_age", &rel, &mut terrain)?;
        let value = json!({
            "path": rel,
            "years": years,
            "seconds": took,
            "dug_cubic_meters": ledger.dug,
            "laid_cubic_meters": ledger.laid,
            "gone_offshore_cubic_meters": ledger.offshore,
            "lost_share": ledger.lost(),
            "river": measures(&terrain)?,
            "suggested_screenshots": views(&terrain),
        });
        let summary = format!(
            "{years:.0} ans passés en {took:.1} s : {:.0} m³ arrachés, {:.0} m³ déposés",
            ledger.dug, ledger.laid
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

    fn river_check(&mut self, args: &Map<String, Value>) -> Out {
        let rel = self.river_path(args)?;
        let path = self.assets_root.join(&rel);
        let terrain = self.load_terrain(&rel, &path)?;
        let mut value = json!({ "path": rel, "river": measures(&terrain)? });
        let playing = self.playing(&rel)?;
        let world = &self.engine.world;
        if let Some(field) = playing.flow.and_then(|e| world.get::<FlowField>(e)) {
            value["in_game"] = live_state(world, field, &terrain, playing.ground);
        }
        value["suggested_screenshots"] = views(&terrain);
        let calm = value["in_game"]["calm"].as_bool();
        let summary = match calm {
            Some(true) => "rivière mesurée ; en jeu, elle est calme et ne se calcule plus",
            Some(false) => "rivière mesurée ; en jeu, son eau bouge",
            None => "rivière mesurée ; pas encore d'eau en jeu (step pour la verser)",
        };
        Ok((vec![json_text(&value)], summary.to_owned()))
    }
}

/// Ce que l'eau fait en ce moment.
fn live_state(
    world: &se_ecs::world::World,
    field: &FlowField,
    terrain: &Terrain,
    ground: Option<Entity>,
) -> Value {
    let bed = (terrain.splines.iter()).find_map(|s| {
        let bed = s.bed.as_ref().filter(|b| b.role == Role::Main)?;
        Some((&s.points, bed.live_from? as usize))
    });
    let (mut wet, mut all, mut depth, mut speed) = (0_u32, 0_u32, 0.0_f32, 0.0_f32);
    if let Some((points, from)) = bed {
        for p in points.iter().skip(from) {
            all += 1;
            if let Some(s) = field.sample(glam::Vec3::new(p[0], 0.0, p[1]))
                && s.depth() > 0.05
            {
                wet += 1;
                depth += s.depth();
                speed = speed.max(s.velocity.length());
            }
        }
    }
    let silt = field.silt();
    let mut value = json!({
        "calm": field.is_steady(),
        "steps_per_tick": field.grid().substeps(),
        "bed_under_water": f64::from(wet) / f64::from(all.max(1)),
        "mean_depth_meters": depth / wet.max(1) as f32,
        "fastest_meters_per_second": speed,
        "cubic_meters": field.grid().volume(),
        "lost_water_cubic_meters": field.grid().drift(),
        "carried_by_water_cubic_meters": silt.afloat,
    });
    if let Some(wear) = ground.and_then(|e| world.get::<TerrainWear>(e)) {
        let gone = wear.balance() + silt.afloat + silt.settling + silt.gone;
        let (deepest, highest) = wear.extremes();
        value["ground"] = json!({
            "dug_cubic_meters": wear.dug(),
            "laid_cubic_meters": wear.balance() + wear.dug(),
            "deepest_cut_meters": deepest,
            "highest_bar_meters": highest,
            "lost_share": gone / wear.dug().max(1e-9),
        });
    }
    value
}
