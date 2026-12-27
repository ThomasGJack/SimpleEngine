//! Nettoyer, remettre en état et salir.

use glam::Vec3;
use se_ecs::{WEAR_CELLS, WEAR_FACE, WEAR_SIDE, Wear};
use serde::{Deserialize, Serialize};

use crate::age::{face_normal, faint};
use crate::laws::{BRUSH_PAINT, DUST_RAIN, MUD_RAIN, rain_on};
use crate::state;

/// Façon de nettoyer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Jet d'eau.
    #[default]
    Jet,
    /// Averse de 10 mm.
    Rain,
    /// Chiffon.
    Cloth,
    /// Papier de verre : enlève la rouille, les rayures et la peinture.
    Sand,
    /// Ponçage léger puis peinture neuve.
    Paint,
}

impl Method {
    /// Toutes les façons.
    pub const ALL: [Self; 5] = [Self::Jet, Self::Rain, Self::Cloth, Self::Sand, Self::Paint];

    /// Nom dans les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Jet => "jet",
            Self::Rain => "rain",
            Self::Cloth => "cloth",
            Self::Sand => "sand",
            Self::Paint => "paint",
        }
    }
}

/// Part de la poussière et de la boue qui reste après un lavage au jet d'une minute. Laver un
/// véhicule au jet enlève 77 à 88 % de sa boue (armée américaine, ERDC/CERL TN-08-1).
pub const JET_LEAVES: [f32; 2] = [0.03, 0.17];

/// Lave une case : `strength` 1 vaut un lavage au jet d'une minute.
pub fn hose(wear: &mut Wear, cell: usize, strength: f32) {
    let cell = cell.min(WEAR_CELLS - 1);
    let strength = strength.max(0.0);
    wear.map.dust[cell] = faint(wear.map.dust[cell] * JET_LEAVES[0].powf(strength));
    wear.map.mud[cell] = faint(wear.map.mud[cell] * JET_LEAVES[1].powf(strength));
}

/// Verse `mm` de pluie sur un objet tourné de `rotation`.
pub fn rain(wear: &mut Wear, rotation: glam::Quat, mm: f32) {
    for f in 0..6 {
        let got = rain_on((rotation * face_normal(f)).y) * mm.max(0.0);
        let (dust, mud) = ((-got / DUST_RAIN).exp(), (-got / MUD_RAIN).exp());
        for i in f * WEAR_FACE..(f + 1) * WEAR_FACE {
            wear.map.dust[i] = faint(wear.map.dust[i] * dust);
            wear.map.mud[i] = faint(wear.map.mud[i] * mud);
        }
    }
}

/// Nettoie tout l'objet.
pub fn clean(wear: &mut Wear, rotation: glam::Quat, method: Method) {
    match method {
        Method::Jet => (0..WEAR_CELLS).for_each(|i| hose(wear, i, 1.0)),
        Method::Rain => rain(wear, rotation, 10.0),
        Method::Cloth => {
            for i in 0..WEAR_CELLS {
                wear.map.dust[i] = faint(wear.map.dust[i] * 0.05);
                wear.map.mud[i] = faint(wear.map.mud[i] * 0.8);
            }
        }
        Method::Sand | Method::Paint => {
            let coated = wear.coat > 0.0;
            wear.map.dust.fill(0.0);
            wear.map.mud.fill(0.0);
            wear.map.shine.fill(0.0);
            wear.map.born.fill(wear.dose);
            wear.scratches.clear();
            if method == Method::Sand {
                wear.map.bare.fill(if coated { 1.0 } else { 0.0 });
            } else {
                wear.map.bare.fill(0.0);
                wear.chalk = 0.0;
                wear.coat = if coated { wear.coat } else { BRUSH_PAINT };
            }
        }
    }
    // Poncer ne rend pas le métal parti : la résistance ne remonte pas.
    let before = wear.strength;
    state::refresh_strength(wear);
    wear.strength = wear.strength.min(before);
}

/// Ce qui salit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dirt {
    /// Boue, surtout en bas et dessous.
    #[default]
    Mud,
    /// Poussière, surtout dessus.
    Dust,
}

/// Salit l'objet de `amount` g/m² en moyenne là où ça se dépose.
pub fn dirty(wear: &mut Wear, rotation: glam::Quat, dirt: Dirt, amount: f32) {
    let amount = amount.max(0.0);
    for i in 0..WEAR_CELLS {
        let (_, normal) = wear.cell_center(i);
        let up = (rotation * Vec3::from(normal)).y;
        match dirt {
            Dirt::Dust => {
                wear.map.dust[i] = (wear.map.dust[i] + amount * crate::laws::dust_on(up))
                    .min(crate::age::MOST_DUST);
            }
            Dirt::Mud => {
                // Projeté d'en bas : le dessous, puis le bas des côtés.
                let row = (i % WEAR_FACE) / WEAR_SIDE;
                let share = if up < -0.5 {
                    1.5
                } else if up > 0.5 {
                    0.1
                } else {
                    [2.0, 1.0, 0.35, 0.1][row]
                };
                wear.map.mud[i] = (wear.map.mud[i] + amount * share).min(MOST_MUD);
            }
        }
    }
}

/// Au-delà, la boue tombe par plaques (g/m²) : 20 kg sur le bas d'une voiture.
pub const MOST_MUD: f32 = 3000.0;

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;
    use se_ecs::Tarnish;

    #[test]
    fn each_method_removes_what_it_should() {
        let dirty_plate = || {
            let mut w = Wear {
                tarnish: Tarnish::Rust,
                wall: 1.0,
                dose: 4000.0,
                ..Wear::default()
            };
            dirty(&mut w, Quat::IDENTITY, Dirt::Mud, 400.0);
            dirty(&mut w, Quat::IDENTITY, Dirt::Dust, 10.0);
            state::refresh_strength(&mut w);
            w
        };
        let before = state::summary(&dirty_plate());
        let after = |m| {
            let mut w = dirty_plate();
            clean(&mut w, Quat::IDENTITY, m);
            state::summary(&w)
        };
        let jet = after(Method::Jet);
        assert!((jet.mud / before.mud - 0.17).abs() < 0.01 && jet.dust < 0.05 * before.dust);
        assert_eq!(jet.tarnished, before.tarnished);
        let cloth = after(Method::Cloth);
        assert!(cloth.dust < 0.06 * before.dust && cloth.mud > 0.7 * before.mud);
        let rain = after(Method::Rain);
        assert!(rain.dust < before.dust && rain.mud < before.mud && rain.mud > 0.0);
        let sand = after(Method::Sand);
        assert_eq!((sand.tarnished, sand.mud), (0.0, 0.0));
        assert_eq!(sand.strength, before.strength);
        assert_eq!(after(Method::Paint).bare, 0.0);
    }
}
