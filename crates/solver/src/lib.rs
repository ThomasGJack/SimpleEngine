//! Solveur physique de SimpleEngine (phase 174) : corps rigides et leurs appuis.
//!
//! Le monde est coupé en groupes d'objets qui ne se touchent pas. Un groupe ([`Group`]) se résout
//! en entier sur un seul fil, tous sous-pas compris : ses données restent dans la mémoire proche
//! du processeur et aucun fil n'en attend un autre. Le résultat ne dépend donc pas du nombre de
//! fils.
//!
//! Méthode : petits pas et impulsions successives (« small steps », Macklin et coll. 2019), donc
//! élan exact dans les chocs. Chaque sous-pas ouvre les appuis en rendant l'enfoncement, avance
//! les corps, puis reprend les appuis sans enfoncement pour ne laisser aucune vitesse en trop.

pub use glam;

mod body;
mod contact;
mod joint;
mod lanes;
mod load;
mod sparse;

pub use body::{BodyInput, BodyOutput, Spin};
pub use contact::{ContactInput, ContactOutput, POINTS, PointInput, Softness};

pub use joint::{Axis, JointInput, JointOutput, Motor};

use body::{Ballast, Limits, Motion, advance, begin, finish, row, vec};
use contact::{Chunk, Pass};
use glam::Quat;
use joint::{Articulation, Beat, Phase};
use lanes::Lane;
use load::Loads;

/// Réglages d'un tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// Durée d'un sous-pas (s).
    pub substep: f32,
    /// Nombre de sous-pas.
    pub substeps: usize,
    /// Fermeté des contacts entre deux corps, puis contre un décor.
    pub softness: [Softness; 2],
    /// Vitesse la plus haute à laquelle un enfoncement se rend (m/s).
    pub max_push: f32,
    /// Vitesse la plus haute d'un corps (m/s).
    pub max_linear: f32,
    /// Rotation la plus rapide d'un corps (rad/s).
    pub max_angular: f32,
}

/// Des objets liés entre eux par leurs appuis, résolus ensemble. Se garde d'un tick à l'autre
/// pour ne rien réserver.
#[derive(Debug, Default)]
pub struct Group {
    /// Les corps ; le numéro 0 est le monde ([`Self::clear`] le pose).
    pub bodies: Vec<BodyInput>,
    /// Les appuis. Ceux qui se suivent sans partager de corps se résolvent quatre à la fois.
    pub contacts: Vec<ContactInput>,
    /// Les articulations.
    pub joints: Vec<JointInput>,
    articulation: Articulation,
    loads: Loads,
    motions: Vec<Motion>,
    ballast: Vec<Ballast>,
    chunks: Vec<Chunk>,
}

impl Group {
    /// Vide le groupe et y pose le monde.
    pub fn clear(&mut self) {
        self.bodies.clear();
        self.contacts.clear();
        self.joints.clear();
        self.bodies.push(BodyInput::default());
    }

    /// Résout le tick.
    pub fn solve(&mut self, settings: &Settings) {
        self.prepare(settings);
        let pass = Pass {
            inv_h: Lane::splat(1.0 / settings.substep),
            max_push: Lane::splat(settings.max_push),
        };
        let limits = Limits {
            linear: settings.max_linear,
            angular: settings.max_angular,
        };
        self.loads.find(&self.bodies, &self.contacts, &self.chunks);
        if !self.joints.is_empty() || !self.loads.list.is_empty() {
            return self.solve_joined(settings, &pass, limits);
        }
        for _ in 0..settings.substeps {
            begin(&mut self.motions, &mut self.ballast);
            for chunk in &mut self.chunks {
                chunk.solve::<true>(&mut self.motions, &pass);
            }
            advance(
                &mut self.motions,
                &mut self.ballast,
                settings.substep,
                limits,
            );
            for chunk in &mut self.chunks {
                chunk.solve::<false>(&mut self.motions, &pass);
                chunk.tally();
            }
            finish(&self.motions, &mut self.ballast);
        }
        for chunk in &mut self.chunks {
            chunk.bounce(&mut self.motions);
        }
    }

    /// Le même tick avec des articulations : elles forment un système résolu d'un coup, en
    /// alternance avec les appuis.
    fn solve_joined(&mut self, settings: &Settings, pass: &Pass, limits: Limits) {
        let Self {
            bodies,
            contacts,
            joints,
            articulation,
            loads,
            motions,
            ballast,
            chunks,
            ..
        } = self;
        let beat = Beat {
            h: f64::from(settings.substep),
            max_push: f64::from(settings.max_push),
        };
        let rounds = if chunks.is_empty() { 1 } else { 2 };
        articulation.prepare(bodies, joints, contacts, loads);
        for _ in 0..settings.substeps {
            // Les corps tournent sous leurs articulations : les appuis repartent de leurs propres
            // efforts, pas de la vitesse qu'ils avaient donnée.
            for b in ballast.iter_mut() {
                (b.warm_linear, b.warm_angular) = (Lane::ZERO, Lane::ZERO);
            }
            begin(motions, ballast);
            for chunk in chunks.iter() {
                chunk.warm(motions);
            }
            articulation.measure(bodies, joints, motions, beat, Phase::Move);
            articulation.press(
                contacts,
                loads,
                motions,
                settings.softness,
                beat,
                Phase::Move,
            );
            for _ in 0..rounds {
                for chunk in chunks.iter_mut() {
                    chunk.solve::<true>(motions, pass);
                }
                articulation.solve(
                    bodies,
                    joints,
                    motions,
                    ballast,
                    beat,
                    Phase::Move,
                    chunks,
                    loads,
                );
            }
            advance(motions, ballast, settings.substep, limits);
            articulation.measure(bodies, joints, motions, beat, Phase::Rest);
            articulation.press(
                contacts,
                loads,
                motions,
                settings.softness,
                beat,
                Phase::Rest,
            );
            for _ in 0..rounds {
                for chunk in chunks.iter_mut() {
                    chunk.solve::<false>(motions, pass);
                }
                articulation.solve(
                    bodies,
                    joints,
                    motions,
                    ballast,
                    beat,
                    Phase::Rest,
                    chunks,
                    loads,
                );
            }
            chunks.iter_mut().for_each(Chunk::tally);
        }
        for chunk in chunks.iter_mut() {
            chunk.bounce(motions);
        }
    }

    fn prepare(&mut self, settings: &Settings) {
        self.motions.clear();
        self.motions.extend(self.bodies.iter().map(|b| Motion {
            linear: row(b.linear),
            angular: row(b.angular),
            ..Motion::REST
        }));
        self.chunks.clear();
        let mut rest = self.contacts.as_slice();
        while !rest.is_empty() {
            let taken = separate(rest, &self.bodies);
            let (now, after) = rest.split_at(taken);
            rest = after;
            let mut four = [&now[0]; 4];
            for (slot, c) in four.iter_mut().zip(now) {
                *slot = c;
            }
            self.chunks.push(Chunk::new(
                &four[..taken],
                &self.bodies,
                &self.motions,
                settings.softness,
            ));
        }
        // Ce que les appuis portaient au tick précédent, mesuré sur les corps eux-mêmes.
        for chunk in &self.chunks {
            chunk.warm(&mut self.motions);
        }
        self.ballast.clear();
        for (m, b) in self.motions.iter_mut().zip(&self.bodies) {
            let (linear, angular) = (row(b.linear), row(b.angular));
            self.ballast.push(Ballast {
                linear_gain: row(b.linear_gain),
                angular_gain: row(b.angular_gain),
                free_linear: linear,
                free_angular: angular,
                warm_linear: m.linear - linear,
                warm_angular: m.angular - angular,
                spin: b.spin,
                fast_rotation: b.fast_rotation,
                hangs: false,
            });
            m.linear = linear;
            m.angular = angular;
        }
        for id in self.joints.iter().flat_map(|j| j.bodies) {
            self.ballast[id as usize].hangs = true;
        }
        for id in self.contacts.iter().flat_map(|c| c.bodies) {
            self.ballast[id as usize].hangs = false;
        }
    }

    /// Les efforts des articulations, dans l'ordre reçu.
    pub fn joints_out(&self) -> Vec<JointOutput> {
        self.articulation.outputs(self.joints.len())
    }

    /// Les corps à la fin du tick, dans l'ordre reçu.
    pub fn bodies_out(&self) -> impl Iterator<Item = BodyOutput> + '_ {
        self.motions.iter().map(|m| BodyOutput {
            linear: vec(m.linear),
            angular: vec(m.angular),
            shift: vec(m.shift),
            turn: Quat::from_array(m.turn.to_array()),
        })
    }

    /// Les efforts des appuis, dans l'ordre reçu.
    pub fn contacts_out(&self) -> impl Iterator<Item = ContactOutput> + '_ {
        self.chunks.iter().flat_map(Chunk::outputs)
    }
}

/// Combien des premiers appuis (quatre au plus) ne partagent aucun corps qui cède.
fn separate(contacts: &[ContactInput], bodies: &[BodyInput]) -> usize {
    let mut seen = [0u32; 8];
    let mut used = 0;
    for (n, c) in contacts.iter().take(4).enumerate() {
        for id in c.bodies {
            let b = &bodies[id as usize];
            if b.inv_mass == glam::Vec3::ZERO && b.inv_inertia == [0.0; 6] {
                continue;
            }
            if seen[..used].contains(&id) {
                return n;
            }
            seen[used] = id;
            used += 1;
        }
    }
    contacts.len().min(4)
}
