//! Ordinateur de bord : décoller, se mettre en orbite, rejoindre une station, s'amarrer, rentrer.
//!
//! Il ne fait qu'appuyer sur les commandes d'un pilote ([`Controls`]) : rien n'est téléporté.

use std::f64::consts::{PI, TAU};

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::kepler::{Motion, Orbit, circular_speed, lambert, propagate};
use crate::ship::{Controls, Hold, ShipPlan, ShipState};
use crate::sky::{Body, Sky};

/// Ce qu'on demande à l'ordinateur de bord.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Goal {
    /// Rien : le pilote a les commandes.
    #[default]
    None,
    /// Orbite ronde à cette altitude (m).
    Orbit {
        /// Altitude (m).
        altitude: f64,
    },
    /// Rejoint un autre vaisseau et s'y amarre.
    Dock {
        /// Identifiant de l'entité visée.
        target: u64,
    },
    /// Freine, traverse l'air et se pose.
    Land,
}

/// Étape en cours.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Phase {
    /// Pas commencé.
    #[default]
    Start,
    /// Attend le bon moment pour décoller.
    Wait,
    /// Monte en se penchant peu à peu.
    Climb,
    /// Moteur coupé jusqu'au point le plus haut.
    Coast,
    /// Arrondit l'orbite.
    Circle,
    /// Attend, sur son orbite, l'instant (s) de partir vers la cible.
    Phasing {
        /// Instant du départ.
        depart: f64,
        /// Instant de l'arrivée.
        arrive: f64,
    },
    /// Se met sur la trajectoire de rencontre.
    Transfer {
        /// Instant de l'arrivée.
        arrive: f64,
    },
    /// Vole vers la rencontre, moteur coupé.
    Meet {
        /// Instant de l'arrivée.
        arrive: f64,
    },
    /// Approche finale, face à l'amarre.
    Approach,
    /// Freine pour quitter l'orbite.
    Deorbit,
    /// Traverse l'air, base en avant.
    Entry,
    /// Freine au moteur au-dessus du sol.
    Brake,
    /// Terminé.
    Done,
    /// Impossible.
    Failed,
}

/// Ordinateur de bord d'un vaisseau.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pilot {
    /// Demande.
    pub goal: Goal,
    /// Étape.
    pub phase: Phase,
    /// Pourquoi la demande a échoué.
    pub trouble: Option<String>,
}

/// Vaisseau visé, ramené au même astre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    /// Mouvement de son centre de masse.
    pub motion: Motion,
    /// Position de son amarre.
    pub port: DVec3,
    /// Direction (unitaire) dans laquelle elle s'ouvre.
    pub facing: DVec3,
}

/// Distance (m) à l'amarre où l'approche s'aligne.
const GATE: f64 = 12.0;
/// Accélération (m/s²) que l'ordinateur de bord ne dépasse pas en montant.
const COMFORT: f64 = 40.0;

/// Ce que l'ordinateur sait à cet instant.
struct View<'a> {
    body: &'a Body,
    plan: &'a ShipPlan,
    state: &'a ShipState,
    mass: f64,
    now: f64,
    dt: f64,
    /// Hauteur des pieds au-dessus du sol (m).
    height: f64,
}

impl View<'_> {
    fn mu(&self) -> f64 {
        self.body.mu()
    }

    fn up(&self) -> DVec3 {
        self.state.motion.position.normalize_or(DVec3::Y)
    }

    fn thrust(&self) -> f64 {
        self.plan.stages[self.state.dropped].thrust
    }

    fn orbit(&self) -> Orbit {
        Orbit::of(self.mu(), &self.state.motion, self.now)
    }

    /// Donne au vaisseau la vitesse qui lui manque. `true` quand il ne manque presque rien.
    fn burn(&self, missing: DVec3, controls: &mut Controls) -> bool {
        let speed = missing.length();
        // En dessous, les petits propulseurs finissent sans tourner le vaisseau.
        let small = self.plan.thrusters / self.mass;
        if speed < (4.0 * small).max(0.2) && self.plan.thrusters > 0.0 {
            controls.hold = Hold::Steady;
            controls.slide = self.slide(missing / self.dt.max(0.5), small);
            return speed < 0.05;
        }
        controls.hold = Hold::Heading;
        controls.heading = missing;
        let nose = self.state.attitude * DVec3::Y;
        if nose.angle_between(missing) < 3f64.to_radians() {
            let acceleration = self.thrust() / self.mass;
            controls.throttle = (speed / (acceleration * self.dt.max(0.5))).clamp(0.02, 1.0);
        }
        speed < 0.05
    }

    /// Commande des petits propulseurs pour l'accélération `wanted` (axes fixes).
    fn slide(&self, wanted: DVec3, available: f64) -> DVec3 {
        let local = self.state.attitude.inverse() * wanted / available.max(1e-9);
        local / local.abs().max_element().max(1.0)
    }
}

impl Pilot {
    /// Nouvelle demande.
    #[must_use]
    pub fn new(goal: Goal) -> Self {
        Self {
            goal,
            ..Self::default()
        }
    }

    /// La demande est remplie ou abandonnée.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.goal == Goal::None || matches!(self.phase, Phase::Done | Phase::Failed)
    }

    fn fail(&mut self, why: impl Into<String>) {
        self.phase = Phase::Failed;
        self.trouble = Some(why.into());
    }

    /// Commandes à donner pour ce pas. `ground` : altitude du sol sous le vaisseau ; `target` :
    /// le vaisseau visé par [`Goal::Dock`].
    pub fn fly(
        &mut self,
        sky: &Sky,
        plan: &ShipPlan,
        state: &ShipState,
        target: Option<&Target>,
        ground: f64,
        (now, dt): (f64, f64),
    ) -> Controls {
        let mut controls = Controls {
            hold: Hold::Steady,
            ..Controls::default()
        };
        let Some(body) = sky.find(&state.body).map(|i| &sky.bodies()[i]) else {
            return controls;
        };
        if self.is_idle() {
            return controls;
        }
        let half = plan.length(state) / 2.0;
        let view = View {
            body,
            plan,
            state,
            mass: plan.mass(state),
            now,
            dt,
            height: state.motion.position.length() - body.radius - half - ground,
        };
        // Réservoir vide : l'étage suivant prend le relais.
        if state.fuel.get(state.dropped).is_some_and(|f| *f <= 0.0) && !state.separating {
            if state.dropped + 1 < plan.stages.len() {
                controls.separate = true;
                return controls;
            }
            if !matches!(self.phase, Phase::Entry | Phase::Approach) {
                self.fail("plus de carburant");
                return controls;
            }
        }
        match self.goal {
            Goal::None => {}
            Goal::Orbit { altitude } => self.enter_orbit(&view, altitude, &mut controls),
            Goal::Dock { .. } => match target {
                Some(target) => self.join_target(&view, target, &mut controls),
                None => self.fail("la cible n'existe plus ou tourne autour d'un autre astre"),
            },
            Goal::Land => self.come_down(&view, &mut controls),
        }
        controls
    }

    /// Montée puis mise en orbite ronde.
    fn enter_orbit(&mut self, view: &View<'_>, altitude: f64, controls: &mut Controls) {
        let radius = view.body.radius + altitude;
        match self.phase {
            Phase::Start | Phase::Wait => {
                self.phase = if view.state.landed || view.height < altitude * 0.5 {
                    Phase::Climb
                } else {
                    Phase::Circle
                };
            }
            Phase::Climb => {
                let orbit = view.orbit();
                let high = orbit.highest().unwrap_or(f64::INFINITY);
                if high >= radius {
                    self.phase = Phase::Coast;
                    return;
                }
                let up = view.up();
                let east = DVec3::Y.cross(up).normalize_or(DVec3::X);
                let thin = view
                    .body
                    .air
                    .map_or(1_000.0, |a| a.scale * 12.0)
                    .min(altitude * 0.6);
                // Droit jusqu'à dégager la tour, puis de plus en plus couché avec l'altitude.
                let part = ((view.height - 300.0).max(0.0) / thin).min(1.0);
                let mut tilt = part.powf(0.45) * 88f64.to_radians();
                // Couché trop tôt, il retombe : le nez remonte si la montée faiblit.
                let climb = view.state.motion.velocity.dot(up);
                if part >= 1.0 {
                    tilt -= ((60.0 - climb) / 400.0).clamp(-0.1, 0.5);
                }
                controls.hold = Hold::Heading;
                controls.heading = up * tilt.cos() + east * tilt.sin();
                let strongest = view.thrust() / view.mass;
                let near = ((radius - high) / 20_000.0).clamp(0.05, 1.0);
                controls.throttle = (COMFORT / strongest).min(1.0) * near;
            }
            Phase::Coast => {
                let m = &view.state.motion;
                let speed = circular_speed(view.mu(), m.position.length());
                let missing = view.level(speed) - m.velocity;
                let burn = missing.length() * view.mass / view.thrust().max(1.0);
                let climb = m.velocity.dot(view.up());
                let fall = view.mu() / m.position.length_squared()
                    - m.velocity.length_squared() / m.position.length();
                let to_top = climb / fall.max(0.05);
                controls.hold = Hold::Heading;
                controls.heading = view.level(1.0);
                if to_top <= burn / 2.0 + view.dt {
                    self.phase = Phase::Circle;
                }
            }
            Phase::Circle => {
                let r = view.state.motion.position.length();
                // Une petite pente ramène à l'altitude demandée pendant la poussée.
                let climb = ((radius - r) / 200.0).clamp(-40.0, 40.0);
                let missing = view.level(circular_speed(view.mu(), r)) + view.up() * climb
                    - view.state.motion.velocity;
                let done = view.burn(missing, controls);
                if done && (radius - r).abs() < 500.0 {
                    self.phase = Phase::Done;
                }
            }
            _ => self.phase = Phase::Start,
        }
    }

    /// Rencontre et amarrage.
    fn join_target(&mut self, view: &View<'_>, target: &Target, controls: &mut Controls) {
        let me = &view.state.motion;
        let mu = view.mu();
        match self.phase {
            Phase::Start | Phase::Wait => {
                if view.state.landed {
                    self.phase = Phase::Wait;
                    let plane = target
                        .motion
                        .position
                        .cross(target.motion.velocity)
                        .normalize();
                    // Décollage quand le plan de l'orbite visée passe au-dessus, sinon tout de
                    // suite si elle est presque dans l'équateur.
                    let off = view.up().dot(plane).asin().to_degrees().abs();
                    let tilt = plane.y.abs().acos().to_degrees();
                    let latitude = view.up().y.asin().to_degrees().abs();
                    if off < 0.5 || tilt < 1.0 && latitude < 6.0 {
                        self.phase = Phase::Climb;
                    } else if latitude > tilt.min(180.0 - tilt) + 0.5 {
                        self.fail(format!(
                            "l'orbite visée ({tilt:.1}° d'inclinaison) ne passe jamais au-dessus de {latitude:.1}° de latitude"
                        ));
                    }
                } else if view.height < 100_000.0 {
                    self.phase = Phase::Climb;
                } else {
                    self.plan_transfer(view, target);
                }
            }
            Phase::Climb | Phase::Coast | Phase::Circle => {
                // Une orbite d'attente plus basse : on tourne plus vite que la cible et on la
                // rattrape.
                let wanted = target.motion.position.length() - view.body.radius;
                let floor = view.body.air.map_or(20_000.0, |a| a.top * 1.3);
                self.enter_orbit(view, (wanted * 0.6).max(floor).min(wanted), controls);
                if self.phase == Phase::Done {
                    self.plan_transfer(view, target);
                }
            }
            Phase::Phasing { depart, arrive } => {
                controls.hold = Hold::Prograde;
                if view.now >= depart {
                    self.phase = Phase::Transfer { arrive };
                }
            }
            Phase::Transfer { arrive } => {
                let left = arrive - view.now;
                let there = propagate(mu, target.motion, left).position;
                let around = me.position.cross(me.velocity);
                let Some(v) = lambert(mu, me.position, there, left, around) else {
                    self.phase = Phase::Start;
                    return;
                };
                if view.burn(v - me.velocity, controls) {
                    self.phase = Phase::Meet { arrive };
                }
            }
            Phase::Meet { arrive } => {
                let relative = target.motion.velocity - me.velocity;
                let gap = (target.motion.position - me.position).length();
                let braking = relative.length() * view.mass / view.thrust().max(1.0);
                controls.hold = Hold::Heading;
                controls.heading = relative;
                if arrive - view.now <= braking / 2.0 + 5.0 || gap < 2_000.0 {
                    self.phase = Phase::Approach;
                }
            }
            Phase::Approach => self.approach(view, target, controls),
            _ => self.phase = Phase::Start,
        }
    }

    /// Cherche le départ et la durée qui coûtent le moins.
    fn plan_transfer(&mut self, view: &View<'_>, target: &Target) {
        let mu = view.mu();
        let me = view.state.motion;
        let around = me.position.cross(me.velocity);
        let turn = view.orbit().period(mu).unwrap_or(6_000.0);
        let floor = view.body.radius + view.body.air.map_or(10_000.0, |a| a.top);
        let mut best: Option<(f64, f64, f64)> = None;
        // Deux orbites voisines se retrouvent face à face au bout de plusieurs tours.
        for i in 0..240 {
            let depart = 60.0 + f64::from(i) * turn / 12.0;
            let from = propagate(mu, me, depart);
            for k in 0..18 {
                let flight = turn * (0.15 + 0.05 * f64::from(k));
                let to = propagate(mu, target.motion, depart + flight);
                let Some(v) = lambert(mu, from.position, to.position, flight, around) else {
                    continue;
                };
                let leaving = Motion {
                    position: from.position,
                    velocity: v,
                };
                if Orbit::of(mu, &leaving, 0.0).lowest() < floor {
                    continue;
                }
                let end = propagate(mu, leaving, flight).velocity;
                // Attendre coûte un peu : 5 m/s par tour.
                let cost =
                    v.distance(from.velocity) + end.distance(to.velocity) + 5.0 * depart / turn;
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, depart, flight));
                }
            }
        }
        let budget = view.plan.delta_v(view.state);
        match best {
            Some((cost, depart, flight)) if cost < budget => {
                self.phase = Phase::Phasing {
                    depart: view.now + depart,
                    arrive: view.now + depart + flight,
                };
            }
            Some((cost, ..)) => self.fail(format!(
                "la rencontre demande {cost:.0} m/s et il en reste {budget:.0}"
            )),
            None => self.fail("aucune trajectoire de rencontre trouvée"),
        }
    }

    /// Du voisinage de la cible jusqu'au contact, vitesse relative toujours sous contrôle.
    fn approach(&mut self, view: &View<'_>, target: &Target, controls: &mut Controls) {
        let me = &view.state.motion;
        // Trop lourd pour ses petits propulseurs : l'étage du bas a fini son travail, si le
        // reste sait encore rentrer.
        let clumsy = view.plan.thrusters > 0.0 && view.plan.thrusters / view.mass < 0.1;
        if clumsy && view.state.dropped + 1 < view.plan.stages.len() {
            let mut lighter = view.state.clone();
            lighter.dropped += 1;
            let around = (view.mu() / me.position.length()).sqrt();
            let share = if view.body.air.is_some() { 0.15 } else { 2.2 };
            if view.plan.delta_v(&lighter) > 100.0 + share * around {
                controls.separate = !view.state.separating;
            }
        }
        let nose = view.state.attitude * DVec3::Y;
        let half = view.plan.length(view.state) / 2.0;
        let small = (view.plan.thrusters / view.mass).max(1e-3);
        let drifting = me.velocity - target.motion.velocity;
        let gap = target.port - me.position;
        if gap.length() > 150.0 {
            // Loin : vitesse d'approche d'où l'on s'arrête encore avec les petits propulseurs.
            let goal = target.port + target.facing * (half + GATE) - me.position;
            let speed = (0.6 * small * goal.length())
                .sqrt()
                .min(goal.length() / 20.0)
                .min(40.0);
            let missing = goal.normalize_or_zero() * speed - drifting;
            if missing.length() > 6.0 * small.max(0.5) {
                view.burn(missing, controls);
            } else {
                controls.hold = Hold::Heading;
                controls.heading = -target.facing;
                controls.slide = view.slide(missing, small);
            }
            return;
        }
        controls.hold = Hold::Heading;
        controls.heading = -target.facing;
        // Dans l'axe de l'amarre d'abord, puis tout droit.
        let tip = me.position + nose * half;
        let from_port = tip - target.port;
        let along = from_port.dot(target.facing);
        let aside = from_port - target.facing * along;
        let aligned = nose.angle_between(-target.facing) < 2f64.to_radians();
        let straight = aside.length() < 0.05 + 0.03 * along.max(0.0) && aligned && along > 0.0;
        let depth = if straight { 0.0 } else { GATE };
        let mut goal = target.facing * (depth - along) - aside;
        if along < 0.5 * GATE && !straight {
            // Du mauvais côté : recule d'abord, sans glisser contre la coque.
            goal = target.facing * (GATE - along) - aside * 0.2;
        }
        let limit = (0.5 * small * goal.length()).sqrt().min(1.5);
        let limit = if straight {
            limit.clamp(0.12, 0.6)
        } else {
            limit
        };
        let missing = goal.normalize_or_zero() * limit.min(goal.length().max(0.1)) - drifting;
        controls.slide = view.slide(missing * 2.0, small);
    }

    /// Retour au sol.
    fn come_down(&mut self, view: &View<'_>, controls: &mut Controls) {
        let me = &view.state.motion;
        let carried = view.body.surface_velocity(me.position);
        let sinking = me.velocity - carried;
        let top = view.body.air.map_or(0.0, |a| a.top);
        // Point le plus bas voulu : dans l'air dense, ou sous le sol sans air.
        let low = view.body.radius + if top > 0.0 { top * 0.25 } else { -20_000.0 };
        match self.phase {
            Phase::Start => {
                let orbit = view.orbit();
                let falling = orbit.eccentricity < 1.0 && orbit.lowest() <= low;
                self.phase = if view.state.landed {
                    Phase::Done
                } else if view.height > top && !falling {
                    Phase::Deorbit
                } else {
                    Phase::Entry
                };
            }
            Phase::Deorbit => {
                let orbit = view.orbit();
                if orbit.eccentricity < 1.0 && orbit.lowest() <= low {
                    self.phase = Phase::Entry;
                    return;
                }
                controls.hold = Hold::Retrograde;
                let nose = view.state.attitude * DVec3::Y;
                if nose.angle_between(-me.velocity) < 3f64.to_radians() {
                    let left = ((orbit.lowest() - low) / 50_000.0).clamp(0.05, 1.0);
                    controls.throttle = left;
                }
            }
            Phase::Entry => {
                // Dans l'air : base en avant, et il ne reste que l'étage du haut, celui du bouclier.
                controls.hold = Hold::Heading;
                controls.heading = -sinking;
                if view.height < top && view.state.dropped + 1 < view.plan.stages.len() {
                    controls.separate = !view.state.separating;
                    return;
                }
                if view.height <= view.braking_height(sinking) {
                    self.phase = Phase::Brake;
                }
            }
            Phase::Brake => {
                if view.state.landed {
                    self.phase = Phase::Done;
                    return;
                }
                let up = view.up();
                let pull = view.mu() / me.position.length_squared();
                let strongest = view.thrust() / view.mass;
                // Vitesse d'où l'on s'arrête encore au sol avec 70 % de la poussée.
                let spare = (0.7 * strongest - pull).max(0.5);
                let allowed = (2.0 * spare * (view.height - 1.0).max(0.0)).sqrt().max(1.0);
                let fall = -sinking.dot(up);
                let aside = sinking + up * fall;
                let wanted = up * (pull + (fall - allowed) / 0.4) - aside * 1.2;
                let nose = view.state.attitude * DVec3::Y;
                // Jamais couché : au plus 20° près du sol.
                let lean = aside.length() / 4.0 * 1.2;
                let steep = up * (pull + (fall - allowed).max(0.0) / 0.4)
                    - aside.normalize_or_zero() * lean.min(pull * 0.36);
                controls.hold = Hold::Heading;
                controls.heading = if fall > 60.0 { -sinking } else { steep };
                controls.throttle = (wanted.dot(nose) / strongest).clamp(0.0, 1.0);
            }
            Phase::Done | Phase::Failed => {}
            _ => self.phase = Phase::Start,
        }
    }
}

impl View<'_> {
    /// Vitesse horizontale de norme `speed`, dans le sens du vol.
    fn level(&self, speed: f64) -> DVec3 {
        let up = self.up();
        let v = self.state.motion.velocity;
        (v - up * v.dot(up)).normalize_or(DVec3::Y.cross(up)) * speed
    }

    /// Hauteur (m) où il faut commencer à freiner au moteur.
    fn braking_height(&self, sinking: DVec3) -> f64 {
        let strongest = 0.7 * self.thrust() / self.mass;
        let pull = self.mu() / self.state.motion.position.length_squared();
        // L'air a déjà freiné la chute jusqu'à sa vitesse limite avant le sol.
        let speed = self.body.air.map_or(sinking.length(), |air| {
            let area = PI * self.plan.width.powi(2) / 4.0;
            let drag = 0.5 * air.density_at(0.0) * self.plan.blunt * area / self.mass;
            sinking.length().min((pull / drag.max(1e-12)).sqrt() * 1.2)
        });
        let turning = (PI / self.plan.turning.to_radians().max(1e-6))
            .sqrt()
            .min(TAU);
        if strongest <= pull {
            return f64::INFINITY;
        }
        speed * speed / (2.0 * (strongest - pull)) * 1.15 + speed * turning * 0.3 + 20.0
    }
}

/// Amarre d'un vaisseau : son nez.
#[must_use]
pub fn port(plan: &ShipPlan, state: &ShipState) -> (DVec3, DVec3) {
    let nose = state.attitude * DVec3::Y;
    (
        state.motion.position + nose * (plan.length(state) / 2.0),
        nose,
    )
}

/// Deux vaisseaux se tiennent-ils ? Écart des amarres (m), angle (degrés), vitesse relative.
#[must_use]
pub fn latches(gap: f64, angle: f64, speed: f64) -> bool {
    gap < 0.3 && angle < 5.0 && speed < 0.8
}

/// Vitesse commune (m/s) de deux vaisseaux qui s'amarrent : la quantité de mouvement reste.
#[must_use]
pub fn joined_velocity(a: (f64, DVec3), b: (f64, DVec3)) -> DVec3 {
    (a.1 * a.0 + b.1 * b.0) / (a.0 + b.0)
}

/// Étapes du voyage qui supportent un pas de temps long (s) : le moteur est coupé et rien n'est
/// proche.
#[must_use]
pub fn longest_step(pilot: &Pilot, now: f64) -> f64 {
    match pilot.phase {
        Phase::Phasing { depart, .. } => (depart - now - 30.0).clamp(0.05, 60.0),
        Phase::Meet { arrive } => ((arrive - now - 120.0) / 2.0).clamp(0.05, 60.0),
        _ => 0.05,
    }
}

impl Sky {
    /// Mouvement de `motion`, donné autour de `from`, vu de l'astre `to`.
    #[must_use]
    pub fn seen_from(&self, motion: &Motion, from: usize, to: usize, time: f64) -> Motion {
        if from == to {
            return *motion;
        }
        let all = self.motions(time);
        Motion {
            position: motion.position + (all[from].position - all[to].position),
            velocity: motion.velocity + (all[from].velocity - all[to].velocity),
        }
    }
}
