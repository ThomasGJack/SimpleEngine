//! Quêtes : fiche JSON (`data/quests/<id>.json`), étapes simples vérifiables par le serveur.

use serde::{Deserialize, Serialize};

use crate::level::Level;
use crate::npc::Npc;
use crate::spec::{ROLES, safe_slug};

/// Version du format des quêtes.
pub const QUEST_VERSION: u32 = 1;

/// Étape de quête (validée côté serveur, jamais par le client).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QuestStep {
    /// Parler à un PNJ (s'en approcher à moins de 2 m).
    Talk {
        /// Identifiant du PNJ.
        npc: String,
    },
    /// Se rendre dans un lieu (devant sa porte, à moins de 3 m).
    GoTo {
        /// Nom du lieu.
        zone: String,
    },
}

/// Quête.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quest {
    /// Version du format.
    pub version: u32,
    /// Identifiant.
    pub id: String,
    /// Titre.
    pub title: String,
    /// PNJ qui la donne.
    pub giver: String,
    /// Texte d'introduction.
    pub description: String,
    /// Étapes, dans l'ordre.
    pub steps: Vec<QuestStep>,
    /// Récompense en argent.
    pub reward: u32,
}

/// Crée une quête d'après une description : les lieux et métiers cités deviennent des
/// étapes (« aller au port », « parler au médecin »), dans l'ordre du texte ; sans rien de
/// reconnu, c'est une visite de tous les PNJ.
#[must_use]
pub fn create_quest(description: &str, npcs: &[Npc], level: &Level) -> Quest {
    let t = description.to_lowercase();
    let mut found: Vec<(usize, QuestStep)> = Vec::new();
    for npc in npcs {
        let words = ROLES
            .iter()
            .find(|r| r.0 == npc.role)
            .map_or(&[][..], |r| r.1);
        if let Some(pos) = words
            .iter()
            .filter_map(|w| t.find(w))
            .min()
            .or_else(|| t.find(&npc.name.to_lowercase()))
        {
            found.push((
                pos,
                QuestStep::Talk {
                    npc: npc.id.clone(),
                },
            ));
        }
    }
    for zone in &level.zones {
        if found.iter().any(|(_, s)| matches!(s, QuestStep::Talk { npc } if npcs.iter().any(|n| &n.id == npc && n.zone == zone.name))) {
            continue;
        }
        if let Some(pos) = t.find(&zone.name) {
            found.push((
                pos,
                QuestStep::GoTo {
                    zone: zone.name.clone(),
                },
            ));
        }
    }
    found.sort_by_key(|(p, _)| *p);
    let mut steps: Vec<QuestStep> = found.into_iter().map(|(_, s)| s).collect();
    if steps.is_empty() {
        steps = npcs
            .iter()
            .map(|n| QuestStep::Talk { npc: n.id.clone() })
            .collect();
    }
    let giver = npcs.first().map(|n| n.id.clone()).unwrap_or_default();
    let title = description
        .trim()
        .trim_end_matches('.')
        .chars()
        .take(60)
        .collect::<String>();
    Quest {
        version: QUEST_VERSION,
        id: format!("quete_{}", safe_slug(&title)),
        title,
        giver,
        description: description.trim().to_owned(),
        reward: 0,
        steps,
    }
}

/// Vérifie qu'une quête ne cite que des PNJ et des lieux qui existent.
#[must_use]
pub fn validate_quest(quest: &Quest, npcs: &[Npc], level: &Level) -> Vec<String> {
    let mut issues = Vec::new();
    if quest.steps.is_empty() {
        issues.push(format!("quête « {} » sans étape", quest.id));
    }
    for (i, step) in quest.steps.iter().enumerate() {
        match step {
            QuestStep::Talk { npc } if !npcs.iter().any(|n| &n.id == npc) => issues.push(format!(
                "quête « {} », étape {} : PNJ « {npc} » introuvable ; PNJ existants : {}",
                quest.id,
                i + 1,
                npcs.iter()
                    .map(|n| n.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            QuestStep::GoTo { zone } if level.zone(zone).is_none() => issues.push(format!(
                "quête « {} », étape {} : lieu « {zone} » introuvable ; lieux : {}",
                quest.id,
                i + 1,
                level
                    .zones
                    .iter()
                    .map(|z| z.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            _ => {}
        }
    }
    issues
}
