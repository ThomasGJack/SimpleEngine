//! Corrections proposées. Le testeur ne touche jamais au jeu : il prépare une modification, que la
//! personne accepte ou non.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use se_core::SessionEntity;
use se_ui::DEFAULT_VIRTUAL_HEIGHT;

use crate::defect::{Kind, Suspect};
use crate::notes::Notes;
use crate::report::{Edit, Fix};
use crate::watch::Lens;

fn part<'e>(entities: &'e [SessionEntity], id: u64, name: &str) -> Option<&'e Value> {
    entities.iter().find(|e| e.id == id)?.components.get(name)
}

fn change(entity: u64, component: &str, value: Value) -> Edit {
    Edit::Component {
        entity,
        component: component.to_owned(),
        value,
    }
}

/// Correction toute prête, si le défaut en a une évidente.
#[must_use]
pub fn propose(
    suspect: &Suspect,
    lens: &Lens,
    notes: &Notes,
    entities: &[SessionEntity],
) -> Option<Fix> {
    match suspect.kind {
        Kind::Hole => solid(suspect.about?, lens, entities),
        Kind::MissingSound => sound(&suspect.key, &lens.assets),
        Kind::MissingImage => picture(suspect.about?, &suspect.key, lens, entities),
        Kind::CutText => text(suspect.about?, &suspect.key, lens, entities),
        Kind::Impossible => closer(suspect, lens, notes, entities),
        _ => None,
    }
}

/// Copie la forme solide d'un semblable.
fn solid(id: u64, lens: &Lens, entities: &[SessionEntity]) -> Option<Fix> {
    let model = *lens.hollow.get(&id)?;
    let (thing, like) = (lens.scenery.thing(id)?, lens.scenery.thing(model)?);
    let mut edits = Vec::new();
    for name in ["Collider", "Collider3d"] {
        let Some(mut shape) = part(entities, model, name).cloned() else {
            continue;
        };
        // En 2D la forme est en mètres : elle suit la taille de l'image.
        if name == "Collider"
            && let (Some(mine), Some(theirs)) = (thing.half, like.half)
            && let Some(half) = shape.pointer_mut("/shape/box/half_extents")
            && let (Some(x), Some(y)) = (half[0].as_f64(), half[1].as_f64())
        {
            let grow = mine / theirs.max(glam::Vec3::splat(0.01));
            *half = json!([x as f32 * grow.x, y as f32 * grow.y]);
        }
        edits.push(change(id, name, shape));
    }
    for name in ["RigidBody", "RigidBody3d"] {
        if part(entities, id, name).is_none()
            && let Some(body) = part(entities, model, name)
        {
            edits.push(change(id, name, body.clone()));
        }
    }
    (!edits.is_empty()).then(|| Fix {
        label: format!("Rendre « {} » solide, comme « {} ».", thing.name, like.name),
        edits,
    })
}

fn best_match(assets: &Path, wanted: &str) -> Option<String> {
    let found = se_core::similar_assets(assets, wanted);
    let stem = |path: &str| {
        Path::new(path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    let name = stem(wanted);
    // Un nom franchement différent serait un son au hasard.
    let same_start = |other: &str| {
        let other = stem(other);
        let common = name
            .chars()
            .zip(other.chars())
            .take_while(|(a, b)| a == b)
            .count();
        common * 2 >= name.chars().count().min(other.chars().count()).max(2)
    };
    found.into_iter().find(|f| same_start(f))
}

fn scripts(dir: &Path, out: &mut Vec<PathBuf>, depth: u8) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.filter_map(Result::ok).map(|e| e.path()) {
        if path.is_dir() {
            if depth < 8 {
                scripts(&path, out, depth + 1);
            }
        } else if path.extension().is_some_and(|e| e == "luau") {
            out.push(path);
        }
    }
}

fn sound(wanted: &str, assets: &Path) -> Option<Fix> {
    let found = best_match(assets, wanted)?;
    let mut files = Vec::new();
    scripts(assets, &mut files, 0);
    let quoted = format!("\"{wanted}\"");
    let edits: Vec<Edit> = files
        .into_iter()
        .filter(|f| std::fs::read_to_string(f).is_ok_and(|t| t.contains(&quoted)))
        .filter_map(|f| {
            let file = f.strip_prefix(assets).ok()?;
            Some(Edit::Text {
                file: file.to_string_lossy().replace('\\', "/"),
                from: quoted.clone(),
                to: format!("\"{found}\""),
            })
        })
        .collect();
    (!edits.is_empty()).then(|| Fix {
        label: format!("Jouer « {found} » à la place de « {wanted} »."),
        edits,
    })
}

fn picture(id: u64, wanted: &str, lens: &Lens, entities: &[SessionEntity]) -> Option<Fix> {
    // Un semblable qui s'affiche vaut mieux qu'un nom qui ressemble.
    let thing = lens.scenery.thing(id)?;
    let stem = |name: &str| {
        name.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ')
            .to_owned()
    };
    let twin = lens
        .scenery
        .things
        .iter()
        .find(|t| {
            t.id != id
                && t.look != wanted
                && !t.look.is_empty()
                && stem(&t.name) == stem(&thing.name)
        })
        .map(|t| t.look.clone());
    let found = twin.or_else(|| best_match(&lens.assets, wanted))?;
    let (component, field) = if part(entities, id, "Sprite").is_some() {
        ("Sprite", "image")
    } else {
        ("Model3d", "model")
    };
    let mut value = part(entities, id, component)?.clone();
    value[field] = json!(found);
    Some(Fix {
        label: format!("Afficher « {found} » pour « {} ».", thing.name),
        edits: vec![change(id, component, value)],
    })
}

/// Ramène un texte dans l'écran, plus petit s'il le faut.
fn text(id: u64, key: &str, lens: &Lens, entities: &[SessionEntity]) -> Option<Fix> {
    let mut label = part(entities, id, "UiLabel")?.clone();
    let font = lens.font.as_ref()?;
    let words = label.get("text")?.as_str()?.to_owned();
    let number = |v: &Value| v.as_f64().unwrap_or(24.0) as f32;
    let mut size = label.get("size").map_or(28.0, number);
    let place = label.get("position");
    let (mut x, mut y) = place.map_or((24.0, 24.0), |p| (number(&p[0]), number(&p[1])));
    let (width, height) = (DEFAULT_VIRTUAL_HEIGHT * 16.0 / 9.0, DEFAULT_VIRTUAL_HEIGHT);
    let measure = |size: f32| {
        words.split('\n').fold((0.0_f32, 0.0), |(w, h), line| {
            let (lw, lh) = font.measure(line, size);
            (w.max(lw), h + lh)
        })
    };
    if let Some(rest) = key.strip_prefix("recouvre ") {
        // Sous l'autre texte.
        let other: u64 = rest.split(' ').next()?.parse().ok()?;
        let above = part(entities, other, "UiLabel")?;
        let top = above.get("position").map_or(24.0, |p| number(&p[1]));
        let lines = above.get("text")?.as_str()?.split('\n').count() as f32;
        let tall = font.line_height(above.get("size").map_or(28.0, number)) * lines;
        y = top + tall + 28.0;
        if y + measure(size).1 > height - 12.0 {
            y = (top - measure(size).1 - 28.0).max(12.0);
        }
    } else {
        while measure(size).0 > width - 48.0 && size > 12.0 {
            size -= 1.0;
        }
        let (w, h) = measure(size);
        x = x.min(width - w - 24.0).max(24.0);
        y = y.min(height - h - 24.0).max(24.0);
    }
    label["position"] = json!([x.round(), y.round()]);
    label["size"] = json!(size);
    let short: String = words.replace('\n', " ").chars().take(30).collect();
    Some(Fix {
        label: format!("Replacer le texte « {short} » dans l'écran."),
        edits: vec![change(id, "UiLabel", label)],
    })
}

/// Rapproche un objet hors d'atteinte de l'endroit où un joueur est vraiment arrivé.
fn closer(
    suspect: &Suspect,
    lens: &Lens,
    notes: &Notes,
    entities: &[SessionEntity],
) -> Option<Fix> {
    let id = suspect.about?;
    if !suspect.key.starts_with("objet ") {
        return None;
    }
    let thing = lens.scenery.thing(id)?;
    let tried = notes.things.get(&id)?;
    let place = tried.place?;
    // Touché sans effet : le déplacer n'y changerait rien.
    if (place - thing.place).length() < 1.2 {
        return None;
    }
    let component = if part(entities, id, "Transform").is_some() {
        "Transform"
    } else {
        "Transform3d"
    };
    let mut value = part(entities, id, component)?.clone();
    let round = |v: f32| (v * 100.0).round() / 100.0;
    value["translation"] = if component == "Transform" {
        json!([round(place.x), round(place.y)])
    } else {
        // Un personnage 3D est posé par les pieds : l'objet est mis à hauteur de main.
        json!([round(place.x), round(place.y + 0.9), round(place.z)])
    };
    Some(Fix {
        label: format!(
            "Rapprocher « {} » : le mettre là où un joueur arrive.",
            thing.name
        ),
        edits: vec![change(id, component, value)],
    })
}

/// Demande prête à donner à une IA.
#[must_use]
pub fn request(suspect: &Suspect, name: Option<&str>, session: &str) -> String {
    let place = suspect.place.map_or(String::new(), |p| {
        format!(" Position : {:.1} ; {:.1} ; {:.1}.", p.x, p.y, p.z)
    });
    let object = name.map_or(String::new(), |n| format!(" Objet : « {n} »."));
    format!(
        "Corrige ce défaut du jeu. {} Cause probable : {}{place}{object} La partie qui le montre est « {session} » (outil replay_session). Ensuite, vérifie avec tester_check.",
        suspect.what, suspect.cause
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_with_a_close_name_is_proposed() {
        let dir = std::env::temp_dir().join(format!("se_tester_fix_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("audio")).unwrap();
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(dir.join("audio/piece.ogg"), "x").unwrap();
        std::fs::write(dir.join("audio/vent.ogg"), "x").unwrap();
        let line = "audio.play(\"effects\", \"audio/pieces.ogg\")";
        std::fs::write(dir.join("scripts/a.luau"), line).unwrap();
        let fix = sound("audio/pieces.ogg", &dir).unwrap();
        assert_eq!(
            fix.edits,
            [Edit::Text {
                file: "scripts/a.luau".to_owned(),
                from: "\"audio/pieces.ogg\"".to_owned(),
                to: "\"audio/piece.ogg\"".to_owned(),
            }]
        );
        assert!(sound("audio/trompette.ogg", &dir).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
