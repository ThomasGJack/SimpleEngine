//! Ce qu'on cherchait sans doute en écrivant un composant qui n'existe pas.

/// Mots d'autres moteurs, ou du langage courant, et ce qui en tient lieu ici.
const ELSEWHERE: &[(&[&str], &str)] = &[
    (
        &["tag", "tags", "label", "group", "groupe", "layer"],
        "« Name » nomme une entité (world.find_all(\"piece\") trouve « piece 1 », « piece 2 »…), \
         « Data » garde vos propres champs, « Sprite.layer » choisit ce qui passe devant",
    ),
    (
        &["position", "rotation", "scale", "translation"],
        "« Transform » (2D) ou « Transform3d » porte position, rotation et taille",
    ),
    (
        &["velocity", "vitesse", "speed", "physics", "gravity"],
        "« RigidBody » (2D) ou « RigidBody3d » porte la vitesse et la pesanteur",
    ),
    (
        &["text", "texte", "ui"],
        "« UiLabel » affiche un texte à l'écran ; un écran complet s'écrit avec ui_write_screen",
    ),
    (
        &["mesh", "meshrenderer", "model"],
        "« Model3d » affiche un modèle ou une forme (@cube, @sphere)",
    ),
    (
        &["image", "spriterenderer", "texture"],
        "« Sprite » affiche une image ou un rectangle de couleur",
    ),
    (
        &["sound", "son", "audiosource"],
        "« AudioEmitter » joue un son à un endroit ; audio.play en joue un depuis un script",
    ),
    (
        &["trigger", "zone2d", "boxcollider", "collision"],
        "« Collider » (2D) ou « Collider3d » arrête les objets, « Zone » prévient quand on entre",
    ),
    (
        &["score", "variables", "state", "properties", "inventaire"],
        "« Data » garde vos propres champs",
    ),
];

/// Ce que `name` voulait dire : un mot d'un autre moteur, sinon les noms qui lui ressemblent.
pub(crate) fn meant(name: &str, known: &[&str]) -> Option<String> {
    let lower = name.to_lowercase();
    if let Some((_, there)) = ELSEWHERE
        .iter()
        .find(|(words, _)| words.contains(&lower.as_str()))
    {
        return Some((*there).to_owned());
    }
    let mut near: Vec<(usize, &str)> = known
        .iter()
        .filter_map(|k| {
            let other = k.to_lowercase();
            let far = distance(&lower, &other);
            let inside = lower.len() >= 4 && (other.contains(&lower) || lower.contains(&other));
            (far <= 1 + lower.len() / 5 || inside).then_some((far, *k))
        })
        .collect();
    near.sort_unstable();
    near.truncate(5);
    let near: Vec<&str> = near.into_iter().map(|(_, k)| k).collect();
    (!near.is_empty()).then(|| format!("noms proches : {}", near.join(", ")))
}

/// Nombre de lettres à changer pour passer d'un mot à l'autre (Levenshtein).
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let change = diagonal + usize::from(ca != *cb);
            diagonal = row[j + 1];
            row[j + 1] = change.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::meant;

    const KNOWN: [&str; 5] = ["Collider", "Name", "RigidBody", "RigidBody3d", "Sprite"];

    #[test]
    fn an_unknown_component_leads_to_the_right_one() {
        assert!(meant("Tags", &KNOWN).unwrap().contains("« Name »"));
        assert_eq!(
            meant("Rigidbody2d", &KNOWN).unwrap(),
            "noms proches : RigidBody3d, RigidBody"
        );
        assert_eq!(meant("Sprit", &KNOWN).unwrap(), "noms proches : Sprite");
        assert_eq!(meant("Vie", &KNOWN), None);
    }
}
