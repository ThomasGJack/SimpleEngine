//! Rapport d'un essai d'endurance : mesures, verdict, page HTML lisible sans rien installer.

use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::plan::{Cut, EndurancePlan};

/// Durée limite d'un tick (ms).
pub const TICK_LIMIT_MS: f64 = 50.0;
/// Part des ticks autorisée au-dessus de la limite : le système d'exploitation prend parfois
/// la main, sans que les joueurs le voient.
pub const LATE_SHARE: f64 = 1.0 / 10_000.0;
/// Ticks trop longs tolérés en plus par démarrage du serveur : le monde se charge ou
/// s'enregistre en entier pendant que les joueurs attendent leur retour.
const LATE_PER_LIFE: f64 = 2.0;
/// Une vie du serveur plus courte ne dit rien de sa mémoire (s).
const MEMORY_MIN_LIFE: f64 = 5400.0;
/// Mise en route écartée de la mesure de la mémoire (s) : l'historique des joueurs, gardé pour
/// les retours en arrière, met 30 minutes à se remplir.
const MEMORY_WARM_UP: f64 = 2700.0;
/// Hausse tolérée de la mémoire sur une vie du serveur : part et plancher (Mo).
const MEMORY_GROWTH: (f64, f64) = (0.05, 16.0);
/// Tous les joueurs doivent être revenus en jeu dans ce délai après une coupure (s).
pub const RETURN_LIMIT: f64 = 60.0;
/// Points gardés pour les courbes.
const MAX_POINTS: usize = 1500;

/// Mesure d'un intervalle.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// Secondes depuis le début.
    pub at: f64,
    /// Vie du serveur (0 : la première).
    pub life: usize,
    /// Tick moyen (ms).
    pub mean_ms: f64,
    /// Tick le plus long (ms).
    pub worst_ms: f64,
    /// Mémoire du serveur (Mo).
    pub memory_mb: Option<f64>,
}

/// Une coupure et ses suites.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CutReport {
    /// Secondes depuis le début.
    pub at: f64,
    /// Sorte.
    pub cut: Cut,
    /// Nom affiché.
    pub label: String,
    /// Joueurs déconnectés au plus fort de la coupure.
    pub disconnected: usize,
    /// Temps pour que tous soient revenus en jeu, coupure finie (s) ; `None` : pas encore.
    pub back_after: Option<f64>,
}

/// Mémoire sur une vie du serveur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryLife {
    /// Numéro de la vie.
    pub life: usize,
    /// Durée (s).
    pub seconds: f64,
    /// Médiane après la mise en route (Mo).
    pub start_mb: f64,
    /// Médiane à la fin (Mo).
    pub end_mb: f64,
    /// Stable ; `None` : vie trop courte pour juger.
    pub stable: Option<bool>,
}

/// Résultat d'un critère : `None` = pas encore jugeable.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    /// Mémoire stable.
    pub memory: Option<bool>,
    /// Aucun objet perdu, aucune session perdue, base exacte à la fin.
    pub inventory: Option<bool>,
    /// Ticks sous 50 ms.
    pub tick: Option<bool>,
    /// Joueurs revenus après chaque coupure.
    pub recovery: Option<bool>,
}

/// Rapport, réécrit pendant tout l'essai.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnduranceReport {
    /// Version du format.
    pub version: u32,
    /// Réglages.
    pub plan: EndurancePlan,
    /// Compilation du serveur : `release` ou `debug` (tick non jugé).
    pub build: String,
    /// Date de début (ms Unix).
    pub started_at: i64,
    /// Secondes écoulées.
    pub elapsed: f64,
    /// Terminé.
    pub finished: bool,
    /// Arrêté avant la fin prévue.
    pub stopped_early: bool,
    /// Tous les critères sont remplis sur la durée prévue ; `None` tant que l'essai dure ou
    /// si l'un d'eux n'a pas pu être jugé.
    pub passed: Option<bool>,
    /// Détail.
    pub verdict: Verdict,
    /// Ticks mesurés, hors démarrages du serveur.
    pub ticks: u64,
    /// Ticks au-dessus de 50 ms.
    pub late_ticks: u64,
    /// Tick le plus long (ms).
    pub worst_tick_ms: f64,
    /// Tick moyen (ms).
    pub mean_tick_ms: f64,
    /// Objets gagnés et vus par les témoins.
    pub items_seen: u64,
    /// Objets perdus.
    pub items_lost: u64,
    /// Joueurs pris pour des inconnus après une coupure.
    pub sessions_lost: u64,
    /// Joueurs dont l'état final en base est faux ou absent (vérifié à la fin).
    pub wrong_in_database: Option<u64>,
    /// Anomalies, en clair (les 100 premières).
    pub problems: Vec<String>,
    /// Coupures faites.
    pub cuts: Vec<CutReport>,
    /// Coupures prévues.
    pub cuts_planned: usize,
    /// Mémoire par vie du serveur.
    pub memory: Vec<MemoryLife>,
    /// Courbes.
    pub points: Vec<Point>,
    /// Durée d'un point (s).
    pub point_seconds: f64,
}

impl EnduranceReport {
    pub(super) fn new(plan: EndurancePlan, started_at: i64) -> Self {
        let point_seconds = (plan.seconds as f64 / MAX_POINTS as f64).max(1.0);
        Self {
            version: 1,
            cuts_planned: plan.schedule().len(),
            plan,
            build: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
            .to_owned(),
            started_at,
            elapsed: 0.0,
            finished: false,
            stopped_early: false,
            passed: None,
            verdict: Verdict::default(),
            ticks: 0,
            late_ticks: 0,
            worst_tick_ms: 0.0,
            mean_tick_ms: 0.0,
            items_seen: 0,
            items_lost: 0,
            sessions_lost: 0,
            wrong_in_database: None,
            problems: Vec::new(),
            cuts: Vec::new(),
            memory: Vec::new(),
            points: Vec::new(),
            point_seconds,
        }
    }

    pub(super) fn problem(&mut self, text: String) {
        eprintln!("endurance : {text}");
        if self.problems.len() < 100 {
            self.problems.push(text);
        }
    }

    /// Ajoute une mesure du serveur : `ticks` ticks, dont `late` trop longs.
    pub(super) fn measure(&mut self, point: Point, ticks: u64, late: u64) {
        if ticks == 0 {
            return;
        }
        let total = self.ticks + ticks;
        self.mean_tick_ms += (point.mean_ms - self.mean_tick_ms) * ticks as f64 / total as f64;
        self.ticks = total;
        self.late_ticks += late;
        self.worst_tick_ms = self.worst_tick_ms.max(point.worst_ms);
        match self.points.last_mut() {
            Some(last) if last.life == point.life && point.at - last.at < self.point_seconds => {
                // La moyenne glisse ; le pire et la mémoire la plus récente sont gardés.
                last.mean_ms += (point.mean_ms - last.mean_ms) * 0.5;
                last.worst_ms = last.worst_ms.max(point.worst_ms);
                last.memory_mb = point.memory_mb.or(last.memory_mb);
            }
            _ => self.points.push(point),
        }
    }

    /// Met à jour la mémoire et le verdict.
    pub(super) fn judge(&mut self) {
        self.memory = memory_lives(&self.points);
        let judged: Vec<bool> = self.memory.iter().filter_map(|m| m.stable).collect();
        self.verdict = Verdict {
            memory: (!judged.is_empty()).then(|| judged.iter().all(|s| *s)),
            inventory: match (self.items_lost + self.sessions_lost, self.wrong_in_database) {
                (0, None) => None,
                (0, Some(0)) => Some(self.items_seen > 0),
                _ => Some(false),
            },
            tick: (self.build == "release" && self.ticks > 0)
                .then_some(self.late_ticks as f64 <= self.late_allowed()),
            recovery: (!self.cuts.is_empty()).then(|| {
                self.cuts.iter().all(|c| {
                    // Une coupure en cours n'est pas encore jugée.
                    c.back_after.map_or(!self.finished, |s| s <= RETURN_LIMIT)
                        && (c.cut.may_disconnect() || c.disconnected == 0)
                })
            }),
        };
        let v = &self.verdict;
        let all = [v.memory, v.inventory, v.tick, v.recovery];
        self.passed = if !self.finished {
            None
        } else if all.contains(&Some(false)) {
            Some(false)
        } else if self.stopped_early || all.contains(&None) {
            None
        } else {
            Some(true)
        };
    }

    /// Ticks trop longs tolérés jusqu'ici.
    fn late_allowed(&self) -> f64 {
        let lives = self.points.last().map_or(1, |p| p.life + 1);
        self.ticks as f64 * LATE_SHARE + lives as f64 * LATE_PER_LIFE
    }

    /// Phrase de résultat.
    #[must_use]
    pub fn summary(&self) -> String {
        let state = match (self.finished, self.passed) {
            (false, _) => "en cours",
            (true, Some(true)) => "réussi",
            (true, Some(false)) => "échoué",
            (true, None) => "terminé, un critère n'a pas pu être jugé",
        };
        format!(
            "essai {state} : {}, {} bots et {} joueurs, {} coupures sur {}, {} objets gagnés, \
             {} perdus, tick moyen {:.1} ms, {} ticks sur {} au-dessus de 50 ms",
            duration(self.elapsed),
            self.plan.bots,
            self.plan.players,
            self.cuts.len(),
            self.cuts_planned,
            self.items_seen,
            self.items_lost,
            self.mean_tick_ms,
            self.late_ticks,
            self.ticks
        )
    }

    /// Écrit `rapport.json` et `rapport.html` dans `dir`.
    ///
    /// # Errors
    /// Dossier impossible à écrire.
    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        se_core::write_atomic(dir.join("rapport.json"), serde_json::to_vec_pretty(self)?)?;
        se_core::write_atomic(dir.join("rapport.html"), self.html())
    }

    /// Page du rapport.
    #[must_use]
    pub fn html(&self) -> String {
        let mark = |v: Option<bool>| match v {
            Some(true) => "<b class=ok>Rempli</b>",
            Some(false) => "<b class=ko>Non rempli</b>",
            None => "<b>Non jugé</b>",
        };
        let v = &self.verdict;
        let mut out = String::from(HEAD);
        let _ = write!(
            out,
            "<h1>Essai d'endurance</h1><p>{}</p><table><tr><th>Critère</th><th>Résultat</th>\
             <th>Mesure</th></tr>",
            escape(&capital(&self.summary()))
        );
        let lives: Vec<String> = self
            .memory
            .iter()
            .filter(|m| m.stable.is_some())
            .map(|m| format!("{:.0} → {:.0} Mo", m.start_mb, m.end_mb))
            .collect();
        let slowest = self
            .cuts
            .iter()
            .filter_map(|c| c.back_after)
            .fold(0.0, f64::max);
        let rows = [
            (
                "Mémoire stable",
                v.memory,
                if lives.is_empty() {
                    "Il faut au moins 90 minutes entre deux démarrages".to_owned()
                } else {
                    lives.join(", ")
                },
            ),
            (
                "Aucune perte d'inventaire",
                v.inventory,
                format!(
                    "{} objets gagnés, {} perdus, {} sessions perdues",
                    self.items_seen, self.items_lost, self.sessions_lost
                ),
            ),
            (
                "Tick sous 50 ms",
                v.tick,
                format!(
                    "moyen {:.1} ms, pire {:.1} ms, {} au-dessus sur {}",
                    self.mean_tick_ms, self.worst_tick_ms, self.late_ticks, self.ticks
                ),
            ),
            (
                "Retour des joueurs",
                v.recovery,
                format!("{slowest:.1} s au plus après une coupure"),
            ),
        ];
        for (name, verdict, measure) in rows {
            let _ = write!(
                out,
                "<tr><td>{name}</td><td>{}</td><td>{}</td></tr>",
                mark(verdict),
                escape(&measure)
            );
        }
        out.push_str("</table>");
        let restarts: Vec<f64> = self.cuts.iter().map(|c| c.at).collect();
        let curve = |f: &dyn Fn(&Point) -> Option<f64>| -> Vec<(usize, f64, f64)> {
            self.points
                .iter()
                .filter_map(|p| f(p).map(|y| (p.life, p.at, y)))
                .collect()
        };
        chart(
            &mut out,
            "Mémoire du serveur (Mo)",
            &curve(&|p| p.memory_mb),
            &restarts,
            self.elapsed,
            None,
        );
        chart(
            &mut out,
            "Tick le plus long (ms)",
            &curve(&|p| Some(p.worst_ms)),
            &restarts,
            self.elapsed,
            Some(TICK_LIMIT_MS),
        );
        out.push_str(
            "<h2>Coupures</h2><table><tr><th>Moment</th><th>Coupure</th>\
             <th>Joueurs déconnectés</th><th>Tous revenus en</th></tr>",
        );
        for cut in &self.cuts {
            let _ = write!(
                out,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                duration(cut.at),
                escape(&cut.label),
                cut.disconnected,
                cut.back_after
                    .map_or_else(|| "en attente".to_owned(), |s| format!("{s:.1} s"))
            );
        }
        out.push_str("</table>");
        if !self.problems.is_empty() {
            out.push_str("<h2>Anomalies</h2><ul>");
            for problem in &self.problems {
                let _ = write!(out, "<li>{}</li>", escape(problem));
            }
            out.push_str("</ul>");
        }
        let _ = write!(
            out,
            "<p class=note>Serveur compilé en {}. Traits verticaux : coupures.</p></main></html>",
            self.build
        );
        out
    }
}

const HEAD: &str = "<!DOCTYPE html><html lang=fr><meta charset=utf-8>\
<meta name=viewport content='width=device-width,initial-scale=1'><title>Essai d'endurance</title>\
<style>body{font:16px/1.5 system-ui,sans-serif;margin:0;background:#fff;color:#1d2128}\
main{max-width:900px;margin:auto;padding:24px}table{border-collapse:collapse;width:100%}\
td,th{text-align:left;padding:6px 12px 6px 0;border-bottom:1px solid #d9dde3}\
.ok{color:#12703f}.ko{color:#b3261e}.note{color:#59616d}svg{width:100%;height:auto}\
text{font-size:12px;fill:#59616d}</style><main>";

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    })
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Durée lisible.
fn duration(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min {:02} s", s / 60, s % 60),
        _ => format!("{} h {:02} min", s / 3600, s % 3600 / 60),
    }
}

/// Courbe SVG : une ligne par vie du serveur, un trait vertical par coupure, une limite.
fn chart(
    out: &mut String,
    title: &str,
    curve: &[(usize, f64, f64)],
    marks: &[f64],
    span: f64,
    limit: Option<f64>,
) {
    const WIDTH: f64 = 850.0;
    const HEIGHT: f64 = 200.0;
    let top = curve.iter().map(|c| c.2).chain(limit).fold(1.0, f64::max) * 1.1;
    let x = |at: f64| 40.0 + (WIDTH - 45.0) * at / span.max(1.0);
    let y = |value: f64| 10.0 + HEIGHT * (1.0 - value / top);
    let _ = write!(
        out,
        "<h2>{title}</h2><svg viewBox='0 0 {WIDTH} 235' role=img aria-label='{title}'>"
    );
    for at in marks {
        let _ = write!(out, "<path d='M{0:.1} 10V210' stroke='#d9dde3'/>", x(*at));
    }
    for value in [0.0, top / 2.2, top / 1.1] {
        let _ = write!(
            out,
            "<path d='M40 {0:.1}H845' stroke='#eceff3'/><text x=0 y={1:.1}>{value:.0}</text>",
            y(value),
            y(value) + 4.0
        );
    }
    if let Some(limit) = limit {
        let _ = write!(
            out,
            "<path d='M40 {0:.1}H845' stroke='#b3261e' stroke-dasharray='5 4'/>",
            y(limit)
        );
    }
    let mut life = None;
    let mut path = String::new();
    for (l, at, value) in curve {
        let command = if life == Some(l) { 'L' } else { 'M' };
        life = Some(l);
        let _ = write!(path, "{command}{:.1} {:.1}", x(*at), y(*value));
    }
    let _ = write!(
        out,
        "<path d='{path}' fill=none stroke='#1f5fbf' stroke-width=1.5 />\
         <text x=40 y=230>0</text><text x=845 y=230 text-anchor=end>{}</text></svg>",
        duration(span)
    );
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// Mémoire de chaque vie : médiane du premier quart après la mise en route, comparée à celle
/// du dernier quart. Une médiane ne voit pas les pointes passagères, seulement une fuite.
fn memory_lives(points: &[Point]) -> Vec<MemoryLife> {
    let mut lives = Vec::new();
    let count = points.last().map_or(0, |p| p.life + 1);
    for life in 0..count {
        let of_life: Vec<&Point> = points.iter().filter(|p| p.life == life).collect();
        let (Some(first), Some(last)) = (of_life.first(), of_life.last()) else {
            continue;
        };
        let seconds = last.at - first.at;
        let judged = seconds >= MEMORY_MIN_LIFE;
        let from = first.at + if judged { MEMORY_WARM_UP } else { 0.0 };
        let quarter = (last.at - from) / 4.0;
        let median_of = |start: f64, end: f64| {
            median(
                of_life
                    .iter()
                    .filter(|p| p.at >= start && p.at <= end)
                    .filter_map(|p| p.memory_mb)
                    .collect(),
            )
        };
        let start_mb = median_of(from, from + quarter);
        let end_mb = median_of(last.at - quarter, last.at);
        let allowed = (start_mb * MEMORY_GROWTH.0).max(MEMORY_GROWTH.1);
        lives.push(MemoryLife {
            life,
            seconds,
            start_mb,
            end_mb,
            stable: (judged && start_mb > 0.0).then_some(end_mb - start_mb <= allowed),
        });
    }
    lives
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(seconds: u64) -> EnduranceReport {
        let plan = EndurancePlan::new(seconds, "essai".into(), "server".into());
        let mut report = EnduranceReport::new(plan, 0);
        report.build = "release".to_owned();
        report
    }

    fn live(report: &mut EnduranceReport, leak_per_hour: f64) {
        for i in 0..(6 * 3600 / 10) {
            let at = f64::from(i) * 10.0;
            let point = Point {
                at,
                life: 0,
                mean_ms: 20.0,
                worst_ms: 30.0,
                memory_mb: Some(400.0 + leak_per_hour * at / 3600.0 + f64::from(i % 7)),
            };
            report.measure(point, 200, 0);
        }
    }

    #[test]
    fn a_leak_fails_and_a_steady_server_passes() {
        for (leak, stable) in [(0.0, true), (1.0, true), (10.0, false)] {
            let mut report = report(EndurancePlan::DAY);
            live(&mut report, leak);
            report.items_seen = 10;
            report.wrong_in_database = Some(0);
            report.cuts.push(CutReport {
                at: 5.0,
                cut: Cut::ServerKilled,
                label: Cut::ServerKilled.label().to_owned(),
                disconnected: 50,
                back_after: Some(4.0),
            });
            report.finished = true;
            report.judge();
            assert_eq!(report.verdict.memory, Some(stable), "{leak} Mo/h");
            assert_eq!(report.passed, Some(stable));
            assert!(report.points.len() <= MAX_POINTS + 1);
        }
    }

    #[test]
    fn a_restart_may_cost_two_late_ticks() {
        for (late, passed) in [(4, true), (5, false)] {
            let mut report = report(120);
            report.measure(Point::default(), 100, 0);
            let point = Point {
                life: 1,
                ..Point::default()
            };
            report.measure(point, 100, late);
            report.judge();
            assert_eq!(report.verdict.tick, Some(passed), "{late} ticks trop longs");
        }
    }

    #[test]
    fn a_short_run_does_not_claim_a_stable_memory() {
        let mut report = report(120);
        report.measure(
            Point {
                at: 1.0,
                memory_mb: Some(300.0),
                ..Point::default()
            },
            20,
            0,
        );
        report.finished = true;
        report.judge();
        assert_eq!((report.verdict.memory, report.passed), (None, None));
        // Un joueur déconnecté par une simple coupure de la base : échec.
        report.cuts.push(CutReport {
            at: 5.0,
            cut: Cut::DatabaseClosed,
            label: String::new(),
            disconnected: 1,
            back_after: Some(0.0),
        });
        report.judge();
        assert_eq!(report.passed, Some(false));
        let html = report.html();
        assert!(
            html.contains("Non rempli") && html.contains("90 minutes"),
            "{html}"
        );
    }
}
