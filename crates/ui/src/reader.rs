//! Lecture d'un écran (phase 165) : ce qu'un lecteur d'écran dit de l'interface.
//!
//! [`Ui::access_nodes`] donne les textes et les contrôles dans l'ordre de lecture, avec un nom,
//! un rôle et une valeur. Le client les transmet au lecteur d'écran du système (Narrateur, NVDA,
//! VoiceOver, Orca) ; [`AccessNode::speech`] en donne le texte, pour vérifier un écran sans lui.

use serde::Serialize;

use crate::{Rect, WidgetId};

/// Rôle d'un élément d'écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessRole {
    /// Texte à lire.
    Text,
    /// Image avec une description.
    Image,
    /// Bouton.
    Button,
    /// Onglet ou bouton à deux états.
    Toggle,
    /// Curseur réglable avec gauche et droite.
    Slider,
    /// Choix dans une liste, avec gauche et droite.
    Choice,
    /// Champ de texte.
    Input,
    /// Barre de valeur (vie, chargement).
    Progress,
    /// Emplacement d'inventaire.
    Slot,
    /// Carte.
    Map,
}

/// Élément d'écran vu par un lecteur d'écran.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AccessNode {
    /// Widget.
    #[serde(skip)]
    pub id: WidgetId,
    /// Identifiant stable, s'il en a un.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Rôle.
    pub role: AccessRole,
    /// Nom lu : texte, libellé, ligne d'option ou description (`alt`). Vide : rien ne le nomme.
    pub name: String,
    /// Valeur lue après le nom (« 80 % », option choisie).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// État d'un interrupteur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    /// Valeur, minimum, maximum et pas d'un curseur ou d'une barre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<[f64; 4]>,
    /// Peut recevoir le focus.
    pub focusable: bool,
    /// A le focus.
    pub focused: bool,
    /// Zone affichée.
    #[serde(skip)]
    pub rect: Rect,
}

impl AccessNode {
    /// Ce qu'un lecteur d'écran dit en arrivant sur l'élément : nom, rôle, valeur.
    #[must_use]
    pub fn speech(&self) -> String {
        let role = match self.role {
            AccessRole::Text => "",
            AccessRole::Image => "image",
            AccessRole::Button => "bouton",
            AccessRole::Toggle => "interrupteur",
            AccessRole::Slider => "curseur",
            AccessRole::Choice => "liste",
            AccessRole::Input => "champ de texte",
            AccessRole::Progress => "barre",
            AccessRole::Slot => "emplacement",
            AccessRole::Map => "carte",
        };
        let state = match self.on {
            Some(true) => "activé",
            Some(false) => "désactivé",
            None => "",
        };
        [self.name.as_str(), role, state, self.value.as_str()]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }
}
