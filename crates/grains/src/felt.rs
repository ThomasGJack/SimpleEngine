//! Phase 188 : ce que le sol rend à ceux qui le foulent, relevé à chaque pas de la partie.

use glam::Vec2;
use se_command::EntityId;
use se_ecs::SoilKind;
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use serde::Serialize;
use serde_json::{Value, json};

/// Pas sans nouvelle au bout desquels une mesure est oubliée.
const FORGET: u64 = 2;

/// Ce qui touche le sol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FeltBy {
    /// Pieds d'un personnage.
    Feet,
    /// Objet posé ou tombé.
    Body,
    /// Roues ou chenilles d'un véhicule.
    Wheels,
}

/// Mesure d'une entité sur un sol meuble.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Felt {
    /// Qui.
    pub entity: Entity,
    /// Par quoi elle touche.
    pub by: FeltBy,
    /// Matière.
    pub soil: SoilKind,
    /// Force du sol vers le haut (N), en moyenne sur un pas.
    pub force: f32,
    /// Force la plus forte du pas (N) : celle du pied qui se pose.
    pub peak: f32,
    /// Force qui la retient (N).
    pub drag: f32,
    /// Enfoncement (m).
    pub sink: f32,
    /// Part de l'allure habituelle qu'un marcheur garde.
    pub pace: f32,
    /// Vitesse au sol (m/s).
    pub speed: f32,
}

impl Felt {
    /// Mesure de `entity` dans `soil`, sans rien de freiné.
    #[must_use]
    pub fn new(entity: Entity, by: FeltBy, soil: SoilKind, force: f32, sink: f32) -> Self {
        Self {
            entity,
            by,
            soil,
            force,
            peak: force,
            drag: 0.0,
            sink,
            pace: 1.0,
            speed: 0.0,
        }
    }
}

/// Forces du sol pendant la partie, tenues par le serveur (ou la partie locale).
#[derive(Resource, Debug, Clone, Default)]
pub struct GroundFelt {
    /// Avec le pas où chacune a été relevée.
    known: Vec<(u64, Felt)>,
    tick: u64,
}

impl GroundFelt {
    /// Un pas commence : ce qui n'a plus touché le sol s'oublie.
    pub(crate) fn turn(&mut self) {
        self.tick += 1;
        let now = self.tick;
        self.known.retain(|(tick, _)| tick + FORGET > now);
    }

    /// Retient la mesure `felt`, à la place de la précédente de la même entité.
    pub fn note(&mut self, felt: Felt) {
        let now = (self.tick, felt);
        match self.known.iter_mut().find(|k| k.1.entity == felt.entity) {
            Some(old) => *old = now,
            None => self.known.push(now),
        }
    }

    /// Mesure de `entity`, si elle touche un sol meuble.
    #[must_use]
    pub fn of(&self, entity: Entity) -> Option<&Felt> {
        self.iter().find(|f| f.entity == entity)
    }

    /// Toutes les mesures.
    pub fn iter(&self) -> impl Iterator<Item = &Felt> {
        self.known.iter().map(|k| &k.1)
    }
}

/// Vitesse à plat d'un déplacement.
pub(crate) fn flat_speed(v: glam::Vec3) -> f32 {
    Vec2::new(v.x, v.z).length()
}

/// Mesures lisibles, pour les outils et les scripts ; `only` : une seule entité.
#[must_use]
pub fn describe_felt(world: &World, only: Option<EntityId>) -> Vec<Value> {
    let Some(felt) = world.get_resource::<GroundFelt>() else {
        return Vec::new();
    };
    let mut out: Vec<(EntityId, Value)> = felt
        .iter()
        .filter_map(|f| {
            let id = *world.get::<EntityId>(f.entity)?;
            if only.is_some_and(|o| o != id) {
                return None;
            }
            let round = |v: f32, by: f64| json!((f64::from(v) * by).round() / by);
            let mut line = json!({
                "id": id,
                "by": f.by,
                "soil": f.soil,
                "force": round(f.force, 1.0),
                "sink": round(f.sink, 1000.0),
                "speed": round(f.speed, 100.0),
            });
            match f.by {
                FeltBy::Feet => {
                    line["peak_force"] = round(f.peak, 1.0);
                    line["pace"] = round(f.pace, 100.0);
                }
                FeltBy::Wheels => line["drag"] = round(f.drag, 1.0),
                FeltBy::Body => {}
            }
            Some((id, line))
        })
        .collect();
    out.sort_by_key(|(id, _)| *id);
    out.into_iter().map(|(_, line)| line).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_measure_is_forgotten_once_the_ground_is_left() {
        let mut world = World::new();
        let who = world.spawn(EntityId(7)).id();
        let mut felt = GroundFelt::default();
        felt.turn();
        let step = |force| Felt::new(who, FeltBy::Feet, SoilKind::Snow, force, 0.12);
        felt.note(step(700.0));
        felt.note(step(785.0));
        assert_eq!(felt.iter().count(), 1);
        world.insert_resource(felt.clone());
        let lines = describe_felt(&world, None);
        assert_eq!(lines[0]["force"], json!(785.0));
        assert_eq!(lines[0]["soil"], json!("snow"));
        assert!(describe_felt(&world, Some(EntityId(8))).is_empty());
        felt.turn();
        assert!(felt.of(who).is_some());
        felt.turn();
        assert!(felt.of(who).is_none());
    }
}
