//! Frottement et rebond par couple de vrais matériaux (phase 116, données de la phase 152).
//!
//! Deux objets qui portent un `RealMaterial` se touchent avec les valeurs mesurées pour leur
//! couple : l'acier glisse sur la glace, le caoutchouc accroche sur le béton. Un réglage
//! changé à la main sur le collider garde le dessus.

use std::collections::HashMap;
use std::sync::Arc;

use se_command::MatterLibrary;
use se_ecs::RealMaterial;
use se_ecs::change_detection::{DetectChanges, Tick};
use se_ecs::entity::{Entity, EntityHash};
use se_ecs::world::World;
use se_matter::{Library, Surface};

/// Vitesse de Stribeck (m/s) : en glissant plus vite, le frottement passe de sa valeur au
/// départ à sa valeur en mouvement.
const STRIBECK_SPEED: f32 = 0.02;

/// Glissement (m/s) encore pris pour de l'adhérence : le solveur en laisse un peu à un objet
/// poussé d'un coup, qui partirait sinon avant la force prévue (92 % au lieu de 98 %).
const STICKING: f32 = 0.01;

/// Part restante du frottement de départ à la vitesse de glissement `slip` (courbe de
/// Stribeck) : 1 au repos, 0 en glissant pour de bon.
fn grip(slip: f32) -> f32 {
    (-((slip - STICKING).max(0.0) / STRIBECK_SPEED).powi(2)).exp()
}

/// Frottement à la vitesse `slip`, en part de celui du départ, quand il en reste `ratio` en
/// mouvement.
pub(crate) fn sliding(slip: f32, ratio: f32) -> f32 {
    ratio + (1.0 - ratio) * grip(slip)
}

/// Réglages d'un collider neuf : ceux que personne n'a choisis.
const DEFAULT_FRICTION: f32 = 0.5;

/// Contact de deux matières.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pair {
    pub(crate) static_friction: f32,
    pub(crate) kinetic_friction: f32,
    pub(crate) restitution: f32,
    /// Faux si le frottement a été réglé à la main sur l'un des deux objets.
    pub(crate) use_friction: bool,
    /// De même pour le rebond.
    pub(crate) use_restitution: bool,
}

impl Pair {
    /// Frottement à cette vitesse de glissement (courbe de Stribeck).
    pub(crate) fn friction_at(&self, slip: f32) -> f32 {
        self.kinetic_friction + (self.static_friction - self.kinetic_friction) * grip(slip)
    }
}

/// Matière d'un objet.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Skin {
    /// Rang dans la liste des matières.
    index: usize,
    friction: bool,
    restitution: bool,
}

/// Matière connue : identifiant, surface mouillée, réglages pour un collider seul.
#[derive(Debug, Clone)]
struct Known {
    id: String,
    wet: bool,
    friction: f32,
    restitution: f32,
}

#[derive(Debug, Clone, Default)]
struct Table {
    skins: HashMap<Entity, Skin, EntityHash>,
    known: Vec<Known>,
    /// Contact des matières `i` et `j`, dans les deux ordres.
    contacts: HashMap<(usize, usize), [f32; 3]>,
    /// Objets qui frottent moins en glissant : part qui reste.
    slides: HashMap<Entity, f32>,
}

/// Matières des objets et contacts de leurs couples. Copie gratuite.
#[derive(Debug, Clone, Default)]
pub(crate) struct Pairs(Arc<Table>);

/// Bibliothèque du projet, ou celle du moteur.
fn library(world: &World) -> Option<&Library> {
    match world.get_resource::<MatterLibrary>() {
        Some(library) => Some(&library.0),
        None => Library::builtin().ok(),
    }
}

/// La bibliothèque a-t-elle été relue depuis `since` ?
pub(crate) fn library_changed(world: &World, since: Option<Tick>) -> bool {
    let (Some(library), Some(since)) = (world.get_resource_ref::<MatterLibrary>(), since) else {
        return false;
    };
    library
        .last_changed()
        .is_newer_than(since, world.read_change_tick())
}

impl Pairs {
    /// Oublie tout (bibliothèque relue).
    pub(crate) fn clear(&mut self) {
        self.0 = Arc::default();
    }

    /// Relit la matière de `entity`, dont le collider a ce frottement et ce rebond, et garde la
    /// part `slide` de son frottement en glissant. `true` si l'un des deux a changé.
    pub(crate) fn refresh(
        &mut self,
        world: &World,
        entity: Entity,
        friction: f32,
        restitution: f32,
        slide: f32,
    ) -> bool {
        let known = self.0.slides.get(&entity).copied().unwrap_or(1.0);
        if known != slide {
            let slides = &mut Arc::make_mut(&mut self.0).slides;
            if slide == 1.0 {
                slides.remove(&entity);
            } else {
                slides.insert(entity, slide);
            }
        }
        self.refresh_skin(world, entity, friction, restitution) || known != slide
    }

    /// Part du frottement qui reste en glissant, moyenne des deux objets ; `None` si aucun ne
    /// frotte moins en mouvement.
    pub(crate) fn slide_ratio(&self, a: Entity, b: Entity) -> Option<f32> {
        if self.0.slides.is_empty() {
            return None;
        }
        let (a, b) = (self.0.slides.get(&a), self.0.slides.get(&b));
        (a.is_some() || b.is_some())
            .then(|| 0.5 * (a.copied().unwrap_or(1.0) + b.copied().unwrap_or(1.0)))
    }

    fn refresh_skin(
        &mut self,
        world: &World,
        entity: Entity,
        friction: f32,
        restitution: f32,
    ) -> bool {
        let skin = world.get::<RealMaterial>(entity).and_then(|m| {
            let library = library(world)?;
            let index = self.index_of(library, m)?;
            let known = &self.0.known[index];
            let chosen = |value: f32, usual: f32, own: f32| {
                (value - usual).abs() > 1e-4 && (value - own).abs() > 1e-4
            };
            Some(Skin {
                index,
                friction: !chosen(friction, DEFAULT_FRICTION, known.friction),
                restitution: !chosen(restitution, 0.0, known.restitution),
            })
        });
        if self.0.skins.get(&entity).copied() == skin {
            return false;
        }
        let table = Arc::make_mut(&mut self.0);
        match skin {
            Some(skin) => table.skins.insert(entity, skin),
            None => table.skins.remove(&entity),
        };
        true
    }

    /// Rang d'une matière, ajoutée avec tous ses contacts si elle est nouvelle.
    fn index_of(&mut self, library: &Library, m: &RealMaterial) -> Option<usize> {
        if let Some(i) = self
            .0
            .known
            .iter()
            .position(|k| k.id == m.material && k.wet == m.wet)
        {
            return Some(i);
        }
        let material = library.material(&m.material).ok()?;
        let own = library.physics(material, m.wet);
        let table = Arc::make_mut(&mut self.0);
        let index = table.known.len();
        table.known.push(Known {
            id: m.material.clone(),
            wet: m.wet,
            friction: own.friction.value as f32,
            restitution: own.restitution.value as f32,
        });
        for (i, other) in table.known.iter().enumerate() {
            let Ok(b) = library.material(&other.id) else {
                continue;
            };
            // L'eau d'une seule des deux surfaces suffit à mouiller le contact.
            let surface = if m.wet || other.wet {
                Surface::Wet
            } else {
                Surface::Dry
            };
            let c = library.contact(material, b, surface);
            let values = [
                c.static_friction.value as f32,
                c.kinetic_friction.value as f32,
                c.restitution.value as f32,
            ];
            table.contacts.insert((index, i), values);
            table.contacts.insert((i, index), values);
        }
        Some(index)
    }

    pub(crate) fn forget(&mut self, entity: Entity) {
        if self.0.skins.contains_key(&entity) {
            Arc::make_mut(&mut self.0).skins.remove(&entity);
        }
        if self.0.slides.contains_key(&entity) {
            Arc::make_mut(&mut self.0).slides.remove(&entity);
        }
    }

    /// Cette entité a-t-elle une matière ?
    pub(crate) fn contains(&self, entity: Entity) -> bool {
        self.0.skins.contains_key(&entity)
    }

    /// Contact de deux entités, si chacune a une matière.
    pub(crate) fn between(&self, a: Entity, b: Entity) -> Option<Pair> {
        let (a, b) = (self.0.skins.get(&a)?, self.0.skins.get(&b)?);
        let [static_friction, kinetic_friction, restitution] =
            *self.0.contacts.get(&(a.index, b.index))?;
        Some(Pair {
            static_friction,
            kinetic_friction,
            restitution,
            use_friction: a.friction && b.friction,
            use_restitution: a.restitution && b.restitution,
        })
    }
}
