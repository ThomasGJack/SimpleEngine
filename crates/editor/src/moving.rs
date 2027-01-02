//! Déplacer, tourner et redimensionner un ou plusieurs objets ensemble (phase 145) : aperçu en
//! direct, puis une seule commande annulable au relâchement.

use glam::{DVec3, Mat3, Vec2, Vec3};
use se_command::{Command, EntityId};
use se_ecs::{Transform, Transform3d};
use serde_json::Value;

use crate::placing::tidy;
use crate::state::EditorState;

/// Place d'un objet, en 2D ou en 3D.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// `Transform`.
    Flat(Transform),
    /// `Transform3d`.
    Solid(Transform3d),
}

impl Place {
    pub(crate) fn of(state: &EditorState, entity: se_ecs::entity::Entity) -> Option<Self> {
        let world = &state.engine.world;
        match world.get::<Transform3d>(entity) {
            Some(t) => Some(Self::Solid(*t)),
            None => world.get::<Transform>(entity).copied().map(Self::Flat),
        }
    }

    fn component(&self) -> &'static str {
        match self {
            Self::Flat(_) => "Transform",
            Self::Solid(_) => "Transform3d",
        }
    }

    /// Position dans le monde.
    #[must_use]
    pub fn position(&self) -> DVec3 {
        match self {
            Self::Flat(t) => t.translation.extend(0.0).as_dvec3(),
            Self::Solid(t) => t.position(),
        }
    }
}

/// Un objet saisi.
#[derive(Debug, Clone, PartialEq)]
struct Held {
    id: EntityId,
    original: Value,
    start: Place,
}

/// Objets saisis, avec leur place de départ.
#[derive(Debug, Clone, PartialEq)]
pub struct Grip {
    items: Vec<Held>,
    pivot: DVec3,
}

/// Changement appliqué à tous les objets saisis, depuis leur départ.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Change {
    /// Déplacement, en mètres.
    pub by: DVec3,
    /// Rotation en degrés, autour du centre du groupe (axe vertical en 3D).
    pub turn: f32,
    /// Échelle, depuis le centre du groupe.
    pub scale: Vec3,
}

impl Default for Change {
    fn default() -> Self {
        Self {
            by: DVec3::ZERO,
            turn: 0.0,
            scale: Vec3::ONE,
        }
    }
}

impl Grip {
    /// Objet principal et sa place de départ.
    #[must_use]
    pub fn first(&self) -> Option<(EntityId, Place)> {
        self.items.first().map(|h| (h.id, h.start))
    }

    /// Identifiants des objets saisis.
    #[must_use]
    pub fn ids(&self) -> Vec<EntityId> {
        self.items.iter().map(|h| h.id).collect()
    }

    /// Nombre d'objets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Aucun objet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Centre du groupe au départ.
    #[must_use]
    pub fn pivot(&self) -> DVec3 {
        self.pivot
    }

    fn changed(&self, start: Place, change: &Change) -> Place {
        let offset = (start.position() - self.pivot).as_vec3();
        match start {
            Place::Flat(mut t) => {
                let turn = change.turn.to_radians();
                let offset =
                    Vec2::from_angle(turn).rotate(offset.truncate()) * change.scale.truncate();
                t.translation = (self.pivot + change.by).truncate().as_vec2() + offset;
                t.rotation += turn;
                t.scale *= change.scale.truncate();
                Place::Flat(t)
            }
            Place::Solid(mut t) => {
                let turned = Mat3::from_rotation_y(change.turn.to_radians()) * offset;
                t.set_position(self.pivot + change.by + (turned * change.scale).as_dvec3());
                if change.turn != 0.0 {
                    t.rotation.y = (t.rotation.y + change.turn).rem_euclid(360.0);
                }
                t.scale *= change.scale;
                Place::Solid(tidy(t))
            }
        }
    }
}

impl EditorState {
    /// Saisit les objets `ids` (sans leurs enfants, qui suivent). `None` si aucun n'a de place.
    pub fn grip(&mut self, ids: &[EntityId]) -> Option<Grip> {
        let mut items = Vec::new();
        for id in self.roots_of(ids) {
            let Some(entity) = self.entity(id) else {
                continue;
            };
            let Some(start) = Place::of(self, entity) else {
                continue;
            };
            let registry = &self.engine.registry;
            let original = registry.get(&self.engine.world, entity, start.component());
            if let Ok(Some(original)) = original {
                items.push(Held {
                    id,
                    original,
                    start,
                });
            }
        }
        if items.is_empty() {
            return None;
        }
        let sum: DVec3 = items.iter().map(|h| h.start.position()).sum();
        let pivot = if items.len() == 1 {
            items[0].start.position()
        } else {
            sum / items.len() as f64
        };
        Some(Grip { items, pivot })
    }

    /// Montre `change` à l'écran, sans commande.
    pub fn preview(&mut self, grip: &Grip, change: &Change) {
        for held in &grip.items {
            self.put(held.id, grip.changed(held.start, change));
            self.hold(held.id);
        }
    }

    /// Écrit la place d'un objet dans le monde, sans commande.
    pub fn put(&mut self, id: EntityId, place: Place) {
        let Some(entity) = self.entity(id) else {
            return;
        };
        let world = &mut self.engine.world;
        match place {
            Place::Flat(new) => {
                if let Some(mut t) = world.get_mut::<Transform>(entity) {
                    *t = new;
                }
            }
            Place::Solid(new) => {
                if let Some(mut t) = world.get_mut::<Transform3d>(entity) {
                    *t = new;
                }
            }
        }
        se_ecs::refresh_children(world, entity);
    }

    /// Fait des places actuelles une seule commande annulable.
    pub fn release(&mut self, grip: Grip, label: &str) -> bool {
        let mut commands = Vec::new();
        for held in grip.items {
            let Some(entity) = self.entity(held.id) else {
                continue;
            };
            let component = held.start.component();
            let current = self
                .engine
                .registry
                .get(&self.engine.world, entity, component);
            let Ok(Some(value)) = current else {
                continue;
            };
            if value == held.original {
                continue;
            }
            // Remis au départ, pour que l'annulation y revienne.
            self.put(held.id, held.start);
            commands.push(Command::SetComponent {
                id: held.id,
                name: component.to_owned(),
                value,
            });
        }
        self.execute_all(label, commands)
    }

    /// Applique `change` à `ids` d'un coup (clavier, IA).
    pub fn change_places(&mut self, ids: &[EntityId], change: &Change, label: &str) -> usize {
        let Some(grip) = self.grip(ids) else {
            return 0;
        };
        let count = grip.len();
        self.preview(&grip, change);
        self.release(grip, label);
        count
    }
}
