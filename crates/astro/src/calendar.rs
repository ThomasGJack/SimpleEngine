//! Dates du calendrier grégorien, temps des horloges et rotation de la Terre.

use std::f64::consts::TAU;

/// Jour julien du 1er janvier de l'an 0 à 0 h : jour 0 de `YearClock` quand un lieu est choisi.
pub const EPOCH: f64 = 1_721_059.5;

/// Jour du calendrier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    /// Année.
    pub year: i32,
    /// Mois (1 à 12).
    pub month: u32,
    /// Jour du mois (1 à 31).
    pub day: u32,
}

/// L'année a-t-elle un 29 février ?
fn leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

impl Date {
    /// Vérifie que le jour existe.
    ///
    /// # Errors
    /// Mois hors de 1 à 12, ou jour absent de ce mois.
    pub fn new(year: i32, month: u32, day: u32) -> Result<Self, String> {
        if !(1..=12).contains(&month) {
            return Err(format!("mois {month} : de 1 à 12 attendu"));
        }
        let last = Self::month_days(year, month);
        if !(1..=last).contains(&day) {
            return Err(format!(
                "jour {day} : ce mois ({month}/{year}) va de 1 à {last}"
            ));
        }
        Ok(Self { year, month, day })
    }

    /// Date écrite `AAAA-MM-JJ`.
    ///
    /// # Errors
    /// Autre écriture, ou jour qui n'existe pas.
    pub fn parse(text: &str) -> Result<Self, String> {
        let wrong = || format!("date « {text} » : attendu AAAA-MM-JJ, par exemple 2026-12-24");
        let mut parts = text.trim().splitn(3, '-');
        let mut next = || parts.next().ok_or_else(wrong);
        let (year, month, day) = (next()?, next()?, next()?);
        Self::new(
            year.parse().map_err(|_| wrong())?,
            month.parse().map_err(|_| wrong())?,
            day.parse().map_err(|_| wrong())?,
        )
    }

    /// Nombre de jours du mois.
    #[must_use]
    pub fn month_days(year: i32, month: u32) -> u32 {
        match month {
            2 => 28 + u32::from(leap(year)),
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    /// Nombre de jours de l'année.
    #[must_use]
    pub fn year_days(year: i32) -> u32 {
        365 + u32::from(leap(year))
    }

    /// Jours écoulés depuis le 1er janvier de l'an 0.
    #[must_use]
    pub fn number(self) -> i64 {
        // Années comptées depuis mars : le 29 février tombe en dernier.
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let of_era = y.rem_euclid(400);
        let month = i64::from(self.month + 9) % 12;
        let of_year = (153 * month + 2) / 5 + i64::from(self.day) - 1;
        era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year + 60
    }

    /// Date du jour `number` (voir [`Self::number`]).
    #[must_use]
    pub fn from_number(number: i64) -> Self {
        let z = number - 60;
        let era = z.div_euclid(146_097);
        let of_era = z.rem_euclid(146_097);
        let y = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * y + y / 4 - y / 100);
        let m = (5 * of_year + 2) / 153;
        let day = (of_year - (153 * m + 2) / 5 + 1) as u32;
        let month = if m < 10 { m + 3 } else { m - 9 } as u32;
        Self {
            year: (era * 400 + y + i64::from(month <= 2)) as i32,
            month,
            day,
        }
    }

    /// Jours écoulés depuis le 1er janvier de la même année.
    #[must_use]
    pub fn day_of_year(self) -> u32 {
        let first = Self {
            month: 1,
            day: 1,
            ..self
        };
        (self.number() - first.number()) as u32
    }

    /// Jour de la semaine (0 : lundi).
    #[must_use]
    pub fn weekday(self) -> u32 {
        (self.number() + 5).rem_euclid(7) as u32
    }
}

/// Écart (s) entre le temps des éphémérides et celui des horloges : la Terre ralentit. Valeurs
/// mesurées jusqu'en 2020, prévues ensuite.
#[must_use]
pub fn delta_t(ut: f64) -> f64 {
    const FIRST: f64 = 1900.0;
    const VALUES: [f64; 26] = [
        -2.0, 11.1, 21.6, 24.4, 24.4, 28.9, 33.1, 39.9, 50.5, 56.9, 63.8, 66.1, 69.4, 69.1, 69.7,
        71.4, 74.2, 78.1, 83.0, 88.9, 95.9, 104.0, 113.0, 123.1, 134.2, 146.3,
    ];
    let decades = ((ut - 2_451_544.5) / 365.2425 + 2000.0 - FIRST) / 10.0;
    let at = decades.clamp(0.0, (VALUES.len() - 1) as f64 - 1e-9);
    let i = at as usize;
    VALUES[i] + (VALUES[i + 1] - VALUES[i]) * (at - i as f64)
}

/// Angle (radians) dont la Terre a tourné sous les étoiles, à Greenwich, au jour julien `ut`.
#[must_use]
pub fn sidereal_angle(ut: f64) -> f64 {
    let d = ut - 2_451_545.0;
    let t = d / 36_525.0;
    // Les tours entiers sont ôtés d'abord : l'arrondi reste sous le millionième de degré.
    let turns = (d.rem_euclid(1.0) + 0.779_057_273_264 + 0.002_737_811_911_354_48 * d).fract();
    let precession = (0.014_506 + 4_612.156_534 * t + 1.391_581_7 * t * t) / 3600.0;
    (turns * TAU + precession.to_radians()).rem_euclid(TAU)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_there_and_back() {
        for number in (700_000..800_000)
            .step_by(17)
            .chain([0, 59, 60, 366, 146_097])
        {
            assert_eq!(Date::from_number(number).number(), number);
        }
        assert_eq!(Date::from_number(0), Date::new(0, 1, 1).unwrap());
        // 1er janvier 2000 : jour julien 2 451 544,5, un samedi.
        let y2k = Date::parse("2000-01-01").unwrap();
        assert_eq!(y2k.number() as f64 + EPOCH, 2_451_544.5);
        assert_eq!(y2k.weekday(), 5);
        assert_eq!(Date::parse("2028-12-31").unwrap().day_of_year(), 365);
        assert!(Date::parse("2027-02-29").unwrap_err().contains("28"));
        assert!(Date::parse("demain").unwrap_err().contains("AAAA-MM-JJ"));
    }
}
