//! Environnement partagé (heure, météo, saison, ciel vivant) : savoir quand il s'écarte de ce
//! que chacun calcule seul depuis le dernier envoi, et le recopier dans un monde.
//!
//! Sert au serveur vers ses joueurs, et entre les zones d'un même monde (`se_shard`).

use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use bevy_ecs::world::World;
use se_ecs::{Environment, LivingSky, YearClock};

/// Environnement d'un monde et son ciel vivant (phase 159).
pub type EnvironmentState = (Environment, Option<Box<LivingSky>>);

/// `Environment` du monde et son ciel vivant, s'il y en a.
#[must_use]
pub fn environment_of(world: &mut World) -> Option<EnvironmentState> {
    world
        .query::<(&Environment, Option<&LivingSky>)>()
        .iter(world)
        .next()
        .map(|(env, sky)| {
            // Le reste de l'arrondi ne sert qu'à ce monde.
            let env = Environment {
                time_rest: 0.0,
                ..*env
            };
            (env, sky.cloned().map(Box::new))
        })
}

/// Recopie un environnement reçu dans le monde (une entité, créée au besoin).
pub fn write_environment(world: &mut World, (env, sky): EnvironmentState) {
    let known = world
        .query_filtered::<Entity, With<Environment>>()
        .iter(world)
        .next();
    let entity = known.unwrap_or_else(|| {
        world
            .spawn(se_ecs::Name("environnement (serveur)".to_owned()))
            .id()
    });
    let mut entity = world.entity_mut(entity);
    entity.insert(env);
    match sky {
        Some(sky) => entity.insert(*sky),
        None => entity.remove::<LivingSky>(),
    };
}

/// La date n'est plus celle que chacun a calculée depuis le dernier envoi (phase 162).
fn date_departs(last: Option<YearClock>, now: Option<YearClock>, elapsed: f32) -> bool {
    match (last, now) {
        (None, None) => false,
        (Some(last), Some(now)) => {
            let passed = if last.seconds_per_day > 0.0 {
                f64::from(elapsed / last.seconds_per_day)
            } else {
                0.0
            };
            last.seconds_per_day != now.seconds_per_day
                || last.latitude != now.latitude
                || last.place != now.place
                || (now.day - last.day - passed).abs() > 0.5
        }
        _ => true,
    }
}

/// Dernier environnement envoyé, tenu à l'heure comme le font ceux qui l'ont reçu.
#[derive(Debug, Clone)]
pub struct EnvironmentWatch {
    env: Environment,
    sky: Option<Box<LivingSky>>,
    ticks: u32,
}

impl EnvironmentWatch {
    /// Vient d'être envoyé (ou reçu).
    #[must_use]
    pub fn new((env, sky): EnvironmentState) -> Self {
        Self { env, sky, ticks: 0 }
    }

    /// Ticks depuis l'envoi.
    #[must_use]
    pub fn ticks(&self) -> u32 {
        self.ticks
    }

    /// Un tick de `step` secondes a passé : l'environnement `(env, sky)` est-il autre chose que
    /// le dernier envoyé, avancé d'autant ?
    pub fn departs(&mut self, (env, sky): &EnvironmentState, step: f32) -> bool {
        let last = &self.env;
        self.ticks += 1;
        let elapsed = self.ticks as f32 * step;
        // Heure changée à la main, pas seulement avancée.
        let other_hour = if last.day_length > 0.0 {
            let expected = elapsed * 24.0 / last.day_length.max(1e-3);
            let delta = (env.time_of_day - last.time_of_day - expected).rem_euclid(24.0);
            delta.min(24.0 - delta) > 0.05
        } else {
            last.time_of_day != env.time_of_day
        };
        // Avec une date, la neige vient du climat du serveur : le client l'attend.
        let snow_step = if env.year.is_some() { 0.03 } else { 0.1 };
        let changed = other_hour
            || last.weather != env.weather
            || last.season != env.season
            || last.wind != env.wind
            || last.gusts != env.gusts
            || last.roughness != env.roughness
            || last.day_length != env.day_length
            || last.heavens != env.heavens
            || date_departs(last.year, env.year, elapsed)
            || (last.snow - env.snow).abs() > snow_step;
        // Le ciel que chacun a dû calculer depuis le dernier envoi.
        if let Some(sky) = &mut self.sky {
            sky.advance(step, env);
        }
        let other_sky = match (&self.sky, sky) {
            (Some(expected), Some(sky)) => sky.departs_from(expected),
            (None, None) => false,
            _ => true,
        };
        changed || other_sky
    }
}
