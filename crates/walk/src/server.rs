//! Marche décidée par le serveur.

use glam::Vec3;
use se_ecs::world::World;
use se_net::{NetId, NetPose, ServerWalker, WalkMove, WalkState};
use se_physics::{
    Burden, CharacterConfig, CharacterInput, CharacterPush, CharacterState, CharacterView,
    Collider3d, ColliderShape3d, CollisionLayer, Footing, GravityZones, Physics, Physics3d,
    show_gesture,
};
use se_wind::WindField;

use crate::{WalkConfig, air_at, face, feet_of, from_state, intent, to_state, weighed};

/// Identifiant d'une plateforme qui n'est pas répliquée : elle porte, mais le client ne peut
/// pas la montrer.
const UNSEEN: u32 = u32::MAX;
/// Durée (s) du premier pas, sur place, d'un arrivant.
const SETTLE: f32 = 0.05;

/// Joueurs et bots d'un serveur, dans son monde physique.
#[derive(Debug, Clone)]
pub struct ServerCharacters {
    config: WalkConfig,
}

/// Un avatar après ses entrées du tick.
struct Walked {
    pose: NetPose,
    state: CharacterState,
    pushes: Vec<CharacterPush>,
    carried: Vec3,
    /// Dernière entrée jouée et hauteur d'eau à la fin.
    last: CharacterInput,
    deep: f32,
}

impl ServerCharacters {
    /// Règle du serveur avec ces réglages.
    #[must_use]
    pub fn new(config: WalkConfig) -> Self {
        Self { config }
    }

    fn walk_3d(
        &self,
        (physics, zones, wind): (&Physics3d, &GravityZones, Option<&WindField>),
        walk: &WalkMove,
        dt: f32,
        speed: f32,
    ) -> Walked {
        let config = weighed(&self.config.character, zones, walk.pose.feet());
        let mut out = Walked {
            pose: walk.pose,
            state: to_state(&walk.state),
            pushes: Vec::new(),
            carried: Vec3::ZERO,
            last: CharacterInput::default(),
            deep: 0.0,
        };
        for input in &walk.inputs[..walk.count] {
            let mut wanted = intent(*input, speed, true);
            wanted.air = air_at(wind, &config, feet_of(&out.pose), out.state.crouched);
            face(&mut out.pose, &mut wanted, Some(&config), &out.state, dt);
            let (step, feet) = physics.move_character_exact(
                &config,
                out.pose.feet(),
                &out.state,
                &wanted,
                dt,
                Some(walk.avatar),
            );
            out.pose.set_feet(feet);
            out.state = step.state;
            out.pushes.extend(step.pushes);
            out.carried += step.carried;
            out.last = wanted;
            out.deep = step.deep;
        }
        out
    }

    fn walk_2d(&self, physics: &Physics, walk: &WalkMove, dt: f32, speed: f32) -> Walked {
        let mut out = Walked {
            pose: walk.pose,
            state: to_state(&walk.state),
            pushes: Vec::new(),
            carried: Vec3::ZERO,
            last: CharacterInput::default(),
            deep: 0.0,
        };
        for input in &walk.inputs[..walk.count] {
            let step = physics.move_character(
                &self.config.character,
                out.pose.transform.translation,
                &out.state,
                &intent(*input, speed, false),
                dt,
                Some(walk.avatar),
            );
            out.pose.transform.translation = step.position.truncate();
            out.state = step.state;
            out.pushes.extend(step.pushes);
            out.carried += step.carried;
        }
        out
    }
}

/// Écrit le résultat dans la marche ; la plateforme porteuse voyage par son [`NetId`].
fn store(world: &World, walk: &mut WalkMove, walked: &Walked) {
    walk.pose = walked.pose;
    walk.carried = walked.carried;
    let s = &walked.state;
    let ride = s
        .ground
        .filter(|_| s.ground_velocity != Vec3::ZERO)
        .map(|e| {
            (
                world.get::<NetId>(e).map_or(UNSEEN, |id| id.0),
                s.ground_velocity,
            )
        });
    walk.state = from_state(s, ride);
}

/// Capsule d'un avatar dans le monde physique : elle suit la position accroupie.
fn fit_capsule(world: &mut World, walk: &WalkMove, config: &CharacterConfig) {
    let height = config.height_of(walk.state.crouched);
    let half_height = (height * 0.5 - config.radius).max(0.0);
    let Some(mut collider) = world.get_mut::<Collider3d>(walk.avatar) else {
        return;
    };
    let fitted = ColliderShape3d::Capsule {
        half_height,
        radius: config.radius,
    };
    if collider.layer == CollisionLayer::Character && collider.shape != fitted {
        collider.shape = fitted;
        collider.offset = Vec3::Y * height * 0.5;
    }
}

impl ServerWalker for ServerCharacters {
    fn walk(&mut self, world: &mut World, moves: &mut [WalkMove], dt: f32, speed: f32) {
        if self.config.three_d {
            let mut physics = world.remove_resource::<Physics3d>().unwrap_or_default();
            if physics.is_fresh() {
                physics.mirror(world);
            }
            let zones = world
                .get_resource::<GravityZones>()
                .cloned()
                .unwrap_or_default();
            let around = (&physics, &zones, world.get_resource::<WindField>());
            for walk in moves.iter_mut() {
                let burden = world
                    .get::<Burden>(walk.avatar)
                    .copied()
                    .unwrap_or_default();
                let all = burden.total();
                walk.state.load = [all.mass.max(0.0), all.volume.max(0.0)];
                walk.state.laden = burden.fills_hands();
            }
            let walked =
                se_core::par_map(moves, 16, |_, walk| self.walk_3d(around, walk, dt, speed));
            for (walk, walked) in moves.iter_mut().zip(&walked) {
                let crouched = walk.state.crouched;
                store(world, walk, walked);
                let weight = if walked.state.grounded {
                    self.config.character.mass
                } else {
                    0.0
                };
                if world.get::<Footing>(walk.avatar) != Some(&Footing(weight))
                    && let Ok(mut avatar) = world.get_entity_mut(walk.avatar)
                {
                    avatar.insert(Footing(weight));
                }
                if walk.state.crouched != crouched {
                    fit_capsule(world, walk, &self.config.character);
                }
                if walk.count > 0 {
                    show_gesture(
                        world,
                        walk.avatar,
                        &self.config.character,
                        &walked.state,
                        &walked.last,
                        walked.deep,
                    );
                }
                physics.push_bodies(&walked.pushes);
                for push in &walked.pushes {
                    physics.publish_velocity(world, push.entity);
                }
            }
            world.insert_resource(physics);
        } else {
            let mut physics = world.remove_resource::<Physics>().unwrap_or_default();
            if physics.is_fresh() {
                physics.mirror(world);
            }
            for walk in moves {
                let walked = self.walk_2d(&physics, walk, dt, speed);
                store(world, walk, &walked);
                if self.config.character.view == CharacterView::TopDown {
                    walk.state = WalkState {
                        moving: walk.state.moving,
                        effort: walk.state.effort,
                        winded: walk.state.winded,
                        ..WalkState::STANDING
                    };
                }
                physics.push_bodies(&walked.pushes);
                for push in &walked.pushes {
                    physics.publish_velocity(world, push.entity);
                }
            }
            world.insert_resource(physics);
        }
    }

    fn place(
        &mut self,
        world: &mut World,
        mut pose: NetPose,
        three_d: bool,
    ) -> (NetPose, WalkState) {
        // Un pas sur place dit s'il est au sol et retient le sol de secours.
        let still = CharacterInput::default();
        let start = CharacterState::default();
        let state = if three_d {
            let mut physics = world.remove_resource::<Physics3d>().unwrap_or_default();
            if physics.is_fresh() {
                physics.mirror(world);
            }
            let config = &self.config.character;
            let feet = physics.stand_at(config, feet_of(&pose));
            let step = physics.move_character(config, feet, &start, &still, SETTLE, None);
            world.insert_resource(physics);
            pose.set_feet(step.position.as_dvec3());
            step.state
        } else {
            let mut physics = world.remove_resource::<Physics>().unwrap_or_default();
            if physics.is_fresh() {
                physics.mirror(world);
            }
            let config = &self.config.character;
            let at = physics.stand_at(config, pose.transform.translation);
            let step = physics.move_character(config, at, &start, &still, SETTLE, None);
            world.insert_resource(physics);
            pose.transform.translation = step.position.truncate();
            if config.view == CharacterView::TopDown {
                return (pose, WalkState::STANDING);
            }
            step.state
        };
        (pose, from_state(&state, None))
    }

    fn reach(&self, world: &World, from: NetPose, to: NetPose) -> NetPose {
        let Some(physics) = world
            .get_resource::<Physics3d>()
            .filter(|_| self.config.three_d)
        else {
            return to;
        };
        let feet = physics.glide(&self.config.character, feet_of(&from), feet_of(&to));
        let mut out = to;
        out.set_feet(feet.as_dvec3());
        out
    }

    fn config(&self) -> serde_json::Value {
        serde_json::to_value(self.config).unwrap_or_default()
    }

    fn sprint(&self) -> f32 {
        self.config.character.sprint_speed
    }
}
