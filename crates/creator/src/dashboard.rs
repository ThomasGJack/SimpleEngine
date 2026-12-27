//! Tableau de bord d'un jeu, calculé depuis les parties reçues.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;

use crate::PlaySession;

const DAY: u64 = 86_400;

/// Ce qu'on regarde.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period {
    /// Derniers jours pris en compte.
    pub days: u32,
    /// Un joueur sans partie depuis ce nombre de jours a arrêté : son dernier niveau non fini
    /// est celui où il a abandonné.
    pub inactive_days: u32,
}

impl Default for Period {
    fn default() -> Self {
        Self {
            days: 30,
            inactive_days: 7,
        }
    }
}

/// Un jour.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Day {
    /// Début du jour (secondes Unix, UTC).
    pub day: u64,
    /// Joueurs différents.
    pub players: usize,
    /// Parties.
    pub sessions: usize,
}

/// Un niveau.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Level {
    /// Nom.
    pub name: String,
    /// Joueurs qui y sont entrés.
    pub players: usize,
    /// Joueurs qui l'ont fini.
    pub finished: usize,
    /// Joueurs qui ont arrêté le jeu à ce niveau.
    pub abandoned: usize,
    /// Part de ses joueurs qui ont arrêté là (0 à 1).
    pub abandon_rate: f32,
    /// Temps médian passé par un joueur (min).
    pub median_minutes: f32,
}

/// Une machine.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MachineFps {
    /// Carte graphique et définition de la fenêtre.
    pub machine: String,
    /// Joueurs.
    pub players: usize,
    /// Images par seconde, médiane des parties.
    pub fps: f32,
    /// Médiane des images les plus lentes.
    pub fps_low: f32,
}

/// Tableau de bord.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Dashboard {
    /// Jours pris en compte.
    pub days: u32,
    /// Joueurs différents.
    pub players: usize,
    /// Parties.
    pub sessions: usize,
    /// Temps de jeu total (h).
    pub hours: f32,
    /// Durée médiane d'une partie (min).
    pub median_minutes: f32,
    /// Part des parties mal fermées (plantage, arrêt forcé).
    pub broken_rate: f32,
    /// Joueurs sans partie depuis `inactive_days` jours.
    pub stopped: usize,
    /// Niveau le plus abandonné, s'il y en a un.
    pub worst_level: Option<String>,
    /// Niveaux, du plus abandonné au moins abandonné.
    pub levels: Vec<Level>,
    /// Images par seconde par machine, de la plus lente à la plus rapide.
    pub machines: Vec<MachineFps>,
    /// Activité par jour, jours vides compris.
    pub activity: Vec<Day>,
    /// Joueurs par version du jeu.
    pub versions: BTreeMap<String, usize>,
    /// Outils, du plus utilisé au moins utilisé (éditeur du moteur seulement).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolUse>,
}

/// Un outil de l'éditeur.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ToolUse {
    /// Nom.
    pub name: String,
    /// Personnes qui s'en sont servies.
    pub players: usize,
    /// Nombre d'utilisations.
    pub uses: u64,
}

fn tools(sessions: &[&PlaySession]) -> Vec<ToolUse> {
    let mut by_name: BTreeMap<&str, (BTreeSet<&str>, u64)> = BTreeMap::new();
    for s in sessions {
        for (name, n) in &s.tools {
            let entry = by_name.entry(name).or_default();
            entry.0.insert(&s.player);
            entry.1 += u64::from(*n);
        }
    }
    let mut tools: Vec<ToolUse> = by_name
        .into_iter()
        .map(|(name, (players, uses))| ToolUse {
            name: name.to_owned(),
            players: players.len(),
            uses,
        })
        .collect();
    tools.sort_by_key(|t| std::cmp::Reverse((t.players, t.uses)));
    tools
}

fn median(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    match values.len() {
        0 => 0.0,
        n if n % 2 == 1 => values[n / 2],
        n => f32::midpoint(values[n / 2 - 1], values[n / 2]),
    }
}

#[derive(Default)]
struct LevelPlayers<'a> {
    time: HashMap<&'a str, f32>,
    finished: BTreeSet<&'a str>,
    abandoned: usize,
}

#[derive(Default)]
struct MachinePlayers<'a> {
    players: BTreeSet<&'a str>,
    fps: Vec<f32>,
    low: Vec<f32>,
}

/// Calcule le tableau de bord à la date `now`.
#[must_use]
pub fn dashboard(sessions: &[PlaySession], now: u64, period: Period) -> Dashboard {
    let from = now.saturating_sub(u64::from(period.days) * DAY);
    let kept: Vec<&PlaySession> = sessions.iter().filter(|s| s.started >= from).collect();

    let mut levels: BTreeMap<&str, LevelPlayers<'_>> = BTreeMap::new();
    let mut players: HashMap<&str, &PlaySession> = HashMap::new();
    let mut machines: BTreeMap<String, MachinePlayers<'_>> = BTreeMap::new();
    let mut days: BTreeMap<u64, (BTreeSet<&str>, usize)> = BTreeMap::new();
    let mut versions: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for s in &kept {
        let player = s.player.as_str();
        let last = players.entry(player).or_insert(s);
        // À la même heure, la dernière reçue est la plus récente.
        if s.started >= last.started {
            *last = s;
        }
        for visit in &s.levels {
            let level = levels.entry(&visit.name).or_default();
            *level.time.entry(player).or_default() += visit.seconds;
            if visit.finished {
                level.finished.insert(player);
            }
        }
        if s.fps.average > 0.0 {
            let [w, h] = s.machine.resolution;
            let machine = machines
                .entry(format!("{} · {w}×{h}", s.machine.gpu))
                .or_default();
            machine.players.insert(player);
            machine.fps.push(s.fps.average);
            machine.low.push(s.fps.low);
        }
        let day = days.entry(s.started / DAY).or_default();
        day.0.insert(player);
        day.1 += 1;
        versions
            .entry(s.game_version.clone())
            .or_default()
            .insert(player);
    }
    let quiet = now.saturating_sub(u64::from(period.inactive_days) * DAY);
    let mut stopped = 0;
    for last in players.values() {
        if last.started > quiet {
            continue;
        }
        stopped += 1;
        if let Some(visit) = last.levels.last()
            && !visit.finished
            && let Some(level) = levels.get_mut(visit.name.as_str())
        {
            level.abandoned += 1;
        }
    }
    let mut levels: Vec<Level> = levels
        .into_iter()
        .map(|(name, l)| Level {
            name: name.to_owned(),
            players: l.time.len(),
            finished: l.finished.len(),
            abandoned: l.abandoned,
            abandon_rate: l.abandoned as f32 / l.time.len().max(1) as f32,
            median_minutes: median(l.time.into_values().map(|s| s / 60.0).collect()),
        })
        .collect();
    levels.sort_by(|a, b| {
        (b.abandoned.cmp(&a.abandoned)).then(b.abandon_rate.total_cmp(&a.abandon_rate))
    });
    let mut machines: Vec<MachineFps> = machines
        .into_iter()
        .map(|(machine, m)| MachineFps {
            machine,
            players: m.players.len(),
            fps: median(m.fps),
            fps_low: median(m.low),
        })
        .collect();
    machines.sort_by(|a, b| a.fps.total_cmp(&b.fps));
    let first_day = days.keys().next().copied().unwrap_or(now / DAY);
    let activity = (first_day..=now / DAY)
        .map(|d| {
            let (players, sessions) = days.get(&d).map_or((0, 0), |(p, n)| (p.len(), *n));
            Day {
                day: d * DAY,
                players,
                sessions,
            }
        })
        .collect();
    Dashboard {
        days: period.days,
        players: players.len(),
        sessions: kept.len(),
        hours: kept.iter().map(|s| s.seconds).sum::<f32>() / 3600.0,
        median_minutes: median(kept.iter().map(|s| s.seconds / 60.0).collect()),
        broken_rate: kept.iter().filter(|s| !s.closed).count() as f32 / kept.len().max(1) as f32,
        stopped,
        worst_level: levels
            .first()
            .filter(|l| l.abandoned > 0)
            .map(|l| l.name.clone()),
        levels,
        machines,
        activity,
        versions: versions.into_iter().map(|(v, p)| (v, p.len())).collect(),
        tools: tools(&kept),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Fps, LevelVisit, Machine, SESSION_VERSION};

    fn play(player: u32, day: u64, levels: &[(&str, bool)], fps: f32) -> PlaySession {
        PlaySession {
            version: SESSION_VERSION,
            id: format!("{:032x}", u64::from(player) * 1000 + day),
            player: format!("{player:032x}"),
            game_version: "1.0".into(),
            started: day * DAY,
            seconds: 600.0,
            machine: Machine {
                gpu: if fps > 50.0 { "Rapide" } else { "Lente" }.into(),
                resolution: [1920, 1080],
                ..Machine::default()
            },
            fps: Fps {
                average: fps,
                low: fps * 0.5,
            },
            levels: levels
                .iter()
                .map(|(name, finished)| LevelVisit {
                    name: (*name).into(),
                    seconds: 300.0,
                    finished: *finished,
                })
                .collect(),
            closed: true,
            tools: BTreeMap::from([("scene".to_owned(), player)]),
        }
    }

    #[test]
    fn the_most_abandoned_level_ignores_players_who_still_play_or_came_back() {
        let mut all = Vec::new();
        // 5 joueurs s'arrêtent au marais, 2 au volcan.
        for p in 0..5 {
            all.push(play(p, 100, &[("plage", true), ("marais", false)], 60.0));
        }
        for p in 5..7 {
            all.push(play(p, 100, &[("volcan", false)], 30.0));
        }
        // 10 joueurs bloqués au volcan sont revenus et l'ont fini : pas un abandon.
        for p in 10..20 {
            all.push(play(p, 100, &[("volcan", false)], 60.0));
            all.push(play(p, 101, &[("volcan", true)], 60.0));
        }
        // 20 joueurs au volcan hier : ils jouent encore.
        for p in 30..50 {
            all.push(play(p, 119, &[("volcan", false)], 60.0));
        }
        let d = dashboard(&all, 120 * DAY, Period::default());
        assert_eq!(d.worst_level.as_deref(), Some("marais"));
        assert_eq!((d.levels[0].abandoned, d.levels[0].players), (5, 5));
        assert_eq!((d.players, d.stopped), (37, 17));
        assert_eq!(d.machines[0].machine, "Lente · 1920×1080");
        assert!((d.machines[0].fps - 30.0).abs() < 1e-3);
        assert_eq!(d.activity.len(), 21);
        assert!((d.median_minutes - 10.0).abs() < 1e-3);
        // Rien dans la période : tableau vide, sans erreur.
        assert_eq!(dashboard(&all, 1000 * DAY, Period::default()).players, 0);
    }
}
