//! Métriques au format texte Prometheus (`GET /metrics` de la console web), lues par
//! Prometheus puis affichées par Grafana (tableau de bord : `deploy/grafana/`).

use std::fmt::Write;

/// Type de métrique.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricKind {
    /// Valeur qui monte et descend.
    Gauge,
    /// Compteur qui ne fait que monter.
    Counter,
}

/// Une métrique (une ligne de valeur, étiquettes facultatives).
#[derive(Debug, Clone, PartialEq)]
pub struct Metric {
    /// Nom (`se_players`…).
    pub name: &'static str,
    /// Description.
    pub help: &'static str,
    /// Type.
    pub kind: MetricKind,
    /// Étiquettes (`server="Arène"`).
    pub labels: Vec<(&'static str, String)>,
    /// Valeur.
    pub value: f64,
}

impl Metric {
    /// Jauge sans étiquette.
    #[must_use]
    pub fn gauge(name: &'static str, help: &'static str, value: f64) -> Self {
        Self {
            name,
            help,
            kind: MetricKind::Gauge,
            labels: Vec::new(),
            value,
        }
    }

    /// Compteur sans étiquette.
    #[must_use]
    pub fn counter(name: &'static str, help: &'static str, value: f64) -> Self {
        Self {
            kind: MetricKind::Counter,
            ..Self::gauge(name, help, value)
        }
    }

    /// Ajoute une étiquette.
    #[must_use]
    pub fn label(mut self, key: &'static str, value: impl Into<String>) -> Self {
        self.labels.push((key, value.into()));
        self
    }
}

fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// Texte Prometheus (format d'exposition 0.0.4). `HELP`/`TYPE` une fois par nom.
#[must_use]
pub fn render_metrics(metrics: &[Metric]) -> String {
    let mut out = String::new();
    let mut seen: Vec<&str> = Vec::new();
    for m in metrics {
        if !seen.contains(&m.name) {
            seen.push(m.name);
            let kind = match m.kind {
                MetricKind::Gauge => "gauge",
                MetricKind::Counter => "counter",
            };
            let _ = writeln!(out, "# HELP {} {}", m.name, m.help);
            let _ = writeln!(out, "# TYPE {} {kind}", m.name);
        }
        let labels = if m.labels.is_empty() {
            String::new()
        } else {
            let inner: Vec<String> = m
                .labels
                .iter()
                .map(|(k, v)| format!("{k}=\"{}\"", escape(v)))
                .collect();
            format!("{{{}}}", inner.join(","))
        };
        let value = if m.value.is_finite() { m.value } else { 0.0 };
        let _ = writeln!(out, "{}{labels} {value}", m.name);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposition_format() {
        let text = render_metrics(&[
            Metric::gauge("se_players", "Joueurs connectés", 3.0).label("server", "Arène \"1\""),
            Metric::gauge("se_players", "Joueurs connectés", 1.0).label("server", "B"),
            Metric::counter("se_bans_total", "Bans prononcés", 2.0),
        ]);
        assert_eq!(text.matches("# TYPE se_players gauge").count(), 1);
        assert!(
            text.contains("se_players{server=\"Arène \\\"1\\\"\"} 3"),
            "{text}"
        );
        assert!(
            text.contains("# TYPE se_bans_total counter\nse_bans_total 2"),
            "{text}"
        );
    }
}
