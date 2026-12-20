//! Format `.sebrain` (TOML lisible) : ce que le cerveau perçoit (sens), ce qu'il peut
//! faire (actions), son architecture et l'empreinte de ses poids (`.sebrain.bin`).
//!
//! ```toml
//! version = 1
//! name = "porteur_eau"
//! kind = "mlp"              # mlp | gru
//! hidden = [32, 32]
//! activation = "tanh"       # tanh | relu
//! precision = "i8"          # f32 | i8
//! rate_hz = 20
//! weights = "porteur_eau.sebrain.bin"
//! weights_sha256 = "…"
//! [lod]
//! distance = 80.0
//! rate_hz = 4
//! [[senses]]
//! kind = "target"
//! target = "Puits"
//! [[actions]]
//! kind = "move_to"
//! targets = ["Puits", "Village"]
//! ```

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::{BrainError, BrainResult, list_or_none};

/// Version du format `.sebrain`.
pub const SEBRAIN_VERSION: u32 = 1;

/// Plafond de neurones par couche (garde les cerveaux « mini »).
pub const MAX_LAYER: usize = 1024;

/// Plafond de rayons d'un sens `rays`.
pub const MAX_RAYS: usize = 32;

/// Architecture du réseau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NetKind {
    /// Perceptron multicouche (sans mémoire).
    #[default]
    Mlp,
    /// Petite cellule récurrente GRU (mémoire courte gardée dans l'ECS), puis couches denses.
    Gru,
}

/// Fonction d'activation des couches cachées.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Activation {
    /// Tangente hyperbolique (déterministe, voir `math::tanh`).
    #[default]
    Tanh,
    /// max(0, x).
    Relu,
}

/// Précision des poids à l'exécution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Precision {
    /// Flottants 32 bits (entraînement, référence).
    F32,
    /// Entiers 8 bits quantifiés par ligne (4× plus petit, plus rapide).
    #[default]
    I8,
}

/// Une cible : nom d'entité (`Name`) ou point [x, y, z].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    /// Entité nommée.
    Named(String),
    /// Point du monde.
    Point([f32; 3]),
}

impl Target {
    /// Libellé lisible.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Named(n) => n.clone(),
            Self::Point(p) => format!("[{}, {}, {}]", p[0], p[1], p[2]),
        }
    }
}

/// Qui compte pour le sens `nearby`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NearbyOf {
    /// Les autres PNJ à cerveau.
    #[default]
    Npcs,
    /// Les joueurs (entités `BrainFocus`).
    Players,
}

fn default_scale() -> f32 {
    50.0
}
fn default_one() -> f32 {
    1.0
}
fn default_period() -> f32 {
    600.0
}

/// Un sens : une ou plusieurs entrées du réseau, calculées depuis l'ECS à chaque décision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Sense {
    /// Direction (x, z) et distance (/ `scale`) vers une cible : 3 entrées.
    Target {
        /// Cible.
        target: Target,
        /// Distance qui vaut 1 (m).
        #[serde(default = "default_scale")]
        scale: f32,
    },
    /// Distance de marche sur le navmesh (`se_nav`, flow field) / `scale` : 1 entrée
    /// (1 si inaccessible ou sans navmesh).
    NavDistance {
        /// Cible.
        target: Target,
        /// Distance qui vaut 1 (m).
        #[serde(default = "default_scale")]
        scale: f32,
    },
    /// `count` rayons autour du PNJ : distance libre sur le navmesh / `range` (0 = mur collé,
    /// 1 = rien jusqu'à `range`) : `count` entrées.
    Rays {
        /// Nombre de rayons (1 à 32), répartis sur un tour.
        count: usize,
        /// Portée (m).
        range: f32,
    },
    /// Entités proches (grille spatiale de cellules comme l'AOI) : nombre dans `radius`
    /// (/ 8) et direction vers la plus proche pondérée par sa proximité : 3 entrées.
    Nearby {
        /// Rayon (m).
        radius: f32,
        /// PNJ ou joueurs.
        #[serde(default)]
        of: NearbyOf,
    },
    /// Valeur nommée du composant `BrainVars` (faim, santé, argent…) / `scale` : 1 entrée.
    Var {
        /// Nom de la valeur.
        name: String,
        /// Valeur qui vaut 1.
        #[serde(default = "default_one")]
        scale: f32,
    },
    /// Horloge du jeu sur une période (s) : sinus et cosinus, 2 entrées.
    Clock {
        /// Durée d'un cycle (s), ex. 600 pour une journée de 10 minutes.
        #[serde(default = "default_period")]
        period_s: f32,
    },
    /// Valeur constante 1 (biais explicite) : 1 entrée.
    Bias,
}

impl Sense {
    /// Noms des sens (pour les messages d'erreur).
    pub const KINDS: &'static [&'static str] = &[
        "target",
        "nav_distance",
        "rays",
        "nearby",
        "var",
        "clock",
        "bias",
    ];

    /// Nombre d'entrées produites.
    #[must_use]
    pub fn width(&self) -> usize {
        match self {
            Self::Target { .. } | Self::Nearby { .. } => 3,
            Self::NavDistance { .. } | Self::Var { .. } | Self::Bias => 1,
            Self::Rays { count, .. } => *count,
            Self::Clock { .. } => 2,
        }
    }

    /// Nom court.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Target { .. } => "target",
            Self::NavDistance { .. } => "nav_distance",
            Self::Rays { .. } => "rays",
            Self::Nearby { .. } => "nearby",
            Self::Var { .. } => "var",
            Self::Clock { .. } => "clock",
            Self::Bias => "bias",
        }
    }

    /// Cible éventuelle.
    #[must_use]
    pub fn target(&self) -> Option<&Target> {
        match self {
            Self::Target { target, .. } | Self::NavDistance { target, .. } => Some(target),
            _ => None,
        }
    }
}

/// Une action : une ou plusieurs sorties du réseau, appliquées à l'ECS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Choisit une destination parmi `targets` (plus forte sortie) et la donne au
    /// `NavAgent` (`se_nav`) : `targets.len()` sorties.
    MoveTo {
        /// Destinations possibles.
        targets: Vec<Target>,
    },
    /// Vitesse de marche dans [min, max] (sigmoïde) donnée au `NavAgent` : 1 sortie.
    Speed {
        /// Vitesse minimale (m/s).
        min: f32,
        /// Vitesse maximale (m/s).
        max: f32,
    },
    /// Choix discret nommé (ex. branche d'un arbre de comportement, lue en Luau) :
    /// `options.len()` sorties.
    Choice {
        /// Nom du choix.
        name: String,
        /// Options.
        options: Vec<String>,
    },
    /// Interrupteur nommé (sortie > 0) : 1 sortie.
    Flag {
        /// Nom.
        name: String,
    },
    /// Valeur continue nommée dans [min, max] : 1 sortie.
    Value {
        /// Nom.
        name: String,
        /// Minimum.
        min: f32,
        /// Maximum.
        max: f32,
    },
}

impl Action {
    /// Noms des actions (pour les messages d'erreur).
    pub const KINDS: &'static [&'static str] = &["move_to", "speed", "choice", "flag", "value"];

    /// Nombre de sorties.
    #[must_use]
    pub fn width(&self) -> usize {
        match self {
            Self::MoveTo { targets } => targets.len(),
            Self::Choice { options, .. } => options.len(),
            Self::Speed { .. } | Self::Flag { .. } | Self::Value { .. } => 1,
        }
    }

    /// Nom de la sortie dans `BrainOutput`.
    #[must_use]
    pub fn output_name(&self) -> &str {
        match self {
            Self::MoveTo { .. } => "move_to",
            Self::Speed { .. } => "speed",
            Self::Choice { name, .. } | Self::Flag { name } | Self::Value { name, .. } => name,
        }
    }
}

/// Niveau de détail : plus loin que `distance` de tout joueur, le cerveau décide à `rate_hz`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lod {
    /// Distance (m) au joueur le plus proche.
    pub distance: f32,
    /// Fréquence des décisions au-delà (Hz).
    pub rate_hz: f32,
}

fn default_version() -> u32 {
    SEBRAIN_VERSION
}
fn default_rate() -> f32 {
    20.0
}

/// Contenu d'un fichier `.sebrain`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrainSpec {
    /// Version du format.
    #[serde(default = "default_version")]
    pub version: u32,
    /// Nom du cerveau.
    pub name: String,
    /// Architecture.
    #[serde(default)]
    pub kind: NetKind,
    /// Tailles des couches cachées (pour `gru`, la première est la mémoire).
    #[serde(default)]
    pub hidden: Vec<usize>,
    /// Activation des couches cachées denses.
    #[serde(default)]
    pub activation: Activation,
    /// Précision des poids.
    #[serde(default)]
    pub precision: Precision,
    /// Fréquence des décisions près des joueurs (Hz).
    #[serde(default = "default_rate")]
    pub rate_hz: f32,
    /// Niveau de détail (facultatif).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lod: Option<Lod>,
    /// Fichier de poids, relatif au `.sebrain`.
    #[serde(default)]
    pub weights: String,
    /// Empreinte SHA-256 (hexadécimal) du fichier de poids.
    #[serde(default)]
    pub weights_sha256: String,
    /// Sens (entrées), dans l'ordre.
    #[serde(default)]
    pub senses: Vec<Sense>,
    /// Actions (sorties), dans l'ordre.
    #[serde(default)]
    pub actions: Vec<Action>,
}

impl BrainSpec {
    /// Nombre d'entrées du réseau.
    #[must_use]
    pub fn inputs(&self) -> usize {
        self.senses.iter().map(Sense::width).sum()
    }

    /// Nombre de sorties du réseau.
    #[must_use]
    pub fn outputs(&self) -> usize {
        self.actions.iter().map(Action::width).sum()
    }

    /// Lit un `.sebrain` (TOML) ; `path` sert aux messages.
    ///
    /// # Errors
    /// TOML invalide ou description incohérente.
    pub fn from_toml_str(text: &str, path: &str) -> BrainResult<Self> {
        let spec: Self = toml::from_str(text).map_err(|e| BrainError::Parse {
            path: path.to_owned(),
            message: format!(
                "{e} (sens possibles : {} ; actions possibles : {})",
                Sense::KINDS.join(", "),
                Action::KINDS.join(", ")
            ),
        })?;
        spec.validate()?;
        Ok(spec)
    }

    /// Écrit le TOML.
    ///
    /// # Errors
    /// Valeur non représentable en TOML (ne devrait pas arriver).
    pub fn to_toml(&self) -> BrainResult<String> {
        toml::to_string_pretty(self).map_err(|e| self.invalid(format!("écriture TOML : {e}")))
    }

    fn invalid(&self, message: String) -> BrainError {
        BrainError::Invalid {
            name: self.name.clone(),
            message,
        }
    }

    /// Vérifie la cohérence de la description.
    ///
    /// # Errors
    /// Version inconnue, aucun sens ou aucune action, tailles hors limites, noms en double.
    pub fn validate(&self) -> BrainResult<()> {
        if self.version != SEBRAIN_VERSION {
            return Err(self.invalid(format!(
                "version {} non prise en charge (version actuelle : {SEBRAIN_VERSION})",
                self.version
            )));
        }
        if self.name.trim().is_empty() {
            return Err(self.invalid("« name » vide".to_owned()));
        }
        if self.senses.is_empty() {
            return Err(self.invalid(format!(
                "aucun sens ; sens possibles : {}",
                Sense::KINDS.join(", ")
            )));
        }
        if self.actions.is_empty() {
            return Err(self.invalid(format!(
                "aucune action ; actions possibles : {}",
                Action::KINDS.join(", ")
            )));
        }
        if self.kind == NetKind::Gru && self.hidden.is_empty() {
            return Err(self.invalid(
                "un cerveau « gru » demande au moins une couche cachée (taille de sa mémoire)"
                    .to_owned(),
            ));
        }
        if let Some(&h) = self.hidden.iter().find(|&&h| h == 0 || h > MAX_LAYER) {
            return Err(self.invalid(format!(
                "couche cachée de {h} neurones : il en faut entre 1 et {MAX_LAYER}"
            )));
        }
        if !(self.rate_hz > 0.0 && self.rate_hz <= 1000.0) {
            return Err(self.invalid(format!(
                "rate_hz = {} : entre 0 (exclu) et 1000 attendu",
                self.rate_hz
            )));
        }
        if let Some(lod) = self.lod
            && !(lod.rate_hz > 0.0 && lod.distance >= 0.0)
        {
            return Err(self.invalid("lod : distance ≥ 0 et rate_hz > 0 attendus".to_owned()));
        }
        for sense in &self.senses {
            match sense {
                Sense::Rays { count, range } => {
                    if *count == 0 || *count > MAX_RAYS || *range <= 0.0 {
                        return Err(self.invalid(format!(
                            "sens rays : count entre 1 et {MAX_RAYS} et range > 0 attendus (reçu count = {count}, range = {range})"
                        )));
                    }
                }
                Sense::Target { scale, .. }
                | Sense::NavDistance { scale, .. }
                | Sense::Var { scale, .. } => {
                    if *scale == 0.0 {
                        return Err(self.invalid(format!(
                            "sens {} : scale ne peut pas valoir 0",
                            sense.kind()
                        )));
                    }
                }
                Sense::Nearby { radius, .. } if *radius <= 0.0 => {
                    return Err(self.invalid("sens nearby : radius > 0 attendu".to_owned()));
                }
                Sense::Clock { period_s } if *period_s <= 0.0 => {
                    return Err(self.invalid("sens clock : period_s > 0 attendu".to_owned()));
                }
                _ => {}
            }
        }
        let mut names = BTreeSet::new();
        for action in &self.actions {
            if action.width() == 0 {
                return Err(self.invalid(format!(
                    "action {} sans option (liste vide)",
                    action.output_name()
                )));
            }
            if let Action::Speed { min, max } | Action::Value { min, max, .. } = action
                && min > max
            {
                return Err(self.invalid(format!(
                    "action {} : min ({min}) > max ({max})",
                    action.output_name()
                )));
            }
            if !names.insert(action.output_name().to_owned()) {
                return Err(self.invalid(format!(
                    "deux actions portent le nom « {} » ; noms déjà pris : {}",
                    action.output_name(),
                    list_or_none(&names)
                )));
            }
        }
        Ok(())
    }

    /// Cibles nommées utilisées par les sens et les actions.
    #[must_use]
    pub fn named_targets(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut add = |t: &Target| {
            if let Target::Named(n) = t {
                out.insert(n.clone());
            }
        };
        for s in &self.senses {
            if let Some(t) = s.target() {
                add(t);
            }
        }
        for a in &self.actions {
            if let Action::MoveTo { targets } = a {
                targets.iter().for_each(&mut add);
            }
        }
        out
    }
}
