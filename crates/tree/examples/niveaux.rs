//! Triangles de chaque matière à chaque niveau de détail (phase 178).

use se_tree::{Detail, Recipe, STEPS};

fn main() -> Result<(), se_tree::TreeError> {
    for phrase in [
        "un chêne",
        "un vieux sapin enneigé",
        "un pin",
        "un bouleau",
        "un palmier",
    ] {
        let growth = Recipe::from_phrase(phrase, Some(1))?.grow()?;
        let details = (0..=STEPS)
            .map(Detail::Step)
            .chain([Detail::Mass, Detail::MassFar]);
        for detail in details {
            let mesh = growth.mesh(detail);
            let parts: Vec<_> = (mesh.parts.iter())
                .map(|p| format!("{} {}", p.name, p.triangles()))
                .collect();
            println!("{phrase} {detail:?} : {}", parts.join(", "));
        }
    }
    Ok(())
}
