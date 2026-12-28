//! Blocage progressif après des essais ratés.
//!
//! Trois compteurs : un compte depuis une adresse (5 essais), une adresse (20), un compte depuis
//! partout (200). Le dernier est large exprès : sinon, n'importe qui pourrait empêcher un
//! administrateur d'entrer en se trompant à sa place.

use std::collections::HashMap;
use std::net::IpAddr;

/// Attente maximale (s).
const MAX_WAIT: u64 = 3600;
/// Un compteur est oublié après ce temps sans essai raté.
const FORGET: u64 = 6 * 3600;
const MAX_KEYS: usize = 20_000;

#[derive(Default)]
struct Count {
    fails: u32,
    last: u64,
    until: u64,
}

#[derive(Default)]
pub struct Guard {
    counts: HashMap<String, Count>,
}

fn keys(name: &str, ip: IpAddr) -> [(String, u32); 3] {
    // Un abonné IPv6 a tout un préfixe /64 : on compte par préfixe.
    let ip = match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            format!("{:x}:{:x}:{:x}:{:x}", s[0], s[1], s[2], s[3])
        }
        IpAddr::V4(v4) => v4.to_string(),
    };
    let name = crate::sha256_hex(name.as_bytes());
    [
        (format!("{name}@{ip}"), 5),
        (format!("@{ip}"), 20),
        (name, 200),
    ]
}

impl Guard {
    /// Attente restante avant un nouvel essai.
    pub fn wait(&self, name: &str, ip: IpAddr, now: u64) -> Option<u64> {
        keys(name, ip)
            .iter()
            .filter_map(|(k, _)| self.counts.get(k))
            .map(|c| c.until.saturating_sub(now))
            .max()
            .filter(|w| *w > 0)
    }

    /// Note un essai, raté tant que [`Self::success`] n'a pas suivi. Compter avant de vérifier
    /// empêche une rafale d'essais simultanés de passer entre les mailles.
    pub fn attempt(&mut self, name: &str, ip: IpAddr, now: u64) {
        if self.counts.len() > MAX_KEYS {
            self.counts.retain(|_, c| c.last + FORGET > now);
        }
        if self.counts.len() > 2 * MAX_KEYS {
            self.counts.retain(|_, c| c.until > now);
        }
        for (key, limit) in keys(name, ip) {
            let c = self.counts.entry(key).or_default();
            if c.last + FORGET < now {
                *c = Count::default();
            }
            c.fails += 1;
            c.last = now;
            if c.fails >= limit {
                c.until = now + (30u64 << (c.fails - limit).min(7)).min(MAX_WAIT);
            }
        }
    }

    /// Retire l'essai qui vient d'être compté, sans effacer les précédents : le mot de passe
    /// était bon et il manque seulement le code du téléphone. Tout effacer ici permettrait
    /// d'essayer des codes sans fin.
    pub fn refund(&mut self, name: &str, ip: IpAddr) {
        for (k, _) in keys(name, ip) {
            if let Some(c) = self.counts.get_mut(&k) {
                c.fails = c.fails.saturating_sub(1);
            }
        }
    }

    /// Connexion réussie : le compte n'est plus bloqué depuis cette adresse.
    pub fn success(&mut self, name: &str, ip: IpAddr) {
        let [(pair, _), (from, _), (account, _)] = keys(name, ip);
        self.counts.remove(&pair);
        for k in [from, account] {
            if let Some(c) = self.counts.get_mut(&k) {
                c.fails = c.fails.saturating_sub(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocage_progressif_puis_oubli() {
        let (mut g, ip) = (Guard::default(), IpAddr::from([203, 0, 113, 9]));
        for _ in 0..4 {
            g.attempt("lea", ip, 100);
        }
        assert_eq!(g.wait("lea", ip, 100), None);
        g.attempt("lea", ip, 100);
        assert_eq!(g.wait("lea", ip, 100), Some(30));
        g.attempt("lea", ip, 130);
        assert_eq!(g.wait("lea", ip, 130), Some(60));
        for i in 0..20 {
            g.attempt("lea", ip, 200 + i);
        }
        assert_eq!(g.wait("lea", ip, 219), Some(MAX_WAIT));
        assert_eq!(g.wait("sam", IpAddr::from([203, 0, 113, 10]), 219), None);
        assert_eq!(
            g.wait("lea", IpAddr::from([203, 0, 113, 10]), 219),
            None,
            "la vraie Léa, ailleurs, peut entrer"
        );
        g.attempt("lea", ip, 219 + FORGET + 1);
        assert_eq!(g.wait("lea", ip, 219 + FORGET + 1), None);
    }

    #[test]
    fn une_adresse_qui_essaie_plusieurs_comptes() {
        let (mut g, ip) = (Guard::default(), IpAddr::from([203, 0, 113, 9]));
        for i in 0..20 {
            g.attempt(&format!("compte{i}"), ip, 100);
        }
        assert!(g.wait("autre", ip, 100).is_some());
        let v6 = |s: &str| s.parse::<IpAddr>().unwrap();
        for _ in 0..5 {
            g.attempt("sam", v6("2001:db8:1:2::1"), 100);
        }
        assert!(g.wait("sam", v6("2001:db8:1:2:ffff::9"), 100).is_some());
    }
}
