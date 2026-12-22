//! Anti-triche côté serveur (phase 41).
//!
//! Le serveur est autoritaire : un client ne décide jamais de sa position ni de son
//! inventaire. Mais un script bogué, une faille de gameplay ou un client malveillant
//! peuvent quand même produire des états impossibles. Le [`CheatGuard`] **observe** chaque
//! joueur à chaque tick et signale :
//!
//! | Type | Ce qui est observé |
//! |---|---|
//! | `speed` | vitesse > `speed_factor` × vitesse du joueur, en moyenne sur 8 s (ou > 2,5 × sur un seul relevé) |
//! | `teleport` | saut de plus de `teleport_distance` m en un tick |
//! | `out_of_bounds` | position hors des limites du monde |
//! | `gold_gain` | or gagné trop vite (`gold_per_minute`) |
//! | `item_duplication` | objets apparus trop vite (`items_per_minute`) |
//! | `stat_tampering` | vie > vie max, valeur négative impossible |
//! | `action_rate` | compteur d'actions qui monte plus vite que `actions_per_second` |
//! | `input_flood` | plus de `inputs_per_second` paquets d'entrées par seconde |
//! | `malformed_packets` | messages réseau illisibles ou falsifiés |
//! | `impossible_action` | gestes ou tirs impossibles répétés (objet loin, tir venu du futur) |
//! | `chat_spam` | messages au-delà de la limite du chat |
//! | `toxic_chat` | message refusé par la modération |
//! | `admin_bruteforce` | jetons d'admin faux répétés |
//!
//! Chaque détection donne un « avertissement » au joueur ; à `ban_after` avertissements
//! en `strike_window` secondes, le serveur le bannit `auto_ban_seconds` (configurable,
//! 0 = jamais). L'IA lit les détections (outil `anticheat_reports`) et décide du reste.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Type de triche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum CheatKind {
    /// Trop rapide.
    Speed,
    /// Téléportation.
    Teleport,
    /// Hors du monde.
    OutOfBounds,
    /// Or gagné trop vite.
    GoldGain,
    /// Objets dupliqués.
    ItemDuplication,
    /// Stats impossibles.
    StatTampering,
    /// Actions trop rapides.
    ActionRate,
    /// Paquets d'entrées en rafale.
    InputFlood,
    /// Messages illisibles ou falsifiés.
    MalformedPackets,
    /// Spam du chat.
    ChatSpam,
    /// Message toxique.
    ToxicChat,
    /// Jetons d'admin faux répétés.
    AdminBruteforce,
    /// Gestes ou tirs impossibles : objet hors de portée, tir venu du futur (phase 141).
    ImpossibleAction,
}

impl CheatKind {
    /// Tous les types.
    pub const ALL: [Self; 13] = [
        Self::Speed,
        Self::Teleport,
        Self::OutOfBounds,
        Self::GoldGain,
        Self::ItemDuplication,
        Self::StatTampering,
        Self::ActionRate,
        Self::InputFlood,
        Self::MalformedPackets,
        Self::ChatSpam,
        Self::ToxicChat,
        Self::AdminBruteforce,
        Self::ImpossibleAction,
    ];

    /// Nom (`speed`, `teleport`…).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Speed => "speed",
            Self::Teleport => "teleport",
            Self::OutOfBounds => "out_of_bounds",
            Self::GoldGain => "gold_gain",
            Self::ItemDuplication => "item_duplication",
            Self::StatTampering => "stat_tampering",
            Self::ActionRate => "action_rate",
            Self::InputFlood => "input_flood",
            Self::MalformedPackets => "malformed_packets",
            Self::ChatSpam => "chat_spam",
            Self::ToxicChat => "toxic_chat",
            Self::AdminBruteforce => "admin_bruteforce",
            Self::ImpossibleAction => "impossible_action",
        }
    }
}

/// Réglages de l'anti-triche (section `[anticheat]` d'`admin.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GuardSettings {
    /// Activé.
    pub enabled: bool,
    /// Tolérance sur la vitesse du joueur.
    pub speed_factor: f32,
    /// Distance (m) au-delà de laquelle un déplacement d'un tick est une téléportation.
    pub teleport_distance: f32,
    /// Limites du monde `[xmin, ymin, xmax, ymax]` (plan de jeu) ; vide = aucune.
    pub bounds: Vec<f32>,
    /// Chemin de l'or dans `Data` (`inventaire.or`).
    pub gold_path: String,
    /// Or gagné par minute au-delà duquel c'est suspect.
    pub gold_per_minute: f64,
    /// Chemin de l'inventaire dans `Data` (objets = valeurs numériques hors or).
    pub items_path: String,
    /// Objets gagnés par minute au-delà duquel c'est suspect.
    pub items_per_minute: f64,
    /// Chemin de la vie dans `Data`.
    pub health_path: String,
    /// Chemin de la vie maximale dans `Data`.
    pub max_health_path: String,
    /// Chemin du compteur d'actions (attaques, récoltes…) dans `Data`.
    pub actions_path: String,
    /// Actions par seconde au maximum.
    pub actions_per_second: f64,
    /// Paquets d'entrées par seconde au maximum (le client en envoie un par tick).
    pub inputs_per_second: u32,
    /// Messages illisibles tolérés par minute.
    pub malformed_per_minute: u32,
    /// Gestes ou tirs impossibles tolérés par minute.
    pub impossible_actions_per_minute: u32,
    /// Jetons d'admin faux tolérés par minute.
    pub admin_failures_per_minute: u32,
    /// Avertissements avant le ban automatique (0 = jamais de ban automatique).
    pub ban_after: u32,
    /// Fenêtre de comptage des avertissements (s).
    pub strike_window: i64,
    /// Durée du ban automatique (s).
    pub auto_ban_seconds: i64,
}

impl Default for GuardSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            speed_factor: 1.5,
            teleport_distance: 8.0,
            bounds: Vec::new(),
            gold_path: "inventaire.or".into(),
            gold_per_minute: 5000.0,
            items_path: "inventaire".into(),
            items_per_minute: 200.0,
            health_path: "stats.vie".into(),
            max_health_path: "stats.vie_max".into(),
            actions_path: "stats.actions".into(),
            actions_per_second: 10.0,
            inputs_per_second: 60,
            malformed_per_minute: 5,
            impossible_actions_per_minute: 5,
            admin_failures_per_minute: 5,
            ban_after: 3,
            strike_window: 600,
            auto_ban_seconds: 3600,
        }
    }
}

/// Une détection.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Detection {
    /// Heure (secondes Unix).
    pub at: i64,
    /// Joueur.
    pub player: String,
    /// Type.
    pub kind: CheatKind,
    /// Explication lisible.
    pub detail: String,
    /// Valeur mesurée.
    pub value: f64,
    /// Seuil dépassé.
    pub threshold: f64,
}

/// Lit `a.b.c` dans un objet JSON.
#[must_use]
pub fn path_value<'a>(data: &'a Map<String, Value>, path: &str) -> Option<&'a Value> {
    let mut parts = path.split('.');
    let mut current = data.get(parts.next()?)?;
    for part in parts {
        current = current.get(part)?;
    }
    Some(current)
}

/// Durée (s) de la moyenne de vitesse. Après une coupure réseau, le serveur rejoue jusqu'à
/// 64 entrées en retard à deux par tick (2 × la vitesse pendant 2,8 s) : sur 8 s, ce
/// rattrapage honnête reste sous 1,5 ×, alors qu'un client accéléré y reste au-dessus.
const SPEED_WINDOW: f32 = 8.0;
/// Facteur au-delà duquel un seul relevé suffit : le rattrapage ne dépasse jamais 2 ×.
const BURST_FACTOR: f32 = 2.5;

#[derive(Debug, Default)]
struct PlayerTrack {
    last_pos: Option<(f32, f32)>,
    /// Relevés récents (durée, distance), pour la vitesse moyenne.
    steps: VecDeque<(f32, f32)>,
    /// Valeurs (heure, or, objets, actions) récentes pour les taux.
    economy: VecDeque<(f64, f64, f64, f64)>,
    inputs: VecDeque<(f64, u32)>,
    malformed: VecDeque<f64>,
    impossible: VecDeque<f64>,
    admin_failures: VecDeque<f64>,
    strikes: VecDeque<i64>,
    /// Dernière détection par type (une par type et par 10 s au plus).
    last: HashMap<CheatKind, i64>,
}

/// Anti-triche : observe, détecte, compte les avertissements.
#[derive(Debug)]
pub struct CheatGuard {
    /// Réglages.
    pub settings: GuardSettings,
    players: HashMap<String, PlayerTrack>,
    detections: VecDeque<Detection>,
}

/// Décision après une détection.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// La détection.
    pub detection: Detection,
    /// Avertissements du joueur dans la fenêtre.
    pub strikes: u32,
    /// `true` : le seuil de ban automatique est atteint.
    pub ban: bool,
}

fn trim_before<T>(q: &mut VecDeque<T>, keep: impl Fn(&T) -> bool) {
    while q.front().is_some_and(|x| !keep(x)) {
        q.pop_front();
    }
}

impl CheatGuard {
    /// Garde avec ces réglages.
    #[must_use]
    pub fn new(settings: GuardSettings) -> Self {
        Self {
            settings,
            players: HashMap::new(),
            detections: VecDeque::new(),
        }
    }

    fn track(&mut self, player: &str) -> &mut PlayerTrack {
        self.players.entry(player.to_lowercase()).or_default()
    }

    /// Enregistre une détection (dédoublonnée : une par type et par joueur toutes les 10 s).
    #[allow(clippy::too_many_arguments)]
    pub fn report(
        &mut self,
        now: i64,
        player: &str,
        kind: CheatKind,
        detail: String,
        value: f64,
        threshold: f64,
    ) -> Option<Verdict> {
        if !self.settings.enabled {
            return None;
        }
        let window = self.settings.strike_window;
        let ban_after = self.settings.ban_after;
        let track = self.track(player);
        if track.last.get(&kind).is_some_and(|t| now - t < 10) {
            return None;
        }
        track.last.insert(kind, now);
        track.strikes.push_back(now);
        trim_before(&mut track.strikes, |t| now - t < window);
        let strikes = track.strikes.len() as u32;
        let detection = Detection {
            at: now,
            player: player.to_owned(),
            kind,
            detail,
            value,
            threshold,
        };
        self.detections.push_back(detection.clone());
        while self.detections.len() > 1000 {
            self.detections.pop_front();
        }
        Some(Verdict {
            detection,
            strikes,
            ban: ban_after > 0 && strikes >= ban_after,
        })
    }

    /// Position du joueur ce tick (`dt` s depuis le précédent, `max_speed` m/s).
    pub fn observe_motion(
        &mut self,
        now: i64,
        player: &str,
        pos: (f32, f32),
        dt: f32,
        max_speed: f32,
    ) -> Vec<Verdict> {
        let s = self.settings.clone();
        let mut out = Vec::new();
        if let [x0, y0, x1, y1] = s.bounds[..]
            && (pos.0 < x0 || pos.0 > x1 || pos.1 < y0 || pos.1 > y1)
        {
            out.extend(self.report(
                now,
                player,
                CheatKind::OutOfBounds,
                format!(
                    "position ({:.1}, {:.1}) hors du monde [{x0}, {y0}] – [{x1}, {y1}]",
                    pos.0, pos.1
                ),
                0.0,
                0.0,
            ));
        }
        let last = self.track(player).last_pos.replace(pos);
        if let Some((lx, ly)) = last
            && dt > 0.0
        {
            let dist = (pos.0 - lx).hypot(pos.1 - ly);
            if dist > s.teleport_distance {
                out.extend(self.report(
                    now,
                    player,
                    CheatKind::Teleport,
                    format!(
                        "saut de {dist:.1} m en un tick (seuil {} m)",
                        s.teleport_distance
                    ),
                    f64::from(dist),
                    f64::from(s.teleport_distance),
                ));
            } else {
                let steps = &mut self.track(player).steps;
                steps.push_back((dt, dist));
                let mut span: f32 = steps.iter().map(|(t, _)| t).sum();
                while let Some((t, _)) = steps.front().copied()
                    && span - t >= SPEED_WINDOW
                {
                    span -= t;
                    steps.pop_front();
                }
                let burst = max_speed * s.speed_factor.max(BURST_FACTOR);
                let sustained = max_speed * s.speed_factor;
                let mean = steps.iter().map(|(_, d)| d).sum::<f32>() / span;
                let (speed, limit) = if span >= SPEED_WINDOW && mean > sustained {
                    (mean, sustained)
                } else {
                    (dist / dt, burst)
                };
                if speed > limit {
                    out.extend(self.report(
                        now,
                        player,
                        CheatKind::Speed,
                        format!("vitesse {speed:.1} m/s (max {limit:.1} m/s)"),
                        f64::from(speed),
                        f64::from(limit),
                    ));
                }
            }
        }
        out
    }

    /// Oublie la dernière position (réapparition, rollback, téléportation voulue par un
    /// script ou un admin).
    pub fn reset_motion(&mut self, player: &str) {
        let track = self.track(player);
        track.last_pos = None;
        track.steps.clear();
    }

    /// Le serveur a lui-même déplacé le joueur de `delta` (téléportation VR acceptée) : ce
    /// bout de trajet n'est pas compté, le reste du suivi continue.
    pub fn displace(&mut self, player: &str, delta: (f32, f32)) {
        if let Some(last) = &mut self.track(player).last_pos {
            last.0 += delta.0;
            last.1 += delta.1;
        }
    }

    /// Composant `Data` du joueur (inventaire, stats), `t` = heure en secondes (f64).
    pub fn observe_data(
        &mut self,
        now: i64,
        t: f64,
        player: &str,
        data: &Map<String, Value>,
    ) -> Vec<Verdict> {
        let s = self.settings.clone();
        let mut out = Vec::new();
        let num = |path: &str| path_value(data, path).and_then(Value::as_f64);
        let gold = num(&s.gold_path).unwrap_or(0.0);
        let gold_leaf = s
            .gold_path
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_owned();
        let items: f64 = path_value(data, &s.items_path)
            .and_then(Value::as_object)
            .map(|inv| {
                inv.iter()
                    .filter(|(k, _)| **k != gold_leaf)
                    .filter_map(|(_, v)| v.as_f64())
                    .sum()
            })
            .unwrap_or(0.0);
        let actions = num(&s.actions_path).unwrap_or(0.0);
        if let (Some(hp), Some(max)) = (num(&s.health_path), num(&s.max_health_path))
            && (hp > max || hp < 0.0 || max > 1.0e6)
        {
            out.extend(self.report(
                now,
                player,
                CheatKind::StatTampering,
                format!("vie {hp} pour un maximum de {max}"),
                hp,
                max,
            ));
        }
        if gold < 0.0 || items < 0.0 {
            out.extend(self.report(
                now,
                player,
                CheatKind::StatTampering,
                format!("inventaire négatif (or {gold}, objets {items})"),
                gold.min(items),
                0.0,
            ));
        }
        let track = self.track(player);
        track.economy.push_back((t, gold, items, actions));
        trim_before(&mut track.economy, |(tt, ..)| t - tt <= 60.0);
        let first = track.economy.front().copied();
        if let Some((t0, g0, i0, a0)) = first {
            // Taux sur la fenêtre, avec au moins 1 s d'écart pour un pic soudain.
            let span = (t - t0).max(1.0);
            let minutes = (span / 60.0).max(1.0 / 60.0);
            let gold_rate = (gold - g0) / minutes.max(1.0);
            if gold - g0 > s.gold_per_minute * minutes.max(1.0 / 6.0) && gold_rate > 0.0 {
                out.extend(self.report(
                    now,
                    player,
                    CheatKind::GoldGain,
                    format!(
                        "+{:.0} or en {span:.0} s (max {:.0} par minute)",
                        gold - g0,
                        s.gold_per_minute
                    ),
                    gold - g0,
                    s.gold_per_minute,
                ));
            }
            if items - i0 > s.items_per_minute * minutes.max(1.0 / 6.0) {
                out.extend(self.report(
                    now,
                    player,
                    CheatKind::ItemDuplication,
                    format!(
                        "+{:.0} objets en {span:.0} s (max {:.0} par minute)",
                        items - i0,
                        s.items_per_minute
                    ),
                    items - i0,
                    s.items_per_minute,
                ));
            }
            let action_rate = (actions - a0) / span;
            if action_rate > s.actions_per_second && actions - a0 > s.actions_per_second {
                out.extend(self.report(
                    now,
                    player,
                    CheatKind::ActionRate,
                    format!("{action_rate:.1} actions/s (max {})", s.actions_per_second),
                    action_rate,
                    s.actions_per_second,
                ));
            }
        }
        out
    }

    /// Paquets d'entrées reçus d'un joueur depuis la dernière observation (`t` en s).
    pub fn observe_inputs(&mut self, now: i64, t: f64, player: &str, packets: u32) -> Vec<Verdict> {
        let limit = self.settings.inputs_per_second;
        let track = self.track(player);
        track.inputs.push_back((t, packets));
        trim_before(&mut track.inputs, |(tt, _)| t - tt < 1.0);
        let total: u32 = track.inputs.iter().map(|(_, n)| n).sum();
        if total > limit {
            return self
                .report(
                    now,
                    player,
                    CheatKind::InputFlood,
                    format!("{total} paquets d'entrées en 1 s (max {limit})"),
                    f64::from(total),
                    f64::from(limit),
                )
                .into_iter()
                .collect();
        }
        Vec::new()
    }

    /// Un message illisible ou falsifié reçu d'un joueur.
    pub fn observe_malformed(
        &mut self,
        now: i64,
        t: f64,
        player: &str,
        what: &str,
    ) -> Vec<Verdict> {
        let limit = self.settings.malformed_per_minute;
        let track = self.track(player);
        track.malformed.push_back(t);
        trim_before(&mut track.malformed, |tt| t - tt < 60.0);
        let n = track.malformed.len() as u32;
        if n > limit {
            return self
                .report(
                    now,
                    player,
                    CheatKind::MalformedPackets,
                    format!("{n} messages invalides en 1 min (dernier : {what})"),
                    f64::from(n),
                    f64::from(limit),
                )
                .into_iter()
                .collect();
        }
        Vec::new()
    }

    /// Phase 141 : un geste ou un tir qu'un client honnête n'enverrait pas. Quelques-uns par
    /// minute sont tolérés (coupure du réseau), pas davantage.
    pub fn observe_impossible_action(
        &mut self,
        now: i64,
        t: f64,
        player: &str,
        what: &str,
    ) -> Vec<Verdict> {
        let limit = self.settings.impossible_actions_per_minute;
        let track = self.track(player);
        track.impossible.push_back(t);
        trim_before(&mut track.impossible, |tt| t - tt < 60.0);
        let n = track.impossible.len() as u32;
        if n > limit {
            return self
                .report(
                    now,
                    player,
                    CheatKind::ImpossibleAction,
                    format!("{n} gestes impossibles en 1 min (dernier : {what})"),
                    f64::from(n),
                    f64::from(limit),
                )
                .into_iter()
                .collect();
        }
        Vec::new()
    }

    /// Un jeton d'admin faux présenté par un joueur.
    pub fn observe_admin_failure(&mut self, now: i64, t: f64, player: &str) -> Vec<Verdict> {
        let limit = self.settings.admin_failures_per_minute;
        let track = self.track(player);
        track.admin_failures.push_back(t);
        trim_before(&mut track.admin_failures, |tt| t - tt < 60.0);
        let n = track.admin_failures.len() as u32;
        if n > limit {
            return self
                .report(
                    now,
                    player,
                    CheatKind::AdminBruteforce,
                    format!("{n} jetons d'admin faux en 1 min"),
                    f64::from(n),
                    f64::from(limit),
                )
                .into_iter()
                .collect();
        }
        Vec::new()
    }

    /// Détections récentes (filtrées par joueur si donné).
    #[must_use]
    pub fn detections(&self, player: Option<&str>) -> Vec<&Detection> {
        self.detections
            .iter()
            .filter(|d| player.is_none_or(|p| d.player.eq_ignore_ascii_case(p)))
            .collect()
    }

    /// Oublie un joueur (suppression de compte).
    pub fn forget(&mut self, player: &str) {
        self.players.remove(&player.to_lowercase());
        self.detections
            .retain(|d| !d.player.eq_ignore_ascii_case(player));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn data(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn motion_checks() {
        let mut g = CheatGuard::new(GuardSettings {
            bounds: vec![-100.0, -100.0, 100.0, 100.0],
            ..GuardSettings::default()
        });
        assert!(g.observe_motion(0, "a", (0.0, 0.0), 0.05, 5.0).is_empty());
        assert!(
            g.observe_motion(0, "a", (0.25, 0.0), 0.05, 5.0).is_empty(),
            "5 m/s ok"
        );
        let v = g.observe_motion(0, "a", (1.0, 0.0), 0.05, 5.0);
        assert_eq!(v[0].detection.kind, CheatKind::Speed);
        let v = g.observe_motion(0, "a", (50.0, 0.0), 0.05, 5.0);
        assert_eq!(v[0].detection.kind, CheatKind::Teleport);
        let v = g.observe_motion(20, "a", (500.0, 0.0), 0.05, 5.0);
        assert!(v.iter().any(|v| v.detection.kind == CheatKind::OutOfBounds));
        assert!(v.iter().any(|v| v.ban), "3e avertissement : ban");
    }

    /// Marche à `speed(t)` m/s pendant 20 s, relevée quatre fois par seconde.
    fn walk(speed: impl Fn(f32) -> f32) -> Vec<Verdict> {
        let mut g = CheatGuard::new(GuardSettings::default());
        let mut x = 0.0;
        (0..80)
            .flat_map(|i| {
                let t = i as f32 * 0.25;
                x += speed(t) * 0.25;
                g.observe_motion(t as i64, "a", (x, 0.0), 0.25, 4.0)
            })
            .collect()
    }

    #[test]
    fn a_displacement_decided_by_the_server_is_not_a_cheat() {
        let mut g = CheatGuard::new(GuardSettings::default());
        assert!(
            g.observe_motion(0, "vera", (0.0, 0.0), 0.25, 4.0)
                .is_empty()
        );
        g.displace("vera", (10.0, 0.0));
        assert!(
            g.observe_motion(0, "vera", (10.5, 0.0), 0.25, 4.0)
                .is_empty()
        );
        // Le même saut sans l'accord du serveur reste détecté.
        let v = g.observe_motion(1, "vera", (20.5, 0.0), 0.25, 4.0);
        assert_eq!(v[0].detection.kind, CheatKind::Teleport);
    }

    #[test]
    fn a_lag_spike_is_not_a_speed_hack() {
        // Coupure de 3 s puis rattrapage à deux entrées par tick.
        let spike = walk(|t| match t {
            t if (5.0..8.0).contains(&t) => 0.0,
            t if (8.0..10.8).contains(&t) => 8.0,
            _ => 4.0,
        });
        assert!(spike.is_empty(), "{spike:?}");
        // Même débit double tenu sans coupure : client accéléré.
        let hack = walk(|_| 8.0);
        assert_eq!(hack[0].detection.kind, CheatKind::Speed);
    }

    #[test]
    fn economy_checks() {
        let mut g = CheatGuard::new(GuardSettings::default());
        let honest = data(
            json!({"inventaire": {"or": 10, "bois": 3}, "stats": {"vie": 80, "vie_max": 100, "actions": 0}}),
        );
        assert!(g.observe_data(0, 0.0, "b", &honest).is_empty());
        assert!(g.observe_data(0, 30.0, "b", &data(json!({"inventaire": {"or": 60, "bois": 5}, "stats": {"vie": 100, "vie_max": 100, "actions": 20}}))).is_empty());
        let rich = data(
            json!({"inventaire": {"or": 99_999, "bois": 5000}, "stats": {"vie": 500, "vie_max": 100, "actions": 900}}),
        );
        let kinds: Vec<CheatKind> = g
            .observe_data(1, 31.0, "b", &rich)
            .into_iter()
            .map(|v| v.detection.kind)
            .collect();
        for k in [
            CheatKind::GoldGain,
            CheatKind::ItemDuplication,
            CheatKind::StatTampering,
            CheatKind::ActionRate,
        ] {
            assert!(kinds.contains(&k), "{k:?} dans {kinds:?}");
        }
    }

    #[test]
    fn rate_checks() {
        let mut g = CheatGuard::new(GuardSettings::default());
        assert!(g.observe_inputs(0, 0.0, "c", 20).is_empty());
        assert_eq!(
            g.observe_inputs(0, 0.5, "c", 100)[0].detection.kind,
            CheatKind::InputFlood
        );
        for i in 0..5 {
            assert!(g.observe_malformed(0, f64::from(i), "c", "x").is_empty());
        }
        assert_eq!(
            g.observe_malformed(0, 6.0, "c", "x")[0].detection.kind,
            CheatKind::MalformedPackets
        );
        assert_eq!(g.detections(Some("C")).len(), 2);
        for i in 0..5 {
            let t = f64::from(i);
            assert!(g.observe_impossible_action(0, t, "d", "x").is_empty());
        }
        let found = g.observe_impossible_action(0, 6.0, "d", "porte à 40 m");
        assert_eq!(found[0].detection.kind, CheatKind::ImpossibleAction);
        g.forget("c");
        assert!(g.detections(Some("c")).is_empty());
    }
}
