//! Machine à états d'animation : fichier `.seanimgraph` (JSON, champ `version`) et composant
//! ECS [`AnimGraph`] (état d'exécution, avancé à pas fixe, déterministe).
//!
//! Exemple :
//! ```json
//! {
//!   "version": 1,
//!   "parameters": { "vitesse": { "kind": "float" }, "saluer": { "kind": "trigger" } },
//!   "entry": "locomotion",
//!   "states": {
//!     "locomotion": { "motion": { "blend1d": { "parameter": "vitesse", "children": [
//!         { "clip": "repos", "at": 0 }, { "clip": "marche", "at": 1.1 }, { "clip": "course", "at": 2.3 } ] } } },
//!     "salut": { "motion": { "clip": { "name": "salut", "looping": false } } }
//!   },
//!   "transitions": [
//!     { "from": "locomotion", "to": "salut", "conditions": [ { "parameter": "saluer" } ], "duration": 0.2 },
//!     { "from": "salut", "to": "locomotion", "exit_time": 1.0, "duration": 0.3 }
//!   ]
//! }
//! ```

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::component::Component;
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::blend_tree::{weights_1d, weights_2d};
use crate::pose::LocalPose;
use crate::skeleton::{AnimationClip, Skeleton};

/// Version du format `.seanimgraph`.
pub const GRAPH_VERSION: u32 = 1;
/// Extension des graphes d'animation.
pub const GRAPH_EXTENSION: &str = "seanimgraph";

/// Type d'un paramètre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    /// Nombre (vitesse, direction…).
    Float,
    /// Booléen (0 ou 1).
    Bool,
    /// Déclencheur : vaut 1 jusqu'à ce qu'une transition le consomme.
    Trigger,
}

/// Déclaration d'un paramètre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamDef {
    /// Type.
    pub kind: ParamKind,
    /// Valeur initiale (booléens : 0 ou 1).
    #[serde(default)]
    pub default: f32,
}

/// Enfant d'un blend tree 1D.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Child1d {
    /// Clip (nom du clip du modèle, ou `chemin.glb#clip` pour un clip reciblé).
    pub clip: String,
    /// Valeur du paramètre où ce clip vaut 100 %.
    pub at: f32,
}

/// Enfant d'un blend tree 2D.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Child2d {
    /// Clip.
    pub clip: String,
    /// Position (x, y) où ce clip vaut 100 %.
    pub at: [f32; 2],
}

/// Ce que joue un état.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    /// Un clip.
    Clip {
        /// Nom du clip.
        name: String,
        /// Boucle (défaut : oui).
        #[serde(default = "yes")]
        looping: bool,
    },
    /// Blend tree 1D piloté par un paramètre `float`.
    Blend1d {
        /// Paramètre.
        parameter: String,
        /// Clips, seuils croissants.
        children: Vec<Child1d>,
    },
    /// Blend tree 2D piloté par deux paramètres `float` (ex. direction x / y).
    Blend2d {
        /// Paramètres x et y.
        parameters: [String; 2],
        /// Clips placés dans le plan.
        children: Vec<Child2d>,
    },
}

fn yes() -> bool {
    true
}

fn one() -> f32 {
    1.0
}

/// Un état de la machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateDef {
    /// Mouvement joué.
    pub motion: Motion,
    /// Vitesse de lecture.
    #[serde(default = "one")]
    pub speed: f32,
}

/// Comparaison d'une condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CondOp {
    /// Paramètre non nul (booléen vrai, déclencheur actif).
    #[default]
    #[serde(rename = "true")]
    IsTrue,
    /// Paramètre nul.
    #[serde(rename = "false")]
    IsFalse,
    /// `>`.
    #[serde(rename = ">")]
    Greater,
    /// `<`.
    #[serde(rename = "<")]
    Less,
    /// `>=`.
    #[serde(rename = ">=")]
    GreaterEq,
    /// `<=`.
    #[serde(rename = "<=")]
    LessEq,
}

/// Condition d'une transition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    /// Paramètre testé.
    pub parameter: String,
    /// Comparaison (défaut : « true »).
    #[serde(default)]
    pub op: CondOp,
    /// Valeur comparée.
    #[serde(default)]
    pub value: f32,
}

impl Condition {
    fn holds(&self, x: f32) -> bool {
        match self.op {
            CondOp::IsTrue => x != 0.0,
            CondOp::IsFalse => x == 0.0,
            CondOp::Greater => x > self.value,
            CondOp::Less => x < self.value,
            CondOp::GreaterEq => x >= self.value,
            CondOp::LessEq => x <= self.value,
        }
    }
}

fn default_fade() -> f32 {
    0.2
}

/// Transition entre deux états.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    /// État de départ (`"*"` = n'importe lequel).
    pub from: String,
    /// État d'arrivée.
    pub to: String,
    /// Toutes doivent être vraies.
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// Durée du fondu (s).
    #[serde(default = "default_fade")]
    pub duration: f32,
    /// Temps normalisé minimal dans l'état de départ (1 = un cycle complet).
    #[serde(default)]
    pub exit_time: Option<f32>,
}

/// Contenu d'un fichier `.seanimgraph`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimGraphAsset {
    /// Version du format ([`GRAPH_VERSION`]).
    pub version: u32,
    /// Paramètres.
    #[serde(default)]
    pub parameters: BTreeMap<String, ParamDef>,
    /// État initial.
    pub entry: String,
    /// États.
    pub states: BTreeMap<String, StateDef>,
    /// Transitions, testées dans l'ordre du fichier.
    #[serde(default)]
    pub transitions: Vec<Transition>,
}

impl AnimGraphAsset {
    /// Lit et valide un graphe.
    ///
    /// # Errors
    /// JSON invalide ou graphe incohérent (message qui liste ce qui existe).
    pub fn from_json(text: &str) -> Result<Self, String> {
        let text = text.trim_start_matches('\u{feff}');
        let asset: Self = serde_json::from_str(text).map_err(|e| {
            format!(
                "JSON invalide : {e} ; attendu : {{\"version\": 1, \"parameters\": {{…}}, \"entry\": \"…\", \"states\": {{…}}, \"transitions\": […]}}"
            )
        })?;
        asset.validate()?;
        Ok(asset)
    }

    /// JSON lisible (sortie déterministe).
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Clips utilisés par les états (pour vérifier qu'un modèle les a).
    #[must_use]
    pub fn clips(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for state in self.states.values() {
            match &state.motion {
                Motion::Clip { name, .. } => out.push(name),
                Motion::Blend1d { children, .. } => {
                    out.extend(children.iter().map(|c| c.clip.as_str()))
                }
                Motion::Blend2d { children, .. } => {
                    out.extend(children.iter().map(|c| c.clip.as_str()))
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Vérifie la cohérence : version, états et paramètres référencés, seuils croissants.
    ///
    /// # Errors
    /// Le premier problème trouvé, avec ce qui existe.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != GRAPH_VERSION {
            return Err(format!(
                "version {} non prise en charge (version attendue : {GRAPH_VERSION})",
                self.version
            ));
        }
        let states = || self.states.keys().cloned().collect::<Vec<_>>().join(", ");
        let params = || {
            let p: Vec<_> = self.parameters.keys().cloned().collect();
            if p.is_empty() {
                "aucun".to_owned()
            } else {
                p.join(", ")
            }
        };
        if self.states.is_empty() {
            return Err("aucun état ; ajouter au moins un état dans « states »".into());
        }
        if !self.states.contains_key(&self.entry) {
            return Err(format!(
                "état initial « {} » inconnu ; états : {}",
                self.entry,
                states()
            ));
        }
        let float_param = |name: &str, state: &str| -> Result<(), String> {
            match self.parameters.get(name) {
                Some(p) if p.kind == ParamKind::Float => Ok(()),
                Some(_) => Err(format!(
                    "état « {state} » : le paramètre « {name} » d'un blend tree doit être de type float"
                )),
                None => Err(format!(
                    "état « {state} » : paramètre « {name} » inconnu ; paramètres : {}",
                    params()
                )),
            }
        };
        for (name, state) in &self.states {
            match &state.motion {
                Motion::Clip { .. } => {}
                Motion::Blend1d {
                    parameter,
                    children,
                } => {
                    float_param(parameter, name)?;
                    if children.is_empty() {
                        return Err(format!("état « {name} » : blend1d sans enfant"));
                    }
                    if children.windows(2).any(|w| w[1].at <= w[0].at) {
                        return Err(format!(
                            "état « {name} » : les seuils « at » du blend1d doivent être strictement croissants"
                        ));
                    }
                }
                Motion::Blend2d {
                    parameters,
                    children,
                } => {
                    float_param(&parameters[0], name)?;
                    float_param(&parameters[1], name)?;
                    if children.is_empty() {
                        return Err(format!("état « {name} » : blend2d sans enfant"));
                    }
                }
            }
            if !state.speed.is_finite() {
                return Err(format!("état « {name} » : vitesse invalide"));
            }
        }
        for (i, t) in self.transitions.iter().enumerate() {
            if t.from != "*" && !self.states.contains_key(&t.from) {
                return Err(format!(
                    "transition n° {} : état de départ « {} » inconnu ; états : {} (ou « * »)",
                    i + 1,
                    t.from,
                    states()
                ));
            }
            if !self.states.contains_key(&t.to) {
                return Err(format!(
                    "transition n° {} : état d'arrivée « {} » inconnu ; états : {}",
                    i + 1,
                    t.to,
                    states()
                ));
            }
            for c in &t.conditions {
                if !self.parameters.contains_key(&c.parameter) {
                    return Err(format!(
                        "transition n° {} : paramètre « {} » inconnu ; paramètres : {}",
                        i + 1,
                        c.parameter,
                        params()
                    ));
                }
            }
            if !(t.duration.is_finite() && t.duration >= 0.0) {
                return Err(format!("transition n° {} : durée invalide", i + 1));
            }
        }
        Ok(())
    }

    /// Graphe de locomotion standard : `vitesse` (blend 1D repos → marche → course),
    /// `dir_x` / `dir_y` (blend 2D de direction), déclencheur `saluer`.
    #[must_use]
    pub fn locomotion_template() -> Self {
        let float = || ParamDef {
            kind: ParamKind::Float,
            default: 0.0,
        };
        let mut parameters = BTreeMap::new();
        parameters.insert("vitesse".to_owned(), float());
        parameters.insert("dir_x".to_owned(), float());
        parameters.insert("dir_y".to_owned(), float());
        parameters.insert(
            "saluer".to_owned(),
            ParamDef {
                kind: ParamKind::Trigger,
                default: 0.0,
            },
        );
        let mut states = BTreeMap::new();
        let c1 = |clip: &str, at: f32| Child1d {
            clip: clip.to_owned(),
            at,
        };
        states.insert(
            "locomotion".to_owned(),
            StateDef {
                motion: Motion::Blend1d {
                    parameter: "vitesse".into(),
                    children: vec![c1("repos", 0.0), c1("marche", 1.1), c1("course", 2.3)],
                },
                speed: 1.0,
            },
        );
        let c2 = |clip: &str, x: f32, y: f32| Child2d {
            clip: clip.to_owned(),
            at: [x, y],
        };
        states.insert(
            "direction".to_owned(),
            StateDef {
                motion: Motion::Blend2d {
                    parameters: ["dir_x".into(), "dir_y".into()],
                    children: vec![
                        c2("repos", 0.0, 0.0),
                        c2("marche", 0.0, 1.0),
                        c2("recul", 0.0, -1.0),
                        c2("pas_droite", 1.0, 0.0),
                        c2("pas_gauche", -1.0, 0.0),
                    ],
                },
                speed: 1.0,
            },
        );
        states.insert(
            "salut".to_owned(),
            StateDef {
                motion: Motion::Clip {
                    name: "salut".into(),
                    looping: false,
                },
                speed: 1.0,
            },
        );
        let cond = |parameter: &str, op: CondOp, value: f32| Condition {
            parameter: parameter.to_owned(),
            op,
            value,
        };
        let transitions = vec![
            Transition {
                from: "*".into(),
                to: "salut".into(),
                conditions: vec![cond("saluer", CondOp::IsTrue, 0.0)],
                duration: 0.2,
                exit_time: None,
            },
            Transition {
                from: "salut".into(),
                to: "locomotion".into(),
                conditions: Vec::new(),
                duration: 0.3,
                exit_time: Some(1.0),
            },
            Transition {
                from: "locomotion".into(),
                to: "direction".into(),
                conditions: vec![cond("dir_x", CondOp::Greater, 0.1)],
                duration: 0.25,
                exit_time: None,
            },
            Transition {
                from: "locomotion".into(),
                to: "direction".into(),
                conditions: vec![cond("dir_x", CondOp::Less, -0.1)],
                duration: 0.25,
                exit_time: None,
            },
            Transition {
                from: "direction".into(),
                to: "locomotion".into(),
                conditions: vec![
                    cond("dir_x", CondOp::LessEq, 0.1),
                    cond("dir_x", CondOp::GreaterEq, -0.1),
                ],
                duration: 0.25,
                exit_time: None,
            },
        ];
        Self {
            version: GRAPH_VERSION,
            parameters,
            entry: "locomotion".into(),
            states,
            transitions,
        }
    }
}

/// Fondu en cours depuis un état précédent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Blending {
    /// État quitté.
    pub from: String,
    /// Temps normalisé de l'état quitté (il continue d'avancer pendant le fondu).
    pub from_phase: f32,
    /// Temps écoulé du fondu (s).
    pub elapsed: f32,
    /// Durée du fondu (s).
    pub duration: f32,
}

/// Composant « AnimGraph » : machine à états d'une entité. Tout l'état d'exécution est ici
/// (rechargement de script ou de graphe sans perte).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimGraph {
    /// Chemin du `.seanimgraph` (relatif au dossier d'assets).
    pub graph: String,
    /// Valeurs des paramètres (booléens et déclencheurs : 0 ou 1). Absents : valeur par
    /// défaut du graphe.
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    /// État courant (vide : état initial du graphe).
    #[serde(default)]
    pub state: String,
    /// Temps normalisé dans l'état (1 = un cycle ; continue au-delà en boucle).
    #[serde(default)]
    pub phase: f32,
    /// Fondu en cours.
    #[serde(default)]
    pub blending: Option<Blending>,
}

impl AnimGraph {
    /// Graphe `path`, à l'état initial.
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            graph: path.into(),
            params: BTreeMap::new(),
            state: String::new(),
            phase: 0.0,
            blending: None,
        }
    }

    /// Valeur du paramètre `name` (défaut du graphe si non réglé).
    #[must_use]
    pub fn param(&self, asset: &AnimGraphAsset, name: &str) -> f32 {
        self.params
            .get(name)
            .copied()
            .or_else(|| asset.parameters.get(name).map(|p| p.default))
            .unwrap_or(0.0)
    }

    /// Avance d'un pas `dt` : transitions (dans l'ordre du fichier), puis temps.
    /// `clips` résout un nom de clip (durées).
    pub fn advance(
        &mut self,
        asset: &AnimGraphAsset,
        dt: f32,
        clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
    ) {
        if !asset.states.contains_key(&self.state) {
            asset.entry.clone_into(&mut self.state);
            self.phase = 0.0;
            self.blending = None;
        }
        let taken = asset.transitions.iter().find(|t| {
            (t.from == "*" || t.from == self.state)
                && t.to != self.state
                && t.exit_time.is_none_or(|e| self.phase >= e)
                && t.conditions
                    .iter()
                    .all(|c| c.holds(self.param(asset, &c.parameter)))
        });
        if let Some(t) = taken {
            for c in &t.conditions {
                if asset
                    .parameters
                    .get(&c.parameter)
                    .is_some_and(|p| p.kind == ParamKind::Trigger)
                {
                    self.params.insert(c.parameter.clone(), 0.0);
                }
            }
            self.blending = (t.duration > 0.0).then(|| Blending {
                from: self.state.clone(),
                from_phase: self.phase,
                elapsed: 0.0,
                duration: t.duration,
            });
            t.to.clone_into(&mut self.state);
            self.phase = 0.0;
        }
        self.phase = Self::folded(self.phase) + self.phase_rate(asset, &self.state, clips) * dt;
        let rate_from = self
            .blending
            .as_ref()
            .map(|b| self.phase_rate(asset, &b.from, clips));
        if let (Some(b), Some(rate)) = (self.blending.as_mut(), rate_from) {
            b.from_phase += rate * dt;
            b.elapsed += dt;
            if b.elapsed >= b.duration {
                self.blending = None;
            }
        }
    }

    /// Phase sans ses plus vieux tours : au-delà de quelques milliers, un petit pas s'y
    /// arrondirait, jusqu'à figer un personnage au repos sur un serveur allumé des jours.
    pub(crate) fn folded(phase: f32) -> f32 {
        const TURNS: f32 = 4096.0;
        if phase >= 2.0 * TURNS {
            phase - TURNS
        } else {
            phase
        }
    }

    /// Vitesse du temps normalisé de `state` (cycles par seconde).
    fn phase_rate(
        &self,
        asset: &AnimGraphAsset,
        state: &str,
        clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
    ) -> f32 {
        let Some(def) = asset.states.get(state) else {
            return 0.0;
        };
        let duration = self.weighted_duration(asset, def, clips);
        if duration > 1e-6 {
            def.speed / duration
        } else {
            0.0
        }
    }

    fn weights(&self, asset: &AnimGraphAsset, motion: &Motion, out: &mut Vec<f32>) {
        match motion {
            Motion::Clip { .. } => {
                out.clear();
                out.push(1.0);
            }
            Motion::Blend1d {
                parameter,
                children,
            } => {
                let thresholds: Vec<f32> = children.iter().map(|c| c.at).collect();
                weights_1d(&thresholds, self.param(asset, parameter), out);
            }
            Motion::Blend2d {
                parameters,
                children,
            } => {
                let points: Vec<Vec2> = children.iter().map(|c| Vec2::from(c.at)).collect();
                let p = Vec2::new(
                    self.param(asset, &parameters[0]),
                    self.param(asset, &parameters[1]),
                );
                weights_2d(&points, p, out);
            }
        }
    }

    fn children(motion: &Motion) -> Vec<(&str, bool)> {
        match motion {
            Motion::Clip { name, looping } => vec![(name.as_str(), *looping)],
            Motion::Blend1d { children, .. } => {
                children.iter().map(|c| (c.clip.as_str(), true)).collect()
            }
            Motion::Blend2d { children, .. } => {
                children.iter().map(|c| (c.clip.as_str(), true)).collect()
            }
        }
    }

    fn weighted_duration(
        &self,
        asset: &AnimGraphAsset,
        def: &StateDef,
        clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
    ) -> f32 {
        let mut w = Vec::new();
        self.weights(asset, &def.motion, &mut w);
        Self::children(&def.motion)
            .iter()
            .zip(&w)
            .filter(|(_, w)| **w > 0.0)
            .map(|((clip, _), w)| clips(clip).map_or(0.0, |c| c.duration) * w)
            .sum()
    }

    /// Clip dominant de l'état courant : nom, instant (s, tours compris) et boucle. Sert aux
    /// événements et au déplacement portés par le clip (phase 125).
    pub(crate) fn dominant<'a>(
        &self,
        asset: &'a AnimGraphAsset,
        clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
    ) -> Option<(&'a str, f32, bool)> {
        let def = asset.states.get(&self.state)?;
        let children = Self::children(&def.motion);
        if !children.iter().any(|(c, _)| crate::is_authored_clip(c)) {
            return None;
        }
        let mut w = Vec::new();
        self.weights(asset, &def.motion, &mut w);
        let ((clip, looping), _) = children
            .into_iter()
            .zip(w)
            .rev()
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        Some((clip, self.phase * clips(clip)?.duration, looping))
    }

    /// Pose d'un état au temps normalisé `phase` (enfants synchronisés en phase).
    fn state_pose(
        &self,
        asset: &AnimGraphAsset,
        state: &str,
        phase: f32,
        skeleton: &Skeleton,
        clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
    ) -> LocalPose {
        let mut pose = LocalPose::rest(skeleton);
        let Some(def) = asset.states.get(state) else {
            return pose;
        };
        let mut w = Vec::new();
        self.weights(asset, &def.motion, &mut w);
        let mut total = 0.0;
        for ((clip, looping), w) in Self::children(&def.motion).iter().zip(&w) {
            if *w <= 0.0 {
                continue;
            }
            let Some(clip) = clips(clip) else {
                continue;
            };
            let p = if *looping { phase } else { phase.min(1.0) };
            let sampled = LocalPose::sample(skeleton, &clip, p * clip.duration, *looping);
            total += w;
            if total <= *w {
                pose = sampled;
            } else {
                pose.blend(&sampled, w / total);
            }
        }
        pose
    }

    /// Pose locale actuelle (fondu compris). `extra` : avance supplémentaire en secondes
    /// (interpolation du rendu entre deux ticks, sans transition).
    #[must_use]
    pub fn pose(
        &self,
        asset: &AnimGraphAsset,
        skeleton: &Skeleton,
        clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
        extra: f32,
    ) -> LocalPose {
        let state = if asset.states.contains_key(&self.state) {
            self.state.as_str()
        } else {
            asset.entry.as_str()
        };
        let phase = self.phase + self.phase_rate(asset, state, clips) * extra;
        let mut pose = self.state_pose(asset, state, phase, skeleton, clips);
        if let Some(b) = &self.blending {
            let from_phase = b.from_phase + self.phase_rate(asset, &b.from, clips) * extra;
            let mut from = self.state_pose(asset, &b.from, from_phase, skeleton, clips);
            let w = if b.duration > 0.0 {
                ((b.elapsed + extra) / b.duration).clamp(0.0, 1.0)
            } else {
                1.0
            };
            from.blend(&pose, w);
            pose = from;
        }
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pose::tests::chain;

    fn clips_of(s: &Skeleton) -> impl Fn(&str) -> Option<Arc<AnimationClip>> + '_ {
        move |name| {
            // Le squelette de test n'a qu'un clip ; « long » = le même, deux fois plus lent.
            let c = s.clips.first()?;
            match name {
                "plier" | "repos" | "marche" | "course" | "salut" | "recul" | "pas_gauche"
                | "pas_droite" => Some(Arc::new(c.clone())),
                "long" => Some(Arc::new(AnimationClip {
                    duration: 2.0,
                    ..c.clone()
                })),
                _ => None,
            }
        }
    }

    #[test]
    fn template_is_valid_and_roundtrips() {
        let g = AnimGraphAsset::locomotion_template();
        g.validate().unwrap();
        let back = AnimGraphAsset::from_json(&g.to_json()).unwrap();
        assert_eq!(back, g);
        assert!(g.clips().contains(&"course"));
    }

    #[test]
    fn validation_lists_what_exists() {
        let mut g = AnimGraphAsset::locomotion_template();
        g.entry = "voler".into();
        let err = g.validate().unwrap_err();
        assert!(
            err.contains("voler") && err.contains("locomotion, salut"),
            "{err}"
        );
        let mut g = AnimGraphAsset::locomotion_template();
        g.transitions[0].conditions[0].parameter = "sauter".into();
        let err = g.validate().unwrap_err();
        assert!(
            err.contains("sauter") && err.contains("dir_x, dir_y, saluer, vitesse"),
            "{err}"
        );
        let err = AnimGraphAsset::from_json("{\"version\": 2}").unwrap_err();
        assert!(
            err.contains("JSON invalide") || err.contains("version"),
            "{err}"
        );
    }

    #[test]
    fn trigger_transition_fade_and_exit_time() {
        let s = chain();
        let clips = clips_of(&s);
        let asset = AnimGraphAsset::locomotion_template();
        let mut g = AnimGraph::new("g.seanimgraph");
        g.advance(&asset, 0.05, &clips);
        assert_eq!(g.state, "locomotion");
        g.params.insert("saluer".into(), 1.0);
        g.advance(&asset, 0.05, &clips);
        assert_eq!(g.state, "salut");
        assert_eq!(g.params["saluer"], 0.0, "déclencheur consommé");
        assert!(g.blending.is_some());
        for _ in 0..4 {
            g.advance(&asset, 0.05, &clips);
        }
        assert!(g.blending.is_none(), "fondu de 0,2 s terminé");
        // Le clip « salut » dure 1 s : retour à la locomotion après exit_time = 1.
        for _ in 0..20 {
            g.advance(&asset, 0.05, &clips);
        }
        assert_eq!(g.state, "locomotion");
    }

    /// Douze jours de marche sans changer d'état : la phase avance toujours.
    #[test]
    fn a_very_long_state_never_freezes() {
        let s = chain();
        let clips = clips_of(&s);
        let asset = AnimGraphAsset::locomotion_template();
        let mut g = AnimGraph::new("g");
        g.advance(&asset, 0.05, &clips);
        g.phase = 8_191.99;
        for _ in 0..40 {
            g.advance(&asset, 0.05, &clips);
        }
        assert!(g.phase < 4_100.0, "{}", g.phase);
    }

    #[test]
    fn deterministic_and_blend_weights_drive_duration() {
        let s = chain();
        let clips = clips_of(&s);
        let mut asset = AnimGraphAsset::locomotion_template();
        if let Some(StateDef {
            motion: Motion::Blend1d { children, .. },
            ..
        }) = asset.states.get_mut("locomotion")
        {
            children[2].clip = "long".into();
        }
        let run = || {
            let mut g = AnimGraph::new("g");
            g.params.insert("vitesse".into(), 2.3);
            for _ in 0..10 {
                g.advance(&asset, 0.05, &clips);
            }
            g
        };
        let a = run();
        assert_eq!(a, run());
        // Course à 100 % : clip de 2 s → 0,5 s = un quart de cycle.
        assert!((a.phase - 0.25).abs() < 1e-5, "{}", a.phase);
        let pose = a.pose(&asset, &s, &clips, 0.0);
        assert_eq!(pose.nodes.len(), s.nodes.len());
    }
}
