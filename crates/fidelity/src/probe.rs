//! Ce qu'une sonde reçoit et ce qu'elle rend.

use std::path::Path;

use serde::Serialize;
use thiserror::Error;

use crate::defect::Defect;
use crate::file::{Line, Tolerance};

/// Demande faite à une sonde.
#[derive(Debug, Clone, Copy)]
pub struct Ask<'a> {
    /// Lignes à mesurer (toutes de cette sonde).
    pub lines: &'a [&'a Line],
    /// Préréglage de qualité ; sans objet pour une sonde qui n'en dépend pas.
    pub quality: &'a str,
    /// Défaut simulé.
    pub defect: Option<Defect>,
    /// Mode complet : ce qu'une sonde garde d'une fois à l'autre se refait.
    pub fresh: bool,
    /// Dossier où chercher les scènes citées par les lignes.
    pub assets: Option<&'a Path>,
}

impl Ask<'_> {
    /// `true` si une ligne demande une mesure qui commence par `prefix`.
    #[must_use]
    pub fn wants(&self, prefix: &str) -> bool {
        self.lines
            .iter()
            .any(|l| l.measure.as_deref().is_some_and(|m| m.starts_with(prefix)))
    }
}

/// Temps de calcul de ce qui est mesuré, avec les mêmes réglages que l'écart.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Cost {
    /// Durée (ms).
    pub ms: f64,
    /// Pour quoi : « image », « tick », « essai », « seconde ».
    pub per: &'static str,
}

/// Courbe mesurée face à la courbe attendue.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Curve {
    /// Axe horizontal, avec l'unité.
    pub x: String,
    /// Axe vertical, avec l'unité.
    pub y: String,
    /// Points mesurés.
    pub measured: Vec<[f64; 2]>,
    /// Points attendus (vide si la référence n'est qu'une valeur).
    pub expected: Vec<[f64; 2]>,
}

/// Image à regarder.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Picture {
    /// Ce qu'elle montre : « moteur », « référence », « écarts ».
    pub title: String,
    /// Fichier PNG complet.
    #[serde(skip)]
    pub png: Vec<u8>,
}

/// Une mesure rendue par une sonde.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reading {
    /// Nom de la mesure, celui que les lignes citent.
    pub measure: String,
    /// Valeur mesurée.
    pub value: f64,
    /// Valeur juste, si la sonde la calcule elle-même (formule qui dépend de l'essai).
    pub expected: Option<f64>,
    /// Tolérance du banc, si la ligne n'en donne pas.
    pub tolerance: Option<Tolerance>,
    /// Coût.
    pub cost: Option<Cost>,
    /// Courbe.
    pub curve: Option<Curve>,
    /// Images.
    pub pictures: Vec<Picture>,
    /// Le défaut demandé a touché cette mesure : c'est la cause à citer.
    pub faulty: bool,
}

impl Reading {
    /// Mesure simple.
    #[must_use]
    pub fn new(measure: impl Into<String>, value: f64) -> Self {
        Self {
            measure: measure.into(),
            value,
            ..Self::default()
        }
    }

    /// Avec la valeur juste, calculée par la sonde.
    #[must_use]
    pub fn expecting(mut self, expected: f64) -> Self {
        self.expected = Some(expected);
        self
    }

    /// Avec la tolérance du banc.
    #[must_use]
    pub fn within(mut self, tolerance: Tolerance) -> Self {
        self.tolerance = Some(tolerance);
        self
    }

    /// Avec son coût.
    #[must_use]
    pub fn costing(mut self, ms: f64, per: &'static str) -> Self {
        self.cost = Some(Cost { ms, per });
        self
    }

    /// Mesure touchée par le défaut demandé.
    #[must_use]
    pub fn faulty(mut self, faulty: bool) -> Self {
        self.faulty = faulty;
        self
    }

    /// Avec sa courbe.
    #[must_use]
    pub fn drawn(mut self, curve: Curve) -> Self {
        self.curve = Some(curve);
        self
    }
}

/// Pourquoi une sonde n'a rien mesuré.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProbeError {
    /// Cette machine ne peut pas : pas de carte graphique, pas de rayons matériels…
    #[error("{0}")]
    Unavailable(String),
    /// Le banc a échoué.
    #[error("{0}")]
    Failed(String),
}

/// Un banc du moteur, branché sur le tableau.
pub trait Probe: Send {
    /// Nom cité par les lignes (`probe = "physics"`).
    fn name(&self) -> &'static str;

    /// Dossiers du code mesuré : un écart qui grandit y cherche sa cause.
    fn sources(&self) -> &'static [&'static str];

    /// `true` si le résultat dépend du préréglage de qualité.
    fn per_quality(&self) -> bool {
        false
    }

    /// Mesure ce que `ask` demande ; des mesures en plus ne gênent pas.
    ///
    /// # Errors
    /// Voir [`ProbeError`].
    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError>;
}
