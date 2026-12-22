//! Messages de module échangés (voir `NetClient::send_extension`).

use se_gameplay::{Inventory, ItemStack};
use serde::{Deserialize, Serialize};

/// Sorte du message client → serveur.
pub const ACTION_KIND: &str = "action";
/// Sorte de la réponse du serveur.
pub const RESULT_KIND: &str = "action_result";
/// Sorte de l'inventaire envoyé à son seul propriétaire.
pub const INVENTORY_KIND: &str = "inventory";

/// Geste demandé. `target` : identifiant réseau de l'entité visée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Ouvrir ou fermer une porte.
    Door {
        /// Porte.
        target: u32,
        /// `true` pour ouvrir.
        open: bool,
    },
    /// Ramasser un objet : il va dans l'inventaire.
    Take {
        /// Objet (`Pickup`).
        target: u32,
    },
    /// Prendre un objet dans ses bras.
    Grab {
        /// Objet (`Grabbable`).
        target: u32,
    },
    /// Donner ou lâcher l'objet porté.
    Drop {},
}

impl Action {
    /// Entité visée.
    #[must_use]
    pub fn target(&self) -> Option<u32> {
        match self {
            Self::Door { target, .. } | Self::Take { target } | Self::Grab { target } => {
                Some(*target)
            }
            Self::Drop {} => None,
        }
    }

    /// Nom court (journaux, mesures).
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Door { open: true, .. } => "ouvrir",
            Self::Door { open: false, .. } => "fermer",
            Self::Take { .. } => "ramasser",
            Self::Grab { .. } => "saisir",
            Self::Drop {} => "lâcher",
        }
    }
}

/// Demande d'un joueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionRequest {
    /// Numéro chez le client, rappelé dans la réponse.
    pub seq: u32,
    /// Geste.
    pub action: Action,
}

/// Décision du serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionResult {
    /// Numéro de la demande.
    pub seq: u32,
    /// `true` si l'action a eu lieu.
    pub accepted: bool,
    /// Tick du serveur au moment de la décision.
    pub tick: u32,
    /// Raison d'un refus, lisible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Inventaire sous forme compacte : seules les cases occupées voyagent.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InventoryMessage {
    /// Nombre de cases.
    pub capacity: u32,
    /// Cases occupées : numéro, objet, quantité.
    pub slots: Vec<(u32, String, u32)>,
}

impl From<&Inventory> for InventoryMessage {
    fn from(inventory: &Inventory) -> Self {
        Self {
            capacity: inventory.capacity,
            slots: inventory
                .slots
                .iter()
                .enumerate()
                .filter_map(|(i, s)| s.as_ref().map(|s| (i as u32, s.item.clone(), s.count)))
                .collect(),
        }
    }
}

impl InventoryMessage {
    /// Inventaire complet, cases vides comprises.
    #[must_use]
    pub fn into_inventory(self) -> Inventory {
        // La taille vient du réseau : une valeur absurde ne doit pas réserver de mémoire.
        let mut inventory = Inventory::new(self.capacity.min(4096));
        for (i, item, count) in self.slots {
            if let Some(slot) = inventory.slots.get_mut(i as usize) {
                *slot = Some(ItemStack::new(item, count));
            }
        }
        inventory
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_as_json() {
        for action in [
            Action::Door {
                target: 7,
                open: true,
            },
            Action::Take { target: 3 },
            Action::Grab { target: 9 },
            Action::Drop {},
        ] {
            let request = ActionRequest { seq: 5, action };
            let json = serde_json::to_value(request).unwrap();
            let back: ActionRequest = serde_json::from_value(json).unwrap();
            assert_eq!(back, request);
        }
        let mut inventory = Inventory::new(6);
        inventory.slots[2] = Some(ItemStack::new("pain", 3));
        let message = InventoryMessage::from(&inventory);
        assert_eq!(message.slots.len(), 1);
        assert_eq!(message.into_inventory(), inventory);
    }
}
