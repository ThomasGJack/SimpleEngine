//! Ce que le vent fait entendre à un endroit : souffle, sifflement des câbles et des arêtes,
//! feuillage.
//!
//! Le bruit d'un obstacle fixe dans le vent a une puissance en `U⁶` (dipôle, Curle 1955), donc
//! une pression en `U³`. Un câble siffle à la fréquence de Strouhal, `0,2 U / d`. Le bruit des
//! feuilles croît moins vite, environ en `U^1,5` (Fégeant 1999).

use bevy_ecs::world::World;
use glam::Vec3;
use se_ecs::{GrassField, Model3d, ScatterField, Transform3d};

use crate::field::WindField;

/// Vent (m/s) pour lequel le souffle atteint son plein volume : tempête.
const LOUD: f32 = 28.0;
/// Le feuillage est à plein volume avant : grand frais.
const RUSTLE: f32 = 16.0;
/// Diamètre du câble type (m) : 4 mm, un fil électrique ou un hauban.
const WIRE: f32 = 0.004;
/// Distance (m) au-delà de laquelle un arbre isolé ne s'entend plus.
const TREE_RANGE: f32 = 40.0;

/// Son du vent à un endroit ; volumes de 0 à 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WindSound {
    /// Souffle grave.
    pub roar: f32,
    /// Coupure du souffle (Hz) : étouffé à l'abri.
    pub cutoff: f32,
    /// Sifflement, s'il y a des constructions autour.
    pub whistle: f32,
    /// Hauteur du sifflement (Hz).
    pub whistle_hz: f32,
    /// Bruissement du feuillage.
    pub leaves: f32,
}

/// Part de feuillage autour de `p` : 0 aucun, 1 dans un bois ou une prairie.
#[must_use]
pub fn leaves_near(world: &mut World, p: Vec3) -> f32 {
    let inside = |at: Vec3, [x, z]: [f32; 2]| {
        let out = glam::Vec2::new(
            ((p.x - at.x).abs() - x / 2.0).max(0.0),
            ((p.z - at.z).abs() - z / 2.0).max(0.0),
        );
        (1.0 - out.length() / TREE_RANGE).max(0.0)
    };
    let tree = |model: &str| {
        let name = model.to_lowercase();
        [
            "sapin", "arbre", "feuillu", "tree", "buisson", "bush", "pine", "oak",
        ]
        .iter()
        .any(|word| name.contains(word))
    };
    let mut sum = 0.0f32;
    let mut grass = world.query::<(&GrassField, &Transform3d)>();
    for (field, t) in grass.iter(world) {
        // L'herbe bruit bien moins que les feuilles.
        sum += 0.35 * inside(t.translation, field.area);
    }
    let mut woods = world.query::<(&ScatterField, &Transform3d)>();
    for (field, t) in woods.iter(world).filter(|(f, _)| tree(&f.model)) {
        let density = field.count as f32 / (field.area[0] * field.area[1]).max(1.0);
        // Un arbre pour 25 m² : un bois.
        sum += (density * 25.0).min(1.0) * inside(t.translation, field.area);
    }
    let mut single = world.query::<(&Model3d, &Transform3d)>();
    for (_, t) in single.iter(world).filter(|(m, _)| tree(&m.model)) {
        sum += 0.25 * inside(t.translation, [0.0; 2]);
    }
    sum.min(1.0)
}

impl WindField {
    /// Son du vent pour une oreille en `p`, avec `leaves` de feuillage autour
    /// ([`leaves_near`]).
    #[must_use]
    pub fn sound(&self, p: Vec3, leaves: f32) -> WindSound {
        let here = self.at(p).length();
        // À l'abri on entend encore le vent du dehors, assourdi.
        let around = self.open_at(p).length();
        let cubed = |speed: f32| (speed / LOUD).powi(3);
        let level = |x: f32| {
            if x.is_finite() {
                x.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let shelter = 1.0 - (here / around.max(0.1)).min(1.0);
        // Un sifflement n'apparaît que si le sillage du câble est assez rapide.
        let whistling = ((here - 7.0) / 5.0).clamp(0.0, 1.0);
        let built = if self.map_size().is_some() { 1.0 } else { 0.0 };
        WindSound {
            roar: level(cubed(here) + 0.12 * cubed(around)),
            cutoff: (90.0 * here + 250.0).min(6000.0) * (1.0 - 0.6 * shelter),
            whistle: level(0.35 * cubed(here) * whistling * built),
            whistle_hz: 0.2 * here / WIRE,
            leaves: level(leaves * (0.5 * (here + around) / RUSTLE).powf(1.5)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::Ambient;
    use std::sync::Arc;

    fn field(speed: f32) -> WindField {
        let ambient = Ambient {
            wind: glam::Vec2::new(speed, 0.0),
            gusts: 0.0,
            roughness: 0.03,
            drift: [0.0; 2],
        };
        WindField::new(ambient, 0.0, None, None, Arc::default(), Arc::default())
    }

    #[test]
    fn doubling_the_wind_adds_18_decibels() {
        let p = Vec3::new(0.0, 2.0, 0.0);
        let [soft, loud] = [8.0, 16.0].map(|s| field(s).sound(p, 0.0).roar);
        let gain = 20.0 * (loud / soft).log10();
        assert!((gain - 18.06).abs() < 0.1, "{gain} dB");
        assert_eq!(field(0.0).sound(p, 1.0).roar, 0.0);
    }

    #[test]
    fn leaves_are_heard_near_trees_only() {
        let mut world = World::new();
        world.spawn((
            ScatterField::new("@sapin", 4000, 200.0),
            Transform3d::IDENTITY,
        ));
        let wood = leaves_near(&mut world, Vec3::ZERO);
        assert!(wood > 0.9, "{wood}");
        assert_eq!(leaves_near(&mut world, Vec3::X * 300.0), 0.0);
        let p = Vec3::new(0.0, 2.0, 0.0);
        assert!(field(10.0).sound(p, wood).leaves > 0.1);
        assert_eq!(field(10.0).sound(p, 0.0).leaves, 0.0);
    }
}
