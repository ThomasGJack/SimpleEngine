//! Saisons et cycle de vie (phase 162) : fonctions `season.*`, `plants.*` et `animals.*`
//! (Luau), outils `season_*`, `plants_*` et `animals_*` (MCP). Le calcul est dans
//! `se_seasons` ; ici, ce qu'on peut demander et les animaux visibles.

mod animals;
mod fauna;
mod herd;
mod ice;
mod plants;

use glam::Vec3;
use se_command::EntityId;
use se_ecs::prelude::{Query, Res, ResMut, With};
use se_ecs::world::World;
use se_ecs::{
    Climate, ComponentRegistry, Environment, Flock, Herd, HerdMember, IceCover, PlantLife,
    PlantView, Planting, Transform3d, Wildfire, WildfireView, YearClock,
};
use se_script::Player;
use se_seasons::system::{Forecast, scene_climate};
use se_seasons::{SeasonStats, SeasonViewers};
use serde_json::{Value, json};

pub use herd::{HerdAlarm, herd_members_system};
pub use ice::{ice_collider, ice_system};

use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx, staged};
use crate::{GameResult, GameplayError, service};

impl GameComponent for Environment {
    const NAME: &'static str = "Environment";
}
impl GameComponent for Climate {
    const NAME: &'static str = "Climate";
}
impl GameComponent for Planting {
    const NAME: &'static str = "Planting";
}
impl GameComponent for PlantLife {
    const NAME: &'static str = "PlantLife";
}
impl GameComponent for PlantView {
    const NAME: &'static str = "PlantView";
}
impl GameComponent for Wildfire {
    const NAME: &'static str = "Wildfire";
}
impl GameComponent for WildfireView {
    const NAME: &'static str = "WildfireView";
}
impl GameComponent for Herd {
    const NAME: &'static str = "Herd";
}
impl GameComponent for Flock {
    const NAME: &'static str = "Flock";
}
impl GameComponent for HerdMember {
    const NAME: &'static str = "HerdMember";
}

const MONTHS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];
const MONTH_DAYS: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// Tous les services de la phase 162.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    let mut all = vec![
        service!(
            "season",
            "set",
            Write,
            "Fait vivre les saisons : date, climat, vitesse du temps. Au premier appel, crée tout avec des valeurs qui marchent (climat tempéré, 15 avril) ; ensuite, ne change que ce qui est donné. Soleil, neige, glace, plantes et animaux suivent la date.",
            [
                opt(
                    "climate",
                    "string",
                    "temperate, oceanic, continental, mediterranean, mountain, boreal ou tropical"
                ),
                opt("month", "integer", "mois, de 1 à 12"),
                opt(
                    "day",
                    "integer",
                    "jour du mois (défaut 1 si le mois est donné)"
                ),
                opt(
                    "year_minutes",
                    "number",
                    "minutes réelles pour une année entière (ex. 30) ; 0 : date figée ; défaut 8760, soit un jour en 24 minutes"
                ),
                opt("latitude", "number", "de -66 à 66 ; négative au sud"),
                opt("temperature", "number", "moyenne de l'année (°C)"),
                opt("rain", "number", "pluie d'une année (mm)"),
                opt(
                    "weather",
                    "boolean",
                    "le climat choisit aussi la météo (défaut vrai) ; faux : seules les pluies de la scène arrosent"
                ),
                opt(
                    "active_radius",
                    "number",
                    "distance aux joueurs où les plantes vivent chaque jour (défaut 300 m) ; plus loin, elles rattrapent au retour"
                ),
                opt("seed", "integer", "graine du temps qu'il fait")
            ],
            s_set
        ),
        service!(
            "season",
            "state",
            Read,
            "Date, saison, temps du jour, neige au sol, glace des lacs, nombre de plantes et d'animaux.",
            [],
            s_state
        ),
        service!(
            "season",
            "skip",
            Write,
            "Avance la date d'un coup : plantes, animaux, neige et glace rattrapent le temps passé, comme s'il s'était écoulé.",
            [req(
                "days",
                "number",
                "jours à passer (365 : un an ; 3650 au plus)"
            )],
            s_skip
        ),
        service!(
            "season",
            "forecast",
            Read,
            "Temps des prochains jours : températures, pluie ou neige.",
            [opt(
                "days",
                "integer",
                "nombre de jours (défaut 7, 60 au plus)"
            )],
            s_forecast
        ),
        service!(
            "season",
            "stop",
            Write,
            "Arrête les saisons : la scène garde sa saison actuelle, figée.",
            [],
            s_stop
        ),
    ];
    all.extend(plants::services());
    all.extend(animals::services());
    all.extend(fauna::services());
    all
}

/// Ces composants citent d'autres entités.
pub(crate) fn link(registry: &mut ComponentRegistry) {
    registry.link_entities(HerdMember::NAME, |v, map| {
        if let Some(id) = v.get_mut("herd")
            && let Some(old) = id.as_u64()
        {
            // Son groupe n'est plus là : 0 n'est l'ID de personne, l'animal sera retiré.
            *id = Value::from(map(old).unwrap_or(0));
        }
    });
}

/// Système : les joueurs autour desquels la nature est calculée chaque jour.
pub fn season_viewers_system(
    players: Query<'_, '_, &'static Transform3d, With<Player>>,
    viewers: Option<ResMut<'_, SeasonViewers>>,
    tick: Option<Res<'_, se_core::Tick>>,
) {
    let Some(mut viewers) = viewers else { return };
    if tick.is_some_and(|t| !t.0.is_multiple_of(10)) && !viewers.0.is_empty() {
        return;
    }
    viewers.0.clear();
    viewers.0.extend(players.iter().map(|t| t.translation));
}

fn between(a: &Args<'_>, name: &str, default: f32, low: f32, high: f32) -> GameResult<f32> {
    let v = a.f64_or(name, f64::from(default))? as f32;
    if (low..=high).contains(&v) {
        Ok(v)
    } else {
        Err(GameplayError::arg(
            name,
            &format!("un nombre de {low} à {high}"),
        ))
    }
}

/// Position demandée ; sans `y`, celle du sol.
pub(crate) fn place(tx: &Tx<'_>, a: &Args<'_>) -> GameResult<Vec3> {
    let (x, z) = (a.f64_or("x", 0.0)? as f32, a.f64_or("z", 0.0)? as f32);
    let y = match a.value("y") {
        Some(v) if !v.is_null() => a.f64_or("y", 0.0)? as f32,
        _ => ground(tx.world(), x, z).unwrap_or(0.0),
    };
    let at = Vec3::new(x, y, z);
    if at.is_finite() && at.abs().max_element() < 1e7 {
        Ok(at)
    } else {
        Err(GameplayError::arg("x", "des coordonnées en mètres"))
    }
}

/// Hauteur du sol à la verticale d'un point.
fn ground(world: &World, x: f32, z: f32) -> Option<f32> {
    se_physics::ground_height_3d(world, Vec3::new(x, 1000.0, z))
}

/// L'environnement de la scène, s'il existe.
fn environment(tx: &mut Tx<'_>) -> GameResult<Option<(EntityId, Environment)>> {
    match tx.ids_with::<Environment>().first() {
        Some(&id) => Ok(tx.get::<Environment>(id)?.map(|e| (id, e))),
        None => Ok(None),
    }
}

/// Vérifie que les saisons tournent.
fn running(tx: &mut Tx<'_>) -> GameResult<(EntityId, Environment, YearClock)> {
    if let Some((id, env)) = environment(tx)?
        && let Some(clock) = env.year
    {
        return Ok((id, env, clock));
    }
    Err(GameplayError::Refused(
        "les saisons ne sont pas lancées : appeler season.set d'abord".to_owned(),
    ))
}

/// Mois (1 à 12) et jour du mois.
fn calendar(clock: &YearClock) -> (u32, u32) {
    if let Some(date) = clock.date() {
        return (date.month, date.day);
    }
    let mut left = clock.day_of_year() as u32;
    for (i, days) in MONTH_DAYS.iter().enumerate() {
        if left < *days {
            return (i as u32 + 1, left + 1);
        }
        left -= days;
    }
    (12, 31)
}

fn day_in_words(clock: &YearClock) -> String {
    let (month, day) = calendar(clock);
    let name = MONTHS[(month as usize - 1).min(11)];
    let first = if day == 1 { "er" } else { "" };
    format!("{day}{first} {name}")
}

fn s_set(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let found = environment(tx)?;
    let mut env = found.map(|(_, e)| e).unwrap_or_default();
    let fresh = env.year.is_none();
    let mut clock = env.year.unwrap_or_default();
    let mut climate = match found {
        Some((id, _)) => tx.get::<Climate>(id)?,
        None => None,
    }
    .unwrap_or_default();
    if let Some(name) = a.opt_str("climate")? {
        let (chosen, latitude) = Climate::preset(name).map_err(GameplayError::Refused)?;
        climate = Climate {
            seed: climate.seed,
            altitude: climate.altitude,
            drives_weather: climate.drives_weather,
            active_radius: climate.active_radius,
            ..chosen
        };
        clock.latitude = latitude;
    }
    clock.latitude = between(a, "latitude", clock.latitude, -66.0, 66.0)?;
    climate.temperature = between(a, "temperature", climate.temperature, -30.0, 40.0)?;
    climate.rain = between(a, "rain", climate.rain, 0.0, 12_000.0)?;
    climate.active_radius = between(a, "active_radius", climate.active_radius, 50.0, 5000.0)?;
    climate.drives_weather = a.bool_or("weather", climate.drives_weather)?;
    climate.seed = a.u64_or("seed", climate.seed)?;
    let now = clock.seconds_per_day * 365.0 / 60.0;
    let minutes = between(a, "year_minutes", now, 0.0, 1_000_000.0)?;
    if minutes > 0.0 && minutes < 2.0 {
        return Err(GameplayError::arg(
            "year_minutes",
            "2 minutes au moins pour une année, ou 0 pour figer la date",
        ));
    }
    clock.seconds_per_day = minutes * 60.0 / 365.0;
    let month = a.u64_or("month", 0)?;
    let day = a.u64_or("day", 0)?;
    if month > 12 || day > 31 {
        return Err(GameplayError::arg(
            "month",
            "un mois de 1 à 12, un jour de 1 à 31",
        ));
    }
    if month > 0 || day > 0 {
        let month = if month > 0 {
            month as usize
        } else {
            calendar(&clock).0 as usize
        };
        let into = MONTH_DAYS[..month - 1].iter().sum::<u32>()
            + (day.max(1) as u32).min(MONTH_DAYS[month - 1])
            - 1;
        let year = clock.year();
        let wanted = clock.day_number(year, into);
        // La date avance toujours : le mois demandé est le prochain, sauf au premier réglage.
        clock.day = if fresh || wanted >= clock.day.floor() {
            wanted
        } else {
            clock.day_number(year + 1, into)
        };
    }
    env.year = Some(clock);
    env.season = clock.season();
    let id = match found {
        Some((id, _)) => {
            tx.set(id, env)?;
            tx.set(id, climate.clone())?;
            id
        }
        None => tx.create(vec![
            staged(se_ecs::Name("environnement".to_owned())),
            staged(env),
            staged(climate.clone()),
        ]),
    };
    Ok(json!({
        "environment": id,
        "date": day_in_words(&clock),
        "season": clock.season(),
        "year_minutes": minutes,
        "latitude": clock.latitude,
        "temperature": climate.temperature,
        "rain": climate.rain,
    }))
}

fn round(v: f32, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (f64::from(v) * k).round() / k
}

fn s_state(tx: &mut Tx<'_>, _: &Args<'_>) -> GameResult<Value> {
    let (id, _, clock) = running(tx)?;
    let climate = tx.get::<Climate>(id)?.unwrap_or_default();
    let day = clock.day.floor() as i64;
    let w = Forecast::new(&climate, clock.latitude, climate.altitude, day, day).day(day);
    let world = tx.world_mut();
    let mut q = world.query::<(&EntityId, &IceCover)>();
    let mut ice: Vec<(u64, f32)> = q.iter(world).map(|(i, c)| (i.0, c.thickness)).collect();
    ice.sort_by_key(|i| i.0);
    let ice: Vec<Value> = ice
        .into_iter()
        .map(|(water, t)| {
            json!({ "water": water, "thickness_cm": round(t * 100.0, 1), "walkable": t >= IceCover::BEARS })
        })
        .collect();
    let stats = world
        .get_resource::<SeasonStats>()
        .copied()
        .unwrap_or_default();
    Ok(json!({
        "date": day_in_words(&clock),
        "year": clock.year(),
        "season": clock.season(),
        "year_minutes": round(clock.seconds_per_day * 365.0 / 60.0, 2),
        "daylight_hours": round(w.daylight, 1),
        "temperature": { "low": round(w.low, 1), "mean": round(w.mean, 1), "high": round(w.high, 1) },
        "rain_mm": round(w.rain, 1),
        "snow_cm": round(climate.snowpack.depth() * 100.0, 1),
        "runoff_mm": round(climate.runoff, 1),
        "ice": ice,
        "plants": stats.plants,
        "zones": stats.zones,
        "zones_waiting": stats.waiting,
        "animals": stats.animals,
    }))
}

fn s_skip(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let (id, mut env, mut clock) = running(tx)?;
    if a.value("days").is_none() {
        return Err(GameplayError::arg("days", "un nombre de jours"));
    }
    let days = between(a, "days", 0.0, 0.0, 3650.0)?;
    clock.day += f64::from(days);
    env.year = Some(clock);
    env.season = clock.season();
    tx.set(id, env)?;
    Ok(json!({ "date": day_in_words(&clock), "season": clock.season() }))
}

fn s_forecast(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    running(tx)?;
    let days = a.u64_or("days", 7)?.clamp(1, 60) as i64;
    let (clock, climate) = scene_climate(tx.world_mut());
    let first = clock.day.floor() as i64;
    let forecast = Forecast::new(
        &climate,
        clock.latitude,
        climate.altitude,
        first,
        first + days - 1,
    );
    let list: Vec<Value> = (first..first + days)
        .map(|day| {
            let w = forecast.day(day);
            let date = YearClock {
                day: day as f64,
                ..clock
            };
            json!({
                "date": day_in_words(&date),
                "low": round(w.low, 1),
                "high": round(w.high, 1),
                "rain_mm": round(w.rain, 1),
                "snow": w.rain > 0.0 && w.mean < 0.5,
            })
        })
        .collect();
    Ok(json!({ "days": list }))
}

fn s_stop(tx: &mut Tx<'_>, _: &Args<'_>) -> GameResult<Value> {
    let (id, mut env, clock) = running(tx)?;
    env.year = None;
    tx.set(id, env)?;
    if tx.get::<Climate>(id)?.is_some() {
        tx.remove::<Climate>(id)?;
    }
    Ok(json!({ "season": clock.season() }))
}
