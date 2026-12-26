//! Phase 135 : abonnements et minuteries des scripts, rangés dans l'ECS.
//!
//! Rien n'est gardé dans Luau : une minuterie ou un abonnement désigne une **fonction par son
//! nom**. Le script peut être rechargé à tout moment, la suite appelle la nouvelle version de
//! la fonction. L'état d'un script d'entité est le composant [`ScriptState`] (sauvegardé avec
//! la scène), celui d'un script global est dans la ressource [`GlobalScriptStates`].

use std::collections::BTreeMap;

use se_ecs::component::Component;
use se_ecs::resource::Resource;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Nombre maximal de minuteries d'un même script (ou d'une même entité).
pub const MAX_TIMERS: usize = 1024;

/// Abonnement à un message : `message.on("alarme", "fermer")`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    /// Nom du message.
    pub message: String,
    /// Fonction du script à appeler.
    pub function: String,
}

/// Minuterie : `timer.after(2, "fermer")` ou `timer.every(1, "tic")`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptTimer {
    /// Numéro (renvoyé par `timer.after` / `timer.every`).
    pub id: u64,
    /// Fonction du script à appeler.
    pub function: String,
    /// Temps de jeu restant, en secondes.
    pub remaining: f64,
    /// Période en secondes ; absente pour une minuterie à un seul coup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<f64>,
    /// Donnée passée à la fonction.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub data: Value,
}

/// État d'un script : démarrage, abonnements, minuteries.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScriptState {
    /// Script auquel cet état appartient et dont `on_start` a été appelé. Si l'entité change
    /// de script, l'état repart de zéro.
    pub script: String,
    /// Abonnements aux messages.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subscriptions: Vec<Subscription>,
    /// Minuteries en cours, dans l'ordre de création.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub timers: Vec<ScriptTimer>,
    /// Numéro de la dernière minuterie créée.
    pub last_timer: u64,
    /// États des autres scripts de l'objet (`Script.more`), par chemin.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub others: BTreeMap<String, ScriptState>,
}

/// Désigne une ou plusieurs minuteries : par numéro ou par nom de fonction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimerRef {
    /// Numéro.
    Id(u64),
    /// Nom de fonction.
    Function(String),
}

impl TimerRef {
    fn matches(&self, t: &ScriptTimer) -> bool {
        match self {
            Self::Id(id) => t.id == *id,
            Self::Function(f) => t.function == *f,
        }
    }
}

impl ScriptState {
    /// État neuf du script `path`.
    #[must_use]
    pub fn new(path: &str) -> Self {
        Self {
            script: path.to_owned(),
            ..Self::default()
        }
    }

    /// État du script `path` de l'objet, s'il a démarré.
    #[must_use]
    pub fn of(&self, path: &str) -> Option<&Self> {
        if self.script == path {
            Some(self)
        } else {
            self.others.get(path)
        }
    }

    /// Comme [`Self::of`], pour le modifier.
    pub fn of_mut(&mut self, path: &str) -> Option<&mut Self> {
        if self.script == path {
            Some(self)
        } else {
            self.others.get_mut(path)
        }
    }

    /// Fait repartir de zéro le script `path`, dont `on_start` va être appelé. `all` : les
    /// scripts de l'objet ; l'état de ceux qui n'y sont plus est oublié.
    pub(crate) fn begin(&mut self, path: &str, all: &[&str]) {
        if all.first() == Some(&path) {
            let others = std::mem::take(&mut self.others);
            *self = Self::new(path);
            self.others = others;
        } else {
            if all.first() != Some(&self.script.as_str()) {
                // Le premier script a changé et n'a pas d'état : celui de l'ancien s'efface.
                let others = std::mem::take(&mut self.others);
                *self = Self {
                    others,
                    ..Self::default()
                };
            }
            self.others.insert(path.to_owned(), Self::new(path));
        }
        self.others
            .retain(|p, _| all.iter().skip(1).any(|a| a == p));
    }

    /// Ajoute une minuterie et renvoie son numéro. Une minuterie répétée déjà en cours pour
    /// la même fonction et la même donnée est mise à jour au lieu d'être doublée : la
    /// relancer dans `on_start` à chaque rechargement est sans risque.
    ///
    /// # Errors
    /// Durée invalide, ou trop de minuteries.
    pub fn add_timer(
        &mut self,
        function: &str,
        seconds: f64,
        repeat: bool,
        data: Value,
    ) -> Result<u64, String> {
        if !seconds.is_finite() || seconds < 0.0 || (repeat && seconds == 0.0) {
            return Err(format!(
                "durée invalide : {seconds} (secondes{} attendues)",
                if repeat { ", plus de 0," } else { " ≥ 0" }
            ));
        }
        if repeat
            && let Some(t) = self
                .timers
                .iter_mut()
                .find(|t| t.every.is_some() && t.function == function && t.data == data)
        {
            t.every = Some(seconds);
            t.remaining = t.remaining.min(seconds);
            return Ok(t.id);
        }
        if self.timers.len() >= MAX_TIMERS {
            return Err(format!(
                "déjà {MAX_TIMERS} minuteries en cours pour ce script : en arrêter avec \
                 timer.cancel, ou utiliser timer.every au lieu d'en recréer"
            ));
        }
        self.last_timer += 1;
        self.timers.push(ScriptTimer {
            id: self.last_timer,
            function: function.to_owned(),
            remaining: seconds,
            every: repeat.then_some(seconds),
            data,
        });
        Ok(self.last_timer)
    }

    /// Arrête les minuteries désignées et renvoie leur nombre.
    pub fn cancel(&mut self, which: &TimerRef) -> usize {
        let before = self.timers.len();
        self.timers.retain(|t| !which.matches(t));
        before - self.timers.len()
    }

    /// Temps restant de la minuterie désignée qui sonnera en premier.
    #[must_use]
    pub fn remaining(&self, which: &TimerRef) -> Option<f64> {
        self.timers
            .iter()
            .filter(|t| which.matches(t))
            .map(|t| t.remaining)
            .min_by(f64::total_cmp)
    }

    /// S'abonne à `message` (sans effet si l'abonnement existe déjà).
    pub fn subscribe(&mut self, message: &str, function: &str) {
        let sub = Subscription {
            message: message.to_owned(),
            function: function.to_owned(),
        };
        if !self.subscriptions.contains(&sub) {
            self.subscriptions.push(sub);
        }
    }

    /// Retire les abonnements à `message` (tous, ou celui de `function`) ; renvoie leur nombre.
    pub fn unsubscribe(&mut self, message: &str, function: Option<&str>) -> usize {
        let before = self.subscriptions.len();
        self.subscriptions
            .retain(|s| s.message != message || function.is_some_and(|f| s.function != f));
        before - self.subscriptions.len()
    }

    /// Fait avancer les minuteries de `dt` secondes ; renvoie celles qui sonnent
    /// (fonction, donnée), dans l'ordre de création.
    pub(crate) fn advance(&mut self, dt: f64) -> Vec<(String, Value)> {
        // Marge : 20 ticks de 0,05 s (f32) doivent valoir 1 s malgré les arrondis.
        const EPSILON: f64 = 1e-4;
        let mut due = Vec::new();
        for t in &mut self.timers {
            t.remaining -= dt;
            if t.remaining > EPSILON {
                continue;
            }
            due.push((t.function.clone(), t.data.clone()));
            if let Some(every) = t.every {
                // Le retard est rattrapé sur la période suivante, sans rafale d'appels.
                t.remaining = (t.remaining + every).max(0.0);
            }
        }
        if !due.is_empty() {
            self.timers
                .retain(|t| t.every.is_some() || t.remaining > EPSILON);
        }
        due
    }
}

/// États des scripts globaux (scripts de ressource, sans entité), par nom de script.
#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GlobalScriptStates(pub BTreeMap<String, ScriptState>);

#[cfg(test)]
mod tests {
    use super::*;

    fn ticks_until_due(state: &mut ScriptState, dt: f32) -> usize {
        (1..1000)
            .find(|_| !state.advance(f64::from(dt)).is_empty())
            .unwrap()
    }

    #[test]
    fn timers_ring_on_the_expected_tick() {
        for (hz, dt) in [(20, 0.05_f32), (30, 1.0 / 30.0), (60, 1.0 / 60.0)] {
            let mut s = ScriptState::new("a.luau");
            s.add_timer("f", 1.0, false, Value::Null).unwrap();
            assert_eq!(ticks_until_due(&mut s, dt), hz);
            assert!(s.timers.is_empty());
        }
    }

    #[test]
    fn repeated_timers_do_not_drift_or_pile_up() {
        let mut s = ScriptState::new("a.luau");
        let id = s.add_timer("f", 0.12, true, Value::Null).unwrap();
        assert_eq!(s.add_timer("f", 0.12, true, Value::Null), Ok(id));
        let n: usize = (0..240).map(|_| s.advance(0.05).len()).sum();
        assert_eq!(n, 100, "12 s de jeu à 0,12 s de période");
        assert_eq!(s.cancel(&TimerRef::Function("f".into())), 1);
        assert_eq!(s.cancel(&TimerRef::Id(id)), 0);
    }

    #[test]
    fn bad_durations_are_refused() {
        let mut s = ScriptState::default();
        assert!(s.add_timer("f", -1.0, false, Value::Null).is_err());
        assert!(s.add_timer("f", f64::NAN, false, Value::Null).is_err());
        assert!(s.add_timer("f", 0.0, true, Value::Null).is_err());
        for _ in 0..MAX_TIMERS {
            s.add_timer("f", 1.0, false, Value::Null).unwrap();
        }
        let e = s.add_timer("f", 1.0, false, Value::Null).unwrap_err();
        assert!(e.contains("timer.cancel"), "{e}");
    }

    #[test]
    fn subscriptions_are_unique() {
        let mut s = ScriptState::default();
        s.subscribe("alarme", "fermer");
        s.subscribe("alarme", "fermer");
        s.subscribe("alarme", "crier");
        assert_eq!(s.subscriptions.len(), 2);
        assert_eq!(s.unsubscribe("alarme", Some("crier")), 1);
        assert_eq!(s.unsubscribe("alarme", None), 1);
    }
}
