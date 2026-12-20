//! Redémarrages planifiés (phase 40) : `restart_schedule = ["04:00", "16:00"]` dans le
//! `.seserver`.
//!
//! Les heures sont en **UTC** par défaut (heure des serveurs et des conteneurs Docker) ;
//! `restart_utc_offset = "+01:00"` les décale d'un écart fixe (pas de changement d'heure
//! automatique : en France, "+01:00" l'hiver, "+02:00" l'été). Logique pure : l'instant
//! courant est toujours passé en argument, ce qui la rend testable.

use crate::DeployError;

/// Heure de la journée (`HH:MM`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DailyTime {
    /// Heure (0 à 23).
    pub hour: u8,
    /// Minute (0 à 59).
    pub minute: u8,
}

impl DailyTime {
    /// Lit `"HH:MM"` (ex. `"04:00"`, `"4:30"`).
    ///
    /// # Errors
    /// [`DeployError::Schedule`] si le format ou les bornes sont faux.
    pub fn parse(value: &str) -> Result<Self, DeployError> {
        let err = |reason: &str| DeployError::Schedule {
            value: value.to_owned(),
            reason: reason.to_owned(),
        };
        let (h, m) = value
            .trim()
            .split_once(':')
            .ok_or_else(|| err("il manque « : »"))?;
        let hour: u8 = h.parse().map_err(|_| err("heure non numérique"))?;
        let minute: u8 = m.parse().map_err(|_| err("minutes non numériques"))?;
        if hour > 23 {
            return Err(err("heure hors limites (0 à 23)"));
        }
        if minute > 59 || m.len() != 2 {
            return Err(err("minutes hors limites (00 à 59, deux chiffres)"));
        }
        Ok(Self { hour, minute })
    }

    fn seconds_of_day(self) -> i64 {
        i64::from(self.hour) * 3600 + i64::from(self.minute) * 60
    }

    /// `"04:00"`.
    #[must_use]
    pub fn label(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

/// Lit un écart UTC fixe : `"+01:00"`, `"-05:30"`, `"Z"` ou `""` (= UTC). En minutes.
///
/// # Errors
/// [`DeployError::Schedule`] si le format est faux ou l'écart dépasse 14 h.
pub fn parse_utc_offset(value: &str) -> Result<i32, DeployError> {
    let v = value.trim();
    if v.is_empty() || v.eq_ignore_ascii_case("z") || v.eq_ignore_ascii_case("utc") {
        return Ok(0);
    }
    let err = |reason: &str| DeployError::Schedule {
        value: value.to_owned(),
        reason: format!("{reason} (écart UTC attendu : \"+01:00\", \"-05:30\" ou \"Z\")"),
    };
    let (sign, rest) = match v.as_bytes().first() {
        Some(b'+') => (1, &v[1..]),
        Some(b'-') => (-1, &v[1..]),
        _ => return Err(err("signe + ou - manquant")),
    };
    let t = DailyTime::parse(rest).map_err(|_| err("écart illisible"))?;
    let minutes = i32::from(t.hour) * 60 + i32::from(t.minute);
    if minutes > 14 * 60 {
        return Err(err("écart supérieur à 14 h"));
    }
    Ok(sign * minutes)
}

/// Liste d'horaires quotidiens de redémarrage.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RestartSchedule {
    times: Vec<DailyTime>,
    utc_offset_minutes: i32,
}

impl RestartSchedule {
    /// Construit le planning depuis les champs du `.seserver`.
    ///
    /// # Errors
    /// [`DeployError::Schedule`] sur le premier horaire ou écart invalide.
    pub fn parse(times: &[String], utc_offset: &str) -> Result<Self, DeployError> {
        let mut parsed = times
            .iter()
            .map(|t| DailyTime::parse(t))
            .collect::<Result<Vec<_>, _>>()?;
        parsed.sort();
        parsed.dedup();
        Ok(Self {
            times: parsed,
            utc_offset_minutes: parse_utc_offset(utc_offset)?,
        })
    }

    /// `true` si aucun redémarrage n'est prévu.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.times.is_empty()
    }

    /// Horaires triés.
    #[must_use]
    pub fn times(&self) -> &[DailyTime] {
        &self.times
    }

    /// Prochain redémarrage strictement après `now` (secondes Unix) : `(instant, horaire)`.
    #[must_use]
    pub fn next_after(&self, now: i64) -> Option<(i64, DailyTime)> {
        let offset = i64::from(self.utc_offset_minutes) * 60;
        let local = now + offset;
        let day_start = local.div_euclid(86_400) * 86_400;
        // Aujourd'hui puis demain (heure locale du planning).
        [0_i64, 86_400]
            .iter()
            .flat_map(|d| {
                self.times
                    .iter()
                    .map(move |t| (day_start + d + t.seconds_of_day() - offset, *t))
            })
            .find(|(at, _)| *at > now)
    }
}

/// Redémarrage planifié à lancer maintenant.
#[derive(Debug, Clone, PartialEq)]
pub struct DueRestart {
    /// Secondes restantes avant l'arrêt (le compte à rebours annoncé aux joueurs).
    pub seconds_left: f32,
    /// Horaire concerné.
    pub time: DailyTime,
    /// Message pour les joueurs.
    pub message: String,
}

/// Suit le planning dans la boucle du serveur : signale chaque redémarrage une seule fois,
/// `warning` secondes avant l'horaire.
#[derive(Debug, Clone)]
pub struct RestartTracker {
    schedule: RestartSchedule,
    warning: i64,
    next: Option<(i64, DailyTime)>,
}

impl RestartTracker {
    /// `now` : instant de démarrage du serveur ; `warning_seconds` : durée du compte à
    /// rebours annoncé (bornée à 3600 s, comme la commande `update`).
    #[must_use]
    pub fn new(schedule: RestartSchedule, warning_seconds: u32, now: i64) -> Self {
        // Un serveur qui démarre à 03:58 pour un redémarrage à 04:00 ne se relance pas
        // aussitôt : le premier horaire visé est au moins `warning` secondes plus tard.
        let warning = i64::from(warning_seconds.min(3600));
        let next = schedule.next_after(now + warning);
        Self {
            schedule,
            warning,
            next,
        }
    }

    /// Prochain redémarrage prévu (secondes Unix, horaire).
    #[must_use]
    pub fn next(&self) -> Option<(i64, DailyTime)> {
        self.next
    }

    /// À appeler régulièrement ; `Some` quand le compte à rebours doit commencer.
    pub fn poll(&mut self, now: i64) -> Option<DueRestart> {
        let (at, time) = self.next?;
        if now < at - self.warning {
            return None;
        }
        self.next = self.schedule.next_after(at);
        let left = (at - now).max(0);
        Some(DueRestart {
            seconds_left: f32::from(u16::try_from(left).unwrap_or(u16::MAX)),
            time,
            message: format!("redémarrage planifié de {}", time.label()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-19 00:00:00 UTC.
    const DAY: i64 = 1_797_638_400;

    fn sched(times: &[&str], offset: &str) -> RestartSchedule {
        let times: Vec<String> = times.iter().map(|s| (*s).to_owned()).collect();
        RestartSchedule::parse(&times, offset).unwrap()
    }

    #[test]
    fn parse_errors_are_explicit() {
        assert_eq!(
            DailyTime::parse("4:05").unwrap(),
            DailyTime { hour: 4, minute: 5 }
        );
        for bad in ["24:00", "04:60", "0400", "aa:00", "04:5"] {
            let e = DailyTime::parse(bad).unwrap_err().to_string();
            assert!(e.contains(bad) && e.contains("HH:MM"), "{e}");
        }
        assert_eq!(parse_utc_offset("+02:00").unwrap(), 120);
        assert_eq!(parse_utc_offset("-05:30").unwrap(), -330);
        assert_eq!(parse_utc_offset("").unwrap(), 0);
        assert!(parse_utc_offset("02:00").is_err());
        assert!(parse_utc_offset("+15:00").is_err());
    }

    #[test]
    fn next_restart_today_tomorrow_and_offset() {
        let s = sched(&["16:00", "04:00", "04:00"], "");
        assert_eq!(s.times().len(), 2);
        // 03:00 → 04:00 le jour même.
        assert_eq!(s.next_after(DAY + 3 * 3600).unwrap().0, DAY + 4 * 3600);
        // Pile 04:00 → strictement après : 16:00.
        assert_eq!(s.next_after(DAY + 4 * 3600).unwrap().0, DAY + 16 * 3600);
        // 17:00 → 04:00 le lendemain.
        assert_eq!(
            s.next_after(DAY + 17 * 3600).unwrap().0,
            DAY + 86_400 + 4 * 3600
        );
        // 04:00 à Paris l'hiver (+01:00) = 03:00 UTC.
        let paris = sched(&["04:00"], "+01:00");
        assert_eq!(paris.next_after(DAY).unwrap().0, DAY + 3 * 3600);
        // -05:00 : 04:00 locale = 09:00 UTC ; à 23:00 UTC, la journée locale est encore
        // la veille (18:00) donc le prochain est 09:00 UTC le lendemain.
        let ny = sched(&["04:00"], "-05:00");
        assert_eq!(
            ny.next_after(DAY + 23 * 3600).unwrap().0,
            DAY + 86_400 + 9 * 3600
        );
        assert!(sched(&[], "").next_after(DAY).is_none());
    }

    #[test]
    fn tracker_fires_once_with_warning() {
        let s = sched(&["04:00"], "");
        let mut t = RestartTracker::new(s, 300, DAY + 3 * 3600);
        assert_eq!(t.next().unwrap().0, DAY + 4 * 3600);
        assert!(t.poll(DAY + 4 * 3600 - 301).is_none());
        let due = t.poll(DAY + 4 * 3600 - 300).unwrap();
        assert!((due.seconds_left - 300.0).abs() < f32::EPSILON);
        assert!(due.message.contains("04:00"), "{}", due.message);
        // Une seule fois ; le suivant est le lendemain.
        assert!(t.poll(DAY + 4 * 3600 - 299).is_none());
        assert_eq!(t.next().unwrap().0, DAY + 86_400 + 4 * 3600);
    }

    #[test]
    fn tracker_skips_restart_too_close_to_startup() {
        // Démarré à 03:58 avec 5 min d'avertissement : pas de relance immédiate.
        let s = sched(&["04:00"], "");
        let t = RestartTracker::new(s, 300, DAY + 4 * 3600 - 120);
        assert_eq!(t.next().unwrap().0, DAY + 86_400 + 4 * 3600);
    }
}
