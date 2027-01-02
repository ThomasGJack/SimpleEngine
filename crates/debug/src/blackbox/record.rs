//! Un enregistrement : ce qu'il contient, et son fichier `.seblackbox`.
//!
//! Le fichier est une suite de lignes JSON : l'en-tête, puis un élément par ligne. Il s'écrit au
//! fil de la partie et reste lisible après un plantage : une dernière ligne coupée est ignorée.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::metric::{Metric, Values};
use crate::DebugError;
use crate::machine::Hardware;

/// Version du format `.seblackbox`.
pub const BLACKBOX_VERSION: u32 = 1;
/// Extension des enregistrements.
pub const BLACKBOX_EXTENSION: &str = "seblackbox";

/// Ce que faisait le moteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// Scène ouverte dans l'éditeur, jeu arrêté.
    #[default]
    Editing,
    /// Jeu lancé dans l'éditeur.
    Playing,
    /// Jeu lancé seul, hors de l'éditeur.
    Game,
}

/// En-tête d'un enregistrement.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Header {
    /// Version du format.
    pub version: u32,
    /// Version du moteur.
    pub engine: String,
    /// Moteur compilé sans optimisation : ses temps ne valent rien pour juger un jeu.
    #[serde(default)]
    pub debug_build: bool,
    /// Début (secondes Unix).
    pub started_unix: u64,
    /// Ce que faisait le moteur.
    pub activity: Activity,
    /// Scène ouverte.
    #[serde(default)]
    pub scene: Option<String>,
    /// Machine.
    #[serde(default)]
    pub hardware: Hardware,
}

/// Mesures d'une demi-seconde.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// Fin de la mesure, en secondes depuis le début.
    pub t: f64,
    /// Durée couverte, en secondes.
    pub seconds: f64,
    /// Images affichées.
    pub frames: u32,
    /// Répartition des durées d'image : (case, nombre), voir [`bucket_ms`].
    pub spread: Vec<(u16, u32)>,
    /// Valeurs.
    pub values: Values,
    /// Étapes de logique les plus longues : nom, ms par tick.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub systems: Vec<(String, f64)>,
    /// Passes les plus longues sur la carte graphique : nom, ms.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passes: Vec<(String, f64)>,
    /// Place de la caméra (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
}

/// Une image bien plus longue que ses voisines.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Hitch {
    /// Instant, en secondes depuis le début.
    pub t: f64,
    /// Durée de l'image.
    pub ms: f64,
    /// Durée habituelle à ce moment.
    pub usual_ms: f64,
    /// Ce qui a pris le temps : nom, ms, du plus long au plus court.
    pub parts: Vec<(String, f64)>,
}

/// Chose arrivée pendant l'enregistrement.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Instant, en secondes depuis le début.
    pub t: f64,
    /// Ce qui s'est passé.
    pub text: String,
}

/// Ce qui occupe une mémoire.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Holder {
    /// Ce que c'est, en clair.
    pub name: String,
    /// Mo occupés.
    pub mb: f64,
    /// Les plus gros éléments : nom, Mo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub largest: Vec<(String, f64)>,
}

/// Contenu de la mémoire à un instant.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MemoryContent {
    /// Instant, en secondes depuis le début.
    pub t: f64,
    /// Mémoire vive du moteur, du plus gros au plus petit.
    pub ram: Vec<Holder>,
    /// Mémoire vidéo, du plus gros au plus petit.
    #[serde(default)]
    pub video: Vec<Holder>,
    /// Modèles les plus gros en mémoire vidéo : nom, Mo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub video_models: Vec<(String, f64)>,
}

/// Une ligne du fichier.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Line {
    Blackbox(Box<Header>),
    Moment(Moment),
    Hitch(Hitch),
    Event(Event),
    Memory(MemoryContent),
}

/// Un enregistrement complet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recording {
    /// En-tête.
    pub header: Header,
    /// Mesures, de la plus ancienne à la plus récente.
    pub moments: Vec<Moment>,
    /// Images longues.
    pub hitches: Vec<Hitch>,
    /// Événements.
    pub events: Vec<Event>,
    /// Contenu de la mémoire, de temps en temps.
    pub memory: Vec<MemoryContent>,
}

/// Largeur d'une case de durée : 4 %.
const BUCKET: f64 = 1.04;
/// Durée de la première case (ms).
const FIRST_MS: f64 = 0.1;

/// Case d'une durée d'image.
#[must_use]
pub(crate) fn bucket_of(ms: f64) -> u16 {
    let n = (ms.max(FIRST_MS) / FIRST_MS).ln() / BUCKET.ln();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = n.round().clamp(0.0, 600.0) as u16;
    n
}

/// Durée (ms) au milieu d'une case de [`Moment::spread`].
#[must_use]
pub fn bucket_ms(bucket: u16) -> f64 {
    FIRST_MS * BUCKET.powi(i32::from(bucket))
}

impl Recording {
    /// Durée, en secondes.
    #[must_use]
    pub fn seconds(&self) -> f64 {
        self.moments.last().map_or(0.0, |m| m.t)
    }

    /// Partie comprise entre deux instants (s).
    #[must_use]
    pub fn between(&self, from: f64, to: f64) -> Self {
        let inside = |t: f64| t >= from && t <= to;
        Self {
            header: self.header.clone(),
            moments: (self.moments.iter().filter(|m| inside(m.t)).cloned()).collect(),
            hitches: (self.hitches.iter().filter(|h| inside(h.t)).cloned()).collect(),
            events: (self.events.iter().filter(|e| inside(e.t)).cloned()).collect(),
            memory: (self.memory.iter().filter(|m| inside(m.t)).cloned()).collect(),
        }
    }

    /// Durée d'image (ms) que la part `p` (0 à 1) des images ne dépasse pas.
    #[must_use]
    pub fn frame_percentile(&self, p: f64) -> Option<f64> {
        let mut all = std::collections::BTreeMap::<u16, u64>::new();
        for (bucket, count) in self.moments.iter().flat_map(|m| &m.spread) {
            *all.entry(*bucket).or_default() += u64::from(*count);
        }
        let total: u64 = all.values().sum();
        #[allow(clippy::cast_precision_loss)]
        let wanted = total as f64 * p.clamp(0.0, 1.0);
        let mut seen = 0u64;
        for (bucket, count) in &all {
            seen += count;
            #[allow(clippy::cast_precision_loss)]
            if seen as f64 >= wanted {
                return Some(bucket_ms(*bucket));
            }
        }
        None
    }

    /// Valeurs de `metric` : (instant, valeur).
    pub fn series(&self, metric: Metric) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.moments
            .iter()
            .filter_map(move |m| Some((m.t, m.values.get(metric)?)))
    }

    /// Lit un fichier `.seblackbox`.
    ///
    /// # Errors
    /// Fichier absent, sans en-tête, ou écrit par une version plus récente du format.
    pub fn load(path: &Path) -> Result<Self, DebugError> {
        let text = std::fs::read_to_string(path).map_err(|e| DebugError::io(path, &e))?;
        Self::parse(&text).map_err(|message| DebugError::Json {
            path: path.display().to_string(),
            reason: message,
        })
    }

    /// Lit la première ligne d'un fichier `.seblackbox`.
    pub(crate) fn load_header(path: &Path) -> Result<Header, DebugError> {
        let file = std::fs::File::open(path).map_err(|e| DebugError::io(path, &e))?;
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(file), &mut line)
            .map_err(|e| DebugError::io(path, &e))?;
        let rec = Self::parse(&line).map_err(|reason| DebugError::Json {
            path: path.display().to_string(),
            reason,
        })?;
        Ok(rec.header)
    }

    /// Lit le texte d'un fichier `.seblackbox`.
    ///
    /// # Errors
    /// Pas d'en-tête, ou version plus récente.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        let header = match lines.next().map(serde_json::from_str) {
            Some(Ok(Line::Blackbox(header))) => *header,
            _ => return Err("la première ligne n'est pas l'en-tête « blackbox »".to_owned()),
        };
        if header.version > BLACKBOX_VERSION {
            return Err(format!(
                "format version {}, ce moteur lit jusqu'à la version {BLACKBOX_VERSION}",
                header.version
            ));
        }
        let mut out = Self {
            header,
            ..Self::default()
        };
        // Une ligne inconnue ou coupée n'empêche pas de lire les autres.
        for line in lines.filter_map(|l| serde_json::from_str(l).ok()) {
            out.push(line);
        }
        Ok(out)
    }

    pub(crate) fn push(&mut self, line: Line) {
        match line {
            Line::Blackbox(header) => self.header = *header,
            Line::Moment(m) => self.moments.push(m),
            Line::Hitch(h) => self.hitches.push(h),
            Line::Event(e) => self.events.push(e),
            Line::Memory(m) => self.memory.push(m),
        }
    }
}
