//! Tournage d'un plan image par image, à pas fixe : une image par tick, 60 par seconde, donc aucune
//! image répétée quelle que soit la machine.
//!
//! `cargo run --release -p client --example tournage -- PLAN.json DOSSIER`. Le plan (voir
//! `tools/tournage/plans.py`) donne `root` (dossier d'assets, ou « tmp »), `scene`, `hz` et la liste
//! `ops` : outils MCP, avances et films. `FILM_SCALE=0.25`, `FILM_QUALITY=low`, `FILM_WARM=2` et
//! `FRAMES=6` font un essai rapide.
#![allow(clippy::print_stderr)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use client::capture::Capturer;
use glam::{Quat, Vec3};
use se_command::{CommandHistory, EntityId};
use se_core::Engine;
use se_ecs::Transform3d;
use se_ecs::prelude::Entity;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use se_vehicle::{VehicleControls, VehicleState};
use serde_json::{Value, json};

const FRAME: Duration = Duration::from_nanos(16_666_667);

struct Set {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    root: PathBuf,
    out: PathBuf,
    vars: HashMap<String, Value>,
    /// Promeneur qui avance vers un troupeau, et sa vitesse (m/s).
    walker: Option<(u64, f32)>,
}

fn v3(v: &Value) -> Vec3 {
    let f = |i: usize| v[i].as_f64().unwrap_or(0.0) as f32;
    Vec3::new(f(0), f(1), f(2))
}

fn env<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok()?.parse().ok()
}

fn size(asked: &Value) -> (u32, u32) {
    let scale: f64 = env("FILM_SCALE").unwrap_or(1.0);
    let side = |i: usize, or: f64| (asked[i].as_f64().unwrap_or(or) * scale) as u32;
    (side(0, 1080.0), side(1, 1920.0))
}

/// Œil et cible à la part `t` du plan ; `keys` : liste de `[t, œil, cible]`, passage sans à-coup.
fn keyed(keys: &Value, t: f32) -> (Vec3, Vec3) {
    let none = Vec::new();
    let keys = keys.as_array().unwrap_or(&none);
    let at = |i: usize| {
        let k = &keys[i];
        (k[0].as_f64().unwrap_or(0.0) as f32, v3(&k[1]), v3(&k[2]))
    };
    match keys.len() {
        0 => return (Vec3::new(0.0, 2.0, 8.0), Vec3::ZERO),
        1 => return (at(0).1, at(0).2),
        _ => {}
    }
    // Catmull-Rom : la vitesse de la caméra reste continue d'une clé à l'autre.
    let last = keys.len() - 1;
    let i = (0..last).rev().find(|&i| at(i).0 <= t).unwrap_or(0);
    let (a, b) = (at(i), at(i + 1));
    let u = ((t - a.0) / (b.0 - a.0).max(1e-6)).clamp(0.0, 1.0);
    let (before, after) = (at(i.saturating_sub(1)), at((i + 2).min(last)));
    let bend = |p: Vec3, a: Vec3, b: Vec3, n: Vec3| {
        let (m, k) = ((b - p) * 0.5, (n - a) * 0.5);
        let (u2, u3) = (u * u, u * u * u);
        a * (2.0 * u3 - 3.0 * u2 + 1.0)
            + m * (u3 - 2.0 * u2 + u)
            + b * (3.0 * u2 - 2.0 * u3)
            + k * (u3 - u2)
    };
    if last == 1 {
        return (a.1.lerp(b.1, u), a.2.lerp(b.2, u));
    }
    (
        bend(before.1, a.1, b.1, after.1),
        bend(before.2, a.2, b.2, after.2),
    )
}

impl Set {
    fn fill(&self, v: &Value) -> Value {
        match v {
            Value::String(s) if s.starts_with('$') => {
                self.vars.get(&s[1..]).cloned().unwrap_or(Value::Null)
            }
            Value::Array(a) => a.iter().map(|x| self.fill(x)).collect(),
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, x)| (k.clone(), self.fill(x)))
                    .collect::<serde_json::Map<_, _>>(),
            ),
            other => other.clone(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value> {
        let (request, reply) = McpRequest::new("film", tool, args);
        let capturer = &mut self.capturer;
        let mut capture = |e: &mut Engine, r: &ScreenshotRequest| capturer.capture(e, r);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let parts = reply
            .blocking_recv()?
            .map_err(|e| anyhow!("{tool} : {e}"))?;
        let found = parts.into_iter().find_map(|c| match c {
            ToolContent::Json(v) => Some(v),
            ToolContent::Text(t) => Some(serde_json::from_str(&t).unwrap_or(Value::String(t))),
            ToolContent::Png(_) => None,
        });
        let value = found.unwrap_or_default();
        Ok(value.get("result").cloned().unwrap_or(value))
    }

    fn entity(&mut self, id: &Value) -> Result<Entity> {
        let id = self.fill(id).as_u64().context("identifiant attendu")?;
        se_command::entity_by_id(&mut self.engine.world, EntityId(id)).map_err(|e| anyhow!("{e}"))
    }

    /// Place et lacet d'un objet.
    fn place(&mut self, id: &Value) -> Option<(Vec3, f32)> {
        let entity = self.entity(id).ok()?;
        let t = self.engine.world.get::<Transform3d>(entity)?;
        Some((t.position().as_vec3(), t.rotation.y.to_radians()))
    }

    /// Milieu des animaux du premier groupe créé.
    fn herd(&mut self) -> Option<Vec3> {
        let mut members = self
            .engine
            .world
            .query::<(&se_ecs::HerdMember, &Transform3d)>();
        let places: Vec<Vec3> = members
            .iter(&self.engine.world)
            .map(|(_, t)| t.translation)
            .collect();
        (!places.is_empty()).then(|| places.iter().sum::<Vec3>() / places.len() as f32)
    }

    fn shot(&mut self, (w, h): (u32, u32), view: Option<(Vec3, Vec3)>) -> Result<Vec<u8>> {
        let ask = ScreenshotRequest {
            width: w,
            height: h,
            center: None,
            view_height: None,
            eye: view.map(|v| v.0.to_array()),
            look_at: view.map(|v| v.1.to_array()),
        };
        self.capturer
            .capture(&mut self.engine, &ask)
            .map_err(anyhow::Error::msg)
    }

    fn step(&mut self, o: &Value) -> Result<()> {
        if let Some((id, speed)) = self.walker {
            let entity = self.entity(&json!(id))?;
            if let Some(mut t) = self.engine.world.get_mut::<Transform3d>(entity) {
                t.translation.z -= speed / 60.0;
            }
        }
        if let Some(keep) = o.get("keep") {
            // Tient la voie `x`, vers −Z, à la vitesse voulue.
            let (car, x) = (self.entity(&keep["id"])?, keep["x"].as_f64().unwrap_or(0.0));
            let (lane, want) = (x as f32, keep["kmh"].as_f64().unwrap_or(40.0) as f32);
            if let Some(s) = self.engine.world.get::<VehicleState>(car).cloned() {
                let left = ((s.position.x - lane) * 0.1).clamp(-0.2, 0.2) - s.yaw.sin();
                let kmh = s.speed * 3.6;
                let controls = VehicleControls {
                    throttle: if kmh < want { 1 } else { 0 },
                    steer: match left {
                        l if l.abs() < 0.03 => 0,
                        l if l > 0.0 => -1,
                        _ => 1,
                    },
                    ..VehicleControls::default()
                };
                self.engine.world.entity_mut(car).insert(controls);
            }
        }
        if o["slow"] == json!(true) {
            self.engine.advance(FRAME);
        } else {
            self.engine.run_ticks(o["per"].as_u64().unwrap_or(1));
        }
        Ok(())
    }

    fn op(&mut self, o: &Value) -> Result<()> {
        if let Some(tool) = o["tool"].as_str() {
            let start = Instant::now();
            let mut args = self.fill(&o["args"]);
            if let (Ok(q), "set_render_quality") = (std::env::var("FILM_QUALITY"), tool) {
                args = json!({ "quality": q });
            }
            match self.call(tool, args) {
                Ok(v) => {
                    let text: String = v.to_string().chars().take(260).collect();
                    eprintln!("{tool} ({:.1} s) : {text}", start.elapsed().as_secs_f32());
                    if let Some(name) = o["as"].as_str() {
                        let at = o["ptr"].as_str().unwrap_or("/id");
                        let found = v.pointer(at).cloned().unwrap_or_default();
                        self.vars.insert(name.to_owned(), found);
                    }
                }
                Err(e) => eprintln!("ERREUR {e:#}"),
            }
        } else if let Some(n) = o["step"].as_u64() {
            for _ in 0..n {
                self.step(&Value::Null)?;
            }
        } else if let Some(n) = o["slow"].as_u64() {
            for _ in 0..n {
                self.engine.advance(FRAME);
            }
        } else if let Some(n) = o["warm"].as_u64() {
            // Images perdues : le tailleur, l'exposition et la lumière indirecte s'installent.
            for _ in 0..n.min(env("FILM_WARM").unwrap_or(n)) {
                self.step(o)?;
                let view = self.view(o, 0.0);
                self.shot(size(&o["size"]), view)?;
                let cut = self.engine.world.get_resource::<se_ecs::ClothesReport>();
                if cut.is_some_and(|r| r.0.values().any(|s| s.state == "taille")) {
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        } else if let Some(wait) = o["until"].as_object() {
            let most = o["most"].as_u64().unwrap_or(600);
            let mut last = Value::Null;
            for i in 0..=most {
                let id = wait.get("id").cloned().unwrap_or_default();
                let done = if let Some(x) = wait.get("x").and_then(Value::as_f64) {
                    self.place(&id).is_none_or(|(p, _)| f64::from(p.x) > x)
                } else {
                    let id = self.fill(&id);
                    let does = self.call("gesture_state", json!({ "id": id }))?["does"].clone();
                    if does != last {
                        eprintln!("tick {i} : {does}");
                        last = does;
                    }
                    wait.get("does") == Some(&last)
                };
                if done || i == most {
                    eprintln!("attente finie après {i} ticks (atteint : {done})");
                    break;
                }
                self.step(&Value::Null)?;
            }
        } else if let Some(car) = o.get("drive_from") {
            let entity = self.entity(car)?;
            let yaw = (o["deg"].as_f64().unwrap_or(0.0) as f32).to_radians();
            let v = o["kmh"].as_f64().unwrap_or(0.0) as f32 / 3.6;
            if let Some(mut s) = self.engine.world.get_mut::<VehicleState>(entity) {
                s.yaw = yaw;
                if o["at"].is_array() {
                    s.position = v3(&o["at"]);
                    s.speed = v;
                    s.velocity = Vec3::new(-yaw.sin() * v, 0.0, -yaw.cos() * v);
                    s.car.wheel_speed = [v / 0.328; 4];
                    s.car.gear = 3;
                    s.car.rpm = 2000.0;
                }
            }
        } else if let Some(speed) = o["walker"].as_f64() {
            let at = self.herd().unwrap_or_default() * Vec3::new(1.0, 0.0, 1.0) + v3(&o["from"]);
            let body =
                json!({"Player": {"name": "Ana"}, "Transform3d": {"translation": at.to_array()}});
            let made = self.call("create_entity", json!({ "components": body }))?;
            self.walker = made["id"].as_u64().map(|id| (id, speed as f32));
        } else if let Some(name) = o["film"].as_str() {
            self.film(name, o)?;
        } else {
            eprintln!("ERREUR opération inconnue : {o}");
        }
        Ok(())
    }

    /// Œil et cible à la part `t` du plan, sans suivi.
    fn view(&self, o: &Value, t: f32) -> Option<(Vec3, Vec3)> {
        if o["eye"].is_array() {
            return Some((v3(&o["eye"]), v3(&o["look"])));
        }
        if o["cam"].is_array() {
            return Some(keyed(&o["cam"], t));
        }
        let view = self.fill(&o["view"]);
        let push = o["push"].as_f64().unwrap_or(0.0) as f32;
        view["eye"].is_array().then(|| {
            let (eye, look) = (v3(&view["eye"]), v3(&view["look_at"]));
            // `aside` : vise à droite, en part de la distance.
            let right = (look - eye).cross(Vec3::Y).normalize_or_zero() * (look - eye).length();
            let look = look + right * o["aside"].as_f64().unwrap_or(0.0) as f32;
            (eye.lerp(look, push * t), look)
        })
    }

    fn film(&mut self, name: &str, o: &Value) -> Result<()> {
        if let Ok(only) = std::env::var("PLANS")
            && !only.split(',').any(|p| p == name)
        {
            return Ok(());
        }
        let dir = self.out.join(name);
        std::fs::create_dir_all(&dir)?;
        let total = o["frames"].as_u64().unwrap_or(1);
        let every = (total / env("FRAMES").unwrap_or(total)).max(1);
        let start = Instant::now();
        let (mut done, mut soft, mut from) = (0, None::<Vec3>, None);
        let cine = match o["cine"].as_str() {
            Some(p) => {
                let text = std::fs::read_to_string(self.root.join(p))?;
                Some(se_cine::Cinematic::from_json(&text, p).map_err(|e| anyhow!("{e}"))?)
            }
            None => None,
        };
        for i in 0..total {
            let t = i as f32 / (total - 1).max(1) as f32;
            for key in [i.to_string(), "each".to_owned()] {
                for e in o["events"][key].as_array().cloned().unwrap_or_default() {
                    self.op(&e)?;
                }
            }
            // La capture montre le début du pas : la caméra vise la place d'avant.
            let followed = if o["herd"].is_object() {
                self.herd().map(|p| (p, 0.0, &o["herd"]))
            } else if let Some(ids) = o["group"]["ids"].as_array() {
                let all: Vec<Vec3> = ids.iter().filter_map(|i| Some(self.place(i)?.0)).collect();
                let middle = all.iter().sum::<Vec3>() / all.len().max(1) as f32;
                Some((middle, 0.0, &o["group"]))
            } else {
                let track = &o["track"];
                self.place(&track["id"]).map(|(p, yaw)| (p, yaw, track))
            };
            self.step(o)?;
            let mut view = self.view(o, t);
            if let Some(cine) = &cine {
                let (a, b) = (o["from"].as_f64(), o["to"].as_f64());
                let (a, b) = (a.unwrap_or(0.0), b.unwrap_or(cine.duration));
                let pose = cine.camera_at(a + (b - a) * f64::from(t));
                view = pose
                    .eye
                    .zip(pose.look_at)
                    .map(|(e, l)| (e.into(), l.into()));
            }
            if let Some((p, yaw, how)) = followed {
                let pull = how["smooth"].as_f64().unwrap_or(1.0) as f32;
                let center = soft.map_or(p, |s| s.lerp(p, pull));
                soft = Some(center);
                let first = *from.get_or_insert((p, yaw));
                let turn = |yaw: f32| {
                    let wanted = how["turn"] == json!(true);
                    Quat::from_rotation_y(if wanted { yaw } else { 0.0 })
                };
                let (a, b) = if how["eye"].is_array() {
                    (v3(&how["eye"]), v3(&how["look"]))
                } else {
                    keyed(&how["keys"], t)
                };
                // `edge` : caméra plantée au bord de la route.
                let eye = if how["edge"] == json!(true) {
                    first.0 + turn(first.1) * a
                } else {
                    center + turn(yaw) * a
                };
                let aim = if how["edge"] == json!(true) {
                    p
                } else {
                    center
                };
                view = Some((eye, aim + turn(yaw) * b));
            }
            if i % every != 0 {
                continue;
            }
            let png = self.shot(size(&o["size"]), view)?;
            std::fs::write(dir.join(format!("{done:04}.png")), png)?;
            done += 1;
        }
        let each = start.elapsed().as_secs_f32() / done.max(1) as f32;
        eprintln!("film {name} : {done} images, {each:.2} s par image");
        Ok(())
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (plan, out) = (
        args.get(1).context("plan attendu")?,
        args.get(2).context("dossier attendu")?,
    );
    let plan: Value = serde_json::from_str(&std::fs::read_to_string(plan)?)?;
    let base = std::env::current_dir()?;
    let out = base.join(out);
    std::fs::create_dir_all(&out)?;
    let empty = base.join("assets/scenes/empty.sescene");
    let root = match plan["root"].as_str() {
        Some("tmp") => {
            let d = std::env::temp_dir().join(format!("se-tournage-{}", std::process::id()));
            std::fs::create_dir_all(d.join("models"))?;
            let body = "models/corps_reference.glb";
            std::fs::copy(base.join("assets").join(body), d.join(body))?;
            d
        }
        Some(p) => base.join(p),
        None => base.join("assets"),
    };
    let scene = plan["scene"].as_str().map_or(empty, |p| root.join(p));
    // Sans les scripts du projet, le plan conduit seul la scène.
    let scripts = std::env::temp_dir().join("se-tournage-sans-scripts");
    std::fs::create_dir_all(&scripts)?;
    let scripts = (plan["sans_scripts"] == json!(true)).then_some(scripts);
    let hz = plan["hz"].as_f64().unwrap_or(60.0);
    let engine = client::app::film_engine(scene, root.clone(), scripts, None, hz)?;
    let mut set = Set {
        engine,
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        capturer: Capturer::new(root.clone(), TextureFilter::Linear),
        root,
        out,
        vars: HashMap::new(),
        walker: None,
    };
    for o in plan["ops"].as_array().context("ops : une liste")? {
        set.op(o)?;
    }
    Ok(())
}
