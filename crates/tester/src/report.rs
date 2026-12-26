//! Le rapport : ce que le testeur a trouvé, du plus grave au plus léger, avec les preuves.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::defect::{Kind, Severity};
use crate::error::TesterError;
use crate::notes::Traffic;
use crate::player::Player;
use crate::press::{Held, Moves, Press};

/// Dossier des rapports, dans le projet. Il n'est ni suivi par Git ni exporté avec le jeu.
pub const FOLDER: &str = ".simpleengine/testeur";
/// Fichier du rapport.
pub const REPORT_FILE: &str = "rapport.json";
/// Carte des visites, des morts et des défauts.
pub const MAP_FILE: &str = "carte.png";

/// Un geste tenu un moment, lisible hors du testeur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gesture {
    /// Durée en ticks.
    pub ticks: u32,
    /// Ce qui est tenu.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub press: Vec<Press>,
    /// Bouton d'un menu cliqué.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click: Option<String>,
}

/// Écrit des gestes avec les noms des boutons.
#[must_use]
pub fn gestures(moves: &Moves, buttons: &[Press]) -> Vec<Gesture> {
    let mut out: Vec<(Held, Gesture)> = Vec::new();
    for (held, click) in moves.iter() {
        if click.is_none()
            && let Some((last, gesture)) = out.last_mut()
            && *last == held
        {
            gesture.ticks += 1;
            continue;
        }
        let press = buttons
            .iter()
            .enumerate()
            .filter(|(i, _)| held & (1 << i) != 0)
            .map(|(_, b)| b.clone())
            .collect();
        out.push((
            held,
            Gesture {
                ticks: 1,
                press,
                click: click.map(|c| c.to_string()),
            },
        ));
    }
    out.into_iter().map(|(_, g)| g).collect()
}

/// Relit des gestes pour ce jeu. Un bouton disparu depuis est simplement laissé de côté.
#[must_use]
pub fn moves(gestures: &[Gesture], buttons: &[Press]) -> Moves {
    let mut out = Moves::default();
    for gesture in gestures {
        let held = gesture
            .press
            .iter()
            .filter_map(|p| buttons.iter().position(|b| b == p))
            .fold(0, |all, i| all | (1 << i));
        for tick in 0..gesture.ticks {
            let click = gesture.click.as_deref().filter(|_| tick == 0);
            out.push(held, click.map(std::sync::Arc::from));
        }
    }
    out
}

/// Une modification proposée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edit {
    /// Donne cette valeur à un composant.
    Component {
        /// Objet.
        entity: u64,
        /// Composant.
        component: String,
        /// Valeur.
        value: Value,
    },
    /// Remplace un texte dans un script.
    Text {
        /// Fichier, relatif aux assets.
        file: String,
        /// Texte à remplacer.
        from: String,
        /// Texte mis à la place.
        to: String,
    },
}

/// Correction proposée, appliquée seulement si la personne l'accepte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fix {
    /// Ce qui changera, en une phrase.
    pub label: String,
    /// Modifications.
    pub edits: Vec<Edit>,
}

/// Où en est un défaut.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// À corriger.
    #[default]
    Open,
    /// Correction appliquée, pas encore vérifiée.
    Changed,
    /// La même partie rejouée ne montre plus le défaut.
    Fixed,
    /// La même partie rejouée le montre toujours.
    Still,
}

/// Un défaut prouvé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Defect {
    /// Numéro, à partir de 1 (le plus grave).
    pub number: usize,
    /// Sorte.
    pub kind: Kind,
    /// Gravité.
    pub severity: Severity,
    /// Nom simple de la sorte.
    pub title: String,
    /// Ce qui arrive.
    pub what: String,
    /// Cause probable.
    pub cause: String,
    /// Ce qui distingue ce défaut (pour le reconnaître en rejouant).
    pub key: String,
    /// Où.
    pub place: Option<[f32; 3]>,
    /// Objet en cause.
    pub entity: Option<u64>,
    /// Son nom.
    pub entity_name: Option<String>,
    /// Joueur qui l'a trouvé.
    pub player: Player,
    /// Moment de la partie (s).
    pub at: f32,
    /// Partie à rejouer, dans le dossier du rapport.
    pub session: String,
    /// La partie rejouée donne exactement le même état à chaque tick.
    pub replays: bool,
    /// Image, dans le dossier du rapport.
    pub picture: Option<String>,
    /// Gestes qui y mènent.
    pub gestures: Vec<Gesture>,
    /// Correction toute prête.
    pub fix: Option<Fix>,
    /// Demande à donner à une IA, si aucune correction n'est toute prête.
    pub request: String,
    /// Où en est la correction.
    #[serde(default)]
    pub state: State,
}

/// Une zone de la carte.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Area {
    /// Case, en nombre de zones depuis l'origine.
    pub cell: [i32; 3],
    /// Passages, morts, abandons.
    #[serde(flatten)]
    pub traffic: Traffic,
}

/// Le rapport d'un test.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Version du format.
    pub version: u32,
    /// Jeu testé.
    pub game: String,
    /// Scène de départ de la partie.
    #[serde(default)]
    pub scene: String,
    /// Défauts, du plus grave au plus léger.
    pub defects: Vec<Defect>,
    /// Durée du test (s).
    pub seconds: f64,
    /// Durée de jeu simulée (s).
    pub played: f64,
    /// Parties jouées.
    pub games: u64,
    /// Morts et retours au départ.
    pub deaths: u64,
    /// Parties côte à côte.
    pub side_by_side: usize,
    /// Joueurs qui ont participé.
    pub players: Vec<Player>,
    /// Côté d'une zone (m).
    pub zone_size: f32,
    /// Zones où un joueur est allé.
    pub zones: Vec<Area>,
    /// Soupçons écartés, parce qu'ils ne revenaient pas en refaisant les mêmes gestes.
    pub dropped: usize,
    /// Ce que le testeur n'a pas pu faire.
    pub limits: Vec<String>,
}

/// Rappel affiché avec chaque rapport.
pub const HUMAN_NOTE: &str = "Ce testeur cherche des défauts. Il ne dit pas si le jeu est amusant : faites-le aussi essayer par de vraies personnes.";

impl Report {
    /// Dossier des rapports d'un projet, à partir de ses assets.
    #[must_use]
    pub fn folder(assets: &Path) -> PathBuf {
        assets.parent().unwrap_or(assets).join(FOLDER)
    }

    /// Relit le dernier rapport.
    ///
    /// # Errors
    /// Fichier absent ou illisible.
    pub fn load(folder: &Path) -> Result<Self, TesterError> {
        let path = folder.join(REPORT_FILE);
        let error = |reason: String| TesterError::File {
            path: path.display().to_string(),
            reason,
        };
        let text = std::fs::read_to_string(&path).map_err(|e| error(e.to_string()))?;
        serde_json::from_str(&text).map_err(|e| error(e.to_string()))
    }

    /// Enregistre le rapport.
    ///
    /// # Errors
    /// Dossier impossible à écrire.
    pub fn save(&self, folder: &Path) -> Result<(), TesterError> {
        let path = folder.join(REPORT_FILE);
        let error = |reason: String| TesterError::File {
            path: path.display().to_string(),
            reason,
        };
        std::fs::create_dir_all(folder).map_err(|e| error(e.to_string()))?;
        let text = serde_json::to_string_pretty(self).map_err(|e| error(e.to_string()))?;
        std::fs::write(&path, text).map_err(|e| error(e.to_string()))
    }

    /// Défaut par son numéro.
    ///
    /// # Errors
    /// Numéro inconnu, avec ceux qui existent.
    pub fn defect(&self, number: usize) -> Result<&Defect, TesterError> {
        self.defects
            .iter()
            .find(|d| d.number == number)
            .ok_or_else(|| {
                TesterError::Refused(if self.defects.is_empty() {
                    "aucun défaut dans le dernier rapport".to_owned()
                } else {
                    format!(
                        "défaut {number} inconnu ; numéros du rapport : 1 à {}",
                        self.defects.len()
                    )
                })
            })
    }

    /// Vitesse du test par rapport au temps réel.
    #[must_use]
    pub fn speed(&self) -> f64 {
        self.played / self.seconds.max(0.001)
    }

    /// Une phrase pour commencer.
    #[must_use]
    pub fn headline(&self) -> String {
        let minutes = (self.played / 60.0).round();
        match self.defects.len() {
            0 => format!("Aucun défaut trouvé en {minutes} minutes de jeu."),
            1 => format!("1 défaut trouvé en {minutes} minutes de jeu."),
            n => format!("{n} défauts trouvés en {minutes} minutes de jeu."),
        }
    }

    /// Le rapport en texte simple.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = format!(
            "{}\n{} parties, {} zones visitées, {} morts ou retours au départ.\n",
            self.headline(),
            self.games,
            self.zones.len(),
            self.deaths
        );
        for d in &self.defects {
            out.push_str(&format!(
                "\n{}. [{}] {} : {}\n   Cause probable : {}\n",
                d.number,
                d.severity.label(),
                d.title,
                d.what,
                d.cause
            ));
            if let Some(fix) = &d.fix {
                out.push_str(&format!("   Correction proposée : {}\n", fix.label));
            }
        }
        for limit in &self.limits {
            out.push_str(&format!("\nÀ savoir : {limit}\n"));
        }
        out.push_str(&format!("\n{HUMAN_NOTE}\n"));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gestures_survive_a_new_button_list() {
        let before = [Press::Action("a".into()), Press::Action("b".into())];
        let mut path = Moves::default();
        for tick in 0..30_u32 {
            path.push(if tick < 10 { 0b11 } else { 0b10 }, None);
        }
        path.push(0, Some("menu.jouer".into()));
        let written = gestures(&path, &before);
        assert_eq!(written.len(), 3);
        // Un bouton de plus, et l'ordre changé.
        let after = [
            Press::Key("x".into()),
            Press::Action("b".into()),
            Press::Action("a".into()),
        ];
        let read = moves(&written, &after);
        assert_eq!(read.ticks(), 31);
        assert_eq!(read.iter().next().unwrap().0, 0b110);
        assert_eq!(gestures(&read, &after)[2], written[2]);
    }
}
