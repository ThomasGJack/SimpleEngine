//! Heure UTC sans dépendance : conversion secondes Unix ↔ date civile (algorithme de
//! Howard Hinnant, valable pour toutes les dates du calendrier grégorien proleptique).

use std::time::{SystemTime, UNIX_EPOCH};

/// Secondes Unix actuelles (UTC).
#[must_use]
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Date et heure civiles UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    /// Année.
    pub year: i64,
    /// Mois (1 à 12).
    pub month: u32,
    /// Jour (1 à 31).
    pub day: u32,
    /// Heure (0 à 23).
    pub hour: u32,
    /// Minute (0 à 59).
    pub minute: u32,
    /// Seconde (0 à 59).
    pub second: u32,
}

impl Civil {
    /// Date civile UTC d'un instant Unix.
    #[must_use]
    pub fn from_unix(unix: i64) -> Self {
        let days = unix.div_euclid(86_400);
        let secs = unix.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        // Toutes ces valeurs sont bornées (jour ≤ 31, mois ≤ 12, secondes < 86 400).
        let small = |v: i64| u32::try_from(v).unwrap_or(0);
        Self {
            year,
            month: small(month),
            day: small(day),
            hour: small(secs / 3600),
            minute: small(secs % 3600 / 60),
            second: small(secs % 60),
        }
    }

    /// `20261219T040000Z` (en-tête `x-amz-date` de SigV4).
    #[must_use]
    pub fn amz_date(&self) -> String {
        format!(
            "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// `20261219` (portée de signature SigV4).
    #[must_use]
    pub fn amz_day(&self) -> String {
        format!("{:04}{:02}{:02}", self.year, self.month, self.day)
    }

    /// `20261219-040000` (nom d'archive, triable).
    #[must_use]
    pub fn stamp(&self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates() {
        let c = Civil::from_unix(0);
        assert_eq!((c.year, c.month, c.day, c.hour), (1970, 1, 1, 0));
        // 2015-08-30T12:36:00Z (suite de tests SigV4 d'AWS).
        let c = Civil::from_unix(1_440_938_160);
        assert_eq!(c.amz_date(), "20150830T123600Z");
        assert_eq!(c.amz_day(), "20150830");
        // 2024-02-29 (bissextile) 23:59:59.
        let c = Civil::from_unix(1_709_251_199);
        assert_eq!(c.stamp(), "20240229-235959");
        // Avant 1970.
        let c = Civil::from_unix(-1);
        assert_eq!(c.stamp(), "19691231-235959");
    }
}
