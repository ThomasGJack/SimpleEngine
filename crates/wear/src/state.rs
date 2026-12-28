//! Ce que vaut chaque case d'un objet usé, déduit de son état.

use se_ecs::{Scratch, Tarnish, WEAR_CELLS, WEAR_FACE, WEAR_SIDE, Wear};
use serde::Serialize;

use crate::laws::{self, DUST_DIMMING, FIRST_PEEL, MUD_COVER, cover, loss, peeled, visible_loss};

/// Une case telle qu'on la voit : chaque part va de 0 à 1.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct CellLook {
    /// Surface sans peinture.
    pub bare: f32,
    /// Matière perdue là où elle est nue (µm).
    pub loss: f32,
    /// Surface nue cachée par la corrosion.
    pub tarnish: f32,
    /// Surface cachée par la poussière.
    pub dust: f32,
    /// Surface cachée par la boue.
    pub mud: f32,
    /// Lustre.
    pub shine: f32,
}

/// Faiblesse de la peinture à un endroit : l'eau stagne en bas et dessous, le soleil cuit le
/// dessus (choix).
#[must_use]
pub fn weakness(cell: usize) -> f32 {
    let (face, inside) = (cell / WEAR_FACE, cell % WEAR_FACE);
    let place = match face {
        2 => 1.45,
        3 => 1.1,
        _ => [1.4, 1.05, 0.95, 1.0][inside / WEAR_SIDE],
    };
    // Aucune tôle ne vieillit pareil : ±15 % tirés du numéro de la case.
    let draw = (cell as u32).wrapping_mul(0x9e37_79b9) >> 24;
    place * (0.85 + 0.3 * draw as f32 / 255.0)
}

/// Une case de l'objet.
#[must_use]
pub fn cell(wear: &Wear, i: usize) -> CellLook {
    let map = &wear.map;
    let since = (wear.dose - map.born[i]).max(0.0);
    let (bare, lost) = if wear.coat <= 0.0 {
        (1.0, loss(wear.tarnish, since))
    } else {
        let scraped = map.bare[i].clamp(0.0, 1.0);
        let weak = weakness(i);
        let fallen = peeled(wear.chalk, weak) * (1.0 - scraped);
        let bare = scraped + fallen;
        if bare <= 0.0 {
            (0.0, 0.0)
        } else {
            // La peinture a commencé à lâcher à une date connue : le métal ne rouille que depuis.
            let late = 1.0 - (FIRST_PEEL / weak / wear.chalk.max(1e-6)).min(1.0);
            let lost =
                scraped * loss(wear.tarnish, since) + fallen * loss(wear.tarnish, since * late);
            (bare, lost / bare)
        }
    };
    CellLook {
        bare,
        loss: lost,
        tarnish: cover(lost / visible_loss(wear.tarnish)),
        dust: cover(DUST_DIMMING * map.dust[i]),
        mud: cover(map.mud[i] / MUD_COVER),
        shine: map.shine[i].clamp(0.0, 1.0),
    }
}

/// Toutes les cases.
#[must_use]
pub fn look(wear: &Wear) -> [CellLook; WEAR_CELLS] {
    std::array::from_fn(|i| cell(wear, i))
}

/// Une rayure telle qu'on la voit : jusqu'au métal (0 ou 1), et part cachée par la corrosion.
#[must_use]
pub fn scratch_look(wear: &Wear, scratch: &Scratch) -> (bool, f32) {
    let through = scratch.depth >= wear.coat;
    if !through || wear.tarnish == Tarnish::None {
        return (through, 0.0);
    }
    let lost = loss(wear.tarnish, wear.dose - scratch.born);
    (true, cover(lost / visible_loss(wear.tarnish)))
}

/// Moyennes de l'objet entier.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Summary {
    /// Surface sans peinture (0 à 1).
    pub bare: f32,
    /// Surface couverte de corrosion (0 à 1).
    pub tarnished: f32,
    /// Perte moyenne là où la matière est nue (µm).
    pub loss: f32,
    /// Poussière (g/m²).
    pub dust: f32,
    /// Boue (g/m²).
    pub mud: f32,
    /// Lustre (0 à 1).
    pub shine: f32,
    /// Nombre de rayures.
    pub scratches: usize,
    /// Résistance qui reste (0 à 1).
    pub strength: f32,
}

/// Moyennes de l'objet.
#[must_use]
pub fn summary(wear: &Wear) -> Summary {
    let cells = look(wear);
    let n = WEAR_CELLS as f32;
    let mean = |f: &dyn Fn(&CellLook) -> f32| cells.iter().map(f).sum::<f32>() / n;
    let bare = mean(&|c| c.bare);
    Summary {
        bare,
        tarnished: mean(&|c| c.bare * c.tarnish),
        loss: mean(&|c| c.bare * c.loss) / bare.max(1e-6),
        dust: wear.map.dust.iter().sum::<f32>() / n,
        mud: wear.map.mud.iter().sum::<f32>() / n,
        shine: mean(&|c| c.shine),
        scratches: wear.scratches.len(),
        strength: wear.strength,
    }
}

/// Recalcule la résistance qui reste.
pub fn refresh_strength(wear: &mut Wear) {
    if wear.tarnish == Tarnish::None || wear.wall <= 0.0 {
        wear.strength = 1.0;
        return;
    }
    let s = summary(wear);
    wear.strength = laws::strength_left(s.loss * s.bare, wear.wall);
}

/// Lumière qu'une vitre ou un phare sale laisse passer sur la face `face` (0 à 1).
#[must_use]
pub fn clear(wear: &Wear, face: usize) -> f32 {
    let cells = face.min(5) * WEAR_FACE..(face.min(5) + 1) * WEAR_FACE;
    let sum: f32 = cells
        .map(|i| {
            let c = cell(wear, i);
            (1.0 - c.dust) * (1.0 - c.mud)
        })
        .sum();
    sum / WEAR_FACE as f32
}
