//! Lecture d'un enregistrement : ce qui a limité les images, et à quel moment.
//!
//! Chaque constat vient d'une règle simple sur les mesures, avec les nombres qui la déclenchent.
//! Un lien entre deux courbes n'est pas une cause : il est donné à part, sous ce nom.

use serde::Serialize;
use serde_json::{Value, json};

use super::metric::{Metric, round2};
use super::record::{Moment, Recording};

/// Gravité d'un constat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Ralentit ou menace le jeu.
    Problem,
    /// À surveiller.
    Warning,
    /// Bon à savoir.
    Info,
}

/// Période concernée, en secondes depuis le début.
pub type Range = (f64, f64);

/// Un constat.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// Gravité.
    pub level: Level,
    /// Constat, avec ses nombres.
    pub text: String,
    /// Première et dernière seconde où il se voit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<Range>,
    /// Quoi regarder ensuite.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub next: &'static str,
}

/// Une valeur pendant les moments lents, face aux autres.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    /// Valeur.
    pub metric: &'static str,
    /// Moyenne des moments ordinaires (ou de l'enregistrement « avant »).
    pub before: f64,
    /// Moyenne des moments lents (ou de l'enregistrement « après »).
    pub after: f64,
    /// Unité.
    pub unit: &'static str,
}

/// Diagnostic d'un enregistrement.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Diagnosis {
    /// Constats, les plus graves d'abord.
    pub findings: Vec<Finding>,
    /// Ce qui change quand le jeu ralentit : moments les plus lents face aux autres.
    pub slow_moments: Vec<Change>,
    /// Valeurs qui montent et descendent avec la durée des images (−1 à 1), sans dire laquelle
    /// cause l'autre.
    pub moves_with_frame_time: Vec<(&'static str, f64)>,
}

/// Mémoire presque pleine (%).
const FULL_PCT: f64 = 92.0;
/// Processeur saturé (%).
const BUSY_PCT: f64 = 90.0;
/// Part de l'image au-delà de laquelle un travail la limite.
const LIMITING: f64 = 0.75;
/// Images plus rares que cela : le joueur le voit.
const LOW_FPS: f64 = 50.0;
/// Montée de la mémoire signalée (Mo).
const JUMP_MB: f64 = 100.0;
/// Il faut assez de mesures pour comparer deux courbes.
const MIN_MOMENTS: usize = 12;

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.fold((0.0, 0u32), |(s, n), v| (s + v, n + 1));
    (count > 0).then(|| sum / f64::from(count))
}

fn mean_of<'a>(moments: impl Iterator<Item = &'a Moment>, metric: Metric) -> Option<f64> {
    mean(moments.filter_map(|m| m.values.get(metric)))
}

fn span<'a>(moments: impl Iterator<Item = &'a Moment>) -> Option<Range> {
    let mut out: Option<Range> = None;
    for m in moments {
        out = Some((out.map_or(m.t, |(from, _)| from), m.t));
    }
    out
}

fn ms(v: f64) -> String {
    if v < 10.0 {
        format!("{v:.1} ms")
    } else {
        format!("{v:.0} ms")
    }
    .replace('.', ",")
}

fn size(mb: f64) -> String {
    if mb >= 1024.0 {
        format!("{:.1} Go", mb / 1024.0).replace('.', ",")
    } else {
        format!("{mb:.0} Mo")
    }
}

/// Moyenne par nom des étapes ou des passes, la plus longue d'abord.
fn longest<'a>(lists: impl Iterator<Item = &'a Vec<(String, f64)>>) -> Vec<(&'a str, f64)> {
    let mut sums = std::collections::BTreeMap::<&str, f64>::new();
    let mut count = 0u32;
    for list in lists.filter(|l| !l.is_empty()) {
        count += 1;
        for (name, ms) in list {
            *sums.entry(name).or_default() += ms;
        }
    }
    let mut out: Vec<(&str, f64)> = sums
        .into_iter()
        .map(|(name, sum)| (name, sum / f64::from(count.max(1))))
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

fn named(list: &[(&str, f64)], count: usize) -> String {
    list.iter()
        .take(count)
        .map(|(name, v)| format!("{name} {}", ms(*v)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Ce qui limite les images d'un moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Limit {
    Gpu,
    Logic,
    Render,
    Interface,
    Tools,
    /// Ni le processeur ni la carte ne sont occupés : écran ou limite de FPS.
    Paced,
    Unknown,
}

fn limit_of(m: &Moment) -> Limit {
    let get = |metric| m.values.get(metric).unwrap_or(0.0);
    let frame = get(Metric::FrameMs).max(0.001);
    // Le chronomètre de la carte ne voit que la scène : sa charge complète ce qu'il ne voit pas.
    if get(Metric::GpuMs) >= frame * LIMITING || get(Metric::GpuPct) >= 95.0 {
        return Limit::Gpu;
    }
    let parts = [
        (get(Metric::LogicMs), Limit::Logic),
        (get(Metric::RenderMs), Limit::Render),
        (get(Metric::InterfaceMs), Limit::Interface),
        (get(Metric::McpMs), Limit::Tools),
    ];
    if parts.iter().map(|(v, _)| v).sum::<f64>() >= frame * LIMITING {
        let largest = parts.iter().max_by(|a, b| a.0.total_cmp(&b.0));
        return largest.map_or(Limit::Unknown, |(_, limit)| *limit);
    }
    // Images lentes, processeur libre, carte occupée plus de la moitié du temps : le reste est de la
    // mise en file, pas de la marge.
    let busy_card = m.values.get(Metric::GpuPct).is_none_or(|p| p >= 80.0);
    if frame > 1000.0 / LOW_FPS && busy_card && get(Metric::GpuMs) >= frame / 2.0 {
        return Limit::Gpu;
    }
    let known = m.values.get(Metric::GpuMs).is_some() || m.values.get(Metric::GpuPct).is_some();
    if known { Limit::Paced } else { Limit::Unknown }
}

fn share_text(part: usize, all: usize) -> String {
    #[allow(clippy::cast_precision_loss)]
    let pct = part as f64 / all.max(1) as f64 * 100.0;
    if part == all {
        "pendant tout l'enregistrement".to_owned()
    } else {
        format!("pendant {:.0} % du temps", pct.max(1.0))
    }
}

fn limit_finding(rec: &Recording, limit: Limit) -> Option<Finding> {
    let here: Vec<&Moment> = rec
        .moments
        .iter()
        .filter(|m| limit_of(m) == limit)
        .collect();
    // Moins d'un vingtième du temps : du bruit.
    if here.len() * 20 < rec.moments.len() || here.is_empty() {
        return None;
    }
    let avg = |metric| mean_of(here.iter().copied(), metric).unwrap_or(0.0);
    let fps = 1000.0 / avg(Metric::FrameMs).max(0.001);
    let share = share_text(here.len(), rec.moments.len());
    let frame = ms(avg(Metric::FrameMs));
    let (text, next) = match limit {
        Limit::Gpu => {
            let passes = longest(here.iter().map(|m| &m.passes));
            let detail = if passes.is_empty() {
                String::new()
            } else {
                format!(" ; passes les plus longues : {}", named(&passes, 3))
            };
            let load = mean_of(here.iter().copied(), Metric::GpuPct)
                .map_or_else(String::new, |p| format!(", carte occupée à {p:.0} %"));
            let gpu = mean_of(here.iter().copied(), Metric::GpuMs)
                .map_or_else(String::new, |v| format!(" : {} de calcul", ms(v)));
            (
                format!(
                    "La carte graphique limite les images {share}{gpu} pour {frame} par image{load}{detail}."
                ),
                "get_render_profile, puis set_upscaling ou set_render_quality",
            )
        }
        Limit::Logic => {
            let systems = longest(here.iter().map(|m| &m.systems));
            let detail = if systems.is_empty() {
                String::new()
            } else {
                format!(
                    " ; étapes les plus longues, par tick : {}",
                    named(&systems, 3)
                )
            };
            (
                format!(
                    "La logique du jeu (processeur) limite les images {share} : {} sur {frame}{detail}.",
                    ms(avg(Metric::LogicMs))
                ),
                "get_tick_profile, script_budget",
            )
        }
        Limit::Render => (
            format!(
                "La préparation de l'image (processeur) limite les images {share} : {} sur {frame}, {:.0} objets dessinés, {:.0} appels de dessin.",
                ms(avg(Metric::RenderMs)),
                avg(Metric::Drawn),
                avg(Metric::DrawCalls)
            ),
            "get_render_profile (cpu_stages)",
        ),
        Limit::Interface => (
            format!(
                "L'interface de l'éditeur limite les images {share} : {} sur {frame}. Le jeu lancé seul ne la dessine pas.",
                ms(avg(Metric::InterfaceMs))
            ),
            "",
        ),
        Limit::Tools => (
            format!(
                "Les outils de l'IA retardent les images {share} : {} sur {frame}.",
                ms(avg(Metric::McpMs))
            ),
            "",
        ),
        Limit::Paced => {
            return Some(Finding {
                level: if fps < LOW_FPS {
                    Level::Warning
                } else {
                    Level::Info
                },
                text: format!(
                    "{fps:.0} images/s avec de la marge {share} : le moteur attend l'écran ou la limite de FPS ({} d'attente sur {frame}).",
                    ms(avg(Metric::WaitMs))
                ),
                when: span(here.into_iter()),
                next: if fps < LOW_FPS {
                    "get_render_profile (cadence)"
                } else {
                    ""
                },
            });
        }
        Limit::Unknown => return None,
    };
    Some(Finding {
        level: if fps < LOW_FPS {
            Level::Problem
        } else {
            Level::Info
        },
        text,
        when: span(here.into_iter()),
        next,
    })
}

/// Effet d'un état sur les FPS : moyenne pendant, moyenne en dehors.
fn fps_effect(rec: &Recording, inside: impl Fn(&Moment) -> bool) -> String {
    let during = mean_of(rec.moments.iter().filter(|m| inside(m)), Metric::FrameMs);
    let outside = mean_of(rec.moments.iter().filter(|m| !inside(m)), Metric::FrameMs);
    match (during, outside) {
        (Some(d), Some(o)) if d > 0.0 && o > 0.0 => {
            format!(
                " ; {:.0} images/s à ce moment-là, {:.0} le reste du temps",
                1000.0 / d,
                1000.0 / o
            )
        }
        (Some(d), None) if d > 0.0 => format!(" ; {:.0} images/s", 1000.0 / d),
        _ => String::new(),
    }
}

fn memory_findings(rec: &Recording, out: &mut Vec<Finding>) {
    let full = |m: &Moment| m.values.get(Metric::RamPct).is_some_and(|v| v >= FULL_PCT);
    if let Some(when) = span(rec.moments.iter().filter(|m| full(m))) {
        let avg = |metric| mean_of(rec.moments.iter().filter(|m| full(m)), metric).unwrap_or(0.0);
        let (ours, all) = (avg(Metric::RamProgramMb), avg(Metric::RamUsedMb));
        let whose = if ours * 2.0 >= all {
            "surtout par le moteur"
        } else {
            "surtout par d'autres programmes"
        };
        let holders = (rec.memory.last())
            .map(|m| {
                let list: Vec<String> = (m.ram.iter().take(3))
                    .map(|h| format!("{} {}", h.name, size(h.mb)))
                    .collect();
                format!(" ; dans le moteur : {}", list.join(", "))
            })
            .unwrap_or_default();
        out.push(Finding {
            level: Level::Problem,
            text: format!(
                "Mémoire vive pleine à {:.0} %, {whose} ({} pour le moteur, {} en tout){holders}{}.",
                avg(Metric::RamPct),
                size(ours),
                size(all),
                fps_effect(rec, full)
            ),
            when: Some(when),
            next: "performance_memory",
        });
    }
    let video = |m: &Moment| m.values.get(Metric::VramPct).is_some_and(|v| v >= FULL_PCT);
    if let Some(when) = span(rec.moments.iter().filter(|m| video(m))) {
        out.push(Finding {
            level: Level::Problem,
            text: format!(
                "Mémoire vidéo pleine : {} occupés{}.",
                size(
                    mean_of(rec.moments.iter().filter(|m| video(m)), Metric::VramMb).unwrap_or(0.0)
                ),
                fps_effect(rec, video)
            ),
            when: Some(when),
            next: "performance_memory, puis compress_textures",
        });
    }
    let swap: Vec<(f64, f64)> = rec.series(Metric::SwapMb).collect();
    if let (Some(first), Some(last)) = (swap.first(), swap.last())
        && last.1 - first.1 > JUMP_MB
    {
        out.push(Finding {
            level: Level::Warning,
            text: format!(
                "{} de mémoire sont partis sur le disque pendant l'enregistrement : la mémoire vive manquait.",
                size(last.1 - first.1)
            ),
            when: Some((first.0, last.0)),
            next: "performance_memory",
        });
    }
    for (when, grown, near) in memory_growth(rec).into_iter().take(3) {
        let near = near.map_or_else(String::new, |e| format!(", juste après « {e} »"));
        out.push(Finding {
            level: Level::Info,
            text: format!(
                "La mémoire du moteur a pris {} d'un coup{near}.",
                size(grown)
            ),
            when: Some(when),
            next: "",
        });
    }
    if let Some(slope) = leak(rec) {
        let (from, to) = (rec.moments.first(), rec.moments.last());
        out.push(Finding {
            level: Level::Warning,
            text: format!(
                "La mémoire du moteur monte sans redescendre : environ {} par minute.{}",
                size(slope),
                grown_holder(rec)
            ),
            when: from.zip(to).map(|(a, b)| (a.t, b.t)),
            next: "performance_memory",
        });
    }
}

/// Montées brusques de la mémoire du moteur, de la plus forte à la plus faible : période, Mo,
/// événement qui les précède de peu.
#[must_use]
pub fn memory_growth(rec: &Recording) -> Vec<(Range, f64, Option<&str>)> {
    let series: Vec<(f64, f64)> = rec.series(Metric::RamProgramMb).collect();
    let mut out = Vec::new();
    let mut i = 1;
    while i < series.len() {
        // Une montée peut durer plusieurs mesures : elles n'en font qu'une.
        let from = i - 1;
        while i < series.len() && series[i].1 - series[i - 1].1 > JUMP_MB / 10.0 {
            i += 1;
        }
        let grown = series[i - 1].1 - series[from].1;
        if grown >= JUMP_MB {
            let when = (series[from].0, series[i - 1].0);
            let near = (rec.events.iter().rev())
                .find(|e| e.t <= when.1 && e.t >= when.0 - 2.0)
                .map(|e| e.text.as_str());
            out.push((when, round2(grown), near));
        }
        i = i.max(from + 1) + 1;
    }
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

/// Mo par minute si la mémoire monte régulièrement : chaque quart de la seconde moitié au-dessus
/// du précédent. La première moitié est ignorée, tout s'y charge.
fn leak(rec: &Recording) -> Option<f64> {
    let half = rec.seconds() / 2.0;
    let series: Vec<(f64, f64)> = rec
        .series(Metric::RamProgramMb)
        .filter(|(t, _)| *t >= half)
        .collect();
    if half < 30.0 || series.len() < 40 {
        return None;
    }
    let quarter = series.len() / 4;
    let means: Vec<f64> = series
        .chunks(quarter)
        .take(4)
        .filter_map(|c| mean(c.iter().map(|(_, v)| *v)))
        .collect();
    let steady = means.windows(2).all(|w| w[1] > w[0] + 2.0);
    let minutes = half * 0.75 / 60.0;
    let slope = (means.last()? - means.first()?) / minutes;
    (steady && slope >= 10.0).then(|| round2(slope))
}

/// Ce qui a le plus grossi entre le premier et le dernier relevé de mémoire.
fn grown_holder(rec: &Recording) -> String {
    let (Some(first), Some(last)) = (rec.memory.first(), rec.memory.last()) else {
        return String::new();
    };
    let grown = |name: &str, mb: f64| {
        let before = first.ram.iter().find(|h| h.name == name);
        mb - before.map_or(0.0, |h| h.mb)
    };
    (last.ram.iter())
        .map(|h| (&h.name, grown(&h.name, h.mb)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, mb)| *mb >= 10.0)
        .map_or_else(String::new, |(name, mb)| {
            format!(" Ce qui a le plus grossi : {name}, +{}.", size(mb))
        })
}

fn machine_findings(rec: &Recording, out: &mut Vec<Finding>) {
    let others = |m: &Moment| {
        let get = |metric| m.values.get(metric).unwrap_or(0.0);
        get(Metric::CpuTotalPct) >= BUSY_PCT
            && get(Metric::CpuProgramPct) < get(Metric::CpuTotalPct) / 2.0
    };
    let count = rec.moments.iter().filter(|m| others(m)).count();
    if count * 20 >= rec.moments.len() && count > 0 {
        let avg = |metric| mean_of(rec.moments.iter().filter(|m| others(m)), metric).unwrap_or(0.0);
        out.push(Finding {
            level: Level::Warning,
            text: format!(
                "D'autres programmes occupent le processeur : {:.0} % en tout, dont {:.0} % pour le moteur{}.",
                avg(Metric::CpuTotalPct),
                avg(Metric::CpuProgramPct),
                fps_effect(rec, others)
            ),
            when: span(rec.moments.iter().filter(|m| others(m))),
            next: "",
        });
    }
    if rec.header.debug_build {
        out.push(Finding {
            level: Level::Warning,
            text: "Moteur compilé sans optimisation : ses temps sont bien plus longs que dans un jeu exporté.".to_owned(),
            when: None,
            next: "",
        });
    }
}

fn hitch_finding(rec: &Recording) -> Option<Finding> {
    let worst = rec.hitches.iter().max_by(|a, b| a.ms.total_cmp(&b.ms))?;
    let causes: Vec<(&str, f64)> = worst.parts.iter().map(|(n, v)| (n.as_str(), *v)).collect();
    let near = (rec.events.iter().rev())
        .find(|e| e.t <= worst.t && e.t >= worst.t - 2.0)
        .map_or_else(String::new, |e| format!(", juste après « {} »", e.text));
    let count = rec.hitches.len();
    #[allow(clippy::cast_precision_loss)]
    let per_minute = count as f64 / (rec.seconds() / 60.0).max(1.0 / 60.0);
    Some(Finding {
        level: if per_minute >= 6.0 || worst.ms >= 250.0 {
            Level::Warning
        } else {
            Level::Info
        },
        text: format!(
            "{count} à-coup{} ; le pire à {} s : une image de {} au lieu de {}{near} ({}).",
            if count > 1 { "s" } else { "" },
            format!("{:.1}", worst.t).replace('.', ","),
            ms(worst.ms),
            ms(worst.usual_ms),
            named(&causes, 4)
        ),
        when: Some((rec.hitches.first()?.t, rec.hitches.last()?.t)),
        next: "performance_timeline autour de cet instant",
    })
}

/// Corrélation de deux listes de même longueur ; `None` si l'une ne varie pas.
fn correlation(pairs: &[(f64, f64)]) -> Option<f64> {
    let mx = mean(pairs.iter().map(|p| p.0))?;
    let my = mean(pairs.iter().map(|p| p.1))?;
    let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
    for (x, y) in pairs {
        xy += (x - mx) * (y - my);
        xx += (x - mx) * (x - mx);
        yy += (y - my) * (y - my);
    }
    // Une courbe presque plate suit n'importe quoi.
    let varies = |sum: f64, m: f64| sum > 1e-9 && sum > (m * 0.02).powi(2);
    #[allow(clippy::cast_precision_loss)]
    let n = pairs.len() as f64;
    (varies(xx / n, mx) && varies(yy / n, my)).then(|| xy / (xx * yy).sqrt())
}

/// Le diagnostic d'un enregistrement ou d'un de ses passages ([`Recording::between`]).
#[must_use]
pub fn diagnose(rec: &Recording) -> Diagnosis {
    let mut out = Diagnosis::default();
    if rec.moments.is_empty() {
        return out;
    }
    for limit in [
        Limit::Gpu,
        Limit::Logic,
        Limit::Render,
        Limit::Interface,
        Limit::Tools,
        Limit::Paced,
    ] {
        out.findings.extend(limit_finding(rec, limit));
    }
    memory_findings(rec, &mut out.findings);
    machine_findings(rec, &mut out.findings);
    out.findings.extend(hitch_finding(rec));
    out.findings.sort_by_key(|f| f.level);

    if rec.moments.len() >= MIN_MOMENTS {
        let mut by_time: Vec<&Moment> = rec.moments.iter().collect();
        let frame = |m: &Moment| m.values.get(Metric::FrameMs).unwrap_or(0.0);
        by_time.sort_by(|a, b| frame(b).total_cmp(&frame(a)));
        let slow = (by_time.len() / 10).max(2);
        let (slow, usual) = by_time.split_at(slow);
        let typical = mean(usual.iter().map(|m| frame(m))).unwrap_or(0.0);
        // Un jeu régulier n'a pas de moments lents à expliquer.
        if mean(slow.iter().map(|m| frame(m))).unwrap_or(0.0) > typical * 1.25 {
            out.slow_moments = changes(usual, slow, 0.15);
        }
        for metric in Metric::ALL.iter().copied() {
            if matches!(metric, Metric::Fps | Metric::FrameMs | Metric::WorstMs) {
                continue;
            }
            let pairs: Vec<(f64, f64)> = rec
                .moments
                .iter()
                .filter_map(|m| Some((m.values.get(metric)?, m.values.get(Metric::FrameMs)?)))
                .collect();
            if pairs.len() >= MIN_MOMENTS
                && let Some(r) = correlation(&pairs).filter(|r| r.abs() >= 0.6)
            {
                out.moves_with_frame_time.push((metric.name(), round2(r)));
            }
        }
        out.moves_with_frame_time
            .sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        out.moves_with_frame_time.truncate(8);
    }
    out
}

/// Valeurs qui diffèrent d'au moins `least` (part de la plus grande), de la plus changée à la moins
/// changée.
fn changes(before: &[&Moment], after: &[&Moment], least: f64) -> Vec<Change> {
    let mut out: Vec<(f64, Change)> = Metric::ALL
        .iter()
        .filter_map(|metric| {
            let b = mean_of(before.iter().copied(), *metric)?;
            let a = mean_of(after.iter().copied(), *metric)?;
            let moved = (a - b).abs() / a.abs().max(b.abs()).max(1e-9);
            // Moins d'un dixième de milliseconde ou d'unité : personne ne le verrait.
            (moved >= least && (a - b).abs() >= 0.1).then(|| {
                (
                    moved,
                    Change {
                        metric: metric.name(),
                        before: round2(b),
                        after: round2(a),
                        unit: metric.unit(),
                    },
                )
            })
        })
        .collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().map(|(_, c)| c).collect()
}

/// Ce qui a changé entre deux enregistrements, d'au moins 5 %.
#[must_use]
pub fn compare(before: &Recording, after: &Recording) -> Vec<Change> {
    let all = |r: &'_ Recording| r.moments.iter().collect::<Vec<_>>().len();
    if all(before) == 0 || all(after) == 0 {
        return Vec::new();
    }
    changes(
        &before.moments.iter().collect::<Vec<_>>(),
        &after.moments.iter().collect::<Vec<_>>(),
        0.05,
    )
}

/// Chiffres de tout l'enregistrement : FPS, durées d'image, puis chaque valeur avec sa moyenne, son
/// minimum, son maximum et l'instant du maximum.
#[must_use]
pub fn summary(rec: &Recording) -> Value {
    let seconds: f64 = rec.moments.iter().map(|m| m.seconds).sum();
    let frames: u64 = rec.moments.iter().map(|m| u64::from(m.frames)).sum();
    let percentile = |p| rec.frame_percentile(p).map(round2);
    let fps_at = |p| {
        rec.frame_percentile(p)
            .map(|ms| round2(1000.0 / ms.max(0.001)))
    };
    let by_fps = |a: &(f64, f64), b: &(f64, f64)| a.1.total_cmp(&b.1);
    let lowest = rec.series(Metric::Fps).min_by(by_fps);
    let highest = rec.series(Metric::Fps).max_by(by_fps);
    let values: serde_json::Map<String, Value> = Metric::ALL
        .iter()
        .filter(|m| !matches!(m, Metric::Fps))
        .filter_map(|metric| {
            let average = mean(rec.series(*metric).map(|(_, v)| v))?;
            let min = rec.series(*metric).map(|(_, v)| v).reduce(f64::min)?;
            let (at, max) = rec.series(*metric).max_by(by_fps)?;
            Some((
                metric.name().to_owned(),
                json!({ "mean": round2(average), "min": min, "max": max, "max_at": at }),
            ))
        })
        .collect();
    #[allow(clippy::cast_precision_loss)]
    let average = if seconds > 0.0 {
        round2(frames as f64 / seconds)
    } else {
        0.0
    };
    json!({
        "seconds": round2(seconds),
        "frames": frames,
        "fps": {
            "mean": average,
            "median": fps_at(0.5),
            // Les 1 % d'images les plus longues : ce que le joueur ressent comme des saccades.
            "low_1_pct": fps_at(0.99),
            "lowest": lowest.map(|(t, v)| json!({ "fps": v, "at": t })),
            "highest": highest.map(|(t, v)| json!({ "fps": v, "at": t })),
        },
        "frame_ms": {
            "median": percentile(0.5),
            "p95": percentile(0.95),
            "p99": percentile(0.99),
        },
        "values": values,
    })
}
