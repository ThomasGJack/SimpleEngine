//! Un code ne se devine pas : essais comptés par réseau et pour tout le relais.
//!
//! Six caractères font 729 millions de codes. Deux barrières rendent l'essai au hasard inutile :
//!
//! 1. chaque réseau a droit à quelques erreurs, puis attend de plus en plus longtemps ;
//! 2. si les erreurs affluent de partout, le relais passe **en alerte** : un code tapé à la main
//!    demande l'accord de l'hôte. Un code trouvé par hasard n'ouvre alors plus rien.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::Duration;

/// Erreurs permises d'affilée depuis un réseau : le temps de relire un code mal noté.
const FREE_ERRORS: u32 = 8;
/// Première attente, doublée à chaque erreur suivante.
const FIRST_WAIT: Duration = Duration::from_secs(15);
const LONGEST_WAIT: Duration = Duration::from_secs(3_600);
/// Un réseau sans erreur depuis ce délai repart à zéro.
const FORGET: Duration = Duration::from_secs(3_600);
/// Erreurs de tout le relais admises d'un coup, puis par seconde.
const SHARED_BURST: f64 = 60.0;
const SHARED_PER_SECOND: f64 = 0.5;
/// Durée de l'alerte après la dernière affluence.
const ALERT: Duration = Duration::from_secs(900);
/// Réseaux suivis, au plus.
const NETWORKS: usize = 200_000;

/// Seau percé : `burst` d'un coup, puis `rate` par seconde.
#[derive(Debug, Clone)]
pub struct Bucket {
    left: f64,
    burst: f64,
    rate: f64,
    at: Duration,
}

impl Bucket {
    /// Seau plein.
    #[must_use]
    pub fn new(burst: f64, rate: f64) -> Self {
        Self {
            left: burst,
            burst,
            rate,
            at: Duration::ZERO,
        }
    }

    /// Prend `amount` s'il en reste assez.
    pub fn take(&mut self, amount: f64, now: Duration) -> bool {
        let passed = now.saturating_sub(self.at).as_secs_f64();
        self.at = self.at.max(now);
        self.left = (self.left + passed * self.rate).min(self.burst);
        let enough = self.left >= amount;
        if enough {
            self.left -= amount;
        }
        enough
    }
}

/// Réseau d'une adresse : une adresse IPv4, ou les 56 premiers bits d'une IPv6 (un abonné en
/// reçoit des milliards).
#[must_use]
pub fn network_of(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let mut bytes = v6.octets();
                bytes[7..].fill(0);
                IpAddr::from(bytes)
            }
        },
    }
}

#[derive(Debug, Clone, Copy)]
struct Errors {
    count: u32,
    last: Duration,
    until: Duration,
}

/// Essais ratés de tous les réseaux.
#[derive(Debug)]
pub struct Attempts {
    networks: HashMap<IpAddr, Errors>,
    shared: Bucket,
    alert_until: Duration,
}

impl Default for Attempts {
    fn default() -> Self {
        Self {
            networks: HashMap::new(),
            shared: Bucket::new(SHARED_BURST, SHARED_PER_SECOND),
            alert_until: Duration::ZERO,
        }
    }
}

impl Attempts {
    /// Ce réseau peut-il essayer un code ? Sinon, l'attente.
    ///
    /// # Errors
    /// Durée avant le prochain essai.
    pub fn check(&self, ip: IpAddr, now: Duration) -> Result<(), Duration> {
        match self.networks.get(&network_of(ip)) {
            Some(e) if e.until > now => Err(e.until - now),
            _ => Ok(()),
        }
    }

    /// Note un code inconnu.
    pub fn failed(&mut self, ip: IpAddr, now: Duration) {
        if !self.shared.take(1.0, now) {
            self.alert_until = now + ALERT;
        }
        if self.networks.len() >= NETWORKS {
            self.networks
                .retain(|_, e| now.saturating_sub(e.last) < FORGET || e.until > now);
        }
        let errors = self.networks.entry(network_of(ip)).or_insert(Errors {
            count: 0,
            last: now,
            until: Duration::ZERO,
        });
        if now.saturating_sub(errors.last) >= FORGET {
            errors.count = 0;
        }
        errors.count += 1;
        errors.last = now;
        if errors.count >= FREE_ERRORS {
            let wait = FIRST_WAIT * 2u32.pow((errors.count - FREE_ERRORS).min(10));
            errors.until = now + wait.min(LONGEST_WAIT);
        }
    }

    /// Des codes sont essayés au hasard en ce moment : l'accord de l'hôte est demandé.
    #[must_use]
    pub fn on_alert(&self, now: Duration) -> bool {
        self.alert_until > now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_friend_who_mistypes_is_not_punished_but_a_robot_is() {
        let (mut attempts, ip) = (Attempts::default(), IpAddr::from([203, 0, 113, 9]));
        let now = Duration::from_secs(10);
        for _ in 0..FREE_ERRORS - 1 {
            attempts.failed(ip, now);
            assert!(attempts.check(ip, now).is_ok());
        }
        attempts.failed(ip, now);
        assert_eq!(attempts.check(ip, now), Err(FIRST_WAIT));
        assert!(attempts.check(IpAddr::from([203, 0, 113, 10]), now).is_ok());
        attempts.failed(ip, now + FIRST_WAIT);
        assert_eq!(attempts.check(ip, now + FIRST_WAIT), Err(FIRST_WAIT * 2));
        assert!(!attempts.on_alert(now));
        // Une heure plus tard, tout est oublié.
        let later = now + FORGET * 2;
        attempts.failed(ip, later);
        assert!(attempts.check(ip, later).is_ok());
    }

    #[test]
    fn a_crowd_of_robots_raises_the_alert() {
        let mut attempts = Attempts::default();
        let now = Duration::from_secs(1);
        for i in 0..200u8 {
            attempts.failed(IpAddr::from([198, 51, 100, i]), now);
        }
        assert!(attempts.on_alert(now) && !attempts.on_alert(now + ALERT));
    }

    #[test]
    fn a_whole_ipv6_home_counts_as_one() {
        let home = |last: u16| IpAddr::from([0x2001, 0xdb8, 1, 0x2200, 0, 0, 0, last]);
        assert_eq!(network_of(home(1)), network_of(home(2)));
        let mapped = "::ffff:203.0.113.9".parse().unwrap();
        assert_eq!(network_of(mapped), IpAddr::from([203, 0, 113, 9]));
    }
}
