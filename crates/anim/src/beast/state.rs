//! Pas d'une bête d'après son seul déplacement : chaque sabot posé reste où il est jusqu'à ce
//! qu'il se lève.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use glam::{DVec3, Quat, Vec3};
use serde::{Deserialize, Serialize};

use super::gait::{self, Pace};
use super::{BeastBones, LegBones};

/// Plus long pas de calcul (s) : un galop de lapin fait huit foulées par seconde.
const LONGEST: f32 = 1.0 / 60.0;
/// Temps rejoué avant la première image d'une bête (s).
const ARRIVAL: f32 = 2.0;
/// Écart (en hauteurs de hanche) entre un sabot posé et sa hanche au-delà duquel il se lève.
const REACH: f32 = 0.66;
/// Écart qui fait replacer un pied à l'arrêt.
const UNEASY: f32 = 0.13;
/// Demi-longueur d'appui la plus longue, en hauteurs de hanche.
const HALF_STANCE: f32 = 0.5;

/// Ce que fait la bête : sa tête, ses oreilles et sa queue le montrent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    /// Rien de particulier.
    #[default]
    Calm,
    /// Elle broute, la tête au sol.
    Graze,
    /// Elle écoute, tête haute, oreilles dressées.
    Alert,
    /// Elle s'enfuit ou elle chasse.
    Run,
}

/// Où la bête est montrée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    /// Place de ses pieds.
    pub at: DVec3,
    /// Lacet (rad) ; à zéro elle regarde vers −Z.
    pub yaw: f32,
    /// Échelle.
    pub scale: f32,
}

/// Un pied en l'air.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Swing {
    from: DVec3,
    /// Où il va se poser.
    goal: DVec3,
    /// Part du vol faite.
    t: f32,
    /// Temps passé en l'air, et temps qui reste avant la pose (s).
    gone: f32,
    left: f32,
    /// Hauteur du sol où il va, et si elle a été relue en chemin.
    floor: f64,
    checked: bool,
}

/// Un pied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Foot {
    pub at: DVec3,
    swing: Option<Swing>,
    /// Il s'est déjà posé pour ce cycle.
    done: bool,
}

/// Pas, allure et humeur d'une bête à l'image montrée.
#[derive(Debug, Clone, PartialEq)]
pub struct BeastState {
    pub(super) bones: Arc<BeastBones>,
    pub(super) now: Shown,
    /// Vitesse au sol lissée (m/s) et vitesse de rotation (rad/s).
    velocity: Vec3,
    turn: f32,
    /// Vitesse verticale lissée (m/s).
    climb: f32,
    pub(super) phase: f32,
    pace: Pace,
    offsets: Vec<f32>,
    /// Part de la foulée où un pied porte, et foulées par seconde.
    cycle: (f32, f32),
    /// Durée de la dernière image (s).
    pause: f32,
    pub(super) feet: Vec<Foot>,
    /// Écart de hauteur du corps (m) et pente du sol sous lui (rad).
    pub(super) rise: f32,
    pub(super) pitch: f32,
    /// Part de galop, de trot, de tête au sol, d'écoute et de fuite (0 à 1).
    pub(super) gallop: f32,
    pub(super) trot: f32,
    pub(super) graze: f32,
    pub(super) alert: f32,
    pub(super) run: f32,
    /// Part de saut, et bête en l'air.
    pub(super) leap: f32,
    flying: bool,
    /// Temps vécu (s), décalé d'une bête à l'autre.
    pub(super) clock: f32,
    /// Changements d'allure : (avant, après, Froude).
    change: Option<(Pace, Pace, f32)>,
}

fn toward(value: &mut f32, target: f32, rate: f32, dt: f32) {
    *value += (target - *value) * (1.0 - (-rate * dt).exp());
}

/// Plus court chemin d'un moment du cycle à un autre.
fn around(from: f32, to: f32) -> f32 {
    (to - from + 0.5).rem_euclid(1.0) - 0.5
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

impl BeastState {
    /// Bête debout, les pieds sous elle. `seed` décale sa respiration et ses gestes.
    #[must_use]
    pub fn standing(bones: Arc<BeastBones>, now: Shown, seed: u64) -> Self {
        let pairs = (bones.shape.legs / 2) as usize;
        let mut state = Self {
            now,
            velocity: Vec3::ZERO,
            turn: 0.0,
            climb: 0.0,
            phase: 0.0,
            pace: Pace::Stand,
            offsets: (bones.legs.iter())
                .map(|l| gait::touch_down(Pace::Walk, pairs, l.pair, l.side > 0.0))
                .collect(),
            cycle: (1.0, 0.0),
            pause: 1.0 / 60.0,
            feet: Vec::new(),
            rise: 0.0,
            pitch: 0.0,
            gallop: 0.0,
            trot: 0.0,
            graze: 0.0,
            alert: 0.0,
            run: 0.0,
            leap: 0.0,
            flying: false,
            clock: (seed % 9973) as f32 * 0.37,
            change: None,
            bones,
        };
        state.feet = (state.bones.legs.iter())
            .map(|leg| Foot {
                at: state.under(leg, 0.0),
                swing: None,
                done: true,
            })
            .collect();
        state
    }

    /// Bête vue pour la première fois en `now`, à la vitesse `velocity` (m/s) : elle est déjà
    /// dans son allure et dans ce qu'elle fait, comme si on l'avait suivie jusque-là.
    #[must_use]
    pub fn arriving(
        bones: Arc<BeastBones>,
        now: Shown,
        (velocity, doing): (Vec3, Doing),
        seed: u64,
        ground: Option<&dyn Fn(DVec3) -> Option<f64>>,
    ) -> Self {
        let before = |ago: f32| Shown {
            at: now.at - (velocity * ago).as_dvec3(),
            ..now
        };
        let mut state = Self::standing(bones, before(ARRIVAL), seed);
        let steps = (ARRIVAL / LONGEST).ceil();
        for i in 1..=steps as u32 {
            let left = ARRIVAL * (1.0 - i as f32 / steps);
            state.advance(before(left), ARRIVAL / steps, doing, ground);
        }
        state
    }

    /// Hauteur de la hanche (m).
    #[must_use]
    pub fn hip(&self) -> f32 {
        self.bones.shape.leg_length() * self.now.scale
    }

    /// Allure du moment.
    #[must_use]
    pub fn pace(&self) -> Pace {
        if self.flying { Pace::Leap } else { self.pace }
    }

    /// Vitesse au sol (m/s).
    #[must_use]
    pub fn speed(&self) -> f32 {
        self.velocity.length()
    }

    pub(super) fn turn_rate(&self) -> f32 {
        self.turn
    }

    pub(super) fn climb(&self) -> f32 {
        self.climb
    }

    /// Dernier changement d'allure : avant, après, nombre de Froude. Rendu une seule fois.
    pub fn take_change(&mut self) -> Option<(Pace, Pace, f32)> {
        self.change.take()
    }

    /// Le pied `i` est posé.
    #[must_use]
    pub fn planted(&self, i: usize) -> bool {
        self.feet.get(i).is_some_and(|f| f.swing.is_none())
    }

    /// Appuis du pied `i` : celui qu'il tient, puis ceux du lever et de la pose, tels qu'ils sont
    /// sous le corps à ces deux instants, avec la part que chacun prend. Le corps va de l'un à
    /// l'autre sans à-coup, au lieu de tomber d'un cran quand la patte arrive au bout.
    pub(super) fn supports(&self, i: usize) -> (Option<DVec3>, [(DVec3, f32); 2]) {
        let foot = &self.feet[i];
        let (duty, rate) = self.cycle;
        let Some(s) = foot.swing else {
            if rate <= 0.0 {
                return (Some(foot.at), [(foot.at, 0.0); 2]);
            }
            let leg = &self.bones.legs[i];
            let local = (self.phase - self.offsets[i]).rem_euclid(1.0);
            let done = (local / duty).min(1.0);
            let level = |at: DVec3| at.with_y(foot.at.y);
            let touch = self.landing(leg, 0.0, (duty, rate));
            // Il se lèvera à la première image où sa part de foulée est passée.
            let images = ((duty - local).max(0.0) / (rate * self.pause)).ceil();
            let lift = foot.at - (self.velocity * images * self.pause).as_dvec3();
            let near = |t: f32| ease((t / 0.75).clamp(0.0, 1.0));
            let parts = [
                (lift, 1.0 - near(1.0 - done)),
                (level(touch), 1.0 - near(done)),
            ];
            return (Some(foot.at), parts);
        };
        let t = s.t.clamp(0.0, 1.0);
        let gone = (self.velocity * s.gone).as_dvec3();
        let left = (self.velocity * s.left).as_dvec3();
        let next = ease(t);
        (None, [(s.from + gone, 1.0 - next), (s.goal - left, next)])
    }

    /// Place du sabot `i`.
    #[must_use]
    pub fn hoof(&self, i: usize) -> Option<DVec3> {
        self.feet.get(i).map(|f| f.at)
    }

    /// Part du vol du pied `i` (0 posé).
    pub(super) fn swing(&self, i: usize) -> f32 {
        self.feet
            .get(i)
            .and_then(|f| f.swing)
            .map_or(0.0, |s| s.t.clamp(0.0, 1.0))
    }

    fn turned(&self, ahead: f32) -> Quat {
        Quat::from_rotation_y(self.now.yaw + self.turn * ahead)
    }

    /// Point du sol sous la hanche de `leg` dans `ahead` secondes, à la hauteur du corps.
    fn under(&self, leg: &LegBones, ahead: f32) -> DVec3 {
        let foot = leg.joints[3] * self.now.scale;
        self.now.at + (self.velocity * ahead + self.turned(ahead) * foot).as_dvec3()
    }

    /// Montre la bête à `next`, `dt` secondes plus tard. `ground` donne la hauteur du sol sous un
    /// point ; `None` pour une bête lointaine : ses pas suivent son allure, sans regarder le sol.
    pub fn step(
        &mut self,
        next: Shown,
        dt: f32,
        doing: Doing,
        ground: Option<&dyn Fn(DVec3) -> Option<f64>>,
    ) {
        let gone = next.at.distance(self.now.at) as f32;
        if dt <= 0.0 {
            return;
        }
        // Une image très longue ou une téléportation : on la retrouve debout.
        if dt > 0.4 || gone > 2.0 + 40.0 * dt || (next.scale - self.now.scale).abs() > 1e-3 {
            let (clock, bones) = (self.clock, Arc::clone(&self.bones));
            *self = Self::standing(bones, next, 0);
            self.clock = clock + dt;
            return;
        }
        let steps = (dt / LONGEST).ceil().max(1.0);
        let h = dt / steps;
        let from = self.now;
        let spin = (next.yaw - from.yaw + PI).rem_euclid(TAU) - PI;
        for i in 1..=steps as u32 {
            let t = i as f32 / steps;
            let shown = Shown {
                at: from.at.lerp(next.at, f64::from(t)),
                yaw: from.yaw + spin * t,
                scale: next.scale,
            };
            self.advance(shown, h, doing, ground);
        }
    }

    fn advance(
        &mut self,
        next: Shown,
        dt: f32,
        doing: Doing,
        ground: Option<&dyn Fn(DVec3) -> Option<f64>>,
    ) {
        let moved = (next.at - self.now.at).as_vec3();
        let keep = (-14.0 * dt).exp();
        let seen = moved.with_y(0.0) / dt;
        self.velocity = seen.lerp(self.velocity, keep);
        let spin = (next.yaw - self.now.yaw + PI).rem_euclid(TAU) - PI;
        self.turn = spin / dt + (self.turn - spin / dt) * keep;
        toward(&mut self.climb, moved.y / dt, 14.0, dt);
        self.now = next;
        self.clock += dt;
        let (hip, speed) = (self.hip(), self.velocity.length());
        let fr = gait::froude(speed, hip);
        let pace = gait::pace(fr, self.pace, self.bones.shape.hops);
        if pace != self.pace {
            self.change = Some((self.pace, pace, fr));
            self.pace = pace;
        }
        let is = |p: Pace| if pace == p { 1.0 } else { 0.0 };
        let hops = if self.bones.shape.hops {
            is(Pace::Leap)
        } else {
            0.0
        };
        toward(&mut self.gallop, f32::max(is(Pace::Gallop), hops), 5.0, dt);
        toward(&mut self.trot, is(Pace::Trot), 5.0, dt);
        let does = |d: Doing| if doing == d { 1.0 } else { 0.0 };
        // Une bête qui broute avance d'un pas ou deux sans relever la tête.
        let slow = 1.0 - ((fr - 0.02) / 0.1).clamp(0.0, 1.0);
        toward(&mut self.graze, does(Doing::Graze) * slow, 2.2, dt);
        toward(&mut self.alert, does(Doing::Alert), 6.0, dt);
        toward(&mut self.run, does(Doing::Run), 4.0, dt);
        self.fly(moved.y / dt, dt, ground);

        let rate = if pace == Pace::Stand {
            0.0
        } else {
            speed / gait::stride_length(fr, hip)
        };
        let duty = gait::duty(fr).min(2.0 * HALF_STANCE * hip * rate / speed.max(1e-3));
        self.cycle = (duty.max(0.05), rate);
        self.pause = dt.max(1e-4);
        self.phase = (self.phase + rate * dt).fract();
        let pairs = (self.bones.shape.legs / 2) as usize;
        let legs = Arc::clone(&self.bones);
        for (i, leg) in legs.legs.iter().enumerate() {
            // D'une allure à l'autre, chaque patte rattrape son nouveau rang sans reculer.
            let wanted = gait::touch_down(pace, pairs, leg.pair, leg.side > 0.0);
            let most = 0.35 * rate * dt;
            self.offsets[i] += around(self.offsets[i], wanted).clamp(-most, most);
            let local = (self.phase - self.offsets[i]).rem_euclid(1.0);
            match ground {
                Some(ground) => self.place_foot(i, leg, (local, duty, rate), dt, ground),
                None => self.sketch_foot(i, leg, (local, duty, rate)),
            }
        }
        self.settle(dt);
    }

    /// Saut : le corps a quitté le sol plus vite qu'une pente ne l'expliquerait.
    fn fly(&mut self, climb: f32, dt: f32, ground: Option<&dyn Fn(DVec3) -> Option<f64>>) {
        let hip = self.hip();
        if let Some(ground) = ground
            && (self.flying || climb.abs() > 1.2 + 0.7 * self.velocity.length())
        {
            let floor = ground(self.now.at + DVec3::Y * f64::from(0.3 * hip));
            let above = floor.map_or(f32::MAX, |y| (self.now.at.y - y) as f32);
            self.flying = above > 0.1 * hip;
        }
        toward(
            &mut self.leap,
            if self.flying { 1.0 } else { 0.0 },
            14.0,
            dt,
        );
    }

    /// Un pied de bête lointaine : sa place dépend du seul moment de la foulée.
    fn sketch_foot(&mut self, i: usize, leg: &LegBones, (local, duty, rate): (f32, f32, f32)) {
        let half = if rate > 0.0 {
            self.velocity * (0.5 * duty / rate)
        } else {
            Vec3::ZERO
        };
        let (along, swing) = if rate <= 0.0 {
            (0.0, None)
        } else if local < duty {
            (1.0 - 2.0 * local / duty, None)
        } else {
            let t = (local - duty) / (1.0 - duty);
            (2.0 * ease(t) - 1.0, Some(t))
        };
        let lift = swing.map_or(0.0, |t| self.lift() * (PI * t).sin());
        let at = self.under(leg, 0.0) + (half * along + Vec3::Y * lift).as_dvec3();
        self.feet[i] = Foot {
            at,
            swing: swing.map(|t| Swing {
                from: at,
                goal: at,
                t,
                gone: 0.0,
                left: 0.0,
                floor: self.now.at.y,
                checked: true,
            }),
            done: swing.is_none(),
        };
    }

    /// Hauteur d'un pied au milieu de son vol (m).
    fn lift(&self) -> f32 {
        let fr = gait::froude(self.velocity.length(), self.hip()).min(3.0);
        self.hip() * (0.09 + 0.05 * fr)
    }

    fn place_foot(
        &mut self,
        i: usize,
        leg: &LegBones,
        (local, duty, rate): (f32, f32, f32),
        dt: f32,
        ground: &dyn Fn(DVec3) -> Option<f64>,
    ) {
        let hip = self.hip();
        let reach = f64::from(0.5 * hip);
        let floor = |p: DVec3| ground(p + DVec3::Y * reach).unwrap_or(p.y);
        if self.flying {
            // En l'air : les avants se replient, les arrières s'étirent derrière.
            let tuck = self.under(leg, 0.0)
                + (self.turned(0.0) * Vec3::new(0.0, 0.42, 0.5 * leg.hind - 0.1) * hip).as_dvec3();
            let foot = &mut self.feet[i];
            foot.at += (self.velocity * dt).as_dvec3();
            foot.at = foot.at.lerp(tuck, f64::from(1.0 - (-12.0 * dt).exp()));
            foot.swing = Some(Swing {
                from: foot.at,
                goal: foot.at,
                t: 0.55,
                gone: 0.0,
                left: 0.0,
                floor: self.now.at.y,
                checked: false,
            });
            return;
        }
        let moving = rate > 0.0;
        let foot = self.feet[i];
        let neutral = self.under(leg, 0.0);
        let flat = |v: DVec3| v.with_y(0.0).length() as f32;
        let Some(mut swing) = foot.swing else {
            let away = flat(foot.at - neutral);
            if local < duty {
                self.feet[i].done = false;
            }
            let due = moving && local >= duty && local < 0.94 && !foot.done;
            let others = (0..self.feet.len()).filter(|j| *j != i && !self.planted(*j));
            let uneasy = !moving && away > UNEASY * hip && others.count() == 0;
            if due || uneasy || away > REACH * hip {
                let ahead = self.landing(leg, 0.0, (duty, rate));
                self.feet[i].swing = Some(Swing {
                    from: foot.at,
                    goal: ahead,
                    t: 0.0,
                    gone: 0.0,
                    left: 0.0,
                    floor: floor(ahead),
                    checked: false,
                });
            }
            return;
        };
        // À l'arrêt, un pas de replacement a sa propre durée.
        let time = if moving {
            ((1.0 - duty) / rate).clamp(0.05, 0.9)
        } else {
            0.32 * hip.sqrt()
        };
        // En marche, il se pose quand son tour revient : parti tard, il se presse, au lieu de
        // garder son retard à chaque foulée.
        let left = if !moving {
            (1.0 - swing.t) * time
        } else if local < 0.5 * duty {
            0.0
        } else {
            (1.0 - local) / rate
        };
        swing.t += ((1.0 - swing.t) * dt / left.max(1e-4)).min(2.0 * dt / time);
        swing.gone += dt;
        swing.left = ((1.0 - swing.t) / 2.0 * time).max(left - dt).max(0.0);
        let goal = self.landing(leg, swing.left, (duty, rate));
        if swing.t > 0.7 && !swing.checked {
            swing.checked = true;
            swing.floor = floor(goal);
        }
        let goal = goal.with_y(swing.floor);
        swing.goal = goal;
        let foot = &mut self.feet[i];
        if swing.t >= 1.0 {
            *foot = Foot {
                at: goal,
                swing: None,
                done: true,
            };
            return;
        }
        foot.swing = Some(swing);
        foot.at = swing.from.lerp(goal, f64::from(ease(swing.t)));
        let lift = self.lift();
        self.feet[i].at.y += f64::from(lift * (PI * swing.t).sin());
    }

    /// Où le pied se posera dans `left` secondes : en avant de la hanche, pour que l'appui soit
    /// centré sous elle.
    fn landing(&self, leg: &LegBones, left: f32, (duty, rate): (f32, f32)) -> DVec3 {
        let ahead = if rate > 0.0 {
            (self.velocity * (0.5 * duty / rate)).clamp_length_max(HALF_STANCE * self.hip())
        } else {
            Vec3::ZERO
        };
        self.under(leg, left) + ahead.as_dvec3()
    }

    /// Le corps suit le sol sous ses pieds ; la pose le baisse ensuite pour que chaque appui
    /// touche.
    fn settle(&mut self, dt: f32) {
        let hip = self.hip();
        let mut sum = 0.0;
        let (mut front, mut behind) = (Vec3::ZERO, Vec3::ZERO);
        for (foot, leg) in self.feet.iter().zip(&self.bones.legs) {
            let floor = foot.swing.map_or(foot.at.y, |s| s.floor);
            let level = (floor - self.now.at.y) as f32;
            sum += level;
            let end = if leg.hind > 0.5 {
                &mut behind
            } else {
                &mut front
            };
            *end += Vec3::new(level, leg.joints[3].z * self.now.scale, 1.0);
        }
        let mean = sum / self.feet.len().max(1) as f32;
        toward(
            &mut self.rise,
            (mean - 0.02 * hip) * (1.0 - self.leap),
            9.0,
            dt,
        );
        let slope = if front.z > 0.0 && behind.z > 0.0 {
            let (a, b) = (front / front.z, behind / behind.z);
            ((a.x - b.x) / (b.y - a.y).max(1e-3))
                .atan()
                .clamp(-0.6, 0.6)
        } else {
            0.0
        };
        toward(&mut self.pitch, slope, 8.0, dt);
    }
}
