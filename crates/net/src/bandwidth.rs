//! **Budget d'octets par client** et mesures de bande passante (phase 35).
//!
//! Chaque client (ou bot) a un seau à jetons : `bytes_per_sec / tick_rate` octets
//! ajoutés à chaque tick, plafonnés à [`BURST_TICKS`] ticks d'avance. Les messages
//! obligatoires (disparitions, joueur local) peuvent mettre le seau en négatif : la dette
//! est remboursée en envoyant moins d'entités aux ticks suivants. Sur une seconde, un
//! client ne reçoit donc jamais plus que son budget (+ la petite avance).
//!
//! Les apparitions ont leur propre compte ([`SpawnBudget`]) : elles prennent une part de
//! chaque tick, jamais celle des positions. Sans cela, cent véhicules qui apparaissent
//! endettaient le client de dix secondes, pendant lesquelles plus rien ne bougeait.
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
/// Dette maximale du seau (en secondes de budget).
const MAX_DEBT_SECS: f64 = 1.0;
/// Part d'un tick toujours laissée aux positions, même en dette.
const MOVES_FLOOR: f64 = 0.25;
/// Part d'un tick toujours laissée aux apparitions, même quand les en-têtes prennent tout.
const SPAWNS_FLOOR: f64 = 0.1;
/// Taille visée d'un lot d'apparitions (octets compressés) : un paquet réseau. Des entités
/// semblables groupées se compressent bien mieux qu'une par une.
const SPAWN_BATCH_BYTES: f64 = 1200.0;
/// Plafond d'apparitions par lot.
const MAX_SPAWNS_PER_BATCH: usize = 64;

/// Seau à jetons d'un client.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandwidthBudget {
    /// Budget (octets/s).
    pub bytes_per_sec: u32,
    tokens: f64,
    /// Octets du tick que le seau, déjà plein, n'a pas pu garder.
    unused: f64,
}

impl BandwidthBudget {
    /// Seau plein d'un tick.
    #[must_use]
    pub fn new(bytes_per_sec: u32) -> Self {
        Self {
            bytes_per_sec,
            tokens: 0.0,
            unused: 0.0,
        }
    }

    /// Ajoute la part d'un tick ; renvoie les octets disponibles pour ce tick (≥ 0).
    pub fn refill(&mut self, tick_rate: f64) -> usize {
        self.refill_scaled(tick_rate, 1.0)
    }

    /// Comme [`BandwidthBudget::refill`], budget multiplié par `factor` (contrôle de
    /// congestion, phase 100).
    pub fn refill_scaled(&mut self, tick_rate: f64, factor: f32) -> usize {
        let per_tick =
            f64::from(self.bytes_per_sec) * f64::from(factor.clamp(0.0, 1.0)) / tick_rate.max(1.0);
        let (tokens, full) = (self.tokens + per_tick, per_tick * BURST_TICKS);
        self.tokens = tokens.min(full);
        self.unused = (tokens - full).clamp(0.0, per_tick);
        self.available()
    }

    /// Octets disponibles maintenant (0 si en dette).
    #[must_use]
    pub fn available(&self) -> usize {
        self.tokens.max(0.0) as usize
    }

    /// Dépense `bytes` (peut mettre le seau en dette, d'une seconde au plus).
    pub fn spend(&mut self, bytes: usize) {
        self.tokens = (self.tokens - bytes as f64).max(-self.max_debt());
    }

    fn max_debt(&self) -> f64 {
        f64::from(self.bytes_per_sec) * MAX_DEBT_SECS
    }

    /// Octets gardés pour les positions à chaque tick, même en dette : un joueur qui reçoit
    /// trop de mises à jour voit quand même le monde bouger.
    #[must_use]
    pub fn moves_floor(&self, tick_rate: f64) -> usize {
        (f64::from(self.bytes_per_sec) * MOVES_FLOOR / tick_rate.max(1.0)) as usize
    }

    /// Octets gardés pour les apparitions à chaque tick : même sur une mauvaise connexion, ce
    /// qui entoure un joueur finit par lui arriver.
    #[must_use]
    pub fn spawns_floor(&self, tick_rate: f64) -> f64 {
        f64::from(self.bytes_per_sec) * SPAWNS_FLOOR / tick_rate.max(1.0)
    }
}

/// Compte des apparitions d'un client. Un lot part dès que le précédent est remboursé par la
/// part de chaque tick qui leur revient.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpawnBudget {
    credit: f64,
    /// Taille compressée moyenne d'une apparition, mesurée.
    cost: f64,
}

impl Default for SpawnBudget {
    fn default() -> Self {
        Self {
            credit: 0.0,
            cost: 100.0,
        }
    }
}

impl SpawnBudget {
    /// Prélève sur `budget` la part `share` (0 à 1) des octets libres du tick (`free`, hors
    /// en-têtes) s'il reste un lot à rembourser ou des apparitions en attente. Jamais moins que
    /// [`BandwidthBudget::spawns_floor`]. Les octets que personne n'utilise remboursent en plus :
    /// avec peu d'objets autour de lui, un joueur reçoit le lot suivant sans attendre.
    pub fn refill(
        &mut self,
        budget: &mut BandwidthBudget,
        tick_rate: f64,
        free: f64,
        share: f64,
        waiting: bool,
    ) {
        if !waiting && self.credit >= 0.0 {
            return;
        }
        let part = (free * share).max(budget.spawns_floor(tick_rate));
        self.credit = (self.credit + part + budget.unused).min(0.0);
        budget.tokens = (budget.tokens - part).max(-budget.max_debt());
    }

    /// Nombre d'apparitions qui peuvent partir ce tick.
    #[must_use]
    pub fn allowed(&self) -> usize {
        if self.credit < 0.0 {
            return 0;
        }
        self.batch()
    }

    /// Nombre d'apparitions d'un lot, dette comprise ou non.
    #[must_use]
    pub fn batch(&self) -> usize {
        ((SPAWN_BATCH_BYTES / self.cost.max(1.0)) as usize).clamp(1, MAX_SPAWNS_PER_BATCH)
    }

    /// Un lot de `count` apparitions vient de partir en `bytes` octets.
    pub fn spend(&mut self, count: usize, bytes: usize) {
        if count > 0 {
            self.credit -= bytes as f64;
            self.cost = 0.5 * self.cost + 0.5 * bytes as f64 / count as f64;
        }
    }
}

/// Mesures de bande passante d'un client sur la dernière seconde (tampons circulaires).
#[derive(Debug, Clone)]
pub struct BandwidthStats {
    raw: Vec<u32>,
    wire: Vec<u32>,
    entities: Vec<u32>,
    entity_bytes: Vec<u32>,
    /// Phase 100 : détail par tick (catégories, couches, économies).
    detail: Vec<TickDetail>,
}

/// Détail d'un tick d'envoi à un client (phase 100), pour `bandwidth_report`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TickDetail {
    /// Octets de l'instantané (après compression, surcoût compris).
    pub snapshot_bytes: u32,
    /// Octets des messages fiables (lot zstd).
    pub reliable_bytes: u32,
    /// Entités envoyées par couche d'intérêt (proche, visible, audible, périphérique).
    pub layer_entities: [u32; 4],
    /// Bits économisés par le delta par champ (entrées partielles au lieu de complètes).
    pub field_delta_saved_bits: u32,
    /// Octets JSON économisés par les correctifs (`patch`) au lieu des composants entiers.
    pub patch_saved_bytes: u32,
    /// Messages de mise à jour retenus pour être regroupés avec les suivants.
    pub held_updates: u32,
    /// Messages fiables envoyés ce tick (avant regroupement en lot).
    pub reliable_messages: u32,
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
            detail: vec![TickDetail::default(); ring],
        }
    }

    /// Enregistre le détail d'un tick (phase 100).
    pub fn record_detail(&mut self, tick: u32, detail: TickDetail) {
        let i = tick as usize % self.detail.len();
        self.detail[i] = detail;
    }

    /// Somme du détail sur la dernière seconde.
    #[must_use]
    pub fn detail_summary(&self) -> DetailSummary {
        let mut out = DetailSummary::default();
        for d in &self.detail {
            out.snapshot_bytes_per_sec += u64::from(d.snapshot_bytes);
            out.reliable_bytes_per_sec += u64::from(d.reliable_bytes);
            for (i, n) in d.layer_entities.iter().enumerate() {
                out.layer_updates_per_sec[i] += u64::from(*n);
            }
            out.field_delta_saved_bytes_per_sec += u64::from(d.field_delta_saved_bits);
            out.patch_saved_bytes_per_sec += u64::from(d.patch_saved_bytes);
            out.held_updates_per_sec += u64::from(d.held_updates);
            out.reliable_messages_per_sec += u64::from(d.reliable_messages);
        }
        out.field_delta_saved_bytes_per_sec = out.field_delta_saved_bytes_per_sec.div_ceil(8);
        out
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

/// Détail de la dernière seconde d'un client (phase 100).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct DetailSummary {
    /// Octets/s des instantanés.
    pub snapshot_bytes_per_sec: u64,
    /// Octets/s des messages fiables.
    pub reliable_bytes_per_sec: u64,
    /// Mises à jour d'entités par seconde et par couche : proche, visible, audible,
    /// périphérique.
    pub layer_updates_per_sec: [u64; 4],
    /// Octets/s économisés par le delta par champ des instantanés.
    pub field_delta_saved_bytes_per_sec: u64,
    /// Octets/s (JSON avant zstd) économisés par les correctifs de composants.
    pub patch_saved_bytes_per_sec: u64,
    /// Mises à jour retenues pour regroupement, par seconde.
    pub held_updates_per_sec: u64,
    /// Messages fiables par seconde (avant regroupement en lots).
    pub reliable_messages_per_sec: u64,
}

/// Contrôle de congestion d'un client (phase 100), d'après les pertes mesurées par
/// `renet2` : **diminution multiplicative** du débit quand les pertes dépassent
/// [`LOSS_HIGH`], **augmentation additive** quand elles redescendent sous [`LOSS_LOW`]
/// (principe AIMD de TCP). Le facteur multiplie le budget du client, entre
/// [`MIN_CONGESTION_FACTOR`] et 1. Évalué une fois par seconde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CongestionControl {
    factor: f32,
    ticks: u32,
}

/// Pertes au-delà desquelles le débit baisse.
pub const LOSS_HIGH: f64 = 0.05;
/// Pertes en dessous desquelles le débit remonte.
pub const LOSS_LOW: f64 = 0.01;
/// Facteur minimal (le client garde au moins 40 % de son budget).
pub const MIN_CONGESTION_FACTOR: f32 = 0.4;

impl Default for CongestionControl {
    fn default() -> Self {
        Self {
            factor: 1.0,
            ticks: 0,
        }
    }
}

impl CongestionControl {
    /// Facteur actuel (0,4 à 1).
    #[must_use]
    pub fn factor(&self) -> f32 {
        self.factor
    }

    /// Un tick de plus avec la perte mesurée `loss` (0 à 1) ; ajuste le facteur une fois
    /// toutes les `period` ticks. Renvoie le facteur.
    pub fn observe(&mut self, loss: f64, period: u32) -> f32 {
        self.ticks += 1;
        if self.ticks >= period.max(1) {
            self.ticks = 0;
            if loss > LOSS_HIGH {
                self.factor = (self.factor * 0.8).max(MIN_CONGESTION_FACTOR);
            } else if loss < LOSS_LOW {
                self.factor = (self.factor + 0.05).min(1.0);
            }
        }
        self.factor
    }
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
        stats.record_detail(
            3,
            TickDetail {
                snapshot_bytes: 200,
                reliable_bytes: 100,
                layer_entities: [1, 2, 3, 4],
                field_delta_saved_bits: 80,
                ..TickDetail::default()
            },
        );
        let d = stats.detail_summary();
        assert_eq!(d.snapshot_bytes_per_sec, 200);
        assert_eq!(d.layer_updates_per_sec, [1, 2, 3, 4]);
        assert_eq!(d.field_delta_saved_bytes_per_sec, 10);
    }

    #[test]
    fn a_hundred_arrivals_never_starve_the_moves() {
        // Cent véhicules à 600 octets l'un, à 8 Ko/s et 20 Hz, 169 octets d'en-têtes par tick.
        let (mut budget, mut spawns) = (BandwidthBudget::new(8000), SpawnBudget::default());
        let (mut waiting, mut spawned_at, mut total) = (100usize, None, 0usize);
        for tick in 0..20 * 60 {
            budget.refill(20.0);
            spawns.refill(&mut budget, 20.0, 400.0 - 169.0, 0.25, waiting > 0);
            let count = spawns.allowed().min(waiting);
            waiting -= count;
            spawns.spend(count, count * 600);
            let moves = budget.available().saturating_sub(169);
            assert!(
                moves >= 150,
                "tick {tick} : {moves} octets pour les positions"
            );
            budget.spend(169 + moves);
            total += count * 600 + 169 + moves;
            if waiting == 0 {
                spawned_at.get_or_insert(tick);
            }
        }
        assert!(spawned_at.is_some(), "encore {waiting} en attente");
        assert!(total <= 8000 * 60 + 2000, "{total} octets en une minute");
    }

    /// Connexion qui perd des paquets (256 octets par tick) et conducteur d'un gros véhicule (371
    /// octets d'en-têtes) : rien ne reste libre, les apparitions avancent quand même.
    #[test]
    fn arrivals_go_on_when_headers_take_everything() {
        let (mut budget, mut spawns) = (BandwidthBudget::new(8000), SpawnBudget::default());
        spawns.spend(5, 430);
        let ticks = (0..)
            .take_while(|_| {
                budget.refill_scaled(20.0, 0.64);
                spawns.refill(&mut budget, 20.0, 256.0 - 371.0, 0.25, true);
                spawns.allowed() == 0
            })
            .count();
        assert!(ticks <= 20, "{ticks} ticks avant le lot suivant");
    }

    /// Deux joueurs seuls sur une route : presque tout le budget reste libre, et la dette d'une
    /// voiture de 5 000 octets ne doit pas cacher quatre secondes celle d'en face.
    #[test]
    fn a_quiet_place_repays_a_big_arrival_quickly() {
        let (mut budget, mut spawns) = (BandwidthBudget::new(8000), SpawnBudget::default());
        let (mut ticks, mut total) = (0, 5000);
        spawns.spend(1, 5000);
        while spawns.allowed() == 0 {
            budget.refill(20.0);
            spawns.refill(&mut budget, 20.0, 400.0 - 169.0, 0.25, true);
            budget.spend(180);
            (ticks, total) = (ticks + 1, total + 180);
        }
        assert!(ticks <= 30, "{ticks} ticks avant le lot suivant");
        assert!(
            total <= ticks * 400 + 800,
            "{total} octets en {ticks} ticks"
        );
    }

    #[test]
    fn debt_is_repaid_within_a_second() {
        let mut b = BandwidthBudget::new(8000);
        b.refill(20.0);
        b.spend(100_000);
        assert!(b.moves_floor(20.0) >= 100);
        let ticks = (0..).take_while(|_| b.refill(20.0) == 0).count();
        assert!(ticks <= 20, "{ticks} ticks sans budget");
    }

    #[test]
    fn congestion_backs_off_then_recovers() {
        let mut c = CongestionControl::default();
        for _ in 0..20 * 5 {
            c.observe(0.2, 20);
        }
        let low = c.factor();
        assert!(low < 0.4 + 1e-6, "{low}");
        let mut b = BandwidthBudget::new(10_000);
        let avail = b.refill_scaled(20.0, low);
        assert!(avail <= 200, "{avail}");
        for _ in 0..20 * 20 {
            c.observe(0.0, 20);
        }
        assert!((c.factor() - 1.0).abs() < 1e-6);
        // Pertes moyennes : le facteur ne bouge pas.
        let mut m = CongestionControl::default();
        m.observe(0.03, 1);
        assert_eq!(m.factor(), 1.0);
    }
}
