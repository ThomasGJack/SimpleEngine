//! Phase 206 : montre l'usure. Chaque objet usé reçoit une place dans les cartes du moteur de
//! rendu ; elle n'est réécrite que lorsque son composant [`Wear`] change.

use std::collections::HashMap;

use glam::Vec3;
use se_ecs::change_detection::Tick;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Tarnish, Transform3d, Wear};
use se_render::{Renderer3d, WearCell, WearScratch, WearSkin};
use se_vehicle::Vehicle;
use se_wear::laws::{cover, loss, visible_loss};
use se_wear::state::{clear, look, scratch_look};

/// Places d'un objet usé dans les cartes, et lumière que ses feux sales laissent passer. Posé par
/// le client sur l'entité ; ni enregistré, ni envoyé.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct WornLook {
    /// Carte de l'objet.
    pub skin: u32,
    /// Carte de ses vitres : saleté seule. Véhicules seulement, sinon la même.
    pub glass: u32,
    /// Lumière qui passe à l'avant et à l'arrière (0 à 1).
    pub lamps: [f32; 2],
}

/// Place de chaque objet usé.
#[derive(Debug, Default)]
pub struct WearAtlas {
    slots: HashMap<Entity, (WornLook, Tick)>,
    free: Vec<u32>,
    next: u32,
    /// Moteur de rendu qui a reçu ces cartes.
    renderer: Option<u64>,
    /// Les phares sales éclairaient-ils moins ?
    effects: bool,
}

/// Couleurs linéaires de la corrosion de chaque matière.
fn tarnish_color(wear: &Wear) -> [f32; 3] {
    match wear.tarnish {
        Tarnish::Rust => [0.17, 0.058, 0.020],
        Tarnish::Zinc => [0.42, 0.43, 0.44],
        Tarnish::Aluminium => [0.55, 0.55, 0.54],
        Tarnish::Wood => [0.25, 0.24, 0.22],
        Tarnish::Copper => {
            // Brun d'abord ; le vert-de-gris vient après une dizaine de microns.
            let green = cover(loss(Tarnish::Copper, wear.dose) / 12.0);
            let mix = |a: f32, b: f32| a + (b - a) * green;
            [mix(0.10, 0.13), mix(0.045, 0.33), mix(0.025, 0.25)]
        }
        Tarnish::None => [0.3; 3],
    }
}

/// Matière sous la peinture.
fn under_color(tarnish: Tarnish) -> [f32; 3] {
    match tarnish {
        Tarnish::Wood => [0.30, 0.20, 0.11],
        Tarnish::Copper => [0.75, 0.36, 0.20],
        Tarnish::Aluminium => [0.77, 0.78, 0.78],
        _ => [0.45, 0.44, 0.43],
    }
}

const MUD: [f32; 3] = [0.115, 0.075, 0.042];

/// Carte d'un objet : `scale` est la taille d'une unité du modèle (m).
#[must_use]
pub fn skin_of(wear: &Wear, scale: Vec3) -> WearSkin {
    let cells = look(wear).map(|c| WearCell {
        bare: c.bare,
        tarnish: c.tarnish,
        dust: c.dust,
        mud: c.mud,
        shine: c.shine,
    });
    let size = Vec3::from(wear.size);
    let scratches = wear
        .scratches
        .iter()
        .map(|s| {
            let (through, tarnish) = scratch_look(wear, s);
            let (from, to) = (Vec3::from(s.from), Vec3::from(s.to));
            let normal = wear.nearest_normal(((from + to) * 0.5).to_array());
            WearScratch {
                from,
                to,
                axis: (0..3).find(|k| normal[*k] != 0.0).unwrap_or(0) as u8,
                width: s.width * 1e-3,
                through,
                tarnish,
            }
        })
        .collect();
    let scale = scale.abs();
    WearSkin {
        low: Vec3::from(wear.center) - size * 0.5,
        size,
        scale: (scale.x * scale.y * scale.z).cbrt(),
        painted: wear.coat > 0.0,
        chalk: (wear.chalk * 0.8).min(1.0),
        tarnish: tarnish_color(wear),
        under: under_color(wear.tarnish),
        mud: MUD,
        runs: match wear.tarnish {
            Tarnish::Rust => 1.0,
            Tarnish::Copper => 0.6,
            Tarnish::Wood => -1.0,
            _ => 0.0,
        },
        cells,
        scratches,
    }
}

/// Les vitres ne rouillent pas : seules la poussière et la boue s'y voient.
fn glass_of(skin: &WearSkin) -> WearSkin {
    WearSkin {
        painted: false,
        runs: 0.0,
        cells: skin.cells.map(|c| WearCell {
            dust: c.dust,
            mud: c.mud,
            ..WearCell::default()
        }),
        scratches: Vec::new(),
        ..skin.clone()
    }
}

/// Rien ne se verrait.
fn invisible(wear: &Wear) -> bool {
    wear.scratches.is_empty()
        && wear.chalk < 0.05
        && (wear.tarnish == Tarnish::None
            || loss(wear.tarnish, wear.dose) < 0.01 * visible_loss(wear.tarnish))
        && wear.map.dust.iter().all(|v| *v < 0.15)
        && wear.map.mud.iter().all(|v| *v < 2.5)
        && wear.map.shine.iter().all(|v| *v < 0.01)
        && wear.map.bare.iter().all(|v| *v < 0.004)
}

impl WearAtlas {
    fn slot(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            self.next += 1;
            self.next - 1
        })
    }

    /// Met à jour les cartes des objets dont l'usure a changé. À appeler avant de relever la
    /// scène.
    pub fn update(&mut self, world: &mut World, three: &mut Renderer3d) {
        let fresh = self.renderer != Some(three.wear_id());
        self.renderer = Some(three.wear_id());
        let effects = se_wear::object::settings(world).effects;
        let fresh = fresh || self.effects != effects;
        self.effects = effects;
        let mut q = world.query::<(
            Entity,
            se_ecs::change_detection::Ref<Wear>,
            Option<&Transform3d>,
        )>();
        let mut seen = 0;
        let mut changed = Vec::new();
        for (entity, wear, t) in q.iter(world) {
            let known = self.slots.get(&entity).copied();
            seen += usize::from(known.is_some());
            let at = se_ecs::change_detection::DetectChanges::last_changed(&wear);
            if known.is_some_and(|(_, tick)| tick == at) && !fresh {
                continue;
            }
            if known.is_none() && invisible(&wear) {
                continue;
            }
            let scale = t.map_or(Vec3::ONE, |t| t.scale);
            let skin = skin_of(&wear, scale);
            let lamps = if effects {
                [clear(&wear, 4), clear(&wear, 5)]
            } else {
                [1.0; 2]
            };
            changed.push((entity, known.map(|k| k.0), skin, lamps, at));
        }
        for (entity, known, skin, lamps, at) in changed {
            let car = world.get::<Vehicle>(entity).is_some();
            let mut shown = known.unwrap_or_else(|| {
                let own = self.slot();
                WornLook {
                    skin: own,
                    glass: if car { self.slot() } else { own },
                    lamps,
                }
            });
            shown.lamps = lamps;
            if shown.glass != shown.skin {
                three.set_wear(shown.glass, &glass_of(&skin));
            }
            three.set_wear(shown.skin, &skin);
            self.slots.insert(entity, (shown, at));
            if world.get::<WornLook>(entity) != Some(&shown)
                && let Ok(mut e) = world.get_entity_mut(entity)
            {
                e.insert(shown);
            }
        }
        // Objets supprimés, ou dont l'usure a été retirée : leurs places resservent.
        if self.slots.len() > seen {
            let gone: Vec<Entity> = self
                .slots
                .keys()
                .filter(|e| world.get::<Wear>(**e).is_none())
                .copied()
                .collect();
            for entity in gone {
                if let Some((look, _)) = self.slots.remove(&entity) {
                    self.free.push(look.skin);
                    if look.glass != look.skin {
                        self.free.push(look.glass);
                    }
                }
                if let Ok(mut e) = world.get_entity_mut(entity) {
                    e.remove::<WornLook>();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dirt_reaches_the_windows() {
        let mut wear = Wear {
            tarnish: Tarnish::Rust,
            coat: 105.0,
            chalk: 2.0,
            dose: 1e4,
            ..Wear::default()
        };
        assert!(!invisible(&wear));
        wear.map.mud.fill(500.0);
        let skin = skin_of(&wear, Vec3::ONE);
        let glass = glass_of(&skin);
        assert!(skin.cells.iter().any(|c| c.bare > 0.3 && c.tarnish > 0.9));
        assert!(glass.cells.iter().all(|c| c.bare == 0.0 && c.mud > 0.8));
        assert!(clear(&wear, 4) < 0.2);
        assert!(invisible(&Wear::default()));
    }
}
