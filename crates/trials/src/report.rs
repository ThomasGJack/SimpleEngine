//! Résultat d'un essai : valeurs mesurées, attendues, et plus grand écart image par image.

use serde::Serialize;

/// Ce que vaut une ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Valeur chiffrée par la référence, avec sa tolérance.
    Value,
    /// Comportement attendu ; le nombre sert à le constater.
    Behaviour,
    /// Donnée pour comparer, sans verdict : la référence elle-même est indicative.
    Indicative,
}

/// Plus grand écart d'une trajectoire avec la référence.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Gap {
    /// Grandeur suivie.
    pub quantity: &'static str,
    /// Unité.
    pub unit: &'static str,
    /// Instant (s).
    pub time: f64,
    /// Valeur du moteur à cet instant.
    pub measured: f64,
    /// Valeur de la référence.
    pub expected: f64,
    /// Écart.
    pub error: f64,
}

impl Gap {
    /// Compare deux suites prises aux mêmes instants, une toutes les `1 / rate` secondes,
    /// jusqu'à `until` (s).
    pub(crate) fn of(
        (quantity, unit): (&'static str, &'static str),
        rate: u32,
        measured: &[f64],
        expected: impl Fn(f64) -> f64,
        until: f64,
    ) -> (Self, Vec<[f64; 3]>) {
        let mut curve = Vec::with_capacity(measured.len());
        let mut worst = Self {
            quantity,
            unit,
            time: 0.0,
            measured: measured.first().copied().unwrap_or(f64::NAN),
            expected: expected(0.0),
            error: 0.0,
        };
        for (i, value) in measured.iter().enumerate() {
            let time = i as f64 / f64::from(rate);
            if time > until {
                break;
            }
            let wanted = expected(time);
            curve.push([time, *value, wanted]);
            let error = (value - wanted).abs();
            // Une valeur qui n'est pas un nombre est le pire des écarts.
            if error.is_nan() || error > worst.error {
                worst = Self {
                    time,
                    measured: *value,
                    expected: wanted,
                    error,
                    ..worst
                };
            }
        }
        (worst, curve)
    }
}

/// Une grandeur mesurée et comparée. Mêmes champs que [`se_physics::reference::Measure`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrialLine {
    /// Objet de l'essai.
    pub object: String,
    /// Grandeur.
    pub quantity: &'static str,
    /// Unité des valeurs.
    pub unit: &'static str,
    /// Valeur mesurée.
    pub measured: f64,
    /// Valeur attendue.
    pub expected: f64,
    /// Écart, dans l'unité `error_unit`.
    pub error: f64,
    /// Écart permis.
    pub tolerance: f64,
    /// Unité de l'écart.
    pub error_unit: &'static str,
    /// Écart dans la marge (toujours vrai pour une ligne indicative).
    pub ok: bool,
    /// Sorte de ligne.
    pub kind: Kind,
    /// Plus grand écart de la trajectoire, image par image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<Gap>,
    /// Trajectoire comparée : instant (s), valeur du moteur, valeur de la référence. Hors du
    /// JSON, trop longue pour un tableau.
    #[serde(skip)]
    pub curve: Vec<[f64; 3]>,
}

impl TrialLine {
    pub(crate) fn new(
        object: &str,
        (quantity, unit): (&'static str, &'static str),
        (measured, expected): (f64, f64),
        (error, tolerance, error_unit): (f64, f64, &'static str),
    ) -> Self {
        Self {
            object: object.to_owned(),
            quantity,
            unit,
            measured,
            expected,
            error,
            tolerance,
            error_unit,
            ok: error <= tolerance,
            kind: Kind::Value,
            gap: None,
            curve: Vec::new(),
        }
    }

    /// Écart relatif, en pour cent.
    pub(crate) fn relative(
        object: &str,
        what: (&'static str, &'static str),
        (measured, expected): (f64, f64),
        tolerance: f64,
    ) -> Self {
        let error = ((measured - expected) / expected).abs() * 100.0;
        Self::new(object, what, (measured, expected), (error, tolerance, "%"))
    }

    /// Écart absolu, dans l'unité de la grandeur.
    pub(crate) fn absolute(
        object: &str,
        what: (&'static str, &'static str),
        (measured, expected): (f64, f64),
        tolerance: f64,
    ) -> Self {
        let error = (measured - expected).abs();
        Self::new(
            object,
            what,
            (measured, expected),
            (error, tolerance, what.1),
        )
    }

    /// Durée comparée en images de référence.
    pub(crate) fn images(
        object: &str,
        quantity: &'static str,
        (measured, expected): (f64, f64),
        tolerance: f64,
    ) -> Self {
        let error = (measured - expected).abs() * crate::csv::FRAMES;
        let what = (quantity, "s");
        Self::new(
            object,
            what,
            (measured, expected),
            (error, tolerance, "images"),
        )
    }

    pub(crate) fn with_gap(mut self, (gap, curve): (Gap, Vec<[f64; 3]>)) -> Self {
        self.gap = Some(gap);
        self.curve = curve;
        self
    }

    pub(crate) fn behaviour(mut self) -> Self {
        self.kind = Kind::Behaviour;
        self
    }

    pub(crate) fn indicative(mut self) -> Self {
        self.kind = Kind::Indicative;
        self.ok = true;
        self
    }
}

/// Résultat d'un essai.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrialReport {
    /// Numéro.
    pub trial: &'static str,
    /// Titre.
    pub title: &'static str,
    /// Ticks par seconde.
    pub rate: u32,
    /// Toutes les lignes sont dans leur marge.
    pub ok: bool,
    /// Mesures.
    pub lines: Vec<TrialLine>,
}

/// Nombre court, à la française.
fn number(value: f64) -> String {
    let digits = match value.abs() {
        v if v >= 100.0 => 1,
        v if v >= 10.0 => 2,
        _ => 3,
    };
    format!("{value:.digits$}").replace('.', ",")
}

/// Tableau Markdown lisible : une ligne par mesure.
#[must_use]
pub fn table(reports: &[TrialReport]) -> String {
    let mut out = String::from(
        "| Essai | Objet | Grandeur | Mesuré | Attendu | Écart | Permis | Plus grand écart en route | |\n\
         |---|---|---|---|---|---|---|---|---|\n",
    );
    for report in reports {
        for l in &report.lines {
            let gap = l.gap.map_or_else(String::new, |g| {
                format!(
                    "{} : {} {} à {} s",
                    g.quantity,
                    number(g.error),
                    g.unit,
                    number(g.time)
                )
            });
            let verdict = match (l.kind, l.ok) {
                (Kind::Indicative, _) => "indicatif",
                (_, true) => "juste",
                (_, false) => "HORS MARGE",
            };
            let cells = [
                format!("{} {}", report.trial, report.title),
                l.object.clone(),
                l.quantity.to_owned(),
                format!("{} {}", number(l.measured), l.unit),
                format!("{} {}", number(l.expected), l.unit),
                format!("{} {}", number(l.error), l.error_unit),
                format!("{} {}", number(l.tolerance), l.error_unit),
                gap,
                verdict.to_owned(),
            ];
            out.push_str("| ");
            out.push_str(&cells.map(|c| c.trim_end().to_owned()).join(" | "));
            out.push_str(" |\n");
        }
    }
    out
}
