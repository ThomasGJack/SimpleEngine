//! Le pilote d'une créature : entre deux sous-pas de la physique, le cerveau règle les muscles.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rapier3d::prelude as rp;
use se_physics::PhysicsDriver;

use crate::gait::{BRAIN_RATE, Brains, Command, Mind, SUBSTEP_RATE};
use crate::plan::CreaturePlan;
use crate::rig::Rig;

/// Ce que la créature et son pilote se partagent.
pub(crate) struct Inner {
    pub rig: Rig,
    pub mind: Mind,
    pub command: Command,
    /// Temps passé à réfléchir (s) depuis la dernière lecture.
    pub thought: f64,
}

/// Une créature vivante, tenue par le jeu et par la physique.
#[derive(Clone)]
pub(crate) struct Shared(Arc<Mutex<Inner>>);

impl Shared {
    pub(crate) fn new(rig: Rig, mind: Mind) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            rig,
            mind,
            command: Command::default(),
            thought: 0.0,
        })))
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Le pilote à confier à la physique.
    pub(crate) fn pilot(&self, plan: &Arc<CreaturePlan>, brains: Brains) -> Box<dyn PhysicsDriver> {
        Box::new(Pilot {
            plan: Arc::clone(plan),
            brains,
            shared: self.clone(),
            wait: 0.0,
        })
    }
}

/// Fait réfléchir la créature entre deux sous-pas de la physique.
struct Pilot {
    plan: Arc<CreaturePlan>,
    brains: Brains,
    shared: Shared,
    /// Temps avant la prochaine décision (s).
    wait: f32,
}

impl PhysicsDriver for Pilot {
    fn rate(&self) -> f32 {
        SUBSTEP_RATE
    }

    fn before_substep(&mut self, world: &mut rp::PhysicsWorld, h: f32) {
        self.wait -= h;
        if self.wait > 1e-4 {
            return;
        }
        let period = 1.0 / BRAIN_RATE;
        self.wait += period;
        let start = web_time::Instant::now();
        let mut shared = self.shared.lock();
        let Inner {
            rig, mind, command, ..
        } = &mut *shared;
        mind.think(&self.brains, &self.plan, rig, world, *command, period);
        shared.thought += start.elapsed().as_secs_f64();
    }
}
