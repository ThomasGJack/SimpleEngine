//! État d'une zone tel que les clients le reçoivent : 4 octets pour le sol, 14 par génération,
//! 5 par plante enlevée, en base 64.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use se_ecs::PlantZone;

/// Ce qu'on voit d'une génération.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CohortView {
    /// Numéro dans la zone.
    pub id: u16,
    /// Rang de l'espèce dans la plantation.
    pub plant: u8,
    /// Plantes au départ.
    pub count: u32,
    /// Part en vie.
    pub alive: f32,
    /// Part de la hauteur adulte.
    pub height: f32,
    /// Feuillage.
    pub leaves: f32,
    /// Jaunissement.
    pub turn: f32,
    /// Fleurs.
    pub bloom: f32,
    /// Fruits.
    pub fruit: f32,
}

/// Ce qu'on voit d'une zone.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ZoneView {
    /// Feuilles mortes au sol (0 à 1).
    pub litter: f32,
    /// Herbe au sol (0 à 1).
    pub grass: f32,
    /// Neige au sol (0 à 1).
    pub snow: f32,
    /// Générations.
    pub cohorts: Vec<CohortView>,
    /// Plantes enlevées : génération, rang.
    pub removed: Vec<(u16, u32)>,
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn wide(v: f32, top: f32) -> [u8; 2] {
    ((v.clamp(0.0, top) / top * 65535.0).round() as u16).to_le_bytes()
}

/// Écrit l'état visible de `zone`.
#[must_use]
pub fn encode(zone: &PlantZone) -> String {
    let mut out = vec![
        byte(zone.litter / 300.0),
        byte(zone.grass / 260.0),
        byte(zone.snow.cover()),
        zone.cohorts.len().min(255) as u8,
    ];
    for c in zone.cohorts.iter().take(255) {
        out.extend(c.id.to_le_bytes());
        out.push(c.plant);
        out.extend(&c.count.min(0x00ff_ffff).to_le_bytes()[..3]);
        out.extend(wide(c.alive, 1.0));
        out.extend(wide(c.height, 1.1));
        out.extend([c.leaves, c.turn, c.bloom, c.fruit].map(byte));
    }
    for (id, index) in &zone.removed {
        out.extend(id.to_le_bytes());
        out.extend(&index.min(&0x00ff_ffff).to_le_bytes()[..3]);
    }
    STANDARD_NO_PAD.encode(out)
}

/// Relit l'état visible d'une zone ; `None` si le texte est abîmé.
#[must_use]
pub fn decode(text: &str) -> Option<ZoneView> {
    const COHORT: usize = 14;
    let bytes = STANDARD_NO_PAD.decode(text).ok()?;
    let (head, rest) = bytes.split_at_checked(4)?;
    let (cohorts, removed) = rest.split_at_checked(usize::from(head[3]) * COHORT)?;
    let share = |b: u8| f32::from(b) / 255.0;
    let word = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
    let triple = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], 0]);
    Some(ZoneView {
        litter: share(head[0]),
        grass: share(head[1]),
        snow: share(head[2]),
        cohorts: cohorts
            .as_chunks::<COHORT>()
            .0
            .iter()
            .map(|b| CohortView {
                id: word(b),
                plant: b[2],
                count: triple(&b[3..]),
                alive: f32::from(word(&b[6..])) / 65535.0,
                height: f32::from(word(&b[8..])) / 65535.0 * 1.1,
                leaves: share(b[10]),
                turn: share(b[11]),
                bloom: share(b[12]),
                fruit: share(b[13]),
            })
            .collect(),
        removed: removed
            .as_chunks::<5>()
            .0
            .iter()
            .map(|b| (word(b), triple(&b[2..])))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::Cohort;

    #[test]
    fn what_is_sent_is_what_is_seen() {
        let zone = PlantZone {
            litter: 150.0,
            cohorts: vec![Cohort {
                id: 513,
                plant: 2,
                count: 70_000,
                alive: 0.75,
                height: 0.5,
                leaves: 1.0,
                turn: 0.2,
                ..Cohort::default()
            }],
            removed: vec![(513, 66_000)],
            ..PlantZone::default()
        };
        let text = encode(&zone);
        assert!(text.len() < 40, "{text}");
        let seen = decode(&text).unwrap();
        let c = seen.cohorts[0];
        assert_eq!((c.id, c.plant, c.count), (513, 2, 70_000));
        assert!((c.alive - 0.75).abs() < 1e-3 && (c.height - 0.5).abs() < 1e-3);
        assert_eq!(seen.removed, [(513, 66_000)]);
        assert!((seen.litter - 0.5).abs() < 0.01);
        for bad in ["", "A", "????", "AAAA/w"] {
            assert_eq!(decode(bad), None, "{bad}");
        }
    }
}
