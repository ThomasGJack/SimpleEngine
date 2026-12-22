//! Liste des joueurs de la partie, tenue à jour chez chaque client : tous les joueurs, même ceux
//! qui sont trop loin pour être affichés. Le serveur envoie la liste entière à celui qui arrive,
//! puis un message par arrivée et par départ.

use serde::{Deserialize, Serialize};

/// Sorte du message (canal des modules).
pub const ROSTER_KIND: &str = "players";

/// Un joueur de la partie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RosterEntry {
    /// Entité du joueur (identifiant réseau).
    pub id: u32,
    /// Nom choisi par le joueur.
    pub name: String,
}

/// Message du serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RosterMessage {
    /// Tous les joueurs présents.
    All(Vec<RosterEntry>),
    /// Un joueur arrive.
    Join(RosterEntry),
    /// Un joueur est parti.
    Leave(u32),
    /// Place du destinataire dans un véhicule : entité du véhicule et siège (0 = conducteur).
    Seat(Option<(u32, u8)>),
}

/// Joueurs connus d'un client, par ordre d'arrivée.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roster {
    players: Vec<RosterEntry>,
    seat: Option<(u32, u8)>,
}

impl Roster {
    /// Joueurs, du plus ancien au plus récent.
    #[must_use]
    pub fn players(&self) -> &[RosterEntry] {
        &self.players
    }

    /// Véhicule où est assis le joueur local, et sa place (0 = conducteur).
    #[must_use]
    pub fn seat(&self) -> Option<(u32, u8)> {
        self.seat
    }

    /// Applique un message du serveur.
    ///
    /// # Errors
    /// Message illisible (serveur d'une autre version).
    pub fn receive(&mut self, payload: serde_json::Value) -> Result<(), serde_json::Error> {
        match serde_json::from_value(payload)? {
            RosterMessage::All(players) => self.players = players,
            RosterMessage::Join(player) => {
                self.players.retain(|p| p.id != player.id);
                self.players.push(player);
            }
            RosterMessage::Leave(id) => self.players.retain(|p| p.id != id),
            RosterMessage::Seat(seat) => self.seat = seat,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_follows_arrivals_and_departures() {
        let entry = |id, name: &str| RosterEntry {
            id,
            name: name.to_owned(),
        };
        let mut roster = Roster::default();
        for message in [
            RosterMessage::All(vec![entry(1, "Ana"), entry(2, "Bo")]),
            RosterMessage::Join(entry(3, "Cy")),
            RosterMessage::Leave(1),
            RosterMessage::Join(entry(2, "Bob")),
            RosterMessage::Seat(Some((40, 1))),
        ] {
            roster
                .receive(serde_json::to_value(message).unwrap())
                .unwrap();
        }
        assert_eq!(roster.players(), [entry(3, "Cy"), entry(2, "Bob")]);
        assert_eq!(roster.seat(), Some((40, 1)));
        assert!(roster.receive(serde_json::json!("abc")).is_err());
        assert_eq!(roster.players().len(), 2);
    }
}
