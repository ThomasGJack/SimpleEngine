//! Modèles 3D gardés d'une image à l'autre (phase 146).
//!
//! Une scène de 100 000 objets immobiles était relue, triée et recopiée à chaque image. Ici, la
//! liste de l'image précédente resert : seuls les objets déplacés (ou encore entre deux ticks) sont
//! recalculés. Un objet qui apparaît ou change est relu seul et glissé à sa place ; un objet qui
//! disparaît laisse une place vide ([`HOLE`]). Aux places vides près, le résultat est toujours
//! identique à une collecte complète, refaite quand trop d'objets ont changé.
//!
//! Les modèles animés (`Animator`) changent à chaque image : ils n'entrent pas dans cette liste et
//! sont relus après elle. Une foule en marche ne fait donc pas relire la ville (phase 121).

use std::collections::HashMap;

use glam::DVec3;
use se_core::{PreviousTransform3d, SceneOrder, interpolated_transform3d};
use se_ecs::archetype::ArchetypeId;
use se_ecs::entity::Entity;
use se_ecs::prelude::{Added, Changed, Or, Query, With, Without};
use se_ecs::system::SystemState;
use se_ecs::world::{World, WorldId};
use se_ecs::{Animator, EntityId, Heat, Material3d, Model3d, Transform3d};
use se_render::{InstanceList, ModelInstance};

use crate::wear_view::WornLook;

/// Modèles gardés : ceux qu'aucune animation ne fait changer à chaque image.
type Kept = (With<Model3d>, Without<Animator>);
type Moved = Or<(
    Changed<Transform3d>,
    Changed<PreviousTransform3d>,
    Changed<Heat>,
)>;
type Remade = Or<(
    Changed<Model3d>,
    Changed<Material3d>,
    Changed<SceneOrder>,
    Changed<EntityId>,
    // Phase 206 : une carte d'usure donnée à un objet ; la carte change ensuite sans lui.
    Added<WornLook>,
)>;
type Count<'w, 's, T> = Query<'w, 's, (), (Kept, With<T>)>;

type Watch = SystemState<(
    Query<'static, 'static, Entity, (Kept, Moved)>,
    Query<'static, 'static, Entity, (Kept, Remade)>,
    // Un modèle qui gagne ou perd son animation change de liste.
    Query<'static, 'static, (), (With<Model3d>, Added<Animator>)>,
    (
        Query<'static, 'static, (), Kept>,
        Query<'static, 'static, (), (With<Model3d>, With<Animator>)>,
        Count<'static, 'static, Transform3d>,
        Count<'static, 'static, PreviousTransform3d>,
        Count<'static, 'static, Material3d>,
        Count<'static, 'static, Heat>,
        Count<'static, 'static, SceneOrder>,
        Count<'static, 'static, EntityId>,
        Count<'static, 'static, WornLook>,
    ),
)>;

/// Entité d'une place vide de la liste ([`ModelInstance::ABSENT`]).
pub(crate) const HOLE: Entity = match Entity::from_raw_u32(u32::MAX - 1) {
    Some(hole) => hole,
    None => Entity::PLACEHOLDER,
};
/// Sans place dans la liste.
const NOWHERE: u32 = u32::MAX;

/// Rang d'un modèle dans la liste : ordre de la scène, puis numéro d'entité.
pub(crate) type Rank = (u64, u32);

/// Liste prêtée par [`ModelCache::lend`].
pub(crate) struct Lent {
    pub(crate) instances: InstanceList,
    pub(crate) entities: Vec<Entity>,
    /// Modèles à relire, sans place pour l'instant ([`ModelCache::put`]).
    pub(crate) again: Vec<Entity>,
}

/// Liste des `Model3d` sans animation de l'image précédente.
#[derive(Default)]
pub(crate) struct ModelCache {
    watch: Option<(WorldId, Watch)>,
    counts: [usize; 9],
    /// La liste peut resservir.
    ready: bool,
    /// La liste est prêtée à la scène en cours et peut être rendue.
    lent: bool,
    instances: InstanceList,
    /// Liste d'une image plus ancienne : la copier sur la dernière coûte bien moins qu'une copie
    /// neuve ([`Self::copy_of`]).
    spare: InstanceList,
    /// Des copies sont demandées : `spare` sert.
    copies: bool,
    entities: Vec<Entity>,
    /// Nombre de modèles de la liste (la scène ajoute d'autres instances après eux).
    len: usize,
    /// Place de l'entité de chaque numéro, construite au premier déplacement ; juste seulement si
    /// la liste y montre bien cette entité.
    places: Vec<u32>,
    /// Rang de chaque place, croissant ; une place vide garde le sien.
    ranks: Vec<Rank>,
    /// Composants de chaque entité à sa dernière lecture.
    archetypes: Vec<ArchetypeId>,
    /// Places vides.
    holes: usize,
    /// La vue qui lit la liste n'accepte pas de places vides.
    pub(crate) whole: bool,
    /// Objets entre deux positions : leur place dépend de l'instant affiché.
    moving: Vec<Entity>,
    hidden: Option<Entity>,
    /// Point du monde d'où les places sont mesurées (`SceneModels::origin`).
    origin: DVec3,
    revision: u64,
    /// Places recalculées à la dernière révision ; `None` : toute la liste a changé.
    moved: Option<Vec<u32>>,
    /// Instances de la liste prêtée que l'image en cours change, telles qu'elles étaient.
    lent_as: Vec<(usize, ModelInstance)>,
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
        self.find_places(list);
        self.known_place(entity, list).or_else(|| {
            let animated = list.get(self.len..)?;
            Some(self.len + animated.iter().position(|e| *e == entity)?)
        })
    }

    fn find_places(&mut self, list: &[Entity]) {
        if !self.places.is_empty() {
            return;
        }
        for (place, entity) in (0..).zip(list.iter().take(self.len)) {
            note_place(&mut self.places, *entity, place);
        }
    }

    fn known_place(&self, entity: Entity, list: &[Entity]) -> Option<usize> {
        let place = *self.places.get(entity.index_u32() as usize)? as usize;
        (place < self.len && list.get(place) == Some(&entity)).then_some(place)
    }

    /// L'image en cours va changer l'instance de `place` (caisse d'une voiture, passager) : elle
    /// reprendra sa valeur `was` quand la liste sera rendue. Sans cela, le changement
    /// s'ajouterait à celui de l'image suivante pour un objet immobile.
    pub(crate) fn will_change(&mut self, place: usize, was: ModelInstance) {
        if place < self.len {
            self.lent_as.push((place, was));
        }
    }

    /// Prête la liste à jour pour l'instant `alpha`, ou `None` s'il faut la refaire
    /// ([`Self::remember`]). `held` : place affichée des objets tenus en main. À appeler une
    /// fois par image.
    pub(crate) fn lend(
        &mut self,
        world: &mut World,
        alpha: f32,
        (hidden, origin): (Option<Entity>, DVec3),
        held: &HashMap<Entity, Transform3d>,
    ) -> Option<Lent> {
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
        let Ok((moved, remade, newly, (models, animated, a, b, c, d, e, f, g))) = watch.get(world)
        else {
            return self.refuse();
        };
        let counts = [
            models.iter().len(),
            animated.iter().len(),
            a.iter().len(),
            b.iter().len(),
            c.iter().len(),
            d.iter().len(),
            e.iter().len(),
            f.iter().len(),
            g.iter().len(),
        ];
        let recount = counts != self.counts || !newly.is_empty();
        self.counts = counts;
        if !usable {
            return self.refuse();
        }
        // Au-delà, tout refaire coûte moins cher.
        let limit = self.len / 4 + 16;
        let mut again: Vec<Entity> = remade.iter().take(limit / 4 + 1).collect();
        if again.len() > limit / 4 {
            return self.refuse();
        }
        touched.extend(moved.iter().take(limit + 1));
        if touched.len() > limit {
            return self.refuse();
        }
        touched.extend(held.keys().filter(|e| {
            world
                .get_entity(**e)
                .is_ok_and(|e| e.contains::<Model3d>() && !e.contains::<Animator>())
        }));
        touched.sort_unstable();
        touched.dedup();
        let edited = recount || !again.is_empty();
        if !touched.is_empty() || edited {
            self.revision += 1;
            self.moved = (!edited).then(|| Vec::with_capacity(touched.len()));
            let entities = std::mem::take(&mut self.entities);
            self.find_places(&entities);
            self.entities = entities;
        }
        if edited && !self.make_room(world, recount, &mut again, limit / 4) {
            return self.refuse();
        }
        for entity in touched {
            if hidden == Some(entity) {
                continue;
            }
            let place = self.known_place(entity, &self.entities);
            if place.is_none() && edited {
                // Disparu, ou relu en entier.
                continue;
            }
            let slot = place.and_then(|i| self.instances.get_mut(i));
            let (Some(slot), Ok(entity_ref)) = (slot, world.get_entity(entity)) else {
                return self.refuse();
            };
            if let Some(moved) = &mut self.moved {
                moved.extend(place.map(|p| p as u32));
            }
            let in_hand = held.get(&entity).copied();
            let transform = in_hand
                .or_else(|| interpolated_transform3d(&entity_ref, alpha))
                .unwrap_or_default()
                .seen_from(origin);
            slot.transform = transform.matrix();
            if let Some(heat) = entity_ref.get::<Heat>() {
                let glow = crate::effects3d::heat_look(&transform, entity_ref.get(), heat);
                let worn = entity_ref.get::<WornLook>().map(|w| w.skin);
                let look =
                    crate::effects3d::hot_material(entity_ref.get::<Material3d>(), glow, worn);
                slot.material = look.map(|(material, _)| material);
            }
            // Un objet lâché reprend sa place à l'image suivante.
            if in_hand.is_some()
                || is_moving(
                    entity_ref.get::<Transform3d>(),
                    entity_ref.get::<PreviousTransform3d>(),
                )
            {
                self.moving.push(entity);
            }
        }
        // Ce qui a bougé autrefois serait relu à chaque image.
        if self.instances.touched().len() > self.len / 16 + 1024 {
            self.instances.settle(self.len);
        }
        self.lent = true;
        Some(Lent {
            instances: std::mem::take(&mut self.instances),
            entities: std::mem::take(&mut self.entities),
            again,
        })
    }

    /// Vide les places des modèles disparus et de ceux à relire, tous dans `again` ensuite. Faux
    /// s'il vaut mieux refaire la liste.
    fn make_room(
        &mut self,
        world: &World,
        recount: bool,
        again: &mut Vec<Entity>,
        limit: usize,
    ) -> bool {
        const PART: usize = 4096;
        if self.ranks.len() != self.len || self.archetypes.len() != self.len {
            return false;
        }
        if recount {
            // Une apparition ou une disparition : chaque place est comparée à son entité.
            let parts: Vec<usize> = (0..self.len).step_by(PART).collect();
            let (entities, archetypes) = (&self.entities, &self.archetypes);
            let changed = se_core::par_map(&parts, 1, |_, &start| {
                (start..(start + PART).min(self.len))
                    .filter(|&k| {
                        let entity = world.get_entity(entities[k]).ok();
                        let now = entity.map(|e| e.archetype().id());
                        entities[k] != HOLE && now != Some(archetypes[k])
                    })
                    .collect::<Vec<usize>>()
            })
            .concat();
            if changed.len() > limit {
                return false;
            }
            for k in changed {
                let entity = self.entities[k];
                let kept = world
                    .get_entity(entity)
                    .is_ok_and(|e| e.contains::<Model3d>() && !e.contains::<Animator>());
                if kept {
                    again.push(entity);
                }
                self.empty(k);
            }
        }
        again.sort_unstable();
        again.dedup();
        for entity in again.iter() {
            if let Some(k) = self.known_place(*entity, &self.entities) {
                self.empty(k);
            }
        }
        let shown = self.len - self.holes + again.len();
        // Un modèle a rejoint la liste sans que rien ne le dise (animation retirée, modèle arrivé).
        shown == self.counts[0] && self.holes <= self.len / 8 + 256 && !self.whole
    }

    fn empty(&mut self, place: usize) {
        self.entities[place] = HOLE;
        self.instances[place] = ModelInstance::ABSENT;
        self.holes += 1;
    }

    /// Donne sa place, selon `rank`, à un modèle relu de la liste prêtée.
    pub(crate) fn put(
        &mut self,
        (instances, entities): (&mut InstanceList, &mut Vec<Entity>),
        (rank, entity, archetype): (Rank, Entity, ArchetypeId),
        instance: ModelInstance,
    ) -> usize {
        let place = self.ranks.partition_point(|r| *r < rank);
        let free = |k: usize| entities.get(k) == Some(&HOLE);
        let place = if place > 0 && !free(place) && free(place - 1) {
            place - 1
        } else {
            place
        };
        if free(place) {
            self.holes -= 1;
            instances[place] = instance;
            entities[place] = entity;
            self.ranks[place] = rank;
            self.archetypes[place] = archetype;
            note_place(&mut self.places, entity, place as u32);
            return place;
        }
        // Les suivants se décalent jusqu'à la première place vide, ou d'un bout à l'autre.
        let hole = (place..self.len).find(|k| free(*k));
        match hole {
            Some(hole) => {
                self.holes -= 1;
                entities.remove(hole);
                self.ranks.remove(hole);
                self.archetypes.remove(hole);
            }
            None => self.len += 1,
        }
        instances.shift_in(place, hole.unwrap_or(self.len - 1), instance);
        entities.insert(place, entity);
        self.ranks.insert(place, rank);
        self.archetypes.insert(place, archetype);
        for (k, entity) in entities.iter().enumerate().skip(place) {
            if hole.is_some_and(|hole| k > hole) {
                break;
            }
            note_place(&mut self.places, *entity, k as u32);
        }
        place
    }

    /// Un modèle relu dépend de l'instant affiché.
    pub(crate) fn follow_moving(&mut self, moving: Vec<Entity>) {
        self.moving.extend(moving);
    }

    /// Rien de ce qui a été relu ne peut resservir.
    pub(crate) fn expire(&mut self) {
        self.lent = false;
    }

    fn refuse<T>(&mut self) -> Option<T> {
        self.revision += 1;
        self.moved = None;
        self.lent = false;
        self.lent_as.clear();
        self.places.clear();
        self.moving.clear();
        None
    }

    /// Mémoire de la liste précédente, vidée, pour en refaire une.
    pub(crate) fn buffers(&mut self) -> (InstanceList, Vec<Entity>) {
        self.instances.clear();
        self.entities.clear();
        (
            std::mem::take(&mut self.instances),
            std::mem::take(&mut self.entities),
        )
    }

    /// Une liste de `len` modèles vient d'être refaite. `reusable` : rien n'y dépend de l'instant
    /// affiché, à part les objets de `moving`. `ranks` et `archetypes` : ceux de chaque place.
    pub(crate) fn remember(
        &mut self,
        (len, ranks, archetypes): (usize, Vec<Rank>, Vec<ArchetypeId>),
        moving: Vec<Entity>,
        reusable: bool,
    ) {
        self.len = len;
        (self.ranks, self.archetypes, self.holes) = (ranks, archetypes, 0);
        self.moving = moving;
        self.lent = reusable;
    }

    /// Copie de `list`, qui reste à l'écran.
    pub(crate) fn copy_of(&mut self, list: &InstanceList) -> InstanceList {
        self.copies = true;
        let older = if self.spare.is_empty() && !self.ready {
            &mut self.instances
        } else {
            &mut self.spare
        };
        let mut copy = std::mem::take(older);
        copy.follow(list);
        copy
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
        instances: InstanceList,
        entities: Vec<Entity>,
    ) {
        if self.ready {
            if self.copies {
                self.spare = instances;
            }
            return;
        }
        let older = std::mem::replace(&mut self.instances, instances);
        if self.copies && !older.is_empty() {
            self.spare = older;
        }
        self.entities = entities;
        if revision != self.revision {
            return;
        }
        // La première valeur notée est la bonne : elle est remise en dernier.
        for (place, was) in self.lent_as.drain(..).rev() {
            if let Some(slot) = self.instances.get_mut(place) {
                *slot = was;
            }
        }
        self.ready = std::mem::take(&mut self.lent)
            && self.instances.len() >= self.len
            && self.entities.len() >= self.len;
        self.instances.truncate(self.len);
        self.entities.truncate(self.len);
    }
}

fn note_place(places: &mut Vec<u32>, entity: Entity, place: u32) {
    if entity == HOLE || entity == Entity::PLACEHOLDER {
        return;
    }
    let index = entity.index_u32() as usize;
    if places.len() <= index {
        places.resize(index + 1, NOWHERE);
    }
    places[index] = place;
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

    /// Une caisse abaissée sur ses ressorts à chaque image ne s'enfonce pas : la voiture
    /// immobile retrouve sa place d'une image à l'autre.
    #[test]
    fn a_changed_instance_comes_back_as_it_was() {
        let mut world = World::new();
        let mut kept = SceneModels::new("/assets");
        world.spawn((Model3d::new("a.glb"), Transform3d::from_xyz(0.0, 1.0, 0.0)));
        let mut wanted = None;
        for _ in 0..4 {
            let mut scene = collect(&mut world, &mut kept, 1.0);
            let first = *wanted.get_or_insert(scene.instances[0]);
            assert_eq!(scene.instances[0], first);
            // Deux changements de suite, comme un passager dans une voiture.
            for _ in 0..2 {
                kept.kept.will_change(0, scene.instances[0]);
                scene.instances[0].transform.w_axis.y -= 0.1;
            }
            kept.recycle(scene);
        }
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
        let (mut reused, mut patched, mut walked) = (0, 0, 0);
        let (mut edited, mut holes) = (0, 0);
        let mut shown = Vec::new();
        let mut walker = None;
        for step in 0..98_usize {
            let e = entities[step * 7 % entities.len()];
            match step % 14 {
                1 => {
                    if let Some(mut place) = world.get_mut::<Transform3d>(e) {
                        place.translation.y += 1.0;
                    }
                }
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
                // Un modèle animé quitte la liste gardée, et la rejoint ensuite.
                3 => {
                    walker = Some(e);
                    world.entity_mut(e).insert(Animator::new("walk"));
                }
                12 => {
                    let walker = walker.take().unwrap();
                    if let Ok(mut walker) = world.get_entity_mut(walker) {
                        walker.remove::<Animator>();
                    }
                }
                // Un objet qui chauffe change d'éclat sans refaire la liste.
                13 => {
                    let temperature = 800.0 + step as f32;
                    world.entity_mut(entities[0]).insert(Heat {
                        temperature,
                        ..Heat::default()
                    });
                }
                0 if step > 0 => {
                    if let Some(mut heat) = world.get_mut::<Heat>(entities[0]) {
                        heat.temperature += 100.0;
                    }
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
                shown.truncate(kept.kept.len());
            }
            let still = scene.instances.iter().take(kept.kept.len());
            let transforms: Vec<_> = still.map(|i| i.transform).collect();
            assert_eq!(shown, transforms, "étape {step}");
            reused += usize::from(kept.model_revision() == before);
            walked += usize::from(kept.model_revision() == before && walker.is_some());
            let mut fresh = SceneModels::new("/assets");
            fresh.hidden = kept.hidden;
            let expected = collect(&mut world, &mut fresh, alpha);
            holes += scene.entities.iter().filter(|e| **e == HOLE).count();
            let filled = |scene: &Scene3d| -> Vec<(Entity, ModelInstance)> {
                let all = scene.entities.iter().copied().zip(scene.instances.clone());
                all.filter(|(e, _)| *e != HOLE).collect()
            };
            assert_eq!(filled(&scene), filled(&expected), "étape {step}");
            edited += usize::from(kept.model_revision() != before && scene.edited);
            for e in &entities {
                assert!(
                    scene.moving.contains(*e) || !expected.moving.contains(*e),
                    "étape {step} : {e} bouge"
                );
            }
            kept.recycle(scene);
        }
        assert!(
            walked > 5,
            "la liste sert malgré un modèle animé ({walked})"
        );
        assert!(
            edited > 10 && holes > 20,
            "un objet qui apparaît ou disparaît ne refait pas tout ({edited}, {holes})"
        );
        assert!(patched > 3, "un déplacement ne refait pas tout ({patched})");
        assert!(reused > 10, "la liste doit resservir ({reused})");
    }

    /// Coût d'une image pour la liste de modèles, sans carte graphique :
    /// `cargo test --release -p client --lib -- --ignored --nocapture coût`.
    #[test]
    #[ignore = "mesure"]
    fn coût_de_la_liste_de_modèles() {
        use std::time::Instant;
        let median = |mut times: Vec<f64>| {
            times.sort_by(f64::total_cmp);
            times[times.len() / 2]
        };
        for count in [20_000_u32, 200_000] {
            let mut world = World::new();
            let mut kept = SceneModels::new("/assets");
            let ids: Vec<Entity> = (0..count)
                .map(|i| {
                    let place = Transform3d::from_xyz((i % 500) as f32, 0.0, (i / 500) as f32);
                    world
                        .spawn((Model3d::new("a.glb"), place, SceneOrder(u64::from(i))))
                        .id()
                })
                .collect();
            let mut shown = collect(&mut world, &mut kept, 1.0);
            let mut next = 0;
            for name in [
                "immobile",
                "200 déplacés",
                "1 apparaît, 1 disparaît",
                "tout refaire",
            ] {
                let (mut read, mut copied, mut followed) = (Vec::new(), Vec::new(), Vec::new());
                for _ in 0..30 {
                    next += 1;
                    match name {
                        "200 déplacés" => {
                            for k in 0..200 {
                                let e = ids[(k * 37 + 1) % ids.len()];
                                world.get_mut::<Transform3d>(e).unwrap().translation.y += 0.1;
                            }
                        }
                        "1 apparaît, 1 disparaît" => {
                            world.despawn(ids[next * 300 % ids.len()]);
                            world.spawn((Model3d::new("a.glb"), Transform3d::IDENTITY));
                        }
                        "tout refaire" => kept.kept.forget(),
                        _ => {}
                    }
                    let start = Instant::now();
                    let copy = kept.kept.copy_of(&shown.instances);
                    copied.push(start.elapsed().as_secs_f64() * 1e3);
                    let entities = shown.entities.clone();
                    if kept.kept.wants(shown.revision) {
                        kept.kept.give_back(shown.revision, copy, entities);
                    }
                    let start = Instant::now();
                    let scene = collect(&mut world, &mut kept, 1.0);
                    read.push(start.elapsed().as_secs_f64() * 1e3);
                    let start = Instant::now();
                    let drawn = [std::mem::take(&mut shown.instances)];
                    let len = scene.instances.len();
                    let blend = crate::frame_blend::Blend3d::following(
                        (&shown, &drawn, &[], &[]),
                        (&scene, (&scene.instances, len), &[], &[]),
                    );
                    followed.push(start.elapsed().as_secs_f64() * 1e3);
                    std::hint::black_box(&blend);
                    let [old] = drawn;
                    shown.instances = old;
                    kept.recycle(std::mem::replace(&mut shown, scene));
                }
                println!(
                    "{count} modèles, {name} : lecture {:.2} ms, copie {:.2} ms, suivi {:.2} ms",
                    median(read),
                    median(copied),
                    median(followed)
                );
            }
        }
    }
}
