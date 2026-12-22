//! Cerveaux de PNJ (données `npc_brains`, `npc_actions`) : arbre de comportement, utility AI,
//! GOAP (planification), routines horaires. Évaluation pure : rien n'écrit le monde ici.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Genre de cerveau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrainKind {
    /// Arbre de comportement.
    Bt,
    /// Utility AI : l'action au meilleur score.
    Utility,
    /// GOAP : plan d'actions vers un but.
    Goap,
}

/// Comparaison d'une condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CmpOp {
    /// Strictement supérieur.
    #[serde(rename = ">")]
    Gt,
    /// Strictement inférieur.
    #[serde(rename = "<")]
    Lt,
    /// Supérieur ou égal.
    #[serde(rename = ">=")]
    Ge,
    /// Inférieur ou égal.
    #[serde(rename = "<=")]
    Le,
}

/// Condition sur une variable du PNJ (ou `hour`, l'heure du jour).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VarCondition {
    /// Variable.
    pub var: String,
    /// Comparaison.
    pub op: CmpOp,
    /// Seuil.
    pub value: f32,
}

impl VarCondition {
    fn test(&self, v: f32) -> bool {
        match self.op {
            CmpOp::Gt => v > self.value,
            CmpOp::Lt => v < self.value,
            CmpOp::Ge => v >= self.value,
            CmpOp::Le => v <= self.value,
        }
    }
}

/// Nœud d'arbre de comportement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BtNode {
    /// Premier enfant qui réussit.
    Selector {
        /// Enfants.
        children: Vec<BtNode>,
    },
    /// Tous les enfants dans l'ordre (échoue au premier échec).
    Sequence {
        /// Enfants.
        children: Vec<BtNode>,
    },
    /// Réussit si la condition est vraie.
    Condition {
        /// Condition.
        #[serde(flatten)]
        cond: VarCondition,
    },
    /// Lance une action (réussit toujours).
    Action {
        /// Action (`npc_actions`).
        action: String,
    },
}

/// Courbe de réponse d'une considération (entrée 0 à 100 → 0 à 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    /// x.
    Linear,
    /// 1 − x.
    Inverse,
    /// x².
    Quadratic,
}

/// Considération de l'utility AI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consideration {
    /// Variable (0 à 100) ou `hour`.
    pub var: String,
    /// Courbe.
    #[serde(default = "linear")]
    pub curve: Curve,
    /// Poids.
    #[serde(default = "one")]
    pub weight: f32,
}

fn linear() -> Curve {
    Curve::Linear
}
fn one() -> f32 {
    1.0
}

/// Option de l'utility AI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UtilityOption {
    /// Action.
    pub action: String,
    /// Score de base.
    #[serde(default)]
    pub base: f32,
    /// Considérations (additionnées, pondérées).
    #[serde(default)]
    pub considerations: Vec<Consideration>,
}

/// But GOAP : des faits à rendre vrais (ou faux).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoapGoal {
    /// Faits voulus.
    pub facts: BTreeMap<String, bool>,
}

/// Créneau de routine (heures du jour, `from` > `to` passe minuit).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutineSlot {
    /// Début (0 à 24).
    pub from: f32,
    /// Fin (0 à 24).
    pub to: f32,
    /// Action imposée pendant le créneau.
    pub action: String,
}

impl RoutineSlot {
    /// L'heure tombe-t-elle dans le créneau ?
    #[must_use]
    pub fn contains(&self, hour: f32) -> bool {
        if self.from <= self.to {
            (self.from..self.to).contains(&hour)
        } else {
            hour >= self.from || hour < self.to
        }
    }
}

/// Cerveau de PNJ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcBrainDef {
    /// Identifiant.
    pub id: String,
    /// Genre.
    pub kind: BrainKind,
    /// Variables de départ (0 à 100 ; un fait GOAP est vrai au-dessus de 50).
    #[serde(default)]
    pub vars: BTreeMap<String, f32>,
    /// Dérive des variables par seconde de jeu.
    #[serde(default)]
    pub drift: BTreeMap<String, f32>,
    /// Arbre (`kind = bt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<BtNode>,
    /// Options (`kind = utility`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<UtilityOption>,
    /// Buts par priorité (`kind = goap`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub goals: Vec<GoapGoal>,
    /// Actions permises au planificateur (`kind = goap`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
    /// Routine : un créneau horaire impose son action (avant le cerveau).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routine: Vec<RoutineSlot>,
    /// Vitesse de marche (m/s).
    #[serde(default = "walk")]
    pub speed: f32,
}

fn walk() -> f32 {
    1.4
}

/// Action de PNJ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcActionDef {
    /// Identifiant.
    pub id: String,
    /// Durée (secondes de jeu, une fois sur place).
    #[serde(default = "five")]
    pub seconds: f32,
    /// Lieu où aller d'abord : `tag` d'une entité `NpcPlace`, ou lieu donné par les sens
    /// du PNJ (`@perceived`, `@search`, `@home`, `@patrol`), suivi s'il bouge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goto: Option<String>,
    /// Vitesse pour y aller (m/s) ; absente : celle du cerveau.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f32>,
    /// Variations des variables à la fin.
    #[serde(default)]
    pub effects: BTreeMap<String, f32>,
    /// GOAP : faits requis.
    #[serde(default)]
    pub pre: BTreeMap<String, bool>,
    /// GOAP : faits obtenus.
    #[serde(default)]
    pub post: BTreeMap<String, bool>,
    /// GOAP : coût.
    #[serde(default = "one")]
    pub cost: f32,
}

fn five() -> f32 {
    5.0
}

/// Valeur d'une variable (`hour` = heure du jour).
#[must_use]
pub fn var(vars: &BTreeMap<String, f32>, name: &str, hour: f32) -> f32 {
    if name == "hour" {
        hour
    } else {
        vars.get(name).copied().unwrap_or(0.0)
    }
}

fn fact(vars: &BTreeMap<String, f32>, name: &str) -> bool {
    vars.get(name).copied().unwrap_or(0.0) > 50.0
}

/// Parcours d'un arbre : renvoie l'action choisie (ou `None` = échec).
#[must_use]
pub fn eval_bt(node: &BtNode, vars: &BTreeMap<String, f32>, hour: f32) -> Option<String> {
    match node {
        BtNode::Selector { children } => children.iter().find_map(|c| eval_bt(c, vars, hour)),
        BtNode::Sequence { children } => {
            let mut last = None;
            for c in children {
                match c {
                    BtNode::Condition { cond } => {
                        if !cond.test(var(vars, &cond.var, hour)) {
                            return None;
                        }
                    }
                    other => {
                        last = Some(eval_bt(other, vars, hour)?);
                    }
                }
            }
            // Une séquence de conditions seules réussit sans action.
            last.or(Some(String::new()))
        }
        BtNode::Condition { cond } => cond.test(var(vars, &cond.var, hour)).then(String::new),
        BtNode::Action { action } => Some(action.clone()),
    }
}

/// Utility AI : l'option au meilleur score (égalité : la première).
#[must_use]
pub fn eval_utility(
    options: &[UtilityOption],
    vars: &BTreeMap<String, f32>,
    hour: f32,
) -> Option<String> {
    let mut best: Option<(&str, f32)> = None;
    for o in options {
        let mut s = o.base;
        for c in &o.considerations {
            let x = if c.var == "hour" {
                hour / 24.0
            } else {
                var(vars, &c.var, hour) / 100.0
            }
            .clamp(0.0, 1.0);
            let y = match c.curve {
                Curve::Linear => x,
                Curve::Inverse => 1.0 - x,
                Curve::Quadratic => x * x,
            };
            s += y * c.weight;
        }
        if best.is_none_or(|(_, b)| s > b) {
            best = Some((&o.action, s));
        }
    }
    best.map(|(a, _)| a.to_owned())
}

/// Profondeur maximale d'un plan GOAP.
pub const GOAP_MAX_DEPTH: usize = 6;

/// GOAP : plan le moins coûteux vers le premier but non atteint (recherche à coût uniforme).
#[must_use]
pub fn plan_goap(
    goals: &[GoapGoal],
    allowed: &[String],
    actions: &BTreeMap<String, NpcActionDef>,
    vars: &BTreeMap<String, f32>,
) -> Vec<String> {
    let start: BTreeMap<String, bool> = vars.keys().map(|k| (k.clone(), fact(vars, k))).collect();
    let satisfied = |state: &BTreeMap<String, bool>, g: &GoapGoal| {
        g.facts
            .iter()
            .all(|(k, v)| state.get(k).copied().unwrap_or(false) == *v)
    };
    let Some(goal) = goals.iter().find(|g| !satisfied(&start, g)) else {
        return Vec::new();
    };
    let usable: Vec<&NpcActionDef> = allowed.iter().filter_map(|a| actions.get(a)).collect();
    // File triée par coût (petite : quelques actions, profondeur 6).
    let mut open: Vec<(f32, BTreeMap<String, bool>, Vec<String>)> = vec![(0.0, start, Vec::new())];
    let mut seen: Vec<BTreeMap<String, bool>> = Vec::new();
    while !open.is_empty() {
        let idx = open
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
            .map_or(0, |(i, _)| i);
        let (cost, state, plan) = open.swap_remove(idx);
        if satisfied(&state, goal) {
            return plan;
        }
        if plan.len() >= GOAP_MAX_DEPTH || seen.contains(&state) {
            continue;
        }
        seen.push(state.clone());
        for a in &usable {
            if a.pre
                .iter()
                .all(|(k, v)| state.get(k).copied().unwrap_or(false) == *v)
            {
                let mut next = state.clone();
                for (k, v) in &a.post {
                    next.insert(k.clone(), *v);
                }
                if next == state {
                    continue;
                }
                let mut p = plan.clone();
                p.push(a.id.clone());
                open.push((cost + a.cost.max(0.01), next, p));
            }
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(id: &str, pre: &[(&str, bool)], post: &[(&str, bool)], cost: f32) -> NpcActionDef {
        NpcActionDef {
            id: id.into(),
            seconds: 1.0,
            goto: None,
            speed: None,
            effects: BTreeMap::new(),
            pre: pre.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
            post: post.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
            cost,
        }
    }

    #[test]
    fn goap_trouve_le_plan_le_moins_cher() {
        let actions: BTreeMap<String, NpcActionDef> = [
            act("voler", &[], &[("riche", true)], 10.0),
            act(
                "acheter",
                &[("argent", true)],
                &[("stock", true), ("argent", false)],
                1.0,
            ),
            act("travailler", &[], &[("argent", true)], 2.0),
            act("vendre", &[("stock", true)], &[("riche", true)], 1.0),
        ]
        .into_iter()
        .map(|a| (a.id.clone(), a))
        .collect();
        let allowed: Vec<String> = actions.keys().cloned().collect();
        let goal = GoapGoal {
            facts: [("riche".to_owned(), true)].into_iter().collect(),
        };
        let plan = plan_goap(&[goal], &allowed, &actions, &BTreeMap::new());
        assert_eq!(plan, ["travailler", "acheter", "vendre"]);
    }

    #[test]
    fn arbre_et_utility() {
        let tree: BtNode = serde_json::from_str(
            r#"{ "type": "selector", "children": [
                { "type": "sequence", "children": [{ "type": "condition", "var": "peur", "op": ">", "value": 50 }, { "type": "action", "action": "fuir" }] },
                { "type": "action", "action": "flaner" } ] }"#,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let mut vars = BTreeMap::new();
        assert_eq!(eval_bt(&tree, &vars, 12.0).as_deref(), Some("flaner"));
        vars.insert("peur".to_owned(), 80.0);
        assert_eq!(eval_bt(&tree, &vars, 12.0).as_deref(), Some("fuir"));
        let opts = vec![
            UtilityOption {
                action: "manger".into(),
                base: 0.0,
                considerations: vec![Consideration {
                    var: "faim".into(),
                    curve: Curve::Linear,
                    weight: 1.0,
                }],
            },
            UtilityOption {
                action: "dormir".into(),
                base: 0.5,
                considerations: vec![],
            },
        ];
        vars.insert("faim".to_owned(), 90.0);
        assert_eq!(eval_utility(&opts, &vars, 12.0).as_deref(), Some("manger"));
        let night = RoutineSlot {
            from: 22.0,
            to: 6.0,
            action: "dormir".into(),
        };
        assert!(night.contains(23.0) && night.contains(2.0) && !night.contains(12.0));
    }
}
