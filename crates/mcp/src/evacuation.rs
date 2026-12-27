//! Outils MCP de l'évacuation (phase 203) : un essai complet en un appel, et le plan en
//! couleurs. Construire, remplir et déclencher un à un : services `crowd_*` du gameplay.

use glam::Vec2;
use image::{Rgba, RgbaImage};
use se_command::Command;
use se_ecs::{SerializedComponents, Transform3d};
use se_nav::{
    ExitState, NavAlarm, NavExit, NavPress, PressLevel, PressMap, PressStance, PressState,
    press_walls,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text, safe_path};
use crate::play::opt_u64;
use crate::tools::object;
use crate::{Permission, ScreenshotRequest, ToolContent, ToolDef, ToolHints};

/// Durée d'un essai au plus (s).
const MAX_SECONDS: u64 = 900;
/// Temps de calcul au plus (s) : une IA attend sa réponse, et l'éditeur est figé pendant
/// l'essai.
const MAX_COMPUTE_S: u64 = 45;
/// Images gardées dans la vidéo : au-delà, une sur deux est retirée et le pas double.
const FRAMES: usize = 48;
/// Marge du plan (m).
const EDGE_M: f32 = 6.0;

/// Définitions des outils de ce module.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "crowd_evacuate",
            description: "« Remplis le stade puis déclenche l'alarme » en un appel : construit le lieu (`venue` : stadium ou room) s'il n'y a ni gens ni sorties, le remplit de `people` personnes (défaut 500), sonne l'alarme et fait avancer le jeu jusqu'à ce que tout le monde soit dehors. Aucune force à régler. Renvoie le temps de sortie, le débit de chaque sortie, les chutes, l'endroit le plus serré, le plan en couleurs des densités et une courte vidéo GIF. Dans l'éditeur, le lieu et les gens posés restent et la scène revient à l'instant d'avant l'alarme. Pour comparer : crowd_exit ferme ou bloque une sortie, puis rappeler avec `refill` : true. Repère de jeu, jamais une étude de sécurité d'un vrai bâtiment.",
            schema: object(
                json!({
                    "venue": { "type": "string", "enum": ["stadium", "room"], "description": "Lieu construit si la scène n'a pas de sortie (défaut stadium)" },
                    "people": { "type": "integer", "minimum": 1, "maximum": 5000 },
                    "guides": { "type": "integer", "minimum": 0 },
                    "hurry": { "type": "number", "minimum": 0, "maximum": 1, "description": "0 calme, 0,3 pressé (défaut), 1 panique" },
                    "refill": { "type": "boolean", "description": "Enlever les gens présents et remplir de nouveau (défaut faux)" },
                    "seconds": { "type": "integer", "minimum": 0, "maximum": MAX_SECONDS, "description": "Durée de jeu au plus (défaut 300) ; 0 : pose le lieu et les gens, sans essai" },
                    "view": { "type": "string", "enum": ["plan", "3d"], "description": "Vidéo : plan animé vu de dessus (défaut) ou scène en 3D" },
                    "path": { "type": "string", "description": "GIF sous les assets (défaut captures/evacuation.gif)" }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "crowd_plan",
            description: "Plan de la foule vu de dessus, en PNG : murs, sorties, personnes, et chaque mètre carré coloré selon le danger (jaune serré, orange dangereux, rouge la pression blesse). `now` : en ce moment ; sinon le pire depuis le début. Repère de jeu, jamais une étude de sécurité.",
            schema: object(
                json!({
                    "now": { "type": "boolean" },
                    "width": { "type": "integer", "minimum": 128, "maximum": 2048, "description": "Largeur en pixels (défaut 960)" }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Appelle un outil de ce module ; `None` : pas le sien.
pub fn call(
    ctx: &mut ToolContext<'_>,
    client: &str,
    tool: &str,
    args: &Map<String, Value>,
) -> Option<Out> {
    match tool {
        "crowd_evacuate" => Some(ctx.crowd_evacuate(client, args)),
        "crowd_plan" => Some(ctx.crowd_plan(args)),
        _ => None,
    }
}

/// Ce qu'on dessine : relevé une fois, pour ne pas garder le monde.
struct Plan {
    min: Vec2,
    scale: f32,
    image: RgbaImage,
}

impl Plan {
    fn at(&self, p: Vec2) -> Vec2 {
        (p - self.min) * self.scale
    }

    fn dot(&mut self, x: i32, y: i32, color: [u8; 3], alpha: f32) {
        if x < 0 || y < 0 || x as u32 >= self.image.width() || y as u32 >= self.image.height() {
            return;
        }
        let old = self.image.get_pixel_mut(x as u32, y as u32);
        for (o, c) in old.0.iter_mut().zip(color) {
            *o = (f32::from(*o) + (f32::from(c) - f32::from(*o)) * alpha) as u8;
        }
    }

    /// Quadrilatère convexe plein.
    fn quad(&mut self, corners: [Vec2; 4], color: [u8; 3], alpha: f32) {
        let c = corners.map(|p| self.at(p));
        let low = c.iter().copied().fold(Vec2::MAX, Vec2::min).floor();
        let high = c.iter().copied().fold(Vec2::MIN, Vec2::max).ceil();
        let size = Vec2::new(self.image.width() as f32, self.image.height() as f32);
        let (low, high) = (low.max(Vec2::ZERO), high.min(size));
        for y in low.y as i32..high.y as i32 {
            for x in low.x as i32..high.x as i32 {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let side = |k: usize| (c[(k + 1) % 4] - c[k]).perp_dot(p - c[k]);
                let sides = [side(0), side(1), side(2), side(3)];
                if sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0) {
                    self.dot(x, y, color, alpha);
                }
            }
        }
    }

    fn disc(&mut self, p: Vec2, radius: f32, color: [u8; 3]) {
        let c = self.at(p);
        let r = (radius * self.scale).max(1.2);
        for y in (c.y - r) as i32..=(c.y + r) as i32 {
            for x in (c.x - r) as i32..=(c.x + r) as i32 {
                let d = Vec2::new(x as f32 + 0.5, y as f32 + 0.5).distance(c);
                self.dot(x, y, color, (r - d + 0.5).clamp(0.0, 1.0));
            }
        }
    }
}

fn color_of(level: PressLevel) -> Option<([u8; 3], f32)> {
    match level {
        PressLevel::Free => None,
        PressLevel::Dense => Some(([250, 200, 60], 0.6)),
        PressLevel::Risky => Some(([240, 120, 30], 0.8)),
        PressLevel::Harmful => Some(([210, 30, 40], 0.9)),
    }
}

impl ToolContext<'_> {
    /// Zone du plan : les sorties et les gens.
    fn crowd_area(&mut self) -> Result<(Vec2, Vec2), String> {
        let world = &mut self.engine.world;
        let (mut min, mut max) = (Vec2::MAX, Vec2::MIN);
        let mut hold = |t: &Transform3d| {
            let p = Vec2::new(t.translation.x, t.translation.z);
            min = min.min(p);
            max = max.max(p);
        };
        let mut exits = world.query::<(&NavExit, &Transform3d)>();
        exits.iter(world).for_each(|(_, t)| hold(t));
        let mut people = world.query::<(&NavPress, &Transform3d)>();
        for (_, t) in people
            .iter(world)
            .filter(|(p, _)| p.state != PressState::Out)
        {
            hold(t);
        }
        if min.x > max.x {
            return Err(
                "ni sortie ni foule serrée dans la scène : crowd_venue construit un lieu, crowd_fill le remplit".to_owned(),
            );
        }
        Ok((min - EDGE_M, max + EDGE_M))
    }

    fn draw_plan(&mut self, (min, max): (Vec2, Vec2), width: u32, now: bool) -> RgbaImage {
        let scale = width as f32 / (max.x - min.x);
        let height = ((max.y - min.y) * scale).round().clamp(16.0, 4096.0) as u32;
        let mut plan = Plan {
            min,
            scale,
            image: RgbaImage::from_pixel(width, height, Rgba([238, 238, 234, 255])),
        };
        let world = &mut self.engine.world;
        let mut query = world.query::<(&NavPress, &Transform3d)>();
        let mut people: Vec<(Vec2, bool, bool)> = Vec::new();
        for (p, t) in query.iter(world) {
            let at = p.center(t.position());
            people.push((
                Vec2::new(at.x as f32, at.z as f32),
                p.stance != PressStance::Standing,
                p.guide,
            ));
        }
        let map = world.get_resource::<PressMap>();
        let mut top = 0.0_f32;
        if let Some(map) = map {
            for s in map.spots() {
                top = top.max(s.y);
                let level = if now { s.now() } else { s.worst() };
                if let Some((color, alpha)) = color_of(level) {
                    let a = Vec2::new(s.x as f32, s.z as f32);
                    let corners = [a, a + Vec2::X, a + Vec2::ONE, a + Vec2::Y];
                    plan.quad(corners, color, alpha);
                }
            }
        }
        // Gradins en clair, murs en sombre : ce qui dépasse encore du plus haut des gens.
        for (corners, round) in press_walls(world, 0.0) {
            if round <= 0.0 {
                plan.quad(corners, [150, 155, 165], 0.18);
            }
        }
        for (corners, round) in press_walls(world, top) {
            if round > 0.0 {
                plan.disc(corners[0], round, [60, 62, 70]);
            } else {
                plan.quad(corners, [60, 62, 70], 1.0);
            }
        }
        let mut exits = world.query::<(&NavExit, &Transform3d)>();
        for (e, t) in exits.iter(world) {
            let (s, c) = t.rotation.y.to_radians().sin_cos();
            let along = Vec2::new(c, -s) * e.width * 0.5;
            let deep = along.perp().normalize_or(Vec2::Y) * 0.35;
            let at = Vec2::new(t.translation.x, t.translation.z);
            let color = match e.state {
                ExitState::Open => [30, 160, 80],
                ExitState::Closed => [120, 120, 120],
                ExitState::Blocked => [190, 30, 40],
            };
            plan.quad(
                [
                    at - along - deep,
                    at + along - deep,
                    at + along + deep,
                    at - along + deep,
                ],
                color,
                1.0,
            );
        }
        for (at, down, guide) in people {
            let color = if down {
                [200, 20, 60]
            } else if guide {
                [240, 110, 10]
            } else {
                [40, 80, 150]
            };
            plan.disc(at, if down { 0.45 } else { 0.24 }, color);
        }
        plan.image
    }

    fn crowd_plan(&mut self, args: &Map<String, Value>) -> Out {
        let width = opt_u64(args, "width", 960, 2048)?.max(128) as u32;
        let now = args.get("now").and_then(Value::as_bool) == Some(true);
        let area = self.crowd_area()?;
        let image = self.draw_plan(area, width, now);
        let s = format!(
            "plan de {:.0} × {:.0} m, {} : jaune serré, orange dangereux, rouge la pression blesse",
            area.1.x - area.0.x,
            area.1.y - area.0.y,
            if now { "en ce moment" } else { "au pire" }
        );
        Ok((
            vec![ToolContent::Png(png(&image)?), ToolContent::Text(s.clone())],
            s,
        ))
    }

    fn service(&mut self, client: &str, tool: &str, args: Value) -> Result<Value, String> {
        let args = args.as_object().cloned().unwrap_or_default();
        let (content, _) = self
            .call_gameplay(client, tool, &args)
            .ok_or_else(|| format!("outil « {tool} » absent de ce moteur"))??;
        let value = content.into_iter().find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str::<Value>(&t).ok(),
            ToolContent::Json(v) => Some(v),
            ToolContent::Png(_) => None,
        });
        Ok(value.map_or(Value::Null, |v| v["result"].clone()))
    }

    /// Construit et remplit ce qui manque.
    fn set_stage(
        &mut self,
        client: &str,
        args: &Map<String, Value>,
        real: bool,
    ) -> Result<(), String> {
        let world = &mut self.engine.world;
        let empty = world.query::<&NavExit>().iter(world).next().is_none();
        if empty {
            let kind = args.get("venue").and_then(Value::as_str);
            self.service(
                client,
                "crowd_venue",
                json!({ "kind": kind.unwrap_or("stadium") }),
            )?;
        }
        if empty || real {
            self.light_stage(client)?;
        }
        let world = &mut self.engine.world;
        let mut people = world.query::<(&se_command::EntityId, &NavPress)>();
        let mut here: Vec<se_command::EntityId> = people.iter(world).map(|(id, _)| *id).collect();
        here.sort_unstable();
        if args.get("refill").and_then(Value::as_bool) == Some(true) && !here.is_empty() {
            let commands = here
                .drain(..)
                .map(|id| Command::DeleteEntity { id })
                .collect();
            let label = "nouvel essai : les gens sont enlevés".to_owned();
            self.execute(client, "crowd_evacuate", Command::Batch { label, commands })?;
        }
        if here.is_empty() {
            let mut fill = Map::new();
            fill.insert("count".into(), json!(opt_u64(args, "people", 500, 5000)?));
            if let Some(g) = args.get("guides") {
                fill.insert("guides".into(), g.clone());
            }
            self.service(client, "crowd_fill", Value::Object(fill))?;
        }
        Ok(())
    }

    /// Une caméra et un soleil, si la scène n'en a pas.
    fn light_stage(&mut self, client: &str) -> Result<(), String> {
        let (min, max) = self.crowd_area()?;
        let world = &mut self.engine.world;
        let camera = world
            .query::<&se_ecs::Camera3d>()
            .iter(world)
            .next()
            .is_some();
        let sun = world
            .query::<&se_ecs::DirectionalLight>()
            .iter(world)
            .next()
            .is_some();
        let mut commands = Vec::new();
        let mut create = |components: Value| {
            let components: SerializedComponents = match components {
                Value::Object(map) => map.into_iter().collect(),
                _ => SerializedComponents::new(),
            };
            commands.push(Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            });
        };
        if !camera {
            let (eye, look) = overview(min, max);
            create(json!({
                "Name": "caméra du lieu",
                "Transform3d": { "translation": eye },
                "Camera3d": { "fov": 50.0, "far": 600.0, "target": look }
            }));
        }
        if !sun {
            create(json!({
                "Name": "soleil",
                "DirectionalLight": { "direction": [-0.4, -1.0, -0.3], "intensity": 2.0 }
            }));
        }
        if !commands.is_empty() {
            let label = "caméra et soleil".to_owned();
            self.execute(client, "crowd_evacuate", Command::Batch { label, commands })?;
        }
        Ok(())
    }

    fn crowd_evacuate(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let place_only = args.get("seconds").and_then(Value::as_u64) == Some(0);
        let seconds = if place_only {
            0
        } else {
            opt_u64(args, "seconds", 300, MAX_SECONDS)?
        };
        // Refusé avant de construire quoi que ce soit.
        if let Some(h) = args.get("hurry").filter(|h| !h.is_null())
            && !h.as_f64().is_some_and(|h| (0.0..=1.0).contains(&h))
        {
            return Err(format!(
                "« hurry » doit être un nombre entre 0 (calme) et 1 (panique), reçu {h}"
            ));
        }
        let rel = args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("captures/evacuation.gif");
        let path = safe_path(self.assets_root, rel, "gif")?;
        let real = args.get("view").and_then(Value::as_str) == Some("3d");
        if real && self.screenshot.is_none() {
            return Err(
                "vidéo en 3D indisponible : ce moteur tourne sans rendu (pas de GPU) ; view: \"plan\" marche partout".to_owned(),
            );
        }
        self.run.paused = true;
        self.set_stage(client, args, real)?;
        if place_only {
            let s = "lieu et gens en place, alarme non déclenchée".to_owned();
            return Ok((vec![ToolContent::Text(s.clone())], s));
        }
        let area = self.crowd_area()?;
        if let Some(map) = &mut self.engine.world.get_resource_mut::<PressMap>() {
            map.clear();
        }
        let mut alarm = Map::new();
        if let Some(h) = args.get("hurry") {
            alarm.insert("hurry".into(), h.clone());
        }
        // Une seconde avant l'alarme : les distances jusqu'aux sorties se calculent.
        self.engine.run_ticks(20);
        self.service(client, "crowd_alarm", Value::Object(alarm))?;
        let mut film: Vec<RgbaImage> = Vec::new();
        let (mut every, mut ticks) = (10u64, 0u64);
        let mut started = std::time::Instant::now();
        let mut cut = false;
        while ticks <= seconds * 20 {
            if started.elapsed().as_secs() >= MAX_COMPUTE_S {
                cut = true;
                film.push(self.crowd_frame(area, real)?);
                break;
            }
            if ticks.is_multiple_of(every) {
                if film.len() == FRAMES {
                    let mut k = 0;
                    film.retain(|_| {
                        k += 1;
                        k % 2 == 1
                    });
                    every *= 2;
                }
                if ticks.is_multiple_of(every) {
                    film.push(self.crowd_frame(area, real)?);
                    if ticks == 0 {
                        // La première image en 3D attend la carte graphique, qui prépare ses
                        // programmes : jusqu'à une minute la première fois sur un ordinateur.
                        started = std::time::Instant::now();
                    }
                }
            }
            self.engine.run_ticks(1);
            ticks += 1;
            let world = &mut self.engine.world;
            let done = world
                .query::<&NavAlarm>()
                .iter(world)
                .any(|a| a.times[2] > 0.0);
            if done {
                film.push(self.crowd_frame(area, real)?);
                break;
            }
        }
        let gif = animate(&film)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("dossier impossible : {e}"))?;
        }
        std::fs::write(&path, &gif).map_err(|e| format!("« {rel} » impossible à écrire : {e}"))?;
        let mut report = self.service(client, "crowd_evacuation", json!({}))?;
        let speed = every as f32 * 0.05 / (FRAME_MS as f32 / 1000.0);
        report["video"] = json!({ "gif": rel, "frames": film.len(), "speed": speed.round() });
        report["cut_short"] = json!(cut);
        let number = |k: &str| report[k].as_f64().unwrap_or(0.0);
        let s = if report["total_s"].is_null() {
            format!(
                "{} personnes sur {} sorties en {:.0} s ; il en reste {}. Vidéo : {rel}",
                number("out"),
                number("people"),
                number("elapsed_s"),
                number("inside")
            )
        } else {
            format!(
                "{} personnes dehors en {:.0} s (la moitié en {:.0} s) ; {} chute(s), {} blessé(s). Vidéo : {rel}",
                number("out"),
                number("total_s"),
                number("half_s"),
                number("falls"),
                number("hurt")
            )
        };
        let s = if cut {
            format!(
                "{s}. Essai arrêté après {MAX_COMPUTE_S} s de calcul : mettre moins de monde, ou `view` : plan"
            )
        } else {
            s
        };
        let plan = self.draw_plan(area, 960, false);
        Ok((
            vec![
                ToolContent::Png(png(&plan)?),
                ToolContent::Text(s.clone()),
                json_text(&report),
            ],
            s,
        ))
    }

    fn crowd_frame(&mut self, area: (Vec2, Vec2), real: bool) -> Result<RgbaImage, String> {
        if !real {
            return Ok(self.draw_plan(area, 480, true));
        }
        let (eye, look) = overview(area.0, area.1);
        let png = self.capture(&ScreenshotRequest {
            width: 640,
            height: 360,
            center: None,
            view_height: None,
            eye: Some(eye),
            look_at: Some(look),
        })?;
        image::load_from_memory(&png)
            .map(|i| i.to_rgba8())
            .map_err(|e| format!("image capturée illisible : {e}"))
    }
}

/// Vue d'ensemble d'un lieu : œil et point regardé.
fn overview(min: Vec2, max: Vec2) -> ([f32; 3], [f32; 3]) {
    let (c, size) = ((min + max) * 0.5, (max - min).max_element());
    (
        [c.x + size * 0.35, size * 0.62, c.y + size * 0.72],
        [c.x, 0.0, c.y],
    )
}

/// Durée d'une image de la vidéo (ms).
const FRAME_MS: u32 = 120;

fn animate(film: &[RgbaImage]) -> Result<Vec<u8>, String> {
    let bad = |e: image::ImageError| format!("GIF : {e}");
    let mut gif = Vec::new();
    let mut encoder = image::codecs::gif::GifEncoder::new_with_speed(&mut gif, 10);
    encoder
        .set_repeat(image::codecs::gif::Repeat::Infinite)
        .map_err(bad)?;
    let delay = image::Delay::from_numer_denom_ms(FRAME_MS, 1);
    for img in film {
        encoder
            .encode_frame(image::Frame::from_parts(img.clone(), 0, 0, delay))
            .map_err(bad)?;
    }
    drop(encoder);
    Ok(gif)
}

fn png(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| format!("plan PNG : {e}"))?;
    Ok(out)
}
