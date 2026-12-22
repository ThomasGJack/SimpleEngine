//! Commandes adaptées (phase 165) : ce que le joueur règle quand il ne peut pas tenir, répéter
//! ou viser comme les autres. Section `[assist]` d'`input.toml` (défauts du jeu) et des choix
//! du joueur ; le jeu lit les mêmes actions, sans rien changer à ses scripts.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Main avec laquelle on joue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    /// Les deux mains : liaisons du jeu telles quelles.
    #[default]
    Both,
    /// La gauche seule : moitié gauche du clavier ou de la manette.
    Left,
    /// La droite seule : moitié droite du clavier ou de la manette.
    Right,
}

impl Hand {
    /// Valeurs possibles, dans l'ordre d'un menu.
    pub const ALL: [Self; 3] = [Self::Both, Self::Left, Self::Right];

    /// Nom dans les fichiers (`both`, `left`, `right`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    /// Main d'après son nom.
    ///
    /// # Errors
    /// Nom inconnu, avec la liste des noms.
    pub fn from_name(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|h| h.name() == name)
            .ok_or_else(|| format!("main « {name} » inconnue ; valeurs : both, left, right"))
    }
}

/// Section `[assist]` d'`input.toml` : aides aux commandes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InputAssist {
    /// Jouer d'une seule main : les actions hors de portée sont replacées.
    pub one_hand: Hand,
    /// Actions qui basculent : un appui les tient, un second les relâche.
    pub toggle: Vec<String>,
    /// Actions répétées toutes seules tant qu'on les tient (au lieu de marteler).
    pub auto_repeat: Vec<String>,
    /// Répétitions par seconde (1 à 20).
    pub repeat_rate: f32,
    /// Durée d'appui avant qu'un bouton compte, en secondes (0 à 2) : ignore les frôlements.
    pub hold_delay: f32,
    /// Après un relâchement, durée pendant laquelle le même bouton est ignoré, en secondes
    /// (0 à 2) : ignore les appuis doubles d'une main qui tremble.
    pub ignore_repeat: f32,
    /// Aide à la visée (0 à 1) : ralentit sur les cibles (`AimTarget`) et s'en rapproche.
    pub aim_assist: f32,
    /// Vitesse du jeu en solo (0,3 à 1). Sans effet en ligne.
    pub game_speed: f32,
}

impl Default for InputAssist {
    fn default() -> Self {
        Self {
            one_hand: Hand::Both,
            toggle: Vec::new(),
            auto_repeat: Vec::new(),
            repeat_rate: 8.0,
            hold_delay: 0.0,
            ignore_repeat: 0.0,
            aim_assist: 0.0,
            game_speed: 1.0,
        }
    }
}

impl InputAssist {
    /// Vérifie les bornes.
    ///
    /// # Errors
    /// Champ fautif, sa valeur et ses bornes.
    pub fn check(&self) -> Result<(), String> {
        for (name, value, min, max) in [
            ("repeat_rate", self.repeat_rate, 1.0, 20.0),
            ("hold_delay", self.hold_delay, 0.0, 2.0),
            ("ignore_repeat", self.ignore_repeat, 0.0, 2.0),
            ("aim_assist", self.aim_assist, 0.0, 1.0),
            ("game_speed", self.game_speed, 0.3, 1.0),
        ] {
            if !(min..=max).contains(&value) {
                return Err(format!(
                    "[assist] {name} = {value} : attendu de {min} à {max}"
                ));
            }
        }
        Ok(())
    }

    /// Une aide change la lecture des boutons.
    pub(crate) fn filters(&self) -> bool {
        !self.toggle.is_empty()
            || !self.auto_repeat.is_empty()
            || self.hold_delay > 0.0
            || self.ignore_repeat > 0.0
    }
}

/// Mémoire d'une action : ce qu'il faut pour filtrer, basculer et répéter.
#[derive(Debug, Clone, Copy, Default)]
struct Memory {
    /// Bouton enfoncé à la mise à jour précédente.
    button: bool,
    /// Appui accepté par les filtres.
    accepted: bool,
    /// Appui refusé jusqu'au relâchement (rebond).
    refused: bool,
    held_for: f32,
    /// Temps depuis le dernier relâchement d'un appui accepté.
    released_for: Option<f32>,
    /// Action enfoncée à la mise à jour précédente, avant la bascule.
    down: bool,
    latched: Option<f32>,
    /// Temps depuis le début de la répétition.
    repeat: f32,
}

/// Applique les aides aux actions d'un joueur, une fois par image.
#[derive(Debug, Clone, Default)]
pub(crate) struct AssistState {
    actions: HashMap<String, Memory>,
}

impl AssistState {
    /// Oublie tout : les bascules sont relâchées.
    pub fn clear(&mut self) {
        self.actions.clear();
    }

    /// Valeur d'une action une fois les aides appliquées. `button` : un de ses boutons est
    /// enfoncé ; `analog` : course de ses sticks (0 à 1), que les filtres ne touchent pas.
    pub fn apply(
        &mut self,
        assist: &InputAssist,
        action: &str,
        button: bool,
        analog: f32,
        dt: f32,
    ) -> f32 {
        let dt = dt.max(0.0);
        let listed = |list: &[String]| list.iter().any(|a| a == action);
        let m = match self.actions.get_mut(action) {
            Some(m) => m,
            None if button || analog > 0.0 => self.actions.entry(action.to_owned()).or_default(),
            None => return 0.0,
        };
        if let Some(t) = &mut m.released_for {
            *t += dt;
        }
        if button {
            if m.button {
                m.held_for += dt;
            } else {
                m.held_for = 0.0;
                m.refused = m.released_for.is_some_and(|t| t < assist.ignore_repeat);
            }
            m.accepted = m.accepted || (!m.refused && m.held_for >= assist.hold_delay);
        } else {
            if m.accepted {
                m.released_for = Some(0.0);
            }
            m.accepted = false;
            m.refused = false;
        }
        m.button = button;

        let mut value = if m.accepted { 1.0 } else { analog };
        let down = value >= crate::state::PRESS_THRESHOLD;
        if listed(&assist.toggle) {
            if down && !m.down {
                m.latched = if m.latched.is_some() {
                    None
                } else {
                    Some(value)
                };
            }
            value = m.latched.unwrap_or(0.0);
        } else {
            m.latched = None;
        }
        m.down = down;
        if value >= crate::state::PRESS_THRESHOLD && listed(&assist.auto_repeat) {
            // Une demi-période enfoncée, une demi-période relâchée.
            let period = 1.0 / assist.repeat_rate;
            if (m.repeat / period).fract() >= 0.5 {
                value = 0.0;
            }
            m.repeat += dt;
        } else {
            m.repeat = 0.0;
        }
        value
    }
}
