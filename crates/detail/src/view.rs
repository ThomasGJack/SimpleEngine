//! Vue en couleurs : où le calcul est fin, où il est allégé.

use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{DVec3, Vec3};
use serde::Serialize;

use crate::plan::Detail;

/// `true` : le rendu dessine la boîte de chaque zone, dans la couleur de son niveau.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DetailView(pub bool);

impl DetailView {
    /// Vue demandée dans ce monde ?
    #[must_use]
    pub fn is_on(world: &World) -> bool {
        world.get_resource::<Self>().is_some_and(|v| v.0)
    }

    /// Montre les zones, ou les cache.
    pub fn toggle(world: &mut World) {
        let on = Self::is_on(world);
        world.insert_resource(Self(!on));
    }
}

/// Une zone à montrer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mark {
    /// Système.
    pub system: &'static str,
    /// Niveau calculé, 0 pour le plus grossier.
    pub level: u8,
    /// Niveau le plus fin de ce système.
    pub finest: u8,
    /// Erreur restante, en pixels ou en part du seuil physique. Au-dessus de 1 : allégée faute de
    /// temps.
    pub error: f32,
    /// Coût prévu (ms).
    pub ms: f32,
    /// Milieu de sa boîte dans le monde (m).
    pub middle: DVec3,
    /// Demi-taille de sa boîte (m).
    pub half: Vec3,
}

impl Mark {
    /// Couleur (rouge, vert, bleu, de 0 à 1) : bleu au plus grossier, vert au plus fin, rouge
    /// quand le temps manque.
    #[must_use]
    pub fn color(&self) -> [f32; 3] {
        if self.error > 1.001 {
            return [1.0, 0.05, 0.03];
        }
        let fine = f32::from(self.level) / f32::from(self.finest.max(1));
        [0.03, 0.15 + 0.7 * fine, 1.0 - 0.9 * fine]
    }
}

impl Detail {
    /// Zones dont le système donne la place ([`crate::Zones::place`]).
    #[must_use]
    pub fn marks(&self) -> Vec<Mark> {
        let mut out = Vec::new();
        for (i, s) in self.systems.iter().enumerate() {
            let law = &s.spec.law;
            for zone in s.zones.ids() {
                let Some((middle, half)) = s.zones.placed(zone) else {
                    continue;
                };
                let level = s.zones.level(zone).min(law.finest());
                out.push(Mark {
                    system: s.spec.name,
                    level,
                    finest: law.finest(),
                    error: s.zones.error(zone, law),
                    ms: s.zones.work[zone.0 as usize] * law.work(level) * self.unit_of(i),
                    middle,
                    half,
                });
            }
        }
        out
    }
}
