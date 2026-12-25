//! Commandes de conduite : une [`MoveInput`] du réseau (axes −1/0/1 + boutons) lue par
//! chaque sorte de véhicule.
//!
//! | Sorte | `y` (+1 / −1) | `x` (+1 = droite) | Boutons |
//! |---|---|---|---|
//! | voiture, moto | accélérer / freiner puis reculer | braquer | `HANDBRAKE` (frein à main, dérapage) |
//! | voiture, moto (feux) | — | — | `INDICATOR_LEFT` / `INDICATOR_RIGHT` (clignotants, les deux : détresse), `LIGHTS` (phares) |
//! | voiture, moto retournée | — | — | `RIGHTING` tenu une seconde (remise sur les roues) |
//! | bateau | gaz / marche arrière | gouvernail | — |
//! | avion | cabrer (tirer le manche) / piquer | roulis (au sol : roulette) | `THROTTLE_UP` / `THROTTLE_DOWN` (gaz), `YAW_LEFT` / `YAW_RIGHT` (palonnier) ; `y` = −1 au sol : freins |
//! | cheval | avancer (trot) / reculer | tourner | `SPRINT` (galop), `SLOW` (pas), `JUMP` (saut) |
//!
//! `USE` (front montant) : monter dans le véhicule le plus proche ou en descendre.

use se_net::MoveInput;

/// Monter / descendre (front montant).
pub const BUTTON_USE: u8 = 1;
/// Cheval : saut (front montant).
pub const BUTTON_JUMP: u8 = 2;
/// Voiture, moto : frein à main (même bit que le saut : touche Espace).
pub const BUTTON_HANDBRAKE: u8 = 2;
/// Cheval : galop. Avion : plus de gaz.
pub const BUTTON_SPRINT: u8 = 4;
/// Avion : plus de gaz (même bit que le galop : touche Maj).
pub const BUTTON_THROTTLE_UP: u8 = 4;
/// Cheval : au pas. Avion : moins de gaz.
pub const BUTTON_SLOW: u8 = 8;
/// Avion : moins de gaz (même bit que « au pas » : touche Ctrl).
pub const BUTTON_THROTTLE_DOWN: u8 = 8;
/// Avion : palonnier à gauche.
pub const BUTTON_YAW_LEFT: u8 = 16;
/// Avion : palonnier à droite.
pub const BUTTON_YAW_RIGHT: u8 = 32;

/// Aéronef : volets et train, ou ouverture du parachute (front montant).
pub const BUTTON_CONFIG: u8 = 64;
/// Aéronef : couper ou relancer le moteur (front montant).
pub const BUTTON_ENGINE: u8 = 128;

/// Voiture, moto : clignotant gauche (front montant ; même bit que le palonnier : touche Q).
pub const BUTTON_INDICATOR_LEFT: u8 = BUTTON_YAW_LEFT;
/// Voiture, moto : clignotant droit (front montant ; touche E). Les deux ensemble : détresse.
pub const BUTTON_INDICATOR_RIGHT: u8 = BUTTON_YAW_RIGHT;
/// Voiture, moto : réglage suivant des phares (front montant ; même bit que les volets : touche C).
pub const BUTTON_LIGHTS: u8 = BUTTON_CONFIG;
/// Voiture, moto : tenu une seconde, remet sur ses roues un véhicule retourné (touche R).
pub const BUTTON_RIGHTING: u8 = BUTTON_ENGINE;
/// Voiture : coupe ou remet les aides à la conduite (front montant ; touche G).
pub const BUTTON_AIDS: u8 = BUTTON_SLOW;

/// Noms des boutons (outils MCP `vehicle_drive`) → bit.
pub const BUTTON_NAMES: &[(&str, u8)] = &[
    ("use", BUTTON_USE),
    ("jump", BUTTON_JUMP),
    ("handbrake", BUTTON_HANDBRAKE),
    ("sprint", BUTTON_SPRINT),
    ("throttle_up", BUTTON_THROTTLE_UP),
    ("slow", BUTTON_SLOW),
    ("throttle_down", BUTTON_THROTTLE_DOWN),
    ("yaw_left", BUTTON_YAW_LEFT),
    ("yaw_right", BUTTON_YAW_RIGHT),
    ("config", BUTTON_CONFIG),
    ("engine", BUTTON_ENGINE),
    ("indicator_left", BUTTON_INDICATOR_LEFT),
    ("indicator_right", BUTTON_INDICATOR_RIGHT),
    ("lights", BUTTON_LIGHTS),
    ("righting", BUTTON_RIGHTING),
    ("aids", BUTTON_AIDS),
];

/// Bit d'un bouton d'après son nom.
///
/// # Errors
/// Message qui liste les noms connus.
pub fn button_bit(name: &str) -> Result<u8, String> {
    BUTTON_NAMES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, b)| *b)
        .ok_or_else(|| {
            format!(
                "bouton « {name} » inconnu ; boutons : {}",
                BUTTON_NAMES
                    .iter()
                    .map(|(n, _)| *n)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
}

/// Entrée de conduite : `throttle` (axe avant/arrière), `steer` (+ = droite), boutons.
#[must_use]
pub fn drive_input(throttle: i8, steer: i8, buttons: u8) -> MoveInput {
    MoveInput::new(steer, throttle).with_buttons(buttons)
}
