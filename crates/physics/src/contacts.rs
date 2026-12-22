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
        }

        impl $recorder {
            /// Vide le relevé en ne gardant que les paires dont les deux entités ont un ID.
            pub(crate) fn drain(
                &mut self,
                id_of: impl Fn($rapier::prelude::ColliderHandle) -> Option<u64>,
            ) -> Vec<se_command::Signal> {
                let events = self
                    .events
                    .get_mut()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                events
                    .drain(..)
                    .filter_map(|(x, y, started)| {
                        let (x, y) = (id_of(x)?, id_of(y)?);
                        Some(se_command::Signal::Contact {
                            a: se_command::EntityId(x.min(y)),
                            b: se_command::EntityId(x.max(y)),
                            started,
                        })
                    })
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
                _dt: f32,
                _bodies: &$rapier::prelude::RigidBodySet,
                _colliders: &$rapier::prelude::ColliderSet,
                _pair: &$rapier::prelude::ContactPair,
                _force: f32,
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
