//! Modèles 3D gardés d'une image à l'autre (phase 146).
//!
//! Une scène de 100 000 objets immobiles était relue, triée et recopiée à chaque image. Ici, la
//! liste de l'image précédente resert : seuls les objets déplacés (ou encore entre deux ticks) sont
//! recalculés. Tout autre changement (modèle, matériau, apparition, disparition, ordre) refait la
//! liste. Le résultat est toujours identique à une collecte complète.

use std::collections::HashMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::{Changed, Or, Query, With};
use bevy_ecs::system::SystemState;
use bevy_ecs::world::{World, WorldId};
use glam::DVec3;
use se_core::{PreviousTransform3d, SceneOrder, interpolated_transform3d};
use se_ecs::{Animator, EntityId, Material3d, Model3d, Transform3d};
use se_render::ModelInstance;

type Moved = Or<(Changed<Transform3d>, Changed<PreviousTransform3d>)>;
type Remade = Or<(
    Changed<Model3d>,
    Changed<Material3d>,
    Changed<Animator>,
    Changed<SceneOrder>,
    Changed<EntityId>,
)>;
type Count<'w, 's, T> = Query<'w, 's, (), (With<Model3d>, With<T>)>;

type Watch = SystemState<(
    Query<'static, 'static, Entity, (With<Model3d>, Moved)>,
    Query<'static, 'static, (), (With<Model3d>, Remade)>,
    Query<'static, 'static, (), With<Model3d>>,
    Count<'static, 'static, Transform3d>,
    Count<'static, 'static, PreviousTransform3d>,
    Count<'static, 'static, Material3d>,
    Count<'static, 'static, Animator>,
    Count<'static, 'static, SceneOrder>,
    Count<'static, 'static, EntityId>,
)>;

/// Liste des `Model3d` de l'image précédente.
#[derive(Default)]
pub(crate) struct ModelCache {
    watch: Option<(WorldId, Watch)>,
    counts: [usize; 7],
    /// La liste peut resservir.
    ready: bool,
    /// La liste est prêtée à la scène en cours et peut être rendue.
    lent: bool,
    instances: Vec<ModelInstance>,
    entities: Vec<Entity>,
    /// Nombre de modèles de la liste (la scène ajoute d'autres instances après eux).
    len: usize,
    /// Place de chaque entité, construite au premier déplacement.
    places: HashMap<Entity, u32>,
    /// Objets entre deux positions : leur place dépend de l'instant affiché.
    moving: Vec<Entity>,
    hidden: Option<Entity>,
    /// Point du monde d'où les places sont mesurées (`SceneModels::origin`).
    origin: DVec3,
    revision: u64,
    /// Places recalculées à la dernière révision ; `None` : toute la liste a changé.
    moved: Option<Vec<u32>>,
}

impl ModelCache {
    /// Change chaque fois qu'un modèle change ou bouge.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Places des modèles déplacés depuis `known`, si rien d'autre n'a changé.
    pub(crate) fn moved_since(&self, known: Option<u64>) -> Option<&[u32]> {
        (known? + 1 == self.revision)
            .then_some(self.moved.as_deref())
            .flatten()
    }

    /// La liste sera refaite à la prochaine image.
    pub(crate) fn forget(&mut self) {
        self.ready = false;
    }

    /// Objets entre deux positions dans la liste prêtée.
    pub(crate) fn moving(&self) -> &[Entity] {
        &self.moving
    }

    /// Nombre de modèles de la dernière liste.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Place de `entity` dans la liste de l'image en cours.
    pub(crate) fn place(&mut self, entity: Entity, list: &[Entity]) -> Option<usize> {
        if self.places.is_empty() {
            self.places = (0_u32..)
                .zip(list.iter().take(self.len))
                .map(|(i, e)| (*e, i))
                .collect();
        }
        self.places.get(&entity).map(|i| *i as usize)
    }

    /// Prête la liste à jour pour l'instant `alpha`, ou `None` s'il faut la refaire
    /// ([`Self::remember`]). À appeler une fois par image.
    pub(crate) fn lend(
        &mut self,
        world: &mut World,
        alpha: f32,
        (hidden, origin): (Option<Entity>, DVec3),
    ) -> Option<(Vec<ModelInstance>, Vec<Entity>)> {
        let watch = match &mut self.watch {
            Some((id, watch)) if *id == world.id() => watch,
            slot => {
                self.ready = false;
                &mut slot.insert((world.id(), SystemState::new(world))).1
            }
        };
        let usable =
            std::mem::take(&mut self.ready) && self.hidden == hidden && self.origin == origin;
        (self.hidden, self.origin) = (hidden, origin);
        let mut touched = std::mem::take(&mut self.moving);
        let Ok((moved, remade, models, a, b, c, d, e, f)) = watch.get(world) else {
            return self.refuse();
        };
        let counts = [
            models.iter().len(),
            a.iter().len(),
            b.iter().len(),
            c.iter().len(),
            d.iter().len(),
            e.iter().len(),
            f.iter().len(),
        ];
        let same = counts == self.counts && remade.is_empty();
        self.counts = counts;
        if !usable || !same {
            return self.refuse();
        }
        // Au-delà, tout refaire coûte moins cher.
        let limit = self.len / 4 + 16;
        touched.extend(moved.iter().take(limit + 1));
        if touched.len() > limit {
            return self.refuse();
        }
        touched.sort_unstable();
        touched.dedup();
        if !touched.is_empty() {
            self.revision += 1;
            self.moved = Some(Vec::with_capacity(touched.len()));
            if self.places.is_empty() {
                self.places = (0_u32..)
                    .zip(&self.entities)
                    .map(|(i, e)| (*e, i))
                    .collect();
            }
        }
        for entity in touched {
            if hidden == Some(entity) {
                continue;
            }
            let place = self.places.get(&entity).copied();
            let slot = place.and_then(|i| self.instances.get_mut(i as usize));
            let (Some(slot), Ok(entity_ref)) = (slot, world.get_entity(entity)) else {
                return self.refuse();
            };
            if let Some(moved) = &mut self.moved {
                moved.extend(place);
            }
            slot.transform = interpolated_transform3d(&entity_ref, alpha)
                .unwrap_or_default()
                .seen_from(origin)
                .matrix();
            if is_moving(
                entity_ref.get::<Transform3d>(),
                entity_ref.get::<PreviousTransform3d>(),
            ) {
                self.moving.push(entity);
            }
        }
        self.lent = true;
        Some((
            std::mem::take(&mut self.instances),
            std::mem::take(&mut self.entities),
        ))
    }

    fn refuse<T>(&mut self) -> Option<T> {
        self.revision += 1;
        self.moved = None;
        self.lent = false;
        self.places.clear();
        self.moving.clear();
        None
    }

    /// Mémoire de la liste précédente, vidée, pour en refaire une.
    pub(crate) fn buffers(&mut self) -> (Vec<ModelInstance>, Vec<Entity>) {
        self.instances.clear();
        self.entities.clear();
        (
            std::mem::take(&mut self.instances),
            std::mem::take(&mut self.entities),
        )
    }

    /// Une liste de `len` modèles vient d'être refaite. `reusable` : rien n'y dépend de l'instant
    /// affiché, à part les objets de `moving`.
    pub(crate) fn remember(&mut self, len: usize, moving: Vec<Entity>, reusable: bool) {
        self.len = len;
        self.moving = moving;
        self.lent = reusable;
    }

    /// `true` si la liste de la révision `revision` est attendue.
    pub(crate) fn wants(&self, revision: u64) -> bool {
        !self.ready && self.lent && revision == self.revision
    }

    /// Rend la liste de la révision `revision` après le dessin. Une liste plus ancienne que la
    /// dernière, ou rendue deux fois, ne sert que de mémoire.
    pub(crate) fn give_back(
        &mut self,
        revision: u64,
        instances: Vec<ModelInstance>,
        entities: Vec<Entity>,
    ) {
        if self.ready {
            return;
        }
        self.instances = instances;
        self.entities = entities;
        if revision != self.revision {
            return;
        }
        self.ready = std::mem::take(&mut self.lent)
            && self.instances.len() >= self.len
            && self.entities.len() >= self.len;
        self.instances.truncate(self.len);
        self.entities.truncate(self.len);
    }
}

/// L'objet est entre deux positions.
pub(crate) fn is_moving(
    current: Option<&Transform3d>,
    previous: Option<&PreviousTransform3d>,
) -> bool {
    matches!((current, previous), (Some(c), Some(p)) if p.0 != *c)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use se_ecs::ComponentRegistry;
    use se_render::ModelId;

    use super::*;
    use crate::view3d::{Scene3d, SceneModels, collect_3d};

    fn collect(world: &mut World, models: &mut SceneModels, alpha: f32) -> Scene3d {
        let registry = ComponentRegistry::with_base_components();
        let mut load = |path: &std::path::Path| -> Result<ModelId, std::io::Error> {
            Ok(ModelId(path.to_string_lossy().len() as u32))
        };
        collect_3d(world, &registry, alpha, models, &mut load).unwrap()
    }

    /// Fenêtre du jeu (phase 122) : la liste d'une image plus ancienne, encore montrée pendant
    /// que la suivante est lue, ne resert jamais à la place de la nouvelle.
    #[test]
    fn an_older_list_never_comes_back() {
        let mut world = World::new();
        let mut kept = SceneModels::new("/assets");
        let ids: Vec<Entity> = (0..50)
            .map(|i| {
                let place = Transform3d::from_xyz(i as f32, 0.0, 0.0);
                world.spawn((Model3d::new("a.glb"), place)).id()
            })
            .collect();
        let old = collect(&mut world, &mut kept, 1.0);
        world.get_mut::<Transform3d>(ids[3]).unwrap().translation.y = 2.0;
        let new = collect(&mut world, &mut kept, 1.0);
        let wanted = new.instances.clone();
        kept.recycle(old);
        kept.recycle(new);
        let revision = kept.model_revision();
        let again = collect(&mut world, &mut kept, 1.0);
        assert_eq!(kept.model_revision(), revision, "la liste resert");
        assert_eq!(again.instances, wanted);
        // Rendues dans l'autre ordre.
        world.get_mut::<Transform3d>(ids[4]).unwrap().translation.y = 3.0;
        let new = collect(&mut world, &mut kept, 1.0);
        let wanted = new.instances.clone();
        kept.recycle(new);
        kept.recycle(again);
        assert_eq!(collect(&mut world, &mut kept, 1.0).instances, wanted);
    }

    /// Toute suite de changements donne la même liste qu'une collecte neuve.
    #[test]
    fn a_kept_list_is_always_the_fresh_one() {
        let mut world = World::new();
        let mut kept = SceneModels::new("/assets");
        let mut entities: Vec<Entity> = (0..200)
            .map(|i| {
                world
                    .spawn((
                        Model3d::new("a.glb"),
                        Transform3d::from_xyz(i as f32, 0.0, 0.0),
                    ))
                    .id()
            })
            .collect();
        let (mut reused, mut patched) = (0, 0);
        let mut shown = Vec::new();
        for step in 0..60_usize {
            let e = entities[step * 7 % entities.len()];
            match step % 12 {
                1 => world.get_mut::<Transform3d>(e).unwrap().translation.y += 1.0,
                2 | 9 => se_core::snapshot_previous_transforms(&mut world),
                4 => world.get_mut::<Model3d>(e).unwrap().tint = [1.0, 0.0, 0.0, 1.0],
                5 => {
                    world.despawn(e);
                    entities.retain(|x| *x != e);
                }
                6 => entities.push(world.spawn(Model3d::new("bb.glb")).id()),
                7 => {
                    world.entity_mut(e).insert(Material3d::default());
                }
                8 => {
                    world.entity_mut(e).insert(SceneOrder(step as u64));
                }
                10 => kept.hidden = Some(e),
                11 => kept.hidden = None,
                _ => {}
            }
            let alpha = (step % 5) as f32 / 4.0;
            let before = kept.model_revision();
            let scene = collect(&mut world, &mut kept, alpha);
            // La liste de l'image d'avant, corrigée aux seules places annoncées, est la nouvelle.
            if let Some(moved) = kept.moved_since(Some(before)) {
                for i in moved {
                    shown[*i as usize] = scene.instances[*i as usize].transform;
                }
                patched += 1;
            } else if kept.model_revision() != before {
                shown = scene.instances.iter().map(|i| i.transform).collect();
            }
            let transforms: Vec<_> = scene.instances.iter().map(|i| i.transform).collect();
            assert_eq!(shown, transforms, "étape {step}");
            reused += usize::from(kept.model_revision() == before);
            let mut fresh = SceneModels::new("/assets");
            fresh.hidden = kept.hidden;
            let expected = collect(&mut world, &mut fresh, alpha);
            assert_eq!(scene.entities, expected.entities, "étape {step}");
            assert_eq!(scene.instances, expected.instances, "étape {step}");
            for e in &entities {
                assert!(
                    scene.moving.contains(*e) || !expected.moving.contains(*e),
                    "étape {step} : {e} bouge"
                );
            }
            kept.recycle(scene);
        }
        assert!(patched > 3, "un déplacement ne refait pas tout ({patched})");
        assert!(reused > 10, "la liste doit resservir ({reused})");
    }
}
