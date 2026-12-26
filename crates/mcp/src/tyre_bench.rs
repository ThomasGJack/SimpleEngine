//! Banc de pneu par MCP (phase 207) : « fais chauffer ce pneu puis donne sa courbe ».

use se_ecs::EntityId;
use se_vehicle::real::tyre_bench::{
    Drive, ROUTES, Setting, Sweep, TyreCurve, heat_up, reference_test, wear_of,
};
use se_vehicle::real::{RealCarParams, rubber::Warmth};
use se_vehicle::{Surface, Vehicle};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::vehicle::{arg_between, rounded, to_value};
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &["tyre_bench"];

/// Largeur, hauteur et marge du graphique (pixels).
const GRAPH: (u32, u32) = (720, 420);
const MARGIN: f32 = 20.0;

pub(crate) fn defs() -> Vec<ToolDef> {
    let mut tests: Vec<_> = Sweep::ALL.map(|(name, _)| name).to_vec();
    tests.extend(["heat", "road"]);
    vec![ToolDef {
        name: "tyre_bench",
        description: "Essaie un pneu mesuré seul sur un banc, sans rien changer à la scène, et rend le tableau et la courbe en image (orange : moteur, gris : mesure publiée quand il y en a une). `test` : angle (effort selon la dérive, par défaut), slip (selon le glissement), load (raideur selon la charge), camber, speed, water, temperature, pressure (vitesse où il flotte), heat (températures dans le temps), road (usure sur route, en mg/km et en mm pour 10 000 km, face aux mesures de six routes d'Espagne et de Chine). `heat_seconds` : fait d'abord chauffer le pneu ainsi réglé, puis donne sa courbe. Tout est facultatif. Pneu de la voiture `id`, sinon du modèle `preset` (berline). Conditions imposées : `load` (N ; sinon la voiture au repos), `slip_angle` et `camber` (degrés), `slip_percent` (100 : roue bloquée), `speed_kmh` (60), `surface`, `water_mm`, `pressure` (bar, à froid), `wear` (0 à 1), `outside_c` (20). Pour monter ces pneus sur une voiture : vehicle_tyre avec `measured: true`.",
        schema: object(
            json!({
                "test": { "type": "string", "enum": tests },
                "id": { "type": "integer", "minimum": 1 },
                "preset": { "type": "string" },
                "heat_seconds": { "type": "number", "minimum": 0, "maximum": 3600 },
                "load": { "type": "number", "minimum": 100, "maximum": 60000 },
                "slip_angle": { "type": "number", "minimum": -30, "maximum": 30 },
                "camber": { "type": "number", "minimum": -20, "maximum": 20 },
                "slip_percent": { "type": "number", "minimum": -100, "maximum": 100 },
                "speed_kmh": { "type": "number", "minimum": 5, "maximum": 300 },
                "surface": { "type": "string" },
                "water_mm": { "type": "number", "minimum": 0, "maximum": 50 },
                "pressure": { "type": "number", "minimum": 0.5, "maximum": 12 },
                "wear": { "type": "number", "minimum": 0, "maximum": 1 },
                "outside_c": { "type": "number", "minimum": -40, "maximum": 60 }
            }),
            &[],
        ),
        permission: Permission::Read,
        hints: ToolHints::READ,
    }]
}

/// Une ligne sur deux de la courbe suffit au tableau.
fn table(points: &[[f32; 2]]) -> Vec<&[f32; 2]> {
    points.iter().step_by(2).collect()
}

/// Courbes en PNG, sur un quadrillage de dix cases, et leurs bornes : `[xmin, xmax, ymin, ymax]`.
fn graph(lines: &[(&[[f32; 2]], [u8; 3])]) -> Result<(Vec<u8>, [f32; 4]), String> {
    let mut b = [f32::MAX, f32::MIN, 0.0, f32::MIN];
    for [x, y] in lines.iter().flat_map(|l| l.0) {
        b = [b[0].min(*x), b[1].max(*x), b[2].min(*y), b[3].max(*y)];
    }
    let (wide, high) = ((b[1] - b[0]).max(1e-6), (b[3] - b[2]).max(1e-6));
    let (w, h) = (GRAPH.0 as f32 - 2.0 * MARGIN, GRAPH.1 as f32 - 2.0 * MARGIN);
    let mut image = image::RgbaImage::from_pixel(GRAPH.0, GRAPH.1, image::Rgba([20, 20, 24, 255]));
    let mut dot = |x: f32, y: f32, [r, g, b]: [u8; 3], size: u32| {
        for (i, j) in (0..size).flat_map(|i| (0..size).map(move |j| (i, j))) {
            let at = (x.max(0.0) as u32 + i, y.max(0.0) as u32 + j);
            if at.0 < GRAPH.0 && at.1 < GRAPH.1 {
                image.put_pixel(at.0, at.1, image::Rgba([r, g, b, 255]));
            }
        }
    };
    for k in 0..=10 {
        let part = k as f32 / 10.0;
        (0..=w as u32).for_each(|x| dot(MARGIN + x as f32, MARGIN + part * h, [48, 48, 54], 1));
        (0..=h as u32).for_each(|y| dot(MARGIN + part * w, MARGIN + y as f32, [48, 48, 54], 1));
    }
    let place = |p: &[f32; 2]| {
        let x = MARGIN + (p[0] - b[0]) / wide * w;
        (x, MARGIN + (1.0 - (p[1] - b[2]) / high) * h)
    };
    for (points, color) in lines {
        for pair in points.windows(2) {
            let (from, to) = (place(&pair[0]), place(&pair[1]));
            let steps = (to.0 - from.0)
                .abs()
                .max((to.1 - from.1).abs())
                .ceil()
                .max(1.0);
            for k in 0..=steps as u32 {
                let t = k as f32 / steps;
                let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
                dot(x, y, *color, 3);
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("graphique impossible à écrire : {e}"))?;
    Ok((out.into_inner(), b))
}

const ENGINE: [u8; 3] = [240, 140, 50];
const EXPECTED: [u8; 3] = [150, 150, 160];

/// Usure sur route de cette voiture, et les campagnes publiées en face.
fn road(name: &str, p: &RealCarParams) -> Out {
    let own = |drive: &Drive| {
        let w = wear_of(p, drive);
        json!({
            "mg_km": w.mg_km, "front_share": w.front, "front_mm_10000_km": w.depth_mm[0],
            "rear_mm_10000_km": w.depth_mm[1], "front_bands_mm": w.bands_mm,
            "skin_c": w.warmth.skin, "core_c": w.warmth.core,
        })
    };
    let campaign = se_vehicle::real::tyre_bench::campaign_car();
    let routes: Vec<_> = ROUTES
        .iter()
        .map(|r| {
            json!({
                "route": r.name, "speed_kmh": r.drive.kmh, "outside_c": r.drive.outside,
                "campaign_car": { "measured_mg_km": r.measured, "engine_mg_km": wear_of(&campaign, &r.drive).mg_km },
                "this_car": own(&r.drive),
            })
        })
        .collect();
    let usual = reference_test().1;
    let w = wear_of(p, &usual);
    let summary = format!(
        "{name} : {:.0} mg/km en conduite ordinaire, {:.2} mm perdus à l'avant et {:.2} à l'arrière en 10 000 km",
        w.mg_km, w.depth_mm[0], w.depth_mm[1]
    );
    let value = json!({
        "car": name, "ordinary_drive": own(&usual), "routes": routes,
        "bands": ["côté caisse", "centre", "côté extérieur"],
        "source": "Lubricants 2024, 12, 338 et Vehicles 2025, 7, 91",
    });
    Ok((vec![json_text(&rounded(value))], summary))
}

impl ToolContext<'_> {
    /// Voiture dont on essaie le pneu.
    fn bench_car(&mut self, args: &Map<String, Value>) -> Result<(String, RealCarParams), String> {
        if let Some(id) = args.get("id").and_then(Value::as_u64) {
            let entity = se_command::entity_by_id(&mut self.engine.world, EntityId(id))
                .map_err(|e| e.to_string())?;
            let vehicle = self.engine.world.get::<Vehicle>(entity);
            let car = vehicle.and_then(|v| v.params.real_car()).ok_or_else(|| {
                format!("l'entité {id} n'est pas une voiture réaliste : sans `id`, le banc prend une berline")
            })?;
            return Ok((format!("véhicule {id}"), *car));
        }
        let name = args.get("preset").and_then(Value::as_str);
        let name = name.unwrap_or("berline");
        Ok((name.to_owned(), RealCarParams::preset(name)?))
    }

    pub(crate) fn tyre_bench(&mut self, args: &Map<String, Value>) -> Out {
        let (name, mut p) = self.bench_car(args)?;
        p.tyre_measured = 1.0;
        let test = args.get("test").and_then(Value::as_str).unwrap_or("angle");
        if test == "road" {
            return road(&name, &p);
        }
        let sweep = match test {
            "heat" => None,
            other => Some(Sweep::parse(other).map_err(|e| format!("{e}, heat, road"))?),
        };
        let usual = Setting::of(&p);
        let slip = arg_between(args, "slip_percent", 0.0, -100.0..=100.0)? / -100.0;
        // Un pneu qui doit chauffer dérive, sauf si on lui a donné autre chose à faire.
        let seconds = arg_between(args, "heat_seconds", 0.0, 0.0..=3600.0)?;
        let drifts = matches!(test, "heat" | "camber") || seconds > 0.0;
        let angle = if drifts && slip == 0.0 { 8.0 } else { 0.0 };
        let outside = arg_between(args, "outside_c", usual.outside, -40.0..=60.0)?;
        let mut at = Setting {
            load: arg_between(args, "load", usual.load, 100.0..=60_000.0)?,
            slip_angle: arg_between(args, "slip_angle", angle, -30.0..=30.0)?,
            camber: arg_between(args, "camber", 0.0, -20.0..=20.0)?,
            slip,
            kmh: arg_between(args, "speed_kmh", usual.kmh, 5.0..=300.0)?,
            surface: match args.get("surface").and_then(Value::as_str) {
                Some(name) => Surface::parse(name)?,
                None => Surface::Asphalt,
            },
            water: arg_between(args, "water_mm", 0.0, 0.0..=50.0)?,
            pressure: arg_between(args, "pressure", usual.pressure, 0.5..=12.0)?,
            warmth: Warmth::even(outside),
            outside,
            wear: arg_between(args, "wear", 0.0, 0.0..=1.0)?,
            flat: 0.0,
        };
        let seconds = if sweep.is_none() && seconds == 0.0 {
            60.0
        } else {
            seconds
        };
        let run = if seconds > 0.0 {
            heat_up(&p, &at, seconds, (seconds / 20.0).max(0.05))
        } else {
            Vec::new()
        };
        if let Some(last) = run.last() {
            at.warmth = last.warmth;
        }
        let w = at.warmth;
        let heated = if run.is_empty() {
            String::new()
        } else {
            format!(
                " après {seconds:.0} s : surface {:.0} °C, cœur {:.0} °C",
                w.skin, w.core
            )
        };
        let mut value = json!({
            "car": name, "test": test, "setting": to_value(&at)?, "heating": to_value(&run)?,
        });
        let Some(sweep) = sweep else {
            let line = |read: fn(&Warmth) -> f32| -> Vec<[f32; 2]> {
                run.iter().map(|h| [h.seconds, read(&h.warmth)]).collect()
            };
            let (skin, core, air) = (line(|w| w.skin), line(|w| w.core), line(|w| w.air));
            let (png, bounds) = graph(&[
                (&air, [90, 160, 230]),
                (&core, [220, 80, 80]),
                (&skin, ENGINE),
            ])?;
            value["image"] = json!({
                "x": "temps (s)", "y": "température (°C)", "bounds": bounds,
                "orange": "surface", "red": "cœur", "blue": "air enfermé",
            });
            let summary = format!("pneu de {name}{heated}");
            return Ok((
                vec![json_text(&rounded(value)), ToolContent::Png(png)],
                summary,
            ));
        };
        let TyreCurve {
            x,
            y,
            points,
            expected,
            source,
        } = sweep.run(&p, &at);
        let (png, bounds) = graph(&[(&expected, EXPECTED), (&points, ENGINE)])?;
        let top = points
            .iter()
            .fold([0.0, f32::MIN], |a, b| if b[1] > a[1] { *b } else { a });
        value["curve"] = json!({
            "x": x, "y": y, "engine": table(&points), "reference": table(&expected),
            "source": source,
        });
        value["image"] = json!({ "bounds": bounds, "orange": "moteur", "grey": "mesure publiée" });
        let summary = format!(
            "pneu de {name}{heated} ; {y} au plus {:.2} à {:.1} ({x})",
            top[1], top[0]
        );
        Ok((
            vec![json_text(&rounded(value)), ToolContent::Png(png)],
            summary,
        ))
    }
}
