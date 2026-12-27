//! Choix d'une prise parmi celles d'un objet, hors du tick : la partie ne s'arrête jamais pour
//! une main qui réfléchit.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::thread::JoinHandle;

use serde::Deserialize;
use serde_json::Value;
use web_time::Instant;

use glam::{Affine3A, Vec3};
use se_anim::fingers::{Bead, HandShape, encode};
use se_core::{FixedStep, Tick};
use se_ecs::prelude::Resource;
use se_ecs::world::World;
use se_ecs::{Grip, HandGrip};

use crate::act::{label, unique};
use crate::force::{self, Squeeze};
use crate::live::{Hold, Side};
use crate::plan::Plan;
use crate::rank::{self, Scene};
use crate::study::{Pending, THINK};

/// Mains qui réfléchissent en même temps ; les suivantes attendent leur tour, dans un ordre fixe.
const TOGETHER: usize = 8;

/// Tout ce qu'il faut pour choisir, relevé dans le monde.
pub(crate) struct Pick {
    pub(crate) item: u64,
    pub(crate) side: Side,
    /// Prise imposée.
    pub(crate) grip: Option<Grip>,
    /// Prise d'usage de l'objet.
    pub(crate) wanted: Option<Grip>,
    pub(crate) shape: Arc<HandShape>,
    pub(crate) shoulder: Vec3,
    /// Place de l'objet dans le repère du personnage, sans échelle.
    pub(crate) seat: Affine3A,
    pub(crate) scale: f32,
    /// Posé quelque part : la main ne passe pas dessous.
    pub(crate) resting: bool,
    pub(crate) avoid: Vec<Bead>,
    pub(crate) standing: bool,
    /// Il peut contenir un liquide.
    pub(crate) full: bool,
    /// Masse de ce liquide (kg).
    pub(crate) liquid: f32,
    /// Direction du poids, dans le repère de l'objet.
    pub(crate) down: Vec3,
    pub(crate) gravity: f32,
    pub(crate) mass: f32,
    /// Masse volumique, quand la physique ne connaît pas la masse.
    pub(crate) density: Option<f32>,
    pub(crate) friction: f32,
    pub(crate) strength: f32,
    pub(crate) study: Pending,
}

type Picked = Result<Hold, String>;

enum Job {
    Running(JoinHandle<Picked>),
    /// Fait sur place : un navigateur n'a pas de fils.
    Done(Box<Picked>),
}

/// Un choix en cours.
struct Thought {
    job: Job,
    /// Départ, en ticks et à l'horloge.
    tick: u64,
    clock: Instant,
}

impl Thought {
    /// Peut-on lire le résultat ? Jamais avant [`THINK`]. Une partie jouée plus vite que
    /// l'horloge (essais, outils) attend le calcul ; un serveur qui suit l'horloge n'attend pas.
    fn ready(&self, tick: u64, dt: f32) -> bool {
        let thought = tick.saturating_sub(self.tick) as f32 * dt;
        if thought + 1e-4 < THINK {
            return false;
        }
        match &self.job {
            Job::Done(_) => true,
            Job::Running(job) => {
                job.is_finished() || self.clock.elapsed().as_secs_f32() < 0.5 * thought
            }
        }
    }
}

/// Main d'un personnage : son identifiant, `true` pour la gauche.
type Who = (u64, bool);

/// Choix en cours.
#[derive(Resource, Default)]
pub(crate) struct Picks {
    jobs: BTreeMap<Who, Thought>,
    /// Ticks des derniers départs.
    started: VecDeque<u64>,
    /// Résultats lisibles à ce tick, quand la partie est enregistrée ou rejouée.
    told: Option<Vec<Who>>,
}

impl Picks {
    /// Reste-t-il de la place pour réfléchir ? Compté en ticks, jamais selon la machine.
    pub(crate) fn room(world: &mut World, tick: u64, dt: f32) -> bool {
        let mut picks = world.get_resource_or_insert_with(Self::default);
        let window = (THINK / dt.max(1e-3)).ceil() as u64;
        while picks
            .started
            .front()
            .is_some_and(|t| *t > tick || tick - t >= window)
        {
            picks.started.pop_front();
        }
        if picks.started.len() >= TOGETHER {
            return false;
        }
        picks.started.push_back(tick);
        true
    }

    pub(crate) fn start(world: &mut World, (id, side): (u64, Side), tick: u64, pick: Pick) {
        let mut picks = world.get_resource_or_insert_with(Self::default);
        let job = if cfg!(target_arch = "wasm32") {
            Job::Done(Box::new(pick.run()))
        } else {
            Job::Running(std::thread::spawn(move || pick.run()))
        };
        let clock = Instant::now();
        let thought = Thought { job, tick, clock };
        picks.jobs.insert((id, side == Side::Left), thought);
    }

    /// Le résultat : `Ok(None)` s'il n'est pas prêt, `Err` si ce choix n'existe pas.
    pub(crate) fn take(
        world: &mut World,
        (id, side): (u64, Side),
        tick: u64,
        dt: f32,
    ) -> Result<Option<Picked>, ()> {
        let who = (id, side == Side::Left);
        let mut picks = world.get_resource_or_insert_with(Self::default);
        let thought = picks.jobs.get(&who).ok_or(())?;
        let ready = match &picks.told {
            Some(told) => told.contains(&who),
            None => thought.ready(tick, dt),
        };
        if !ready {
            return Ok(None);
        }
        let thought = picks.jobs.remove(&who).ok_or(())?;
        Ok(Some(match thought.job {
            Job::Done(picked) => *picked,
            Job::Running(job) => job
                .join()
                .unwrap_or_else(|_| Err("choix de la prise interrompu".to_owned())),
        }))
    }

    /// Fin du tick : la liste donnée par l'enregistrement ne vaut que pour lui.
    pub(crate) fn end_tick(world: &mut World) {
        if let Some(mut picks) = world.get_resource_mut::<Self>()
            && picks.told.is_some()
        {
            picks.told = None;
        }
    }

    /// Entrée d'une partie enregistrée : le tick où un choix est prêt dépend de la machine, il
    /// est donc noté comme une touche.
    pub(crate) fn read(world: &mut World) -> Option<Value> {
        let dt = world.get_resource::<FixedStep>()?.0;
        let tick = world.get_resource::<Tick>()?.0;
        let mut picks = world.get_resource_mut::<Self>()?;
        let ready: Vec<Who> = picks
            .jobs
            .iter()
            .filter(|(_, t)| t.ready(tick, dt))
            .map(|(who, _)| *who)
            .collect();
        picks.told = Some(ready.clone());
        (!ready.is_empty()).then(|| serde_json::json!(ready))
    }

    pub(crate) fn write(world: &mut World, value: &Value) -> Result<(), String> {
        let told = Option::<Vec<Who>>::deserialize(value).map_err(|e| e.to_string())?;
        world.get_resource_or_insert_with(Self::default).told = Some(told.unwrap_or_default());
        Ok(())
    }
}

impl Pick {
    fn run(self) -> Picked {
        let study = self.study.wait()?;
        let scale = self.scale;
        let mass = self.density.map_or(self.mass, |density| {
            (study.item.mesh.volume() * scale.powi(3) * density + self.liquid).max(0.001)
        });
        let floor = self.resting.then(|| {
            study
                .item
                .mesh
                .triangles()
                .iter()
                .flatten()
                .map(|p| self.seat.transform_point3(*p * scale).y)
                .fold(f32::INFINITY, f32::min)
        });
        let scene = Scene {
            side: self.side,
            shoulder: self.shoulder,
            item: self.seat,
            scale,
            floor,
            avoid: &self.avoid,
        };
        let level = self.level(study.item.hollow);
        let load = mass * self.gravity;
        let price = |p: &Plan, most: f32| {
            let mut extra = 0.0;
            if self.wanted.is_some_and(|w| w != p.grip) {
                // Un poignet un peu tordu vaut mieux qu'un marteau pris par la tête.
                extra += 3.0;
            }
            let support = force::support(&p.touches, self.friction, p.turn.inverse() * self.down);
            if support * force::strength(p.grip) * self.strength < 1.2 * load {
                // Trop faible pour ce poids : seulement s'il n'y a rien de mieux.
                extra += 30.0;
            }
            if extra < most && level {
                // Porté droit, le poignet doit rester à l'aise.
                let up = p.turn.inverse() * Vec3::Y;
                let along = Vec3::new(0.0, -0.1, -1.0).normalize();
                extra += 0.8 * rank::effort(rank::carried(Some(up), along), along);
            }
            extra + rank::cost(&scene, &self.shape, p, most - extra)
        };
        let mut best: Option<(f32, Plan)> = None;
        let allowed = study
            .plans
            .iter()
            .filter(|p| self.grip.is_none_or(|g| p.grip == g));
        for plan in allowed.flat_map(|p| study.around(p)) {
            let most = best.as_ref().map_or(f32::INFINITY, |b| b.0);
            let cost = price(&plan, most);
            if cost < most {
                best = Some((cost, plan));
            }
        }
        let Some((_, p)) = best else {
            let tried: Vec<String> = study.plans.iter().map(|p| label(p.grip)).collect();
            return Err(match self.grip {
                Some(g) if !tried.is_empty() => format!(
                    "prise « {} » impossible sur cet objet ; possibles : {}",
                    label(g),
                    unique(tried).join(", ")
                ),
                _ => "aucune prise : objet trop gros ou trop fin pour une main".to_owned(),
            });
        };
        let grip_of = |fingers| HandGrip {
            grip: p.grip,
            fingers: encode(fingers),
        };
        let long = p
            .touches
            .iter()
            .flat_map(|a| p.touches.iter().map(|b| a.at.distance(b.at)))
            .fold(0.0, f32::max);
        Ok(Hold {
            item: self.item,
            grip: p.grip,
            at: p.at * scale,
            turn: p.turn,
            open: grip_of(&p.open),
            closed: grip_of(&p.closed),
            touches: p.touches.clone(),
            length: (0.5 * long * scale).clamp(0.02, 0.08),
            mass,
            level,
            squeeze: Squeeze::default(),
            drift: Vec3::ZERO,
            settle: 0.0,
            carry: None,
            gentle: None,
            upright: false,
            last: None,
            quiet: None,
        })
    }

    /// Un récipient, un plateau ou ce qui se tenait debout reste droit une fois pris.
    fn level(&self, hollow: bool) -> bool {
        let vessel = self.wanted.is_none_or(|w| {
            matches!(
                w,
                Grip::LargeWrap
                    | Grip::SmallWrap
                    | Grip::LateralTripod
                    | Grip::Hook
                    | Grip::PrecisionDisk
                    | Grip::PlateEdge
                    | Grip::Tray
            )
        });
        self.full || (self.standing && (hollow || vessel))
    }
}
