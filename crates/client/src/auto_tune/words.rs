//! Explique un réglage trouvé avec des mots de tous les jours.

use super::knobs::Space;
use super::search::{Effect, Found};

/// Différence d'image, en mots.
#[must_use]
pub fn seen(gap: f32) -> &'static str {
    match gap.abs() {
        g if g < 0.002 => "invisible",
        g if g < 0.01 => "à peine visible",
        g if g < 0.03 => "visible",
        _ => "très visible",
    }
}

/// Nombre à une ou deux décimales, avec une virgule.
fn number(value: f32) -> String {
    let text = if value.abs() < 1.0 {
        format!("{value:.2}")
    } else {
        format!("{value:.1}")
    };
    text.replace('.', ",")
}

/// Phrases les plus utiles : ce qui a été allégé et ce que cela rapporte, puis ce qui a été gardé
/// malgré son prix.
#[must_use]
pub fn explain(space: &Space, found: &Found, limit: f32, cpu: f32) -> Vec<String> {
    let mut out = Vec::new();
    let fps = |ms: f32| 1000.0 / ms.max(0.001);
    if !found.holds {
        out.push(if cpu >= found.point.ms * 0.95 {
            format!(
                "La cadence n'est pas tenue : le processeur met déjà {} ms à préparer une image. \
                 Moins d'objets à la fois aiderait plus que les réglages.",
                number(cpu)
            )
        } else {
            format!(
                "La cadence n'est pas tenue, même au plus léger : {:.0} images par seconde au lieu \
                 de {:.0}.",
                fps(found.point.ms),
                fps(limit)
            )
        });
    } else if found.choice == space.preset(0) {
        out.push(format!(
            "L'image la plus belle tient la cadence : {} ms par image pour {} disponibles.",
            number(found.point.ms),
            number(limit)
        ));
        return out;
    }
    let name = |e: &Effect| space.knob(e.knob).map_or("", |k| k.label);
    // Un niveau plus fin écarté : son prix, et ce qu'il aurait changé.
    let mut saved: Vec<&Effect> = Vec::new();
    // Un niveau plus léger écarté : l'image y aurait perdu.
    let mut kept: Vec<&Effect> = Vec::new();
    for e in &found.effects {
        let finer = e.ms > 0.05;
        let lighter = e.ms < -0.05 && e.gap > 0.002;
        let (list, better): (_, fn(&Effect, &Effect) -> bool) = if finer {
            (&mut saved, |a, b| a.ms > b.ms)
        } else if lighter {
            (&mut kept, |a, b| a.gap > b.gap)
        } else {
            continue;
        };
        match list.iter_mut().find(|o| o.knob == e.knob) {
            Some(other) if better(e, other) => *other = e,
            Some(_) => {}
            None => list.push(e),
        }
    }
    saved.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    kept.sort_by(|a, b| b.gap.total_cmp(&a.gap));
    for e in saved.iter().take(5) {
        out.push(format!(
            "Pousser {} au plus fin coûterait {} ms de plus pour un écart {}.",
            name(e),
            number(e.ms),
            seen(e.gap)
        ));
    }
    for e in kept.iter().take(3) {
        out.push(format!(
            "Alléger {} ferait gagner {} ms, mais l'écart serait {}.",
            name(e),
            number(-e.ms),
            seen(e.gap)
        ));
    }
    // Rien à comparer : aucun autre réglage n'a donné de différence mesurable.
    if out.is_empty() {
        out.push(format!(
            "Ces réglages tiennent la cadence : {} ms par image pour {} disponibles. Aucun autre \
             essai n'a montré de différence nette.",
            number(found.point.ms),
            number(limit)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auto_tune::search::Point;
    use se_ecs::RenderSettings;

    #[test]
    fn it_says_what_was_saved_and_what_was_kept() {
        let space = Space::new(&RenderSettings::default(), false).unwrap();
        let index = |name| (1..space.len()).find(|i| space.knob(*i).unwrap().name == name);
        let p = Point {
            ms: 15.0,
            gap: 0.01,
        };
        let effect = |name, ms, gap| Effect {
            knob: index(name).unwrap(),
            kept: 1,
            other: 0,
            ms,
            gap,
        };
        let mut found = Found {
            choice: space.preset(1),
            point: p,
            presets: [p; 4],
            holds: true,
            tried: 9,
            effects: vec![
                effect("sun_shadows", 1.2, -0.001),
                effect("lueur", -3.0, 0.05),
            ],
        };
        let lines = explain(&space, &found, 16.7, 2.0);
        assert_eq!(
            lines[0],
            "Pousser les ombres du soleil au plus fin coûterait 1,2 ms de plus pour un écart invisible."
        );
        assert!(lines[1].contains("très visible"), "{lines:?}");
        // Aucun autre réglage comparé : le choix reste expliqué.
        let effects = std::mem::take(&mut found.effects);
        assert!(explain(&space, &found, 16.7, 2.0)[0].contains("tiennent la cadence"));
        found.effects = effects;
        found.holds = false;
        assert!(explain(&space, &found, 16.7, 14.8)[0].contains("processeur"));
        assert!(explain(&space, &found, 10.0, 1.0)[0].contains("67 images"));
    }
}
