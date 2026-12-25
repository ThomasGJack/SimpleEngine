//! Phase 194 : « fais pleuvoir » en un seul outil, et l'essai de pluie mesuré.

use glam::DVec2;
use se_ecs::world::World;
use se_ecs::{Camera3d, EntityId, LivingSky, Transform3d};
use se_sky::{Plan, Wanted, summon};
use se_vehicle::real::RealCarParams;
use se_vehicle::{RainMoment, RainTrial, Vehicle, rain_trial};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::environment::number;
use crate::tools::object;
use crate::vehicle::arg_between;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module (groupe « ciel vivant » du catalogue).
pub(crate) const TOOLS: &[&str] = &["make_it_rain", "rain_trial"];

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "make_it_rain",
            description: "Fait pleuvoir, sans rien d'autre à régler : le tonnerre au loin, le vent qui se lève, la pluie, les flaques, les vitres mouillées, puis le ciel qui se dégage et la route qui sèche. `thunder: false` pour une averse sans orage. Facultatifs : `mm_h` (pluie moyenne : 2 petite pluie, 10 bonne pluie, 25 par défaut, 50 déluge), `minutes` (durée de la pluie, 5 par défaut), `wait` (secondes avant la première goutte, 90 par défaut), `x` et `z` (lieu ; sinon la caméra ou la première voiture). Renvoie le déroulé prévu en secondes : premier tonnerre, vent, début et fin de la pluie, route sèche, eau tombée. L'orage frappe pour de vrai (feu, blessures) comme avec add_weather. Pour voir le séchage plus vite, set_sky avec `speed` (20 : une heure en trois minutes). Annulable.",
            schema: object(
                json!({
                    "thunder": { "type": "boolean" },
                    "mm_h": { "type": "number", "minimum": 0.5, "maximum": 150 },
                    "minutes": { "type": "number", "minimum": 0.5, "maximum": 120 },
                    "wait": { "type": "number", "minimum": 0, "maximum": 900 },
                    "x": { "type": "number" }, "z": { "type": "number" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "rain_trial",
            description: "Essai de pluie mesuré, sans rien changer à la scène : arrose le décor autour de `x`, `z` (sinon la caméra ou la première voiture) à `mm_h` (10 par défaut) pendant `minutes` (10), puis le laisse sécher `dry_minutes` (60). Renvoie le tableau dans le temps : film d'eau et flaque (mm), part du sol inondée, adhérence des pneus et distance d'arrêt à `speed_kmh` (90), vitesse où ils flottent ; puis le bilan de l'eau (tombée, ruisselée, bue, évaporée, restante, en litres) et le temps de séchage. Pneus : ceux de la voiture `id`, sinon une berline. Pour le voir : make_it_rain avec les mêmes `mm_h` et `minutes`, puis record_video.",
            schema: object(
                json!({
                    "x": { "type": "number" }, "z": { "type": "number" },
                    "mm_h": { "type": "number", "minimum": 0.1, "maximum": 200 },
                    "minutes": { "type": "number", "minimum": 0.5, "maximum": 240 },
                    "dry_minutes": { "type": "number", "minimum": 0, "maximum": 480 },
                    "speed_kmh": { "type": "number", "minimum": 20, "maximum": 250 },
                    "id": { "type": "integer", "minimum": 1 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Lieu demandé, sinon la caméra de la scène, sinon la première voiture, sinon le centre.
fn place(world: &mut World, args: &Map<String, Value>) -> Result<DVec2, String> {
    match (number(args, "x")?, number(args, "z")?) {
        (Some(x), Some(z)) => return Ok(DVec2::new(x.into(), z.into())),
        (None, None) => {}
        _ => return Err("donner `x` et `z` ensemble (m), ou aucun des deux".into()),
    }
    let flat = |t: &Transform3d| {
        let p = t.position();
        DVec2::new(p.x, p.z)
    };
    let mut cameras = world.query::<(&Camera3d, &Transform3d)>();
    if let Some((_, t)) = cameras.iter(world).next() {
        return Ok(flat(t));
    }
    let mut cars = world.query::<(&EntityId, &Vehicle, &Transform3d)>();
    let first = cars.iter(world).min_by_key(|c| c.0.0);
    Ok(first.map_or(DVec2::ZERO, |c| flat(c.2)))
}

fn plan_json(plan: &Plan) -> Value {
    json!({
        "first_thunder": plan.first_thunder,
        "wind_rises": plan.gust,
        "wind_m_s": plan.wind,
        "rain_starts": plan.rain_starts,
        "rain_ends": plan.rain_ends,
        "road_dry": plan.dry,
        "total_mm": plan.total,
        "strikes": plan.strikes,
    })
}

fn row(m: &RainMoment) -> Value {
    json!({
        "minute": m.minute, "rain_mm_h": m.rain, "film_mm": m.film, "puddle_mm": m.depth,
        "flooded": m.flooded, "grip": m.grip, "stop_m": m.stop, "floats_kmh": m.floats,
    })
}

impl ToolContext<'_> {
    fn make_it_rain(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let thunder = args.get("thunder").and_then(Value::as_bool).unwrap_or(true);
        let wanted = Wanted {
            at: place(&mut self.engine.world, args)?,
            thunder,
            rain: arg_between(args, "mm_h", 25.0, 0.5..=150.0)?,
            seconds: 60.0 * arg_between(args, "minutes", 5.0, 0.5..=120.0)?,
            wait: arg_between(args, "wait", 90.0, 0.0..=900.0)?,
        };
        let found = self.sky();
        let env = found.as_ref().map(|(_, env, _)| *env).unwrap_or_default();
        let mut sky = found.and_then(|(_, _, sky)| sky).unwrap_or_default();
        let plan = summon(&mut sky, &env, &wanted);
        self.write_sky(client, "make_it_rain", &sky)?;
        let mut value = plan_json(&plan);
        value["place"] = json!([wanted.at.x, wanted.at.y]);
        let snow = if sky.temperature < 1.0 {
            " (il gèle : ce sera de la neige, set_sky `temperature` pour réchauffer)"
        } else {
            ""
        };
        let summary = format!(
            "{} en ({:.0}, {:.0}) : pluie dans {:.0} s, pendant {:.0} min, {:.1} mm{}{snow}",
            if thunder { "orage" } else { "averse" },
            wanted.at.x,
            wanted.at.y,
            plan.rain_starts,
            (plan.rain_ends - plan.rain_starts) / 60.0,
            plan.total,
            plan.dry
                .map(|t| format!(", route sèche {:.0} min après", (t - plan.rain_ends) / 60.0))
                .unwrap_or_default(),
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn rain_trial(&mut self, args: &Map<String, Value>) -> Out {
        let car = match args.get("id").and_then(Value::as_u64) {
            None => RealCarParams::default(),
            Some(id) => {
                let entity = se_command::entity_by_id(&mut self.engine.world, EntityId(id))
                    .map_err(|e| e.to_string())?;
                let vehicle = self.engine.world.get::<Vehicle>(entity);
                *vehicle.and_then(|v| v.params.real_car()).ok_or_else(|| {
                    format!("l'entité {id} n'est pas une voiture réaliste : sans `id`, l'essai prend une berline")
                })?
            }
        };
        let (env, sky) = self.sky().map_or_else(Default::default, |(_, env, sky)| {
            (env, sky.unwrap_or_else(LivingSky::default))
        });
        let trial = RainTrial {
            at: place(&mut self.engine.world, args)?,
            rain: arg_between(args, "mm_h", 10.0, 0.1..=200.0)?,
            minutes: arg_between(args, "minutes", 10.0, 0.5..=240.0)?,
            dry_minutes: arg_between(args, "dry_minutes", 60.0, 0.0..=480.0)?,
            kmh: arg_between(args, "speed_kmh", 90.0, 20.0..=250.0)?,
            cover: sky.now(&env).stratus,
        };
        let report = rain_trial(&self.engine.world, (&sky, &env), &car, &trial);
        let b = report.budget;
        let worst = report
            .moments
            .iter()
            .map(|m| m.grip)
            .fold(f32::MAX, f32::min);
        let dry = report.moments.first().map_or(0.0, |m| m.grip);
        let value = json!({
            "place": [trial.at.x, trial.at.y],
            "surface": report.surface.name(),
            "speed_kmh": trial.kmh,
            "table": report.moments.iter().map(row).collect::<Vec<_>>(),
            "water_liters": {
                "fallen": b.fallen, "run_off": b.run_off, "soaked": b.soaked,
                "evaporated": b.evaporated, "left": report.held,
            },
            "balance_gap": report.gap(),
            "drying_mm_h": report.drying,
            "dry_after_minutes": report.dry_after,
        });
        let summary = format!(
            "{:.0} mm/h pendant {:.0} min : adhérence {dry:.2} sèche, {worst:.2} au pire, {}",
            trial.rain,
            trial.minutes,
            match report.dry_after {
                Some(m) => format!("sol sec {m:.0} min après la pluie"),
                None => "sol encore mouillé à la fin".to_owned(),
            }
        );
        Ok((vec![json_text(&value)], summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_rain(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "make_it_rain" => self.make_it_rain(client, args),
            "rain_trial" => self.rain_trial(args),
            _ => return None,
        })
    }
}
