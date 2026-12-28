//! Le temps qui passe sur un objet.
//!
//! Le calcul va de jour en jour et chaque pas est la solution exacte de sa loi : avancer d'une
//! heure mille fois ou de mille heures d'un coup donne le même état. Un objet que personne ne
//! regarde peut donc attendre et se rattraper.

use glam::{Quat, Vec3};
use se_ecs::{Climate, WEAR_FACE, Wear, YearClock};
use se_seasons::climate::weather_of;
use serde::Serialize;

use crate::laws::{self, Air, DUST_RAIN, MUD_RAIN, YEAR, dust_on, rain_on, wetness_weight};
use crate::state;

/// Abri d'un objet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shelter {
    /// Sous le ciel.
    #[default]
    Open,
    /// Un toit, mais l'air du dehors : hangar, auvent, grange.
    Roof,
    /// Une pièce fermée.
    Indoor,
}

/// Où se trouve un objet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Site {
    /// Air du lieu.
    pub air: Air,
    /// Abri.
    pub shelter: Shelter,
    /// Orientation de l'objet.
    pub rotation: Quat,
    /// Direction où souffle le vent (longueur 1), ou zéro.
    pub wind: Vec3,
    /// Vitesse de l'usure (1 : réelle).
    pub speed: f64,
}

impl Site {
    /// Objet debout, dehors, à vitesse réelle.
    #[must_use]
    pub fn open(air: Air) -> Self {
        Self {
            air,
            shelter: Shelter::Open,
            rotation: Quat::IDENTITY,
            wind: Vec3::ZERO,
            speed: 1.0,
        }
    }
}

/// Normale d'une face dans le repère de l'objet.
#[must_use]
pub fn face_normal(face: usize) -> Vec3 {
    let axis = [Vec3::X, Vec3::Y, Vec3::Z][(face / 2).min(2)];
    if face % 2 == 1 { axis } else { -axis }
}

/// Pluie de chaque jour, gardée une fois calculée : cinq cents objets vivent le même temps.
#[derive(Debug, Clone, Default)]
pub struct Days {
    climate: Climate,
    latitude: f32,
    first: i64,
    rain: Vec<f32>,
}

/// Jours gardés au plus : deux siècles.
const KEPT: usize = 73_000;

impl Days {
    /// Temps d'un climat vu d'une latitude.
    #[must_use]
    pub fn new(climate: Climate, latitude: f32) -> Self {
        Self {
            climate,
            latitude,
            first: 0,
            rain: Vec::new(),
        }
    }

    /// Climat et latitude d'où viennent ces jours. L'état de la neige, qui change chaque jour,
    /// ne compte pas.
    #[must_use]
    pub fn matches(&self, climate: &Climate, latitude: f32) -> bool {
        let known = |c: &Climate| {
            (
                c.temperature,
                c.yearly_swing,
                c.rain,
                c.rainy_days,
                c.summer_rain,
                c.seed,
            )
        };
        self.latitude == latitude && known(&self.climate) == known(climate)
    }

    /// Part de jours de pluie.
    #[must_use]
    pub fn rainy(&self) -> f64 {
        f64::from(self.climate.rainy_days)
    }

    /// Pluie du jour `day` (mm).
    pub fn rain(&mut self, day: i64) -> f32 {
        let compute = |s: &Self, d: i64| weather_of(&s.climate, s.latitude, d, 0.0).rain;
        let last = self.first + self.rain.len() as i64;
        if self.rain.is_empty() || day < self.first || day > last + KEPT as i64 {
            self.first = day;
            self.rain.clear();
        } else if self.rain.len() > KEPT {
            self.rain.drain(..KEPT / 2);
            self.first += (KEPT / 2) as i64;
            if day < self.first {
                return compute(self, day);
            }
        }
        while self.first + self.rain.len() as i64 <= day {
            let next = compute(self, self.first + self.rain.len() as i64);
            self.rain.push(next);
        }
        self.rain[(day - self.first) as usize]
    }
}

/// Ce que devient le dépôt d'une face : `après = gardé × avant + ajouté`.
#[derive(Clone, Copy)]
struct Deposit {
    kept: f64,
    added: f64,
}

impl Deposit {
    /// `gain` par jour, emporté au taux `rate` (par jour), pendant `days`.
    fn pass(&mut self, gain: f64, rate: f64, days: f64) {
        let kept = (-rate * days).exp();
        let fresh = if rate * days > 1e-9 {
            gain * (1.0 - kept) / rate
        } else {
            gain * days
        };
        self.kept *= kept;
        self.added = self.added * kept + fresh;
    }
}

/// Fait vivre l'objet jusqu'à la date `to` (jours de [`YearClock`]).
pub fn advance(wear: &mut Wear, site: &Site, days: &mut Days, to: f64) {
    if !to.is_finite() {
        return;
    }
    if wear.day < 0.0 || wear.day > to {
        // Jamais datée, ou date de la scène reculée : on repart d'ici.
        wear.day = to;
        return;
    }
    let open = site.shelter == Shelter::Open;
    let speed = site.speed.max(0.0);
    let per_day = laws::dose_per_year(wear.tarnish, &site.air) / YEAR * speed;
    // Sous un toit, la pluie ne lave ni ne mouille plus : moitié moins (choix).
    let per_day = if site.shelter == Shelter::Roof {
        per_day * 0.5
    } else {
        per_day
    };
    // Le soleil cuit la peinture dehors ; à l'ombre d'un toit elle tient trois fois plus.
    let chalk_day = speed / (site.air.paint_years * YEAR * if open { 1.0 } else { 3.0 });

    let faces: [(f64, f64); 6] = std::array::from_fn(|f| {
        let n = site.rotation * face_normal(f);
        let facing = 1.0 - 0.5 * n.dot(site.wind);
        (
            f64::from(dust_on(n.y) * facing) * site.air.dust * speed,
            f64::from(rain_on(n.y)) * speed,
        )
    });
    let mut dust = [Deposit {
        kept: 1.0,
        added: 0.0,
    }; 6];
    let mut rained = 0.0;
    let (mut dose, mut chalk, mut now) = (0.0f64, 0.0f64, wear.day);
    let rainy = days.rainy();
    while now < to {
        let end = (now.floor() + 1.0).min(to);
        let span = end - now;
        let rain = f64::from(days.rain(now.floor() as i64));
        let weight = if open {
            wetness_weight(rain > 0.0, rainy)
        } else {
            1.0
        };
        dose += per_day * weight * span;
        chalk += chalk_day * span;
        let rain = if open { rain } else { 0.0 };
        rained += rain * span;
        for (d, (gain, share)) in dust.iter_mut().zip(&faces) {
            d.pass(*gain, rain * share / f64::from(DUST_RAIN), span);
        }
        now = end;
    }
    wear.day = to;
    wear.dose = (f64::from(wear.dose) + dose) as f32;
    if wear.coat > 0.0 {
        wear.chalk = (f64::from(wear.chalk) + chalk) as f32;
    }
    for (f, (d, (_, share))) in dust.iter().zip(&faces).enumerate() {
        let mud = (-rained * share / f64::from(MUD_RAIN)).exp() as f32;
        for i in f * WEAR_FACE..(f + 1) * WEAR_FACE {
            wear.map.dust[i] =
                ((f64::from(wear.map.dust[i]) * d.kept + d.added) as f32).min(MOST_DUST);
            wear.map.mud[i] = faint(wear.map.mud[i] * mud);
        }
    }
    state::refresh_strength(wear);
}

/// Au-delà, la poussière glisse d'elle-même (g/m², choix).
pub const MOST_DUST: f32 = 150.0;

/// Une trace qu'on ne voit plus n'existe plus : la sauvegarde reste courte.
pub(crate) fn faint(v: f32) -> f32 {
    if v < 0.01 { 0.0 } else { v }
}

/// Fait vivre l'objet pendant les `years` dernières années.
pub fn live(wear: &mut Wear, site: &Site, days: &mut Days, years: f64, now: f64) {
    let years = years.clamp(0.0, 1000.0);
    wear.day = (now - years * YEAR).max(0.0);
    let to = wear.day + years * YEAR;
    advance(wear, site, days, to);
    wear.day = now;
}

/// Date de la scène, si ses jours passent.
#[must_use]
pub fn running(clock: Option<&YearClock>) -> Option<f64> {
    clock.filter(|c| c.seconds_per_day > 0.0).map(|c| c.day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::{Tarnish, WearPlace};

    fn plate() -> Wear {
        Wear {
            tarnish: Tarnish::Rust,
            wall: 5.0,
            day: 7300.0,
            ..Wear::default()
        }
    }

    #[test]
    fn a_first_year_on_bare_steel_is_the_iso_loss() {
        for place in [WearPlace::Countryside, WearPlace::City, WearPlace::Coast] {
            let site = Site::open(Air::of(place));
            let mut wear = plate();
            advance(&mut wear, &site, &mut Days::default(), 7665.0);
            let expected = laws::first_year(Tarnish::Rust, &site.air) as f32;
            let got = state::summary(&wear).loss;
            // La pluie tirée au sort s'écarte un peu de sa moyenne.
            assert!((got / expected - 1.0).abs() < 0.05, "{got} pour {expected}");
        }
    }

    #[test]
    fn living_day_by_day_or_catching_up_is_the_same() {
        let site = Site::open(Air::of(WearPlace::Coast));
        let car = Wear {
            coat: 105.0,
            wall: 0.8,
            ..plate()
        };
        let (mut live, mut late) = (car.clone(), car);
        live.map.mud.fill(300.0);
        late.map.mud.fill(300.0);
        let mut days = Days::default();
        let mut at = 7300.0;
        while at < 7300.0 + 5.0 * YEAR {
            at += 0.37;
            advance(&mut live, &site, &mut days, at);
        }
        advance(&mut late, &site, &mut Days::default(), at);
        let close = |a: f32, b: f32| (a - b).abs() <= 0.01 * a.abs().max(b.abs()) + 1e-3;
        assert!(close(live.dose, late.dose) && close(live.chalk, late.chalk));
        for i in 0..live.map.dust.len() {
            assert!(close(live.map.dust[i], late.map.dust[i]), "case {i}");
            assert!(close(live.map.mud[i], late.map.mud[i]), "case {i}");
        }
        let (a, b) = (state::summary(&live), state::summary(&late));
        assert!(close(a.tarnished, b.tarnished) && close(a.strength, b.strength));
    }

    #[test]
    fn dust_stays_under_a_roof_and_leaves_with_the_rain() {
        let mut open = Site::open(Air::of(WearPlace::Countryside));
        let mut washed = plate();
        advance(&mut washed, &open, &mut Days::default(), 7665.0);
        open.shelter = Shelter::Roof;
        let mut barn = plate();
        advance(&mut barn, &open, &mut Days::default(), 7665.0);
        let top = 3 * WEAR_FACE;
        assert!(
            (barn.map.dust[top] - 7.3).abs() < 0.05,
            "{}",
            barn.map.dust[top]
        );
        assert!(washed.map.dust[top] < 0.5);
        // Le dessous est abrité de la pluie, le dessus reçoit le plus de poussière à l'abri.
        assert!(barn.map.dust[top] > 3.0 * barn.map.dust[0]);
        assert!(washed.map.dust[2 * WEAR_FACE] > 0.3);
    }

    #[test]
    fn a_clock_set_back_does_not_undo_the_wear() {
        let site = Site::open(Air::of(WearPlace::City));
        let mut wear = plate();
        advance(&mut wear, &site, &mut Days::default(), 7400.0);
        let dose = wear.dose;
        advance(&mut wear, &site, &mut Days::default(), 100.0);
        assert_eq!((wear.dose, wear.day), (dose, 100.0));
    }
}
