//! Dialogues à choix : nœuds, conditions (quêtes, objets, niveaux, drapeaux) et actions
//! (lancer ou rendre une quête, donner, prendre, payer, poser un drapeau, embaucher).

use se_command::EntityId;
use se_ecs::component::Component;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::economy::{add_coins, note_destroyed, reward_coins};
use crate::inventory::{ItemStack, data, give, take};
use crate::progression::{SkillReq, Skills, join_job};
use crate::quests::{accept, check_available, complete, quest_log, refresh, set_flag};
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx};
use crate::{GameResult, GameplayError, service};

/// Condition d'affichage d'un choix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    /// Quête terminée.
    QuestDone(String),
    /// Quête pas terminée.
    NotQuestDone(String),
    /// Quête en cours.
    QuestActive(String),
    /// Quête acceptable maintenant.
    QuestAvailable(String),
    /// Objets possédés.
    HasItem(ItemStack),
    /// Niveau minimal.
    Skill(SkillReq),
    /// Drapeau posé.
    Flag(String),
    /// Drapeau absent.
    NotFlag(String),
}

/// Action d'un nœud ou d'un choix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Accepter une quête.
    StartQuest(String),
    /// Rendre une quête.
    TurnIn(String),
    /// Poser un drapeau.
    SetFlag(String),
    /// Donner des objets.
    GiveItem(ItemStack),
    /// Prendre des objets.
    TakeItem(ItemStack),
    /// Donner des pièces.
    GiveCoins(i64),
    /// Embaucher dans un métier.
    JoinJob(String),
}

/// Choix proposé au joueur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceDef {
    /// Texte.
    pub text: String,
    /// Nœud suivant (absent = fin du dialogue).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Conditions (toutes) pour proposer ce choix.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
    /// Actions quand le choix est pris.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
}

/// Nœud de dialogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeDef {
    /// Identifiant dans le dialogue.
    pub id: String,
    /// Qui parle.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub speaker: String,
    /// Texte (ou clé de traduction).
    pub text: String,
    /// Jeu de celui qui parle (« avec colère puis regrette ») ; vide : d'après les mots.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub emotion: String,
    /// Actions à l'arrivée sur le nœud.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    /// Choix.
    #[serde(default)]
    pub choices: Vec<ChoiceDef>,
}

/// Définition d'un dialogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialogueDef {
    /// Identifiant.
    pub id: String,
    /// Premier nœud.
    pub start: String,
    /// Nœuds.
    pub nodes: Vec<NodeDef>,
}

impl DialogueDef {
    /// Nœud par identifiant.
    #[must_use]
    pub fn node(&self, id: &str) -> Option<&NodeDef> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Vérifie que le départ et tous les `next` existent.
    ///
    /// # Errors
    /// Nœud manquant, avec la liste des nœuds.
    pub fn validate(&self) -> Result<(), String> {
        let ids: Vec<&str> = self.nodes.iter().map(|n| n.id.as_str()).collect();
        let check = |target: &str, from: &str| {
            if ids.contains(&target) {
                Ok(())
            } else {
                Err(format!(
                    "dialogue « {} » : nœud « {target} » introuvable ({from}) ; nœuds : {}",
                    self.id,
                    ids.join(", ")
                ))
            }
        };
        check(&self.start, "start")?;
        for n in &self.nodes {
            if !n.emotion.is_empty() {
                se_character::face::read_emotions(&n.emotion)
                    .map_err(|e| format!("dialogue « {} », nœud « {} » : {e}", self.id, n.id))?;
            }
            for c in &n.choices {
                if let Some(next) = &c.next {
                    check(next, &format!("choix « {} » du nœud « {} »", c.text, n.id))?;
                }
            }
        }
        Ok(())
    }
}

/// Conversation en cours d'une entité.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialogueState {
    /// Dialogue.
    pub dialogue: String,
    /// Nœud courant.
    pub node: String,
    /// Interlocuteur (PNJ), s'il y en a un.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npc: Option<u64>,
}

impl GameComponent for DialogueState {
    const NAME: &'static str = "DialogueState";
}

fn holds(tx: &mut Tx<'_>, id: EntityId, c: &Condition) -> GameResult<bool> {
    let log = quest_log(tx, id)?;
    Ok(match c {
        Condition::QuestDone(q) => log.is_done(q),
        Condition::NotQuestDone(q) => !log.is_done(q),
        Condition::QuestActive(q) => log.is_active(q),
        Condition::QuestAvailable(q) => check_available(tx, id, q).is_ok(),
        Condition::HasItem(s) => tx
            .get::<crate::Inventory>(id)?
            .is_some_and(|inv| inv.count(&s.item) >= u64::from(s.count)),
        Condition::Skill(r) => tx.get::<Skills>(id)?.unwrap_or_default().level(&r.skill) >= r.level,
        Condition::Flag(f) => log.has_flag(f),
        Condition::NotFlag(f) => !log.has_flag(f),
    })
}

fn run_actions(tx: &mut Tx<'_>, id: EntityId, actions: &[Action]) -> GameResult<()> {
    for a in actions {
        match a {
            Action::StartQuest(q) => accept(tx, id, q)?,
            Action::TurnIn(q) => {
                complete(tx, id, q)?;
            }
            Action::SetFlag(f) => set_flag(tx, id, f)?,
            Action::GiveItem(s) => give(tx, id, std::slice::from_ref(s))?,
            Action::TakeItem(s) => take(tx, id, std::slice::from_ref(s))?,
            Action::GiveCoins(c) => {
                if *c < 0 {
                    // Montant négatif : le joueur paie, les pièces quittent le monde.
                    add_coins(tx, id, *c)?;
                    note_destroyed(tx, &[], c.unsigned_abs());
                } else {
                    reward_coins(tx, id, *c)?;
                }
            }
            Action::JoinJob(j) => join_job(tx, id, j)?,
        }
    }
    refresh(tx, id, &[])?;
    Ok(())
}

fn enter(
    tx: &mut Tx<'_>,
    id: EntityId,
    dialogue: &str,
    node: &str,
    npc: Option<u64>,
) -> GameResult<()> {
    let data = data(tx);
    let def = data.dialogue(dialogue)?;
    let n = def.node(node).ok_or_else(|| {
        GameplayError::refused(format!("nœud « {node} » introuvable dans « {dialogue} »"))
    })?;
    tx.set(
        id,
        DialogueState {
            dialogue: dialogue.to_owned(),
            node: node.to_owned(),
            npc,
        },
    )?;
    tx.emit(
        "dialogue_node",
        json!({ "entity": id.0, "dialogue": dialogue, "node": node, "target": format!("{dialogue}/{node}"), "npc": npc }),
    );
    let (actions, text, tone) = (n.actions.clone(), n.text.clone(), n.emotion.clone());
    if let Some(npc) = npc.map(EntityId).filter(|npc| tx.exists(*npc)) {
        crate::voice::speak(tx, npc, &text, Some(tone.as_str()))?;
    }
    run_actions(tx, id, &actions)
}

/// Vue du nœud courant : orateur, texte, choix proposés (avec leur numéro).
///
/// # Errors
/// Pas de conversation en cours.
pub fn view(tx: &mut Tx<'_>, id: EntityId) -> GameResult<Value> {
    let Some(state) = tx.get::<DialogueState>(id)? else {
        return Ok(json!({ "active": false }));
    };
    let data = data(tx);
    let def = data.dialogue(&state.dialogue)?.clone();
    let node = def
        .node(&state.node)
        .ok_or_else(|| GameplayError::refused(format!("nœud « {} » disparu", state.node)))?
        .clone();
    let mut choices = Vec::new();
    for (i, c) in node.choices.iter().enumerate() {
        let mut ok = true;
        for cond in &c.conditions {
            ok &= holds(tx, id, cond)?;
        }
        if ok {
            choices.push(json!({ "choice": i, "text": c.text, "ends": c.next.is_none() }));
        }
    }
    Ok(json!({
        "active": true, "dialogue": state.dialogue, "node": state.node, "npc": state.npc,
        "speaker": node.speaker, "text": node.text, "choices": choices,
    }))
}

fn s_start(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let dialogue = a.str("dialogue")?;
    let npc = a.opt_id("npc")?.map(|n| n.0);
    let start = data(tx).dialogue(dialogue)?.start.clone();
    enter(tx, id, dialogue, &start, npc)?;
    view(tx, id)
}

fn s_view(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    view(tx, a.id("entity")?)
}

fn s_choose(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let choice = a.u64_or("choice", u64::MAX)?;
    let state = tx.require::<DialogueState>(id, "commencer par dialogue.start")?;
    let shown = view(tx, id)?;
    let offered: Vec<u64> = shown["choices"]
        .as_array()
        .map(|c| c.iter().filter_map(|x| x["choice"].as_u64()).collect())
        .unwrap_or_default();
    if !offered.contains(&choice) {
        return Err(GameplayError::refused(format!(
            "choix {choice} non proposé ; choix possibles : {offered:?}"
        )));
    }
    let data = data(tx);
    let def = data.dialogue(&state.dialogue)?;
    let c = def
        .node(&state.node)
        .and_then(|n| n.choices.get(choice as usize))
        .cloned()
        .ok_or_else(|| GameplayError::refused("choix introuvable"))?;
    run_actions(tx, id, &c.actions)?;
    match &c.next {
        Some(next) => enter(tx, id, &state.dialogue, next, state.npc)?,
        None => {
            tx.remove::<DialogueState>(id)?;
            tx.emit(
                "dialogue_ended",
                json!({ "entity": id.0, "dialogue": state.dialogue }),
            );
        }
    }
    view(tx, id)
}

fn s_end(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    if tx.get::<DialogueState>(id)?.is_some() {
        tx.remove::<DialogueState>(id)?;
    }
    Ok(json!({ "active": false }))
}

fn s_list(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    let data = data(tx);
    Ok(serde_json::to_value(data.dialogues.values().collect::<Vec<_>>()).unwrap_or(Value::Null))
}

/// Services des dialogues.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "dialogue",
            "list",
            Read,
            "Dialogues définis (nœuds, choix, conditions, actions).",
            [],
            s_list
        ),
        service!(
            "dialogue",
            "start",
            Write,
            "Commence un dialogue pour un joueur (actions du premier nœud jouées) ; renvoie le texte et les choix proposés.",
            [
                req("entity", "integer", "ID du joueur"),
                req("dialogue", "string", "dialogue"),
                opt("npc", "integer", "ID du PNJ interlocuteur")
            ],
            s_start
        ),
        service!(
            "dialogue",
            "view",
            Read,
            "Nœud courant du joueur : orateur, texte, choix proposés (numéro `choice`, conditions déjà filtrées).",
            [req("entity", "integer", "ID du joueur")],
            s_view
        ),
        service!(
            "dialogue",
            "choose",
            Write,
            "Prend un choix proposé (numéro `choice` de dialogue.view) : ses actions sont jouées (quête lancée, objet donné…), puis nœud suivant ou fin.",
            [
                req("entity", "integer", "ID du joueur"),
                req("choice", "integer", "numéro du choix")
            ],
            s_choose
        ),
        service!(
            "dialogue",
            "end",
            Write,
            "Interrompt la conversation en cours.",
            [req("entity", "integer", "ID du joueur")],
            s_end
        ),
    ]
}
