//! Rayures et frottements.

use glam::Vec3;
use se_ecs::{Scratch, WEAR_CELLS, Wear};
use serde::{Deserialize, Serialize};

use crate::laws::{PAINT_HARDNESS, groove, rubbed_off};

/// Outil courant qui raye.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// Clé de maillechort ou de laiton dur.
    #[default]
    Key,
    /// Pièce de monnaie en cuivre et nickel.
    Coin,
    /// Clou d'acier.
    Nail,
    /// Lame de couteau trempée.
    Knife,
    /// Caillou de quartz.
    Stone,
    /// Diamant.
    Diamond,
}

impl Tool {
    /// Tous les outils.
    pub const ALL: [Self; 6] = [
        Self::Key,
        Self::Coin,
        Self::Nail,
        Self::Knife,
        Self::Stone,
        Self::Diamond,
    ];

    /// Nom dans les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::Coin => "coin",
            Self::Nail => "nail",
            Self::Knife => "knife",
            Self::Stone => "stone",
            Self::Diamond => "diamond",
        }
    }

    /// Dureté Vickers (MPa), valeurs usuelles.
    #[must_use]
    pub fn hardness(self) -> f64 {
        match self {
            Self::Key => 1_600.0,
            Self::Coin => 1_000.0,
            Self::Nail => 2_000.0,
            Self::Knife => 6_500.0,
            Self::Stone => 11_000.0,
            Self::Diamond => 90_000.0,
        }
    }
}

/// Ce qu'une pointe laisse sur un objet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Mark {
    /// Largeur (mm).
    pub width: f32,
    /// Profondeur (µm).
    pub depth: f32,
    /// La matière sous la peinture est à nu.
    pub through: bool,
}

/// Trace d'une pointe de dureté `tool` (MPa) appuyée de `force` N sur un objet peint (`coat` µm)
/// dont la matière a la dureté `under`, ou `None` si rien ne marque.
#[must_use]
pub fn mark(coat: f32, under: Option<f64>, tool: f64, force: f64) -> Option<Mark> {
    if coat <= 0.0 {
        let (width, depth) = groove(force, tool, under?)?;
        return Some(Mark {
            width,
            depth,
            through: true,
        });
    }
    let (width, depth) = groove(force, tool, PAINT_HARDNESS)?;
    if depth < coat {
        return Some(Mark {
            width,
            depth,
            through: false,
        });
    }
    // La pointe traverse la peinture ; la matière la porte alors, et se creuse si elle cède.
    let deeper = under
        .and_then(|h| groove(force, tool, h))
        .map_or(0.0, |g| g.1);
    Some(Mark {
        width,
        depth: coat + deeper,
        through: true,
    })
}

/// Pose une rayure de `from` à `to` (repère de l'objet).
pub fn scratch(wear: &mut Wear, from: Vec3, to: Vec3, mark: Mark) {
    wear.add_scratch(Scratch {
        from: from.to_array(),
        to: to.to_array(),
        width: mark.width,
        depth: mark.depth,
        born: wear.dose,
    });
}

/// Surface d'une case (m²), pour un objet à l'échelle `scale`.
#[must_use]
pub fn cell_area(wear: &Wear, cell: usize, scale: Vec3) -> f32 {
    let axis = cell / (2 * se_ecs::WEAR_FACE);
    let [u, v] = Wear::across(axis);
    let side = |k: usize| wear.size[k] * scale[k].abs();
    (side(u) * side(v) / se_ecs::WEAR_FACE as f32).max(1e-6)
}

/// Peinture partie, ou corrosion raclée, par un frottement de `work` joules sur une case : part
/// de la case en plus. `None` si la matière du dessus ne craint rien de `tool`.
#[must_use]
pub fn scuff(coat: f32, under: Option<f64>, tool: f64, work: f64, area: f32) -> Option<f32> {
    let (soft, layer) = if coat > 0.0 {
        (PAINT_HARDNESS, coat)
    } else {
        // Sur du métal nu, le frottement ne fait qu'enlever la peau corrodée : 20 µm.
        (under?, 20.0)
    };
    if tool < crate::laws::HARDER * soft {
        return None;
    }
    let volume = rubbed_off(work, soft);
    Some((volume / (f64::from(layer) * 1e-6 * f64::from(area))) as f32)
}

/// Met à nu la part `share` d'une case.
pub fn scrape(wear: &mut Wear, cell: usize, share: f32) {
    let cell = cell.min(WEAR_CELLS - 1);
    let share = share.clamp(0.0, 1.0);
    let dose = wear.dose;
    let map = &mut wear.map;
    if wear.coat <= 0.0 {
        // Métal brillant sur cette part : la dose moyenne de la case recule d'autant.
        map.born[cell] += (dose - map.born[cell]) * share;
    } else {
        let old = map.bare[cell];
        let new = old + (1.0 - old) * share;
        if new > old {
            map.born[cell] = (map.born[cell] * old + dose * (new - old)) / new;
            map.bare[cell] = new;
        }
    }
    map.dust[cell] *= 1.0 - share;
    map.mud[cell] *= 1.0 - share;
}

/// Part du lustre complet donnée par un passage de main ou de pied (choix : un millier de
/// passages en donnent les deux tiers).
pub const POLISH: f32 = 0.001;

/// `passes` mains ou pieds sur une case : elle se lustre et perd sa poussière.
pub fn polish(wear: &mut Wear, cell: usize, passes: f32) {
    let cell = cell.min(WEAR_CELLS - 1);
    let left = (-POLISH * passes.max(0.0)).exp();
    let shine = &mut wear.map.shine[cell];
    *shine = 1.0 - (1.0 - *shine) * left;
    wear.map.dust[cell] *= (-0.05 * passes.max(0.0)).exp();
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::Tarnish;

    #[test]
    fn a_harder_push_goes_through_the_paint() {
        let under = Some(1080.0);
        let light = mark(105.0, under, Tool::Key.hardness(), 10.0).unwrap();
        assert!(
            !light.through && (0.35..0.5).contains(&light.width),
            "{light:?}"
        );
        assert!((50.0..105.0).contains(&light.depth), "{light:?}");
        let hard = mark(105.0, under, Tool::Key.hardness(), 40.0).unwrap();
        assert!(hard.through && hard.depth > 105.0, "{hard:?}");
        // Une vitre n'est pas peinte et reste intacte.
        assert_eq!(mark(0.0, Some(6100.0), Tool::Key.hardness(), 40.0), None);
        assert!(mark(0.0, Some(6100.0), Tool::Stone.hardness(), 40.0).is_some());
    }

    #[test]
    fn rust_starts_the_day_the_paint_leaves() {
        let mut wear = Wear {
            tarnish: Tarnish::Rust,
            coat: 105.0,
            dose: 5000.0,
            ..Wear::default()
        };
        scrape(&mut wear, 20, 0.5);
        assert_eq!(crate::state::cell(&wear, 20).tarnish, 0.0);
        wear.dose += 500.0;
        let c = crate::state::cell(&wear, 20);
        assert!((c.bare - 0.5).abs() < 1e-6 && c.tarnish > 0.9);
        assert_eq!(crate::state::cell(&wear, 21).bare, 0.0);
    }

    #[test]
    fn a_thousand_hands_make_it_shine() {
        let mut wear = Wear::default();
        wear.map.dust[5] = 3.0;
        for _ in 0..1000 {
            polish(&mut wear, 5, 1.0);
        }
        assert!((wear.map.shine[5] - 0.632).abs() < 0.01 && wear.map.dust[5] < 1e-6);
    }
}
