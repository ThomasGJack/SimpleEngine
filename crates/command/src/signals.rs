//! Phase 135 : signaux du moteur (contact, zone, clic, joueur, message), en attente d'être
//! lus par les scripts.
//!
//! Les systèmes du moteur (physique, zones, fenêtre, serveur) déposent des [`Signal`] dans la
//! ressource [`Signals`] ; l'hôte de scripts les distribue au tick suivant. La file est un
//! journal circulaire numéroté : plusieurs lecteurs (scripts du jeu, scripts des mods) lisent
//! chacun à leur rythme, sans se voler les signaux.

use std::collections::VecDeque;

use bevy_ecs::resource::Resource;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::EntityId;

/// Nombre de signaux gardés : au-delà, les plus anciens sont oubliés.
pub const SIGNAL_CAPACITY: usize = 16_384;

/// Quelque chose qui vient de se passer dans le monde.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    /// Deux entités commencent (`started`) ou cessent de se toucher.
    Contact {
        /// Première entité (plus petit ID).
        a: EntityId,
        /// Seconde entité.
        b: EntityId,
        /// `true` au début du contact, `false` à la fin.
        started: bool,
    },
    /// Une entité entre dans une zone ou en sort.
    Zone {
        /// Entité qui porte la zone.
        zone: EntityId,
        /// Entité qui entre ou sort.
        other: EntityId,
        /// `true` à l'entrée, `false` à la sortie.
        entered: bool,
    },
    /// Clic sur une entité.
    Click {
        /// Entité visée.
        target: EntityId,
        /// Bouton : `left`, `right` ou `middle`.
        button: String,
        /// Joueur qui a cliqué, s'il est connu.
        by: Option<EntityId>,
    },
    /// Un joueur arrive ou part.
    Player {
        /// Entité du joueur (déjà supprimée au départ).
        player: EntityId,
        /// Nom du joueur.
        name: String,
        /// `true` à l'arrivée, `false` au départ.
        joined: bool,
    },
    /// Un objet prend feu, ou son feu s'éteint : un seul signal à chaque fois.
    Fire {
        /// Objet.
        entity: EntityId,
        /// `true` : il vient de prendre feu ; `false` : éteint, ou consumé (déjà supprimé).
        burning: bool,
        /// Centre des flammes (monde, m).
        position: [f32; 3],
        /// Puissance (W) au moment du signal.
        power: f32,
    },
    /// Un appareil électrique s'allume, s'éteint ou tombe en panne (phase 155).
    Power {
        /// Appareil ou câble.
        entity: EntityId,
        /// `true` : il marche.
        on: bool,
        /// Ce qui l'a arrêté.
        fault: Option<se_ecs::Fault>,
    },
    /// Fin d'un trajet demandé par un script (`nav.go_to`).
    Arrive {
        /// Entité qui se déplaçait.
        entity: EntityId,
        /// `true` : but atteint ; `false` : inaccessible ou abandonné.
        reached: bool,
    },
    /// Quelqu'un en tête d'une file d'attente vient d'être servi (phase 139).
    Served {
        /// Entité qui porte la file.
        queue: EntityId,
        /// Personne servie.
        entity: EntityId,
    },
    /// Un PNJ perçoit quelque chose, le perd ou abandonne ses recherches (phase 138).
    Sense {
        /// PNJ.
        entity: EntityId,
        /// Ce qui se passe.
        event: SenseEvent,
        /// Entité perçue, si elle est connue.
        other: Option<EntityId>,
        /// Genre de bruit (vide sauf pour [`SenseEvent::Hear`]).
        kind: String,
        /// Dernière position connue.
        position: [f32; 3],
    },
    /// Événement posé sur la timeline d'un clip, atteint en jeu (phase 125).
    Anim {
        /// Entité qui joue le clip.
        entity: EntityId,
        /// Nom de l'événement.
        name: String,
        /// Clip.
        clip: String,
        /// Données de l'événement.
        data: Value,
    },
    /// Objet qui vient de se briser (phase 119).
    Break {
        /// Objet brisé.
        entity: EntityId,
        /// Ce qui l'a frappé, s'il a un ID.
        by: Option<EntityId>,
        /// Nombre de morceaux.
        pieces: u32,
        /// Point d'impact.
        position: [f32; 3],
        /// Énergie du choc (J).
        energy: f32,
    },
    /// Personnage blessé par un coup.
    Hurt {
        /// Personnage touché.
        target: EntityId,
        /// Points de vie retirés.
        damage: f32,
        /// Attaquant.
        by: Option<EntityId>,
    },
    /// Explosion, réservoir qui éclate ou volume écrasé par la pression (phase 156).
    Burst {
        /// Volume ou charge d'où elle part.
        entity: EntityId,
        /// `explosion` (gaz enflammé ou charge), `burst` (paroi qui cède vers dehors) ou
        /// `implosion`.
        kind: String,
        /// Centre (m).
        position: [f32; 3],
        /// Énergie de l'onde de choc (J).
        energy: f32,
    },
    /// Bouton de l'interface activé par le joueur.
    UiAction {
        /// Action du bouton.
        action: String,
        /// Écran d'origine.
        screen: String,
    },
    /// Valeur de l'interface changée par le joueur.
    UiChange {
        /// Élément.
        key: String,
        /// Nouvelle valeur.
        value: Value,
    },
    /// Message d'un script (ou d'un outil) à un ou à tous les abonnés.
    Message {
        /// Nom du message.
        name: String,
        /// Contenu.
        data: Value,
        /// Entité qui l'envoie, s'il y en a une.
        from: Option<EntityId>,
        /// Destinataire ; `None` = tous les abonnés.
        to: Option<EntityId>,
    },
}

/// Événement des sens d'un PNJ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SenseEvent {
    /// Vient de repérer quelqu'un.
    See,
    /// Ne le voit plus.
    Lose,
    /// Entend un bruit.
    Hear,
    /// Abandonne ses recherches.
    GiveUp,
}

/// File circulaire des signaux (ressource ECS).
#[derive(Resource, Debug, Default)]
pub struct Signals {
    /// Numéro du dernier signal déposé (0 = aucun).
    last: u64,
    queue: VecDeque<Signal>,
}

impl Signals {
    /// Dépose un signal.
    pub fn push(&mut self, signal: Signal) {
        if self.queue.len() == SIGNAL_CAPACITY {
            self.queue.pop_front();
        }
        self.queue.push_back(signal);
        self.last += 1;
    }

    /// Remplace les signaux déposés après `cursor` (relecture d'une partie) et renvoie le
    /// curseur à partir duquel lire les nouveaux.
    pub fn replace_since(&mut self, cursor: u64, signals: Vec<Signal>) -> u64 {
        let unread = self.since(cursor).0.count();
        self.queue.truncate(self.queue.len() - unread);
        let cursor = self.last;
        for signal in signals {
            self.push(signal);
        }
        cursor
    }

    /// Numéro du dernier signal déposé : à garder comme curseur de lecture.
    #[must_use]
    pub fn last_seq(&self) -> u64 {
        self.last
    }

    /// Signaux déposés après `cursor`, dans l'ordre, et nombre de signaux perdus (déjà
    /// sortis de la file avant d'avoir été lus).
    pub fn since(&self, cursor: u64) -> (impl Iterator<Item = &Signal>, u64) {
        let unread = self.last.saturating_sub(cursor);
        let kept = self.queue.len() as u64;
        let lost = unread.saturating_sub(kept);
        #[allow(clippy::cast_possible_truncation)]
        let skip = kept.saturating_sub(unread) as usize;
        (self.queue.iter().skip(skip), lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(n: usize) -> Signal {
        Signal::Message {
            name: n.to_string(),
            data: Value::Null,
            from: None,
            to: None,
        }
    }

    #[test]
    fn each_reader_has_its_own_cursor() {
        let mut s = Signals::default();
        s.push(message(1));
        s.push(message(2));
        assert_eq!(s.since(0).0.count(), 2);
        let cursor = s.last_seq();
        s.push(message(3));
        let (new, lost) = s.since(cursor);
        assert_eq!(new.cloned().collect::<Vec<_>>(), vec![message(3)]);
        assert_eq!(lost, 0);
        assert_eq!(s.since(0).0.count(), 3);
    }

    #[test]
    fn unread_signals_can_be_replaced() {
        let mut s = Signals::default();
        for n in 0..4 {
            s.push(message(n));
        }
        let cursor = s.replace_since(2, vec![message(9)]);
        let (new, lost) = s.since(cursor);
        assert_eq!(new.cloned().collect::<Vec<_>>(), vec![message(9)]);
        assert_eq!(lost, 0);
        let cursor = s.replace_since(cursor, Vec::new());
        assert_eq!(s.since(cursor).0.count(), 0);
    }

    #[test]
    fn full_queue_reports_lost_signals() {
        let mut s = Signals::default();
        for n in 0..SIGNAL_CAPACITY + 5 {
            s.push(message(n));
        }
        let (kept, lost) = s.since(0);
        assert_eq!(kept.count(), SIGNAL_CAPACITY);
        assert_eq!(lost, 5);
    }
}
