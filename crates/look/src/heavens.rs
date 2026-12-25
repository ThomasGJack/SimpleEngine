//! `Environment` → astres du ciel (phase 211) : vrai ciel d'un lieu et d'une date, ou monde inventé.

use glam::{Mat3, Vec3};
use se_astro::{
    Ephemeris, PLANETS, SkyView, lux_of_magnitude, moonlight, planet_magnitude, showers, sky_turn,
};
use se_ecs::{Environment, Moon, YearClock};
use se_render::{Heavens, Meteor, MoonLook, PlanetPoint};

/// Plus petite part du soleil laissée par une éclipse totale : l'horizon reste clair, et l'œil
/// s'habitue vite.
const TOTALITY: f32 = 0.006;

/// Astres de cet environnement ; `time` (s) ne sert aux étoiles filantes que si l'heure est figée.
pub(crate) fn heavens_of(env: &Environment, time: f32) -> Heavens {
    let own = env.heavens.unwrap_or_default();
    let mut look = match env.moment() {
        Some((place, ut)) => {
            let sky = Ephemeris::at(ut);
            real(&sky, &SkyView::new(&sky, place, ut))
        }
        None => Heavens {
            stars: summer_night(env),
            ..Heavens::default()
        },
    };
    if env.heavens.is_some() {
        look.starlight = own.stars;
        look.town = own.town;
        look.sun_tint *= Vec3::from(own.sun_color) * own.sun_power;
        if own.sun_size != se_ecs::Heavens::default().sun_size || env.moment().is_some() {
            // Le vrai soleil garde sa taille du jour : elle change de 3 % dans l'année.
            let ratio = own.sun_size / se_ecs::Heavens::default().sun_size;
            look.sun_radius = if env.moment().is_some() {
                look.sun_radius * ratio
            } else {
                own.sun_size.to_radians() * 0.5
            };
        }
        let invented = own.moons.iter().any(Option::is_some);
        if invented {
            look.moons = own.moons.map(|m| m.map(|m| moon(env, &m, own.sun_power)));
        } else if !look.measured {
            // Un ciel réglé à la main a une vraie lune, pleine au jour 0.
            look.moons[0] = Some(moon(env, &Moon::default(), own.sun_power));
        }
        look.measured = true;
    }
    look.meteor = meteor(env, &look.stars, time);
    look
}

fn real(sky: &Ephemeris, view: &SkyView) -> Heavens {
    let mut planets = [PlanetPoint::default(); 5];
    for ((out, seen), planet) in planets.iter_mut().zip(view.planets).zip(PLANETS) {
        *out = PlanetPoint {
            direction: seen.apparent().as_vec3(),
            lux: lux_of_magnitude(planet_magnitude(sky, planet)) as f32,
            color_index: planet.color_index(),
        };
    }
    let moon = view.moon;
    let direction = moon.apparent().as_vec3();
    // L'ombre de la Terre ne compte que si elle touche la lune.
    let off = (view.shadow - moon.direction).as_vec3();
    let [dark, half] = view.shadow_radii.map(|r| r as f32);
    let shaded = off.length() < half + moon.radius as f32;
    let lux = moonlight(view.moon_phase_angle, moon.distance) as f32;
    Heavens {
        stars: view.stars.as_mat3(),
        starlight: 1.0,
        planets,
        moons: [
            Some(MoonLook {
                direction,
                radius: moon.radius as f32,
                north: view.moon_pole.as_vec3(),
                to_sun: view.moon_light.as_vec3(),
                color: Vec3::ONE,
                lux: lux * (1.0 - 0.9998 * view.moon_shaded() as f32),
                shadow: if shaded {
                    (off, [dark, half])
                } else {
                    (Vec3::ZERO, [0.0; 2])
                },
            }),
            None,
        ],
        sun_radius: view.sun.radius as f32,
        sun_tint: Vec3::splat((view.sun_shown as f32).max(TOTALITY)),
        town: 0.0,
        measured: true,
        meteor: None,
    }
}

/// Étoiles d'une nuit de juillet à 46° nord : elles font un tour par jour de jeu, sans saut à
/// minuit.
fn summer_night(env: &Environment) -> Mat3 {
    let (latitude, midnight) = env.year.map_or((46.0, 293.0), |y| {
        // Sans lieu réel, le jour de l'année suffit à savoir quelles étoiles passent.
        let turned = f64::from(y.day_of_year()) / YearClock::DAYS * 360.0;
        (f64::from(y.latitude), 100.0 + turned)
    });
    let angle = midnight + f64::from(env.time_of_day) * 15.0;
    sky_turn(latitude, angle.to_radians()).as_mat3()
}

/// Lune inventée, éclairée par le soleil de ce monde.
fn moon(env: &Environment, moon: &Moon, sun_power: f32) -> MoonLook {
    let [direction, to_sun] = env.invented_moon(moon).map(Vec3::from);
    let phase_angle = f64::from((-direction).angle_between(to_sun)).to_degrees();
    let size = moon.size / Moon::default().size;
    let color = Vec3::from(moon.color);
    MoonLook {
        direction,
        radius: moon.size.to_radians() * 0.5,
        north: Vec3::Y,
        to_sun,
        color: color * sun_power.min(2.0),
        lux: moonlight(phase_angle, 384_400.0) as f32
            * size
            * size
            * sun_power
            * color.element_sum()
            / 3.0,
        shadow: (Vec3::ZERO, [0.0; 2]),
    }
}

/// Hasard (0 à 1) d'un tirage : le même chez tous les joueurs.
fn draw(slot: i64, which: u64) -> f64 {
    let mut h = (slot as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ which.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    h = (h ^ (h >> 32)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    h = (h ^ (h >> 32)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    ((h ^ (h >> 32)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Étoile filante de cette seconde, s'il y en a une. Les essaims tombent aux bonnes dates.
fn meteor(env: &Environment, stars: &Mat3, time: f32) -> Option<Meteor> {
    // Temps vrai écoulé, déduit de l'heure du jeu, que tous les joueurs partagent.
    let seconds = if env.day_length > 0.0 {
        let hour = f64::from(env.time_of_day) + f64::from(env.time_rest);
        (env.year.map_or(0.0, |y| y.day.floor()) + hour / 24.0) * f64::from(env.day_length)
    } else {
        f64::from(time)
    };
    let slot = seconds.floor() as i64;
    let mut pick = draw(slot, 0) * 3600.0 - showers::SPORADIC;
    let mut from = None;
    if pick > 0.0 {
        let sun = env
            .moment()
            .map(|(_, ut)| Ephemeris::at(ut).sun_longitude())?;
        for (shower, rate) in showers::active(sun) {
            let radiant = *stars * shower.direction().as_vec3();
            pick -= rate * f64::from(radiant.y.max(0.0));
            if pick <= 0.0 {
                from = Some((radiant, shower.speed));
                break;
            }
        }
        from?;
    }
    let turn = draw(slot, 1) as f32 * std::f32::consts::TAU;
    let up = 0.2 + 0.75 * draw(slot, 2) as f32;
    let flat = (1.0 - up * up).sqrt();
    let start = Vec3::new(flat * turn.cos(), up, flat * turn.sin());
    let (radiant, speed) = from.unwrap_or_else(|| {
        let a = draw(slot, 3) as f32 * std::f32::consts::TAU;
        (
            Vec3::new(a.cos(), 0.6, a.sin()).normalize(),
            25.0 + 35.0 * draw(slot, 4),
        )
    });
    // Elle fuit le radiant, d'autant plus longue qu'elle en est loin.
    let away = (start - radiant * start.dot(radiant)).normalize_or(Vec3::X);
    let away = (away - start * away.dot(start)).normalize_or(Vec3::X);
    let apart = start.cross(radiant).length().max(0.15);
    let length = 0.3 * apart * (0.5 + draw(slot, 5) as f32);
    let lasts = (0.9 - speed as f32 / 120.0) * (0.5 + 0.5 * draw(slot, 6) as f32);
    let magnitude = (4.0 + draw(slot, 7).max(1e-6).ln() / 2.3f64.ln()).max(-4.0);
    let progress = (seconds - slot as f64) as f32 / lasts;
    (progress < 1.6).then_some(Meteor {
        path: [start, (start + away * length).normalize()],
        progress,
        magnitude: magnitude as f32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_astro::Date;
    use se_astro::cities::City;

    fn env(city: &str, date: &str, hour: f32) -> Environment {
        let (city, date) = (City::find(city).unwrap(), Date::parse(date).unwrap());
        let mut clock = YearClock::default();
        clock.go_to_place(date, city.place(), city.utc_offset(date));
        Environment {
            time_of_day: hour,
            year: Some(clock),
            ..Environment::default()
        }
    }

    #[test]
    fn christmas_eve_in_lyon() {
        let look = heavens_of(&env("Lyon", "2026-12-24", 22.0), 0.0);
        // Pleine lune ce soir-là, haute à l'est ; Orion au sud-est.
        let moon = look.moons[0].unwrap();
        assert!(moon.lux > 0.25 && moon.direction.y > 0.6, "{moon:?}");
        let orion = look.stars * se_astro::stars::direction(83.8, -1.0).as_vec3();
        assert!(orion.y > 0.5 && orion.z > 0.0 && orion.x > 0.0, "{orion}");
    }

    #[test]
    fn invented_moons_keep_the_laws() {
        let mut env = env("Paris", "2026-06-01", 12.0);
        env.year.as_mut().unwrap().place = None;
        env.year.as_mut().unwrap().day = 100.0;
        let look = |env: &Environment, phase: f32| {
            let m = Moon {
                phase,
                period: 10.0,
                tilt: 0.0,
                ..Moon::default()
            };
            // Le jour 100 tombe pile sur une période entière.
            let mut env = *env;
            env.time_of_day = 0.0;
            super::moon(&env, &m, 1.0)
        };
        let (new, full) = (look(&env, 0.0), look(&env, 0.5));
        assert!(
            new.lux < 1e-3 && new.direction.dot(new.to_sun) > 0.99,
            "{new:?}"
        );
        assert!(full.lux > 0.25 && full.direction.y > 0.0, "{full:?}");
        assert!(full.direction.dot(full.to_sun) < -0.99);
    }

    #[test]
    fn shooting_stars_come_on_the_right_nights() {
        let count = |date: &str| {
            (0..7200)
                .filter(|s| {
                    let mut env = env("Lyon", date, 3.0);
                    env.day_length = 86_400.0;
                    env.time_of_day += *s as f32 / 3600.0;
                    let look = heavens_of(&env, 0.0);
                    look.meteor.is_some_and(|m| m.progress < 1.0)
                })
                .count()
        };
        let (perseids, june) = (count("2026-08-13"), count("2026-06-15"));
        assert!(perseids > 60 && june < 40, "{perseids} contre {june}");
    }
}
