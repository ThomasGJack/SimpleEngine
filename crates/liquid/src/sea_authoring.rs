//! Créer une mer et la vérifier (phase 196) : les mêmes demandes servent au MCP et à Luau.
//!
//! Aucune hauteur de vague ne se demande : elle vient du vent, de l'eau libre devant lui et du
//! fond.

use glam::{DVec2, DVec3, Vec2};
use se_command::{Command, EntityId, entity_by_id};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Environment, Sea, SeaState, SeaTrain, Transform3d, Water};
use se_sea::{
    Breaker, Coast, SeaNow, Shape, WindSea, breaker_index, iribarren, run_up_2, whitecaps,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::authoring::{
    Plan, allocate, create, finite, json_of, library, liquid_id, move_and_rename, positive, set,
};
use crate::sea::{opening, sea_key};

/// Vent d'une plage un jour de vagues (m/s).
const BREEZE: f32 = 9.0;

/// Mer à créer (`id` absent) ou à modifier ; ce qui manque garde sa valeur.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SeaRequest {
    /// Étendue existante.
    pub id: Option<EntityId>,
    /// Nom affiché.
    pub name: Option<String>,
    /// Centre ; la hauteur est le niveau de la mer.
    pub position: Option<[f64; 3]>,
    /// Taille X, Z (m).
    pub size: Option<[f32; 2]>,
    /// Profondeur du large (m).
    pub depth: Option<f32>,
    /// Vent (m/s), que toute la scène ressent.
    pub wind: Option<f32>,
    /// Où va le vent (X, Z).
    pub toward: Option<[f32; 2]>,
    /// Largeur d'eau libre devant le vent (km).
    pub fetch_km: Option<f32>,
    /// Heures depuis lesquelles ce vent souffle.
    pub wind_hours: Option<f32>,
    /// Houles venues de loin, d'après un bulletin.
    pub swells: Option<Vec<SeaTrain>>,
}

fn sky_of(world: &mut World) -> Option<(Entity, Option<EntityId>, Environment)> {
    let mut query = world.query::<(Entity, Option<&EntityId>, &Environment)>();
    (query.iter(world).next()).map(|(e, id, env)| (e, id.copied(), *env))
}

/// Prépare la création ou la modification d'une mer, déjà établie sous son vent.
///
/// # Errors
/// Taille, vent ou houle invalide, entité introuvable ou sans [`Water`].
pub fn sea_command(world: &mut World, request: SeaRequest) -> Result<Plan, String> {
    let library = library(world)?;
    let (mut water, mut sea) = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            let water = world.get::<Water>(entity).cloned().ok_or_else(|| {
                format!("l'entité {id} n'a pas de composant « Water » : ce n'est pas une étendue")
            })?;
            (water, world.get::<Sea>(entity).cloned().unwrap_or_default())
        }
        None => {
            let mut water: Water =
                serde_json::from_value(json!({ "size": [20_000.0, 20_000.0], "depth": 60.0 }))
                    .map_err(|e| e.to_string())?;
            water.liquid = liquid_id(&library, "eau de mer")?;
            (water, Sea::default())
        }
    };
    if let Some(size) = request.size {
        positive("size", &size)?;
        water.size = size;
    }
    if let Some(depth) = request.depth {
        positive("depth", &[depth])?;
        water.depth = depth;
    }
    if let Some(km) = request.fetch_km {
        positive("fetch_km", &[km])?;
        sea.fetch_km = Some(km);
    }
    if let Some(hours) = request.wind_hours {
        positive("wind_hours", &[hours])?;
        sea.wind_hours = Some(hours);
    }
    if let Some(swells) = request.swells {
        for swell in &swells {
            positive(
                "swells.height, swells.period",
                &[swell.height, swell.period],
            )?;
            finite("swells.toward", &swell.toward)?;
        }
        sea.swells = swells;
    }
    let sky = sky_of(world);
    let before = sky.as_ref().map(|s| Vec2::from(s.2.wind));
    let mut wind = before.unwrap_or(Vec2::ZERO);
    let ahead = match request.toward {
        Some(toward) => {
            finite("toward", &toward)?;
            Vec2::from(toward)
                .try_normalize()
                .ok_or("« toward » : direction [X, Z] non nulle attendue, reçu [0, 0]")?
        }
        None => wind.normalize_or(Vec2::X),
    };
    // Sans rien demander, une mer neuve a assez de vent pour montrer des vagues.
    let least =
        (request.id.is_none() && request.wind.is_none() && wind.length() < 5.0).then_some(BREEZE);
    if request.wind.is_some() || request.toward.is_some() || least.is_some() {
        let speed = request.wind.or(least).unwrap_or(wind.length());
        if !(speed.is_finite() && (0.0..=70.0).contains(&speed)) {
            return Err(format!(
                "« wind » : vent de 0 à 70 m/s attendu, reçu {speed} (10 : bonne brise, 20 : coup de vent, 30 : tempête)"
            ));
        }
        wind = ahead * speed;
    }
    let state = opening(&sea, wind);
    let mut commands = Vec::new();
    if before != Some(wind) {
        match &sky {
            Some((_, Some(id), env)) => {
                let mut env = *env;
                env.wind = wind.to_array();
                commands.push(set(*id, "Environment", json_of(&env)?));
            }
            _ => {
                let id = allocate(world);
                let env = Environment {
                    wind: wind.to_array(),
                    ..Environment::default()
                };
                commands.push(create(
                    id,
                    json!({ "Name": "Ciel", "Environment": json_of(&env)? }),
                ));
            }
        }
    }
    let id = if let Some(id) = request.id {
        commands.push(set(id, "Water", json_of(&water)?));
        commands.push(set(id, "Sea", json_of(&sea)?));
        commands.push(set(id, "SeaState", json_of(&state)?));
        move_and_rename(
            world,
            id,
            request.position,
            request.name.as_deref(),
            &mut commands,
        )?;
        id
    } else {
        let id = allocate(world);
        let position = request.position.unwrap_or_default();
        finite("position", &position.map(|v| v as f32))?;
        commands.push(create(
            id,
            json!({
                "Name": request.name.as_deref().unwrap_or("Mer"),
                "Transform3d": { "translation": position },
                "Water": json_of(&water)?,
                "Sea": json_of(&sea)?,
            }),
        ));
        id
    };
    let summary = format!(
        "mer {id} : vent {:.1} m/s, vagues de {:.1} m",
        wind.length(),
        sea_key(&state.to).height()
    );
    Ok(Plan {
        command: Command::Batch {
            label: summary.clone(),
            commands,
        },
        id,
        summary,
    })
}

/// Une ligne du tableau : ce que la loi publiée donne, ce que la mer du jeu fait.
fn line(what: &str, unit: &str, expected: f64, measured: f64, tolerance: f64) -> Value {
    let gap = (measured - expected).abs() / expected.abs().max(1e-9);
    let round = |x: f64| (x * 1000.0).round() / 1000.0;
    json!({
        "what": what, "unit": unit, "expected": round(expected), "measured": round(measured),
        "gap_percent": round(100.0 * gap), "ok": gap <= tolerance,
    })
}

/// Fréquences qu'une bouée de mesure publie (Hz).
const BUOY: std::ops::Range<f64> = 0.03..0.5;

/// Période d'énergie (s) d'une mer du vent, vue par une bouée : moyenne des périodes, chacune
/// pesée par l'énergie de ses vagues.
fn energy_period(sea: &WindSea) -> f64 {
    let shape = Shape::of_wind(sea);
    let (mut slow, mut sum) = (0.0, 0.0);
    let mut f = BUOY.start;
    while f < BUOY.end {
        let energy = shape.density(f);
        slow += energy / f;
        sum += energy;
        f += 1e-3;
    }
    slow / f64::max(sum, 1e-12)
}

/// Hauteur significative et période d'énergie d'une bouée virtuelle posée au large.
fn buoy(world: &World, entity: Entity, at: DVec2, from: f64) -> Option<(f64, f64)> {
    const STEP: f64 = 0.5;
    // Plusieurs places à la fois : une seule demanderait des heures de mer.
    const PLACES: usize = 12;
    const COUNT: usize = 1200;
    let mut heights = vec![Vec::new(); PLACES];
    for i in 0..COUNT {
        let now = crate::sea_now(world, entity, from + STEP * i as f64)?;
        for (k, column) in heights.iter_mut().enumerate() {
            let angle = k as f64 * 2.4;
            let place = at + DVec2::from_angle(angle) * 180.0 * (k as f64).sqrt();
            column.push(f64::from(now.at(place).rise));
        }
    }
    let all = (PLACES * COUNT) as f64;
    let mean = heights.iter().flatten().sum::<f64>() / all;
    let variance = heights
        .iter()
        .flatten()
        .map(|h| (h - mean).powi(2))
        .sum::<f64>()
        / all;
    let (mut slow, mut sum) = (0.0, 0.0);
    // Fenêtre de Hann : le début et la fin du relevé ne font pas de fausses vagues longues.
    let turn = std::f64::consts::TAU / COUNT as f64;
    for column in &heights {
        let seen: Vec<f64> = (column.iter().enumerate())
            .map(|(i, h)| (h - mean) * (0.5 - 0.5 * (turn * i as f64).cos()))
            .collect();
        for k in 1..COUNT / 2 {
            let f = k as f64 / (STEP * COUNT as f64);
            if !BUOY.contains(&f) {
                continue;
            }
            // Goertzel : l'énergie du relevé à cette fréquence.
            let twice = 2.0 * (turn * k as f64).cos();
            let (mut one, mut two) = (0.0, 0.0);
            for h in &seen {
                (one, two) = (h + twice * one - two, one);
            }
            let energy = one * one + two * two - twice * one * two;
            slow += energy / f;
            sum += energy;
        }
    }
    Some((4.0 * variance.sqrt(), slow / sum.max(1e-12)))
}

/// Bord où les vagues se brisent : pente du fond, là où l'eau a la profondeur du déferlement.
fn shore(coast: &Coast, now: &SeaNow) -> Option<Value> {
    let ground = coast.survey();
    let (h, l) = (now.height, now.length());
    if h < 0.02 {
        return None;
    }
    let mut slopes: Vec<f32> = (ground.depth.iter().zip(coast.slopes()))
        .filter(|(d, s)| (0.3 * h..1.6 * h).contains(*d) && **s > 1e-3)
        .map(|(_, s)| *s)
        .collect();
    if slopes.is_empty() {
        return None;
    }
    slopes.sort_unstable_by(f32::total_cmp);
    let slope = slopes[slopes.len() / 2];
    let xi = iribarren(slope, h, l);
    let index = breaker_index(xi);
    let two = |x: f32| (f64::from(x) * 100.0).round() / 100.0;
    Some(json!({
        "slope": (f64::from(slope) * 1000.0).round() / 1000.0,
        "iribarren": two(xi),
        "breaker": Breaker::of(xi).name(),
        "breaks_at_depth": two(h / index),
        "height_over_depth": two(index),
        "run_up_2_percent": two(run_up_2(slope, h, l)),
    }))
}

/// État d'une mer et comparaison aux lois publiées ; `points` : ce que l'eau fait à ces endroits.
///
/// # Errors
/// Aucune mer dans la scène, ou `only` n'en est pas une.
pub fn describe_sea(
    world: &mut World,
    only: Option<EntityId>,
    points: &[[f64; 3]],
) -> Result<Value, String> {
    crate::prepare_seas(world);
    crate::sea::finish_surveys(world);
    let mut query = world.query::<(Entity, Option<&EntityId>, &Sea, &Water, &Transform3d)>();
    let seas: Vec<_> = (query.iter(world))
        .map(|(e, id, sea, water, t)| (e, id.copied(), sea.clone(), water.clone(), t.position()))
        .collect();
    let known: Vec<String> = seas
        .iter()
        .filter_map(|s| s.1.map(|id| id.to_string()))
        .collect();
    let found = seas.into_iter().find(|s| only.is_none() || s.1 == only);
    let Some((entity, id, sea, water, center)) = found else {
        return Err(match (only, known.is_empty()) {
            (Some(id), false) => format!(
                "l'entité {id} n'est pas une mer, mers existantes : {}",
                known.join(", ")
            ),
            _ => "aucune mer dans la scène : créez-en une avec « sea_create »".to_owned(),
        });
    };
    let time = crate::water_seconds(world);
    let now = crate::sea_now(world, entity, time).ok_or("la mer n'est pas encore calculée")?;
    let state = world.get::<SeaState>(entity).copied();
    let key = sea_key(&state.unwrap_or_else(|| opening(&sea, now.wind)).to);
    let swell: f32 = sea.swells.iter().map(|s| s.height * s.height).sum();
    let height = key.height().hypot(swell.sqrt());
    let two = |x: f32| (f64::from(x) * 100.0).round() / 100.0;
    let far = far_from_shore(&now, center, &water);
    let mut table = Vec::new();
    if height > 0.05
        && let Some((measured, period)) = buoy(world, entity, far, time)
    {
        table.push(line(
            "hauteur significative au large",
            "m",
            f64::from(height),
            measured,
            0.10,
        ));
        if sea.swells.is_empty() && key.old.height < 0.05 {
            table.push(line(
                "période des vagues, pesée par leur énergie",
                "s",
                energy_period(&key.wind),
                period,
                0.10,
            ));
        }
    }
    let places: Vec<Value> = points
        .iter()
        .map(|p| {
            let at = DVec2::new(p[0], p[2]);
            let point = now.at(at);
            let ground = now
                .coast
                .as_ref()
                .filter(|c| c.matters(at))
                .map(|c| c.ground(at));
            json!({
                "at": p,
                "surface": center.y + f64::from(point.rise),
                "depth": two(ground.map_or(water.depth, |g| g.depth)),
                "water_speed": point.velocity.to_array().map(two),
                "breaking": two(point.breaking),
            })
        })
        .collect();
    Ok(json!({
        "id": id,
        "wind": { "speed": two(now.wind.length()), "toward": now.wind.to_array().map(two) },
        "height": two(now.height),
        "period": two(now.period),
        "length": two(now.length()),
        "settled": state.is_none_or(|s| s.from == s.to),
        "whitecaps_percent": two(100.0 * whitecaps(now.wind.length())),
        "table": table,
        "all_ok": table.iter().all(|l| l["ok"] == true),
        "shore": now.coast.as_ref().and_then(|c| shore(c, &now)),
        "points": places,
    }))
}

/// Endroit du large le plus loin du bord relevé, dans l'étendue.
fn far_from_shore(now: &SeaNow, center: DVec3, water: &Water) -> DVec2 {
    let middle = DVec2::new(center.x, center.z);
    let half = Vec2::from(water.size).as_dvec2() * 0.45;
    let deepest = |p: &DVec2| {
        let coast = now.coast.as_ref().filter(|c| c.matters(*p));
        coast.map_or(f32::MAX, |c| c.ground(*p).depth)
    };
    let corners = [(0.0, 0.0), (-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)];
    corners
        .map(|(x, z)| middle + half * DVec2::new(x, z))
        .into_iter()
        .reduce(|a, b| if deepest(&b) > deepest(&a) { b } else { a })
        .unwrap_or(middle)
}
