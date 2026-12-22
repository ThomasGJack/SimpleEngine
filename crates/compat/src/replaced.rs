//! Table des écritures remplacées, avec leur période d'annonce.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::{CompatError, Version, engine_version};

/// Texte embarqué de la table.
const TABLE: &str = include_str!("../data/remplacements.toml");

/// Ce qui est remplacé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Fonction de l'API Luau (`module.fonction`).
    Luau,
    /// Outil MCP.
    Mcp,
    /// Composant d'une scène.
    Component,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Luau => "la fonction",
            Self::Mcp => "l'outil",
            Self::Component => "le composant",
        }
    }
}

/// Une écriture remplacée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replaced {
    /// Nature.
    pub kind: Kind,
    /// Ancienne écriture.
    pub old: String,
    /// Ce qui la remplace.
    pub new: String,
    /// Version où l'ancienne écriture est devenue dépassée.
    pub since: String,
    /// Première version où elle n'est plus acceptée.
    pub removed_in: String,
    /// Nouvelle écriture montrée telle quelle (défaut : `new`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write: Option<String>,
    /// Précision utile à celui qui corrige.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Luau : `function(new, ...)` appelée à la place de l'ancienne fonction quand les
    /// arguments ont changé. Absent : mêmes arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    /// MCP : arguments renommés, ancien → nouveau.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

impl Replaced {
    /// Version où l'écriture est devenue dépassée.
    #[must_use]
    pub fn since(&self) -> Version {
        self.since.parse().unwrap_or(Version::new(0, 0, 0))
    }

    /// Première version sans l'ancienne écriture.
    #[must_use]
    pub fn removed_in(&self) -> Version {
        self.removed_in.parse().unwrap_or(Version::new(0, 0, 0))
    }

    /// `true` si `engine` accepte encore l'ancienne écriture.
    #[must_use]
    pub fn served_by(&self, engine: Version) -> bool {
        engine < self.removed_in()
    }

    /// Nouvelle écriture à montrer.
    #[must_use]
    pub fn writing(&self) -> &str {
        self.write.as_deref().unwrap_or(&self.new)
    }

    /// `true` si remplacer le nom suffit (mêmes arguments).
    #[must_use]
    pub fn is_rename(&self) -> bool {
        self.adapter.is_none() && self.write.is_none()
    }

    /// Avertissement (écriture encore acceptée) ou explication (écriture retirée).
    #[must_use]
    pub fn message(&self, engine: Version) -> String {
        let note = self
            .note
            .as_ref()
            .map_or_else(String::new, |n| format!(" ({n})"));
        let end = if self.served_by(engine) {
            format!("s'arrêtera en {}", self.removed_in)
        } else {
            format!("n'existe plus depuis la {}", self.removed_in)
        };
        format!(
            "{} « {} » est remplacé{} depuis la {} et {end} ; écrire : {}{note}",
            self.kind.label(),
            self.old,
            if self.kind == Kind::Luau { "e" } else { "" },
            self.since,
            self.writing(),
        )
    }
}

/// Table complète.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replacements {
    /// Entrées, dans l'ordre du fichier.
    #[serde(default, rename = "replaced")]
    pub entries: Vec<Replaced>,
}

impl Replacements {
    /// Lit une table et vérifie qu'elle respecte la période d'annonce.
    ///
    /// # Errors
    /// TOML invalide, version illisible, période trop courte, entrée en double.
    pub fn from_toml(text: &str, origin: &str) -> Result<Self, CompatError> {
        let fail = |reason: String| CompatError::Data {
            origin: origin.to_owned(),
            reason,
        };
        let table: Self = toml::from_str(text).map_err(|e| fail(e.to_string()))?;
        for (i, entry) in table.entries.iter().enumerate() {
            let since: Version = entry.since.parse().map_err(&fail)?;
            let removed: Version = entry.removed_in.parse().map_err(&fail)?;
            if removed < since.earliest_removal() {
                return Err(fail(format!(
                    "« {} » : retrait en {removed} trop tôt ; dépassée depuis la {since}, elle doit rester au moins jusqu'à la {}",
                    entry.old,
                    since.earliest_removal()
                )));
            }
            if entry.old == entry.new {
                return Err(fail(format!(
                    "« {} » est remplacée par elle-même",
                    entry.old
                )));
            }
            if table.entries[..i]
                .iter()
                .any(|e| e.kind == entry.kind && e.old == entry.old)
            {
                return Err(fail(format!("« {} » apparaît deux fois", entry.old)));
            }
        }
        Ok(table)
    }

    /// Table livrée avec le moteur. Une table invalide est vide ici ; le test
    /// `shipped_table_is_valid` empêche de la publier.
    #[must_use]
    pub fn shipped() -> &'static Self {
        static SHIPPED: OnceLock<Replacements> = OnceLock::new();
        SHIPPED.get_or_init(|| {
            Self::from_toml(TABLE, "crates/compat/data/remplacements.toml").unwrap_or_default()
        })
    }

    /// Entrée qui remplace `old`.
    #[must_use]
    pub fn find(&self, kind: Kind, old: &str) -> Option<&Replaced> {
        self.entries.iter().find(|e| e.kind == kind && e.old == old)
    }

    /// Entrées d'une nature.
    pub fn of(&self, kind: Kind) -> impl Iterator<Item = &Replaced> {
        self.entries.iter().filter(move |e| e.kind == kind)
    }

    /// Message d'une écriture remplacée, pour la version du moteur en cours.
    #[must_use]
    pub fn explain(&self, kind: Kind, old: &str) -> Option<String> {
        self.find(kind, old).map(|e| e.message(engine_version()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: &str = "[[replaced]]\nkind = \"luau\"\nold = \"entity.find\"\nnew = \"world.find\"\nsince = \"0.3.0\"\nremoved_in = \"0.5.0\"\n";

    #[test]
    fn shipped_table_is_valid() {
        Replacements::from_toml(TABLE, "remplacements.toml").unwrap();
    }

    #[test]
    fn messages_give_the_new_writing() {
        let table = Replacements::from_toml(ENTRY, "t").unwrap();
        let entry = table.find(Kind::Luau, "entity.find").unwrap();
        let warn = entry.message(Version::new(0, 4, 0));
        assert!(warn.contains("s'arrêtera en 0.5.0"), "{warn}");
        assert!(warn.contains("écrire : world.find"), "{warn}");
        let gone = entry.message(Version::new(0, 5, 0));
        assert!(gone.contains("n'existe plus depuis la 0.5.0"), "{gone}");
        assert!(gone.contains("écrire : world.find"), "{gone}");
    }

    #[test]
    fn a_short_period_is_refused() {
        let short = ENTRY.replace("0.5.0", "0.4.0");
        let err = Replacements::from_toml(&short, "t")
            .unwrap_err()
            .to_string();
        assert!(err.contains("au moins jusqu'à la 0.5.0"), "{err}");
        let twice = format!("{ENTRY}{ENTRY}");
        assert!(Replacements::from_toml(&twice, "t").is_err());
    }
}
