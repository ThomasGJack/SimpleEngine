//! Mesures du serveur (outil MCP `server_metrics`, bilan console).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::GameServer;

/// Nombre de ticks pris en compte dans les moyennes (5 s à 20 Hz).
const WINDOW: usize = 100;

/// Durées des derniers ticks.
#[derive(Debug, Clone)]
pub struct TickMetrics {
    target_hz: f64,
    durations: VecDeque<Duration>,
    stamps: VecDeque<Instant>,
    total: u64,
    overruns: u64,
    interval: TickInterval,
}

/// Ticks d'un intervalle, voir [`TickMetrics::take_interval`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TickInterval {
    /// Ticks exécutés.
    pub ticks: u64,
    /// Dont plus longs que le pas.
    pub late: u64,
    /// Durée totale.
    pub sum: Duration,
    /// Tick le plus long.
    pub worst: Duration,
}

impl TickInterval {
    /// Durée moyenne (ms).
    #[must_use]
    pub fn mean_ms(&self) -> f64 {
        if self.ticks == 0 {
            return 0.0;
        }
        self.sum.as_secs_f64() * 1000.0 / self.ticks as f64
    }
}

impl TickMetrics {
    /// Mesures pour une logique à `target_hz`.
    #[must_use]
    pub fn new(target_hz: f64) -> Self {
        Self {
            target_hz,
            durations: VecDeque::with_capacity(WINDOW),
            stamps: VecDeque::with_capacity(WINDOW),
            total: 0,
            overruns: 0,
            interval: TickInterval::default(),
        }
    }

    /// Note la durée d'un tick.
    pub fn record(&mut self, duration: Duration) {
        if self.durations.len() == WINDOW {
            self.durations.pop_front();
            self.stamps.pop_front();
        }
        self.durations.push_back(duration);
        self.stamps.push_back(Instant::now());
        self.total += 1;
        self.interval.ticks += 1;
        self.interval.sum += duration;
        self.interval.worst = self.interval.worst.max(duration);
        if duration.as_secs_f64() > 1.0 / self.target_hz {
            self.overruns += 1;
            self.interval.late += 1;
        }
    }

    /// Ticks depuis le dernier appel : aucun n'échappe à qui relève régulièrement.
    pub fn take_interval(&mut self) -> TickInterval {
        std::mem::take(&mut self.interval)
    }

    /// Durée moyenne (ms) sur la fenêtre.
    #[must_use]
    pub fn average_ms(&self) -> f64 {
        if self.durations.is_empty() {
            return 0.0;
        }
        let sum: Duration = self.durations.iter().sum();
        sum.as_secs_f64() * 1000.0 / self.durations.len() as f64
    }

    /// Durée maximale (ms) sur la fenêtre.
    #[must_use]
    pub fn max_ms(&self) -> f64 {
        self.durations
            .iter()
            .max()
            .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
    }

    /// Fréquence réellement tenue (Hz) sur la fenêtre.
    #[must_use]
    pub fn measured_hz(&self) -> f64 {
        match (self.stamps.front(), self.stamps.back()) {
            (Some(first), Some(last)) if self.stamps.len() > 1 => {
                let span = (*last - *first).as_secs_f64();
                if span > 0.0 {
                    (self.stamps.len() - 1) as f64 / span
                } else {
                    0.0
                }
            }
            _ => 0.0,
        }
    }

    /// Ticks exécutés depuis le démarrage.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Ticks plus longs que le pas (le serveur prend du retard).
    #[must_use]
    pub fn overruns(&self) -> u64 {
        self.overruns
    }
}

/// Résultat de `server_metrics`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ServerMetrics {
    /// Ticks exécutés.
    pub ticks: u64,
    /// Fréquence visée (Hz).
    pub tick_rate_target: f64,
    /// Fréquence tenue sur les 100 derniers ticks (Hz).
    pub tick_rate_measured: f64,
    /// Durée moyenne d'un tick (ms), entrées + logique + réplication.
    pub tick_ms_avg: f64,
    /// Durée maximale d'un tick sur la fenêtre (ms).
    pub tick_ms_max: f64,
    /// Ticks plus longs que le pas depuis le démarrage.
    pub tick_overruns: u64,
    /// Joueurs humains connectés.
    pub players: usize,
    /// Bots.
    pub bots: usize,
    /// Entités répliquées.
    pub entities: usize,
    /// Débit moyen par client (Ko/s), charge utile + surcoût estimé des paquets.
    pub kb_per_client_avg: f64,
    /// Débit du client le plus servi (Ko/s).
    pub kb_per_client_max: f64,
    /// Débit sortant total estimé (Ko/s), bots compris.
    pub kb_total: f64,
    /// Objectifs CLAUDE.md : tick moyen < 25 ms et < 20 Ko/s par client.
    pub within_targets: bool,
    /// Sauvegarde des joueurs (phase 10), `null` si elle n'est pas branchée.
    pub persistence: Option<crate::PersistMetrics>,
    /// Monde modifiable (phase 29) : objets, bots bâtisseurs, sauvegarde.
    pub building: crate::BuildingMetrics,
}

impl ServerMetrics {
    /// Relève les mesures de `server`.
    #[must_use]
    pub fn collect(server: &GameServer) -> Self {
        let (avg, max) = server.net.bandwidth_per_viewer();
        let viewers = server.net.player_count() + server.net.bot_count();
        let tick_ms_avg = server.ticks.average_ms();
        let kb_per_client_avg = avg / 1000.0;
        let kb_per_client_max = f64::from(max) / 1000.0;
        Self {
            ticks: server.ticks.total(),
            tick_rate_target: server.net.config().tick_rate,
            tick_rate_measured: round2(server.ticks.measured_hz()),
            tick_ms_avg: round2(tick_ms_avg),
            tick_ms_max: round2(server.ticks.max_ms()),
            tick_overruns: server.ticks.overruns(),
            players: server.net.player_count(),
            bots: server.net.bot_count(),
            entities: server.net.entity_count(),
            kb_per_client_avg: round2(kb_per_client_avg),
            kb_per_client_max: round2(kb_per_client_max),
            kb_total: round2(kb_per_client_avg * viewers as f64),
            within_targets: tick_ms_avg < 25.0 && kb_per_client_max < 20.0,
            persistence: server.persistence.as_ref().map(crate::Persistence::metrics),
            building: server.building.metrics(&server.engine.world),
        }
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_and_overruns() {
        let mut m = TickMetrics::new(20.0);
        m.record(Duration::from_millis(10));
        m.record(Duration::from_millis(60));
        assert!((m.average_ms() - 35.0).abs() < 1e-9);
        assert!((m.max_ms() - 60.0).abs() < 1e-9);
        assert_eq!(m.overruns(), 1);
        assert_eq!(m.total(), 2);
    }
}
