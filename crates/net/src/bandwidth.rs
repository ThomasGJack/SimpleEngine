//! **Budget d'octets par client** et mesures de bande passante (phase 35).
//!
//! Chaque client (ou bot) a un seau à jetons : `bytes_per_sec / tick_rate` octets
//! ajoutés à chaque tick, plafonnés à [`BURST_TICKS`] ticks d'avance. Les messages
//! obligatoires (disparitions, joueur local) peuvent mettre le seau en négatif : la dette
//! est remboursée en envoyant moins d'entités aux ticks suivants. Sur une seconde, un
//! client ne reçoit donc jamais plus que son budget (+ la petite avance).
//!
//! [`BandwidthStats`] garde, sur la dernière seconde, les octets avant/après compression et
//! le nombre d'entités envoyées : outil MCP `bandwidth_report`.

use serde::Serialize;

/// Budget par défaut d'un client (octets/s, surcoût des paquets compris) : 8000 o/s,
/// sous l'objectif de 10 Ko/s de la phase 35.
pub const DEFAULT_CLIENT_BUDGET: u32 = 8000;
/// Budget minimal accepté (doit couvrir l'en-tête + le joueur local à chaque tick).
pub const MIN_CLIENT_BUDGET: u32 = 2000;
/// Budget maximal accepté.
pub const MAX_CLIENT_BUDGET: u32 = 1_000_000;
/// Avance maximale du seau (en ticks de budget).
pub const BURST_TICKS: f64 = 2.0;

/// Seau à jetons d'un client.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandwidthBudget {
    /// Budget (octets/s).
    pub bytes_per_sec: u32,
    tokens: f64,
}

impl BandwidthBudget {
    /// Seau plein d'un tick.
    #[must_use]
    pub fn new(bytes_per_sec: u32) -> Self {
        Self {
            bytes_per_sec,
            tokens: 0.0,
        }
    }

    /// Ajoute la part d'un tick ; renvoie les octets disponibles pour ce tick (≥ 0).
    pub fn refill(&mut self, tick_rate: f64) -> usize {
        let per_tick = f64::from(self.bytes_per_sec) / tick_rate.max(1.0);
        self.tokens = (self.tokens + per_tick).min(per_tick * BURST_TICKS);
        self.available()
    }

    /// Octets disponibles maintenant (0 si en dette).
    #[must_use]
    pub fn available(&self) -> usize {
        self.tokens.max(0.0) as usize
    }

    /// Dépense `bytes` (peut mettre le seau en dette).
    pub fn spend(&mut self, bytes: usize) {
        self.tokens -= bytes as f64;
    }
}

/// Mesures de bande passante d'un client sur la dernière seconde (tampons circulaires).
#[derive(Debug, Clone)]
pub struct BandwidthStats {
    raw: Vec<u32>,
    wire: Vec<u32>,
    entities: Vec<u32>,
    entity_bytes: Vec<u32>,
}

impl BandwidthStats {
    /// Tampons d'un tour (`ring` = ticks par seconde).
    #[must_use]
    pub fn new(ring: usize) -> Self {
        let ring = ring.max(1);
        Self {
            raw: vec![0; ring],
            wire: vec![0; ring],
            entities: vec![0; ring],
            entity_bytes: vec![0; ring],
        }
    }

    /// Enregistre un tick : octets avant compression, octets envoyés, entités envoyées dans
    /// l'instantané et octets de ces entrées.
    pub fn record(
        &mut self,
        tick: u32,
        raw: usize,
        wire: usize,
        entities: usize,
        entity_bytes: usize,
    ) {
        let i = tick as usize % self.raw.len();
        self.raw[i] = raw as u32;
        self.wire[i] = wire as u32;
        self.entities[i] = entities as u32;
        self.entity_bytes[i] = entity_bytes as u32;
    }

    /// Résumé de la dernière seconde.
    #[must_use]
    pub fn summary(&self) -> BandwidthSummary {
        let sum = |v: &[u32]| v.iter().map(|x| u64::from(*x)).sum::<u64>();
        let (raw, wire) = (sum(&self.raw), sum(&self.wire));
        let (entities, entity_bytes) = (sum(&self.entities), sum(&self.entity_bytes));
        BandwidthSummary {
            bytes_per_sec: wire,
            raw_bytes_per_sec: raw,
            compression_ratio: if wire == 0 {
                1.0
            } else {
                round2(raw as f64 / wire as f64)
            },
            entity_updates_per_sec: entities,
            bytes_per_entity: if entities == 0 {
                0.0
            } else {
                round2(entity_bytes as f64 / entities as f64)
            },
        }
    }
}

/// Résumé de la bande passante d'un client (dernière seconde).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct BandwidthSummary {
    /// Octets envoyés (après compression, surcoût des paquets compris).
    pub bytes_per_sec: u64,
    /// Octets avant compression.
    pub raw_bytes_per_sec: u64,
    /// `raw / envoyés`.
    pub compression_ratio: f64,
    /// Entités mises à jour par seconde dans les instantanés.
    pub entity_updates_per_sec: u64,
    /// Octets moyens par entité mise à jour (instantanés).
    pub bytes_per_entity: f64,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_limits_the_average() {
        let mut b = BandwidthBudget::new(8000);
        let mut sent = 0usize;
        for _ in 0..200 {
            let avail = b.refill(20.0);
            assert!(avail <= 800);
            // Le client essaie d'envoyer 1000 o par tick : il n'en a jamais plus que permis.
            let n = avail.max(90);
            b.spend(n);
            sent += n;
        }
        let per_sec = sent as f64 / 10.0;
        assert!(per_sec <= 8000.0 + 800.0, "{per_sec}");
        let mut stats = BandwidthStats::new(20);
        for t in 0..20 {
            stats.record(t, 900, 300, 50, 250);
        }
        let s = stats.summary();
        assert_eq!(s.bytes_per_sec, 6000);
        assert_eq!(s.compression_ratio, 3.0);
        assert_eq!(s.entity_updates_per_sec, 1000);
        assert_eq!(s.bytes_per_entity, 5.0);
    }
}
