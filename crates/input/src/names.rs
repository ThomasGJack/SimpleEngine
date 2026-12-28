//! Nom d'une action écrit sur un bouton de l'écran : court, et dans la langue du jeu.

/// Actions courantes : nom, français, anglais.
const KNOWN: [(&str, &str, &str); 50] = [
    ("jump", "Sauter", "Jump"),
    ("fire", "Tirer", "Fire"),
    ("shoot", "Tirer", "Shoot"),
    ("attack", "Frapper", "Attack"),
    ("melee", "Frapper", "Strike"),
    ("block", "Parer", "Block"),
    ("aim", "Viser", "Aim"),
    ("run", "Courir", "Run"),
    ("sprint", "Courir", "Sprint"),
    ("dash", "Élan", "Dash"),
    ("dodge", "Esquive", "Dodge"),
    ("roll", "Roulade", "Roll"),
    ("walk", "Marcher", "Walk"),
    ("crouch", "Accroupi", "Crouch"),
    ("climb", "Grimper", "Climb"),
    ("use", "Agir", "Use"),
    ("interact", "Agir", "Use"),
    ("action", "Agir", "Action"),
    ("talk", "Parler", "Talk"),
    ("open", "Ouvrir", "Open"),
    ("grab", "Prendre", "Grab"),
    ("drop", "Lâcher", "Drop"),
    ("throw", "Lancer", "Throw"),
    ("reload", "Recharger", "Reload"),
    ("build", "Bâtir", "Build"),
    ("pause", "Pause", "Pause"),
    ("menu", "Menu", "Menu"),
    ("back", "Retour", "Back"),
    ("cancel", "Annuler", "Cancel"),
    ("confirm", "Valider", "OK"),
    ("map", "Carte", "Map"),
    ("inventory", "Sac", "Bag"),
    ("restart", "Rejouer", "Restart"),
    ("reset", "Replacer", "Reset"),
    ("respawn", "Replacer", "Reset"),
    ("camera", "Vue", "View"),
    ("throttle", "Gaz", "Gas"),
    ("accelerate", "Gaz", "Gas"),
    ("brake", "Freiner", "Brake"),
    ("handbrake", "Frein à main", "Hand brake"),
    ("horn", "Klaxon", "Horn"),
    ("lights", "Phares", "Lights"),
    ("aids", "Aides", "Assists"),
    ("indicator_left", "Cligno gauche", "Left signal"),
    ("indicator_right", "Cligno droit", "Right signal"),
    ("up", "Haut", "Up"),
    ("down", "Bas", "Down"),
    ("left", "Gauche", "Left"),
    ("right", "Droite", "Right"),
    ("next", "Suivant", "Next"),
];

/// Nom lisible de l'action `action` : « Vue » pour `race_camera`, « Open door » pour
/// `open_door`. Une action inconnue garde ses mots, sans tirets bas.
#[must_use]
pub fn action_name(action: &str, french: bool) -> String {
    let find = |name: &str| {
        KNOWN
            .iter()
            .find(|(known, ..)| known.eq_ignore_ascii_case(name))
            .map(|(_, fr, en)| (if french { fr } else { en }).to_string())
    };
    // Le premier mot dit souvent à quoi l'action se rapporte : `race_camera`, `player.jump`.
    let known = find(action).or_else(|| find(action.split_once(['_', '.', '-'])?.1));
    known.unwrap_or_else(|| {
        let words = action.replace(['_', '.', '-'], " ");
        let mut letters = words.trim().chars();
        letters.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(letters).collect()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raw_name_never_reaches_the_screen() {
        assert_eq!(action_name("race_camera", true), "Vue");
        assert_eq!(action_name("race_camera", false), "View");
        assert_eq!(action_name("jump", true), "Sauter");
        assert_eq!(action_name("open_door", true), "Open door");
        assert_eq!(action_name("éteindre_feu", true), "Éteindre feu");
        assert_eq!(action_name("", true), "");
    }
}
