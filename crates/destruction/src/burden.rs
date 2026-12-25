//! Ce qu'un corps posé peut vraiment peser sur ce qu'il touche.
//!
//! Le calcul des contacts coince parfois un morceau entre deux solides immobiles et le repousse
//! avec vingt fois son poids. Au repos, rien ne pousse plus fort que son poids et celui de ce
//! qu'il porte : c'est la limite donnée ici.

use std::collections::HashMap;

use se_physics::rapier3d::prelude as rp;

/// Marge laissée au tremblement des contacts et aux petits coins.
const MARGIN: f64 = 1.5;
/// Étages suivis dans un tas. Au-delà, un morceau compte pour son seul poids.
const DEEP: u32 = 16;

/// Poids portés dans un monde physique, calculés à la demande.
pub(crate) struct Burden<'a> {
    world: &'a rp::PhysicsWorld,
    known: HashMap<rp::RigidBodyHandle, f64>,
}

impl<'a> Burden<'a> {
    pub(crate) fn new(world: &'a rp::PhysicsWorld) -> Self {
        Self {
            world,
            known: HashMap::new(),
        }
    }

    fn body_of(&self, c: rp::ColliderHandle) -> Option<(rp::RigidBodyHandle, &'a rp::RigidBody)> {
        let handle = self.world.colliders.get(c)?.parent()?;
        let body = self.world.bodies.get(handle)?;
        body.is_dynamic().then_some((handle, body))
    }

    /// Part de `force` (N), mesurée entre `a` et `b`, qu'un corps au repos peut exercer.
    pub(crate) fn share(
        &mut self,
        a: rp::ColliderHandle,
        b: rp::ColliderHandle,
        force: f64,
    ) -> f64 {
        let mut most = 0.0_f64;
        for c in [a, b] {
            if let Some((handle, _)) = self.body_of(c) {
                most = most.max(self.weight(handle, 0));
            }
        }
        (MARGIN * most / force.max(1e-9)).min(1.0)
    }

    /// Part de `force` (N) qu'un morceau posé, donc figé, exerce sans l'avoir : pris de travers
    /// dans un tas, il presse ce qu'il touche comme un coin, bien au-delà de son poids. 0 pour
    /// tout autre solide.
    pub(crate) fn excess(&mut self, c: rp::ColliderHandle, force: f64) -> f64 {
        let laid = self
            .world
            .colliders
            .get(c)
            .and_then(rp::Collider::parent)
            .filter(|b| self.world.bodies.get(*b).is_some_and(|b| b.is_fixed()));
        laid.map_or(0.0, |body| {
            (1.0 - MARGIN * self.weight(body, 0) / force.max(1e-9)).max(0.0)
        })
    }

    /// Poids (N) de `handle` et de ce qui repose sur lui.
    fn weight(&mut self, handle: rp::RigidBodyHandle, depth: u32) -> f64 {
        if let Some(known) = self.known.get(&handle) {
            return *known;
        }
        let Some(body) = self.world.bodies.get(handle) else {
            return 0.0;
        };
        // Tenu par une articulation, il peut recevoir bien plus que son poids.
        if self
            .world
            .impulse_joints
            .attached_joints(handle)
            .next()
            .is_some()
            || self
                .world
                .multibody_joints
                .rigid_body_link(handle)
                .is_some()
        {
            return f64::INFINITY;
        }
        let gravity = self.world.gravity.length();
        let mut total = body.mass() * gravity + body.user_force().length();
        if depth >= DEEP {
            return total;
        }
        self.known.insert(handle, total);
        let h = self.world.integration_parameters.dt.max(1e-9);
        let height = body.center_of_mass().y;
        for own in body.colliders() {
            for pair in self.world.contact_pairs_with(*own) {
                let other = if pair.collider1 == *own {
                    pair.collider2
                } else {
                    pair.collider1
                };
                let push = pair.total_impulse_magnitude() / h;
                if push > 0.0
                    && let Some((above, body)) = self.body_of(other)
                    && body.center_of_mass().y > height
                {
                    total += push.min(self.weight(above, depth + 1));
                }
            }
        }
        self.known.insert(handle, total);
        total
    }
}
