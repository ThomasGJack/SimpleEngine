//! Phase 135 : débuts et fins de contact relevés pendant un pas de simulation, déposés dans
//! [`se_command::Signals`] pour les scripts (`on_contact`, `on_contact_end`).
//!
//! La même logique sert à la 2D et à la 3D : seuls les types de `rapier` changent.

macro_rules! contact_recorder {
    ($recorder:ident, $rapier:ident) => {
        /// Contacts du pas en cours : paires de colliders, début ou fin.
        #[derive(Default)]
        pub(crate) struct $recorder {
            events: std::sync::Mutex<
                Vec<(
                    $rapier::prelude::ColliderHandle,
                    $rapier::prelude::ColliderHandle,
                    bool,
                )>,
            >,
            /// Colliders de la seconde entité présents dans la zone de la première : un
            /// ragdoll entre une fois, pas quinze.
            inside: std::collections::HashMap<(u64, u64), u32>,
        }

        impl $recorder {
            /// Vide le relevé en ne gardant que les paires dont les deux entités ont un ID.
            /// `id_of` rend l'ID et « capteur ? ».
            pub(crate) fn drain(
                &mut self,
                id_of: impl Fn($rapier::prelude::ColliderHandle) -> Option<(u64, bool)>,
            ) -> Vec<se_command::Signal> {
                let events = self
                    .events
                    .get_mut()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let inside = &mut self.inside;
                events
                    .drain(..)
                    .filter_map(|(x, y, started)| Some((id_of(x)?, id_of(y)?, started)))
                    .flat_map(|(x, y, started)| {
                        let contact = se_command::Signal::Contact {
                            a: se_command::EntityId(x.0.min(y.0)),
                            b: se_command::EntityId(x.0.max(y.0)),
                            started,
                        };
                        // Phase 116 : un collider « sensor » est aussi une zone.
                        let mut zone = |zone: (u64, bool), other: (u64, bool)| {
                            if !zone.1 || other.1 {
                                return None;
                            }
                            let count = inside.entry((zone.0, other.0)).or_default();
                            let before = *count;
                            *count = if started {
                                before + 1
                            } else {
                                before.saturating_sub(1)
                            };
                            let now = *count;
                            if now == 0 {
                                inside.remove(&(zone.0, other.0));
                            }
                            ((before == 0) != (now == 0)).then_some(se_command::Signal::Zone {
                                zone: se_command::EntityId(zone.0),
                                other: se_command::EntityId(other.0),
                                entered: started,
                            })
                        };
                        [Some(contact), zone(x, y), zone(y, x)]
                    })
                    .flatten()
                    .collect()
            }
        }

        impl $rapier::prelude::EventHandler for $recorder {
            fn handle_collision_event(
                &self,
                _bodies: &$rapier::prelude::RigidBodySet,
                _colliders: &$rapier::prelude::ColliderSet,
                event: $rapier::prelude::CollisionEvent,
                _pair: Option<&$rapier::prelude::ContactPair>,
            ) {
                self.events
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((event.collider1(), event.collider2(), event.started()));
            }

            fn handle_contact_force_event(
                &self,
                _dt: $rapier::prelude::Real,
                _bodies: &$rapier::prelude::RigidBodySet,
                _colliders: &$rapier::prelude::ColliderSet,
                _pair: &$rapier::prelude::ContactPair,
                _force: $rapier::prelude::Real,
            ) {
            }

            fn handle_soft_body_tear_event(
                &self,
                _bodies: &$rapier::prelude::SoftBodySet,
                _event: &$rapier::prelude::SoftBodyTearEvent,
            ) {
            }
        }
    };
}

contact_recorder!(ContactRecorder2d, rapier2d);
contact_recorder!(ContactRecorder3d, rapier3d);

/// Prévient les scripts qu'une articulation a cassé : message `joint_break`, envoyé par
/// l'entité qui la portait.
pub(crate) fn report_broken(world: &mut bevy_ecs::world::World, broken: &[crate::joints::Broken]) {
    if broken.is_empty() {
        return;
    }
    let Some(mut queue) = world.get_resource_mut::<se_command::Signals>() else {
        return;
    };
    for b in broken {
        queue.push(se_command::Signal::Message {
            name: "joint_break".to_owned(),
            data: serde_json::json!({
                "kind": b.kind.name(),
                "to": b.to.map(|id| id.0),
                "force": b.force,
            }),
            from: b.entity,
            to: None,
        });
    }
}
