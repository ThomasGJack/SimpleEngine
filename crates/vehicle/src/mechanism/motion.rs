//! Poses des pièces mécaniques, calculées à chaque image. Rien n'est enregistré ni envoyé sur le
//! réseau : tout se déduit du régime, du rapport, du braquage et de la hauteur des roues.
//!
//! Conventions : la marche avant fait tourner roues et vilebrequin dans le sens négatif autour de
//! +X ; les angles gardés ici sont positifs en marche avant.

use std::f64::consts::TAU;

use glam::{Mat3, Mat4, Quat, Vec3};

use super::names::{Cams, Link, Part, Pedal};
use super::rig::{Item, Rig};
use super::works::GearPlan;
use super::works::build::LINKS;
use super::works::plan::{BALLS, SATELLITE_TEETH, SIDE_TEETH, ball_ratio, cage_ratio};
use crate::damage::details::STEERING_RATIO;
use crate::equipment::{Gearbox, VehicleEquipment, Wipers, share};
use crate::lights::Turn;
use crate::mechanics::Faults;
use crate::real::RealCarParams;
use crate::real::engine::RPM;
use crate::real::engine::{gear_count, gears};

/// Levée des soupapes (m), celle des cames dessinées.
const LIFT: f32 = 0.0088;
/// Angle du vilebrequin où la soupape est la plus ouverte, après l'allumage (rad).
const PEAK: [f64; 2] = [470.0 * TAU / 360.0, 250.0 * TAU / 360.0];
/// Tours du turbo pour un tour de vilebrequin, pleins gaz.
const TURBO: f64 = 37.0;
/// Bascule du moteur pleins gaz en première (rad), mesurée sur un vrai moteur en travers.
const ROCK: f32 = 0.047;
/// Tremblement du moteur au ralenti (rad).
const SHAKE: f32 = 0.0026;
/// Moteur sur ses silentblocs : pulsation propre (rad/s) et amortissement (part du critique),
/// ceux de la voiture de référence (7 kg·m² sur 4 000 N·m/rad).
const MOUNT: (f32, f32) = (23.9, 0.14);
/// Bascule (rad) par N·m de couple du moteur au point mort : un coup de gaz franc penche le bloc
/// de 2,5 à 3°, comme sur la vidéo de référence (le calcul 17, plus raide, en donne 2,3 à 3,2).
const TILT: f32 = 1.0 / 3200.0;
/// Angle (part de l'écart entre deux dents ou deux rayons) au-delà duquel une pièce qui tourne se
/// montre brouillée : plus loin, l'œil la verrait tourner à l'envers.
const BLURRED: f64 = 0.3;
/// Balayage d'un essuie-glace (rad).
const SWEEP: (f32, f32) = (1.42, 1.75);

/// Ce que fait la voiture à cette image.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drive {
    /// Moteur en marche.
    pub running: bool,
    /// Régime (tr/min).
    pub rpm: f32,
    /// Pédales (0 à 1).
    pub gas: f32,
    /// Frein.
    pub brake: f32,
    /// Embrayage : 1 enfoncé.
    pub clutch: f32,
    /// Rapport engagé : −1, 0 ou 1 à 8.
    pub gear: i8,
    /// Braquage des roues avant (rad, positif à gauche).
    pub steer: f32,
    /// Tour de chaque roue depuis l'image d'avant (rad, positif en marche avant).
    pub rolled: [f32; 4],
    /// Clignotants.
    pub turn: Turn,
    /// Pannes, et part de cylindres morts.
    pub faults: Faults,
    /// Part des cylindres qui n'allument plus (0 à 1).
    pub dead: f32,
    /// Inertie du moteur (kg·m²) : débrayé, ses à-coups le font basculer sur ses supports.
    pub inertia: f32,
    /// Pluie sur le pare-brise (mm/h).
    pub rain: f32,
}

/// Aspect d'une pièce selon sa vitesse à l'image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Blur {
    /// Nette.
    #[default]
    Sharp,
    /// Tourne trop vite : volume de révolution.
    Swept,
    /// Va et vient trop vite : plusieurs positions fondues.
    Ghost,
}

/// Tour de chaque arbre depuis l'image d'avant (rad).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Step {
    crank: f64,
    input: f64,
    counter: f64,
    output: f64,
    wheel: f64,
    fan: f64,
    turbo: f64,
}

/// Un bras d'essuie-glace qui balaie.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sweep {
    /// Pied du bras.
    pub pivot: Vec3,
    /// Axe autour duquel il monte.
    pub axis: Vec3,
    /// Du pied au bout, au repos.
    pub arm: Vec3,
    /// Angle le plus grand (rad).
    pub most: f32,
    /// Où il en est de son aller-retour (0 à 1).
    pub turn: f32,
    /// Allers-retours par seconde.
    pub speed: f32,
}

/// Ce qui entoure la mécanique, dans le repère du modèle : où un point au repos se trouve
/// maintenant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Around {
    /// Porte-moyeux : hauteur et braquage, sans le tour de la roue.
    pub hubs: [Mat4; 4],
    /// Capot.
    pub hood: Mat4,
    /// Coffre.
    pub trunk: Mat4,
}

impl Default for Around {
    fn default() -> Self {
        Self {
            hubs: [Mat4::IDENTITY; 4],
            hood: Mat4::IDENTITY,
            trunk: Mat4::IDENTITY,
        }
    }
}

/// Bouton à l'écran.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Press {
    on: bool,
    /// Coup de doigt, de 1 à 0.
    tap: f32,
    /// Position d'un bouton qui tourne.
    value: f32,
}

/// Mouvement de la mécanique d'une voiture.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mechanism {
    started: bool,
    crank: f64,
    input: f64,
    output: f64,
    diff: f64,
    /// Arbre intermédiaire d'une boîte calculée ; ses pignons en découlent, dent pour dent.
    counter: f64,
    step: Step,
    wheels: [f64; 4],
    gears: [f64; 9],
    turbo: f64,
    fan: (f64, f32),
    /// Course de chaque crabot : −1 vers le petit rapport, 1 vers le grand.
    dogs: [f32; 5],
    rock: f32,
    rocking: f32,
    /// Tour que les accessoires n'ont pas fait, courroie cassée (rad).
    slack: f64,
    /// Régime de l'image d'avant (tr/min), et couple moyen sur le bloc (N·m, lissé).
    revs: f32,
    push: f32,
    /// Remplissage montré par les gaz d'échappement (0 à 1).
    pub load: f32,
    faults: Faults,
    /// Part du tremblement ajoutée par les cylindres morts.
    limp: f32,
    steer: f32,
    /// Levier : côté, puis avant (1) ou arrière (−1).
    lever: [f32; 2],
    pedals: [f32; 3],
    handbrake: f32,
    stalks: [f32; 2],
    wiper: (f64, f32),
    /// Passages demandés à l'essuie-glace avant, par seconde.
    wiper_speed: f32,
    rear_wiper: (f64, f32),
    /// Ouvertures demandées par le jeu, animées : portières.
    pub doors: [f32; 4],
    /// Vitres.
    pub windows: [f32; 4],
    /// Capot.
    pub hood: f32,
    /// Coffre.
    pub trunk: f32,
    presses: Vec<Press>,
}

/// Avance vers `to` d'au plus `rate` par seconde ; une image isolée montre l'arrivée.
fn toward(x: &mut f32, to: f32, rate: f32, dt: f32) {
    if dt == 0.0 {
        *x = to;
    } else {
        let step = rate * dt.abs();
        *x += (to - *x).clamp(-step, step);
    }
}

/// Départ et arrivée en douceur.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Vérin : il pousse fort, puis retient la pièce en fin de course.
fn sprung(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powf(1.7)
}

/// Demi-tours d'allumage de chaque cylindre après le premier.
fn firing(cylinders: usize) -> &'static [u8] {
    match cylinders {
        2 => &[0, 1],
        3 => &[0, 2, 1],
        // 1-3-4-2
        4 => &[0, 3, 1, 2],
        5 => &[0, 4, 2, 1, 3],
        6 => &[0, 4, 2, 5, 1, 3],
        8 => &[0, 7, 5, 2, 1, 4, 6, 3],
        _ => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    }
}

/// Place du levier pour un rapport : côté (rangée), puis avant ou arrière.
fn slot_of(gear: i8) -> [f32; 2] {
    match gear {
        i8::MIN..=-1 => [-2.0, 1.0],
        0 => [0.0, 0.0],
        n => {
            let row = f32::from((n - 1) / 2) - 1.0;
            [row, if n % 2 == 1 { 1.0 } else { -1.0 }]
        }
    }
}

fn spin(at: Vec3, axis: Vec3, angle: f32) -> Mat4 {
    Mat4::from_translation(at) * Mat4::from_axis_angle(axis, angle) * Mat4::from_translation(-at)
}

/// Sens d'un axe : les pièces en travers tournent vers l'avant, celles en long comme le moteur.
fn way_of(axis: Vec3) -> f64 {
    if axis.x < -0.5 { -1.0 } else { 1.0 }
}

/// Part du chemin faite en `dt` secondes vers une valeur, à `rate` par seconde.
fn blend(dt: f32, rate: f32) -> f32 {
    if dt == 0.0 {
        1.0
    } else {
        1.0 - (-rate * dt.abs()).exp()
    }
}

fn wrapped(angle: f64) -> f32 {
    angle.rem_euclid(TAU) as f32
}

/// Pose qui amène l'origine de `item` en `from`, et son axe vers `to`.
fn aimed(item: &Item, from: Vec3, to: Vec3) -> Mat4 {
    let turn = Quat::from_rotation_arc(item.axis, (to - from).normalize_or(item.axis));
    Mat4::from_translation(from) * Mat4::from_quat(turn) * Mat4::from_translation(-item.pivot)
}

fn wiper(clock: &mut (f64, f32), speed: f64, wait: f32, dt: f32) {
    let (turn, left) = clock;
    if *left > 0.0 {
        *left -= dt.abs();
        return;
    }
    // Arrêté, il finit son passage avant de se ranger.
    let speed = if speed > 0.0 {
        speed
    } else if *turn > 0.0 {
        0.8
    } else {
        return;
    };
    *turn += speed * f64::from(dt.abs());
    if *turn >= 1.0 {
        *turn = if wait > 0.0 || speed == 0.8 {
            0.0
        } else {
            *turn - 1.0
        };
        *left = wait;
    }
}

impl Mechanism {
    /// Bras d'essuie-glace du pare-brise en mouvement, dans le repère du modèle.
    pub fn sweeps<'a>(&'a self, rig: &'a Rig) -> impl Iterator<Item = Sweep> + 'a {
        let arms = rig.items.iter().filter(|i| i.part == Part::Wiper);
        arms.filter(|_| self.wiper_speed > 0.0).map(|item| {
            let arm = item.center - item.pivot;
            let up = item.axis.cross(arm).y;
            Sweep {
                pivot: item.pivot,
                axis: item.axis * if up < 0.0 { -1.0 } else { 1.0 },
                arm: arm.normalize_or_zero() * item.span,
                most: SWEEP.0,
                turn: self.wiper.0 as f32,
                speed: self.wiper_speed,
            }
        })
    }

    /// Angle (rad) de la portière `door` sur sa charnière.
    #[must_use]
    pub fn door_angle(&self, door: usize) -> f32 {
        self.doors.get(door).map_or(0.0, |d| smooth(*d) * 1.13)
    }

    /// Angle (rad) du coffre, sinon du capot, poussés par leurs vérins.
    #[must_use]
    pub fn lid_angle(&self, trunk: bool) -> f32 {
        if trunk {
            sprung(self.trunk) * 1.25
        } else {
            sprung(self.hood) * 0.85
        }
    }

    /// Vilebrequin : angle depuis l'allumage du premier cylindre (rad).
    #[must_use]
    pub fn crank_angle(&self) -> f64 {
        self.crank
    }

    /// Le moteur brûle encore : ses gaz se voient.
    #[must_use]
    pub fn is_firing(&self) -> bool {
        self.revs > 380.0
    }

    /// Avance d'une image de `dt` secondes ; `dt` nul montre l'état atteint.
    pub fn advance(
        &mut self,
        rig: &Rig,
        gear: &VehicleEquipment,
        params: Option<&RealCarParams>,
        drive: &Drive,
        dt: f32,
    ) {
        self.advance_both((rig, rig), gear, params, drive, dt);
    }

    /// Capot et coffre sont fermés, `gear` ne demande ni à les ouvrir, ni une carrosserie
    /// transparente.
    #[must_use]
    pub fn is_shut(&self, gear: &VehicleEquipment) -> bool {
        [self.hood, self.trunk, gear.hood, gear.trunk] == [0.0; 4] && !gear.cutaway
    }

    /// Comme [`Self::advance`], avec les pièces de la voiture, puis celles de son moteur et de sa
    /// boîte.
    pub fn advance_both(
        &mut self,
        (rig, works): (&Rig, &Rig),
        gear: &VehicleEquipment,
        params: Option<&RealCarParams>,
        drive: &Drive,
        dt: f32,
    ) {
        let still = if self.started { dt } else { 0.0 };
        self.started = true;
        for (shown, wanted) in self.doors.iter_mut().zip(gear.doors) {
            toward(shown, share(wanted), 1.15, still);
        }
        for (shown, wanted) in self.windows.iter_mut().zip(gear.windows) {
            // Une vraie vitre met trois secondes et demie à descendre.
            toward(shown, share(wanted), 0.29, still);
        }
        toward(&mut self.hood, share(gear.hood), 0.75, still);
        toward(&mut self.trunk, share(gear.trunk), 0.55, still);
        self.cabin(rig, gear, drive, still);
        self.steer = drive.steer;
        if self.faults != drive.faults {
            self.faults = drive.faults.clone();
        }
        let (speed, wait) = match gear.wipers.under(drive.rain) {
            Wipers::Off | Wipers::Auto => (0.0, 0.0),
            Wipers::Pause => (0.75, 3.0),
            Wipers::Slow => (0.75, 0.0),
            Wipers::Fast => (1.15, 0.0),
        };
        self.wiper_speed = speed as f32;
        wiper(&mut self.wiper, speed, wait, still);
        let speed: f64 = if gear.rear_wiper { 0.6 } else { 0.0 };
        wiper(&mut self.rear_wiper, speed, 2.0, still);
        self.engine(works, gear, params, drive, still);
    }

    fn engine(
        &mut self,
        rig: &Rig,
        gear: &VehicleEquipment,
        params: Option<&RealCarParams>,
        drive: &Drive,
        dt: f32,
    ) {
        let pace = f64::from(gear.pace());
        let rpm = if drive.running {
            drive.rpm.max(0.0)
        } else {
            0.0
        };
        let turned = f64::from(rpm / 60.0 * dt) * TAU * pace;
        self.crank = (self.crank + turned).rem_euclid(TAU * 5040.0);
        if drive.faults.belt {
            self.slack = (self.slack + turned).rem_euclid(TAU * 5040.0);
        }
        let spool = turned * TURBO * f64::from(0.15 + 0.85 * drive.gas);
        self.turbo += spool;
        self.load += (drive.gas - self.load) * blend(dt, 8.0);
        self.step = Step {
            crank: turned,
            turbo: spool,
            ..Step::default()
        };
        let fan = if drive.running { 24.0 } else { 0.0 };
        toward(&mut self.fan.1, fan, 12.0, dt);
        self.step.fan = f64::from(self.fan.1 * dt) * pace;
        self.fan.0 += self.step.fan;

        for (total, rolled) in self.wheels.iter_mut().zip(drive.rolled) {
            *total += f64::from(rolled) * pace;
        }
        let first = rig.axle.min(2);
        let carrier = f64::from(drive.rolled[first] + drive.rolled[first + 1]) * 0.5 * pace;
        self.diff += carrier;
        self.step.wheel = carrier;
        if let Some(g) = &rig.gears {
            self.toothed(g, drive, (turned, carrier));
            self.slide_dogs(drive, dt);
            self.lean(drive, rpm, self.ratio_share(g, drive.gear), dt);
            return;
        }
        let fallback = RealCarParams::default();
        let p = params.unwrap_or(&fallback);
        let ratios = gears(p);
        let out = carrier * f64::from(p.final_drive);
        self.output += out;
        let engaged = match drive.gear {
            0 => None,
            i8::MIN..=-1 => Some(-p.reverse_gear),
            n => ratios.get(n as usize - 1).copied().filter(|r| *r > 0.0),
        };
        let input = match engaged {
            Some(ratio) => out * f64::from(ratio),
            None if drive.clutch < 0.5 => turned,
            None => 0.0,
        };
        self.input += input;
        for (total, ratio) in self.gears.iter_mut().zip(ratios) {
            if ratio > 0.0 {
                *total += input / f64::from(ratio);
            }
        }
        self.slide_dogs(drive, dt);
        // Le couple aux roues fait basculer le moteur sur ses silentblocs.
        let strength = engaged.map_or(0.0, |r| r / ratios[0].max(0.1));
        self.lean(drive, rpm, strength, dt);
    }

    fn slide_dogs(&mut self, drive: &Drive, dt: f32) {
        for (pair, dog) in self.dogs.iter_mut().enumerate() {
            let low = i8::try_from(2 * pair + 1).unwrap_or(1);
            let to = if pair == 4 {
                -f32::from(drive.gear < 0)
            } else if drive.clutch > 0.6 && drive.gear == 0 {
                0.0
            } else {
                f32::from(drive.gear == low + 1) - f32::from(drive.gear == low)
            };
            toward(dog, to, 14.0, dt);
        }
    }

    /// Démultiplication d'un rapport, rapportée à celle de la première.
    fn ratio_share(&self, g: &GearPlan, gear: i8) -> f32 {
        let first = g.ratio(1).unwrap_or(1.0);
        g.ratio(gear).map_or(0.0, |r| (r / first) as f32)
    }

    /// Boîte calculée : chaque arbre suit l'autre dent pour dent, du moteur aux roues.
    fn toothed(&mut self, g: &GearPlan, drive: &Drive, (turned, carrier): (f64, f64)) {
        let out = carrier * g.last_ratio();
        self.output += out;
        let engaged = g.ratio(drive.gear);
        let first = g
            .input
            .map_or(1.0, |p| f64::from(p.high) / f64::from(p.low));
        let input = match engaged {
            Some(ratio) => out * ratio,
            None if drive.clutch < 0.5 => turned,
            None => 0.0,
        };
        // Embrayé, le vilebrequin et l'arbre d'entrée ne font qu'un.
        let close = (input - turned).abs() < 0.2 * turned.abs() + 0.02;
        if engaged.is_some() && drive.clutch < 0.05 && drive.running && close {
            self.crank += input - turned;
            self.step.crank = input;
        }
        self.input += input;
        self.counter += input / first;
        self.step = Step {
            input,
            counter: input / first,
            output: out,
            ..self.step
        };
        for (i, pair) in g.gears.iter().enumerate().take(8) {
            self.gears[i] = pair.map_or(self.input, |p| {
                self.counter * f64::from(p.low) / f64::from(p.high)
            });
        }
        // Le renvoi change le sens.
        self.gears[8] = -self.counter * f64::from(g.reverse.low) / f64::from(g.reverse.high);
    }

    /// Bloc sur ses silentblocs : un seul degré de liberté, calculé seulement quand on le voit.
    fn lean(&mut self, drive: &Drive, rpm: f32, strength: f32, dt: f32) {
        let push = if rpm > 0.0 { drive.gas } else { 0.0 } * (1.0 - drive.clutch) * strength;
        let free = if strength == 0.0 || drive.clutch > 0.5 {
            // Couple que demande son changement de régime.
            let quick = (rpm - self.revs) / dt.abs().max(1e-3) / RPM * drive.inertia;
            quick.clamp(-400.0, 400.0)
        } else {
            0.0
        };
        self.limp += (drive.dead.clamp(0.0, 1.0) - self.limp) * blend(dt, 4.0);
        let dead = self.faults.mount;
        // Mort, le caoutchouc ne tient plus que par l'autre support.
        let (soft, damp) = if dead { (0.45, 0.45) } else { (1.0, 1.0) };
        self.revs = rpm;
        self.push += (free - self.push) * blend(dt, 25.0);
        let rest = (push * ROCK + self.push * TILT) / soft;
        if dt == 0.0 {
            (self.rock, self.rocking) = (rest, 0.0);
            return;
        }
        let w = MOUNT.0 * f32::sqrt(soft);
        let left = dt.abs().min(0.25);
        let steps = (left / 0.004).ceil().max(1.0);
        let h = left / steps;
        for _ in 0..steps as u32 {
            // Butée : le caoutchouc durcit quand il s'écrase.
            let stretch = self.rock / 0.06;
            let pull = w * w * (rest - self.rock * (1.0 + 0.4 * stretch * stretch));
            self.rocking += (pull - 2.0 * MOUNT.1 * damp * w * self.rocking) * h;
            self.rock += self.rocking * h;
        }
    }

    /// Tremblement du bloc à cet instant : les combustions le poussent tour à tour, et son inertie
    /// les efface à haut régime.
    fn shake(&self, rig: &Rig) -> f32 {
        if self.revs < 30.0 {
            return 0.0;
        }
        let n = rig.cylinders().max(1) as f64;
        // Un bicylindre à plat ou un six en ligne tremble moins qu'un monocylindre.
        let rough = (4.0 / n as f32).clamp(0.45, 3.0);
        let order = n * 0.5;
        let soft: f32 = if self.faults.mount { 0.45 } else { 1.0 };
        let own = MOUNT.0 * MOUNT.0 * soft;
        let answer = |order: f64| {
            let w = self.revs / 60.0 * std::f32::consts::TAU * order as f32;
            let idle = 850.0 / 60.0 * std::f32::consts::TAU * 2.0;
            let gap = ((w * w - own).powi(2) + (2.0 * MOUNT.1 * MOUNT.0 * w).powi(2)).sqrt();
            (idle * idle - MOUNT.0 * MOUNT.0) / gap.max(1.0)
        };
        // Entraîné par le démarreur, il n'y a que la compression.
        let strong = if self.revs < 500.0 { 0.35 } else { 1.0 };
        let even = (self.crank * order).sin() as f32 * answer(order).min(9.0) * rough * strong;
        // Un cylindre mort laisse un trou tous les deux tours.
        let hole = (self.crank * 0.5).sin() as f32 * answer(0.5).min(6.0) * 5.0 * self.limp;
        let loose = if self.faults.mount { 2.2 } else { 1.0 };
        SHAKE * (even + hole) * loose
    }

    /// Bascule du bloc à cet instant (rad).
    #[must_use]
    pub fn tilt(&self, rig: &Rig) -> f32 {
        self.rock + self.shake(rig)
    }

    /// Tour d'une pièce depuis l'image d'avant (rad), et nombre de dents, de rayons ou de temps
    /// qui se répètent sur un tour.
    fn swing(&self, rig: &Rig, item: &Item) -> (f64, f64) {
        let s = &self.step;
        let toothed = |pick: &dyn Fn(&GearPlan) -> u32, usual: f64| {
            rig.gears.as_ref().map_or(usual, |g| f64::from(pick(g)))
        };
        match item.part {
            Part::Crank if item.name.contains("flywheel") => (s.crank, 18.0),
            Part::Crank if item.name.contains("sprocket") => (s.crank, 21.0),
            Part::Crank => (s.crank, 1.0),
            Part::CrankPulley => (s.crank, 5.0),
            Part::Pulley => {
                let own = item.radius.max(0.005);
                let main = rig.find(Part::CrankPulley).map_or(own, |c| c.radius);
                let turned = if self.faults.belt { 0.0 } else { s.crank };
                (turned * f64::from(main / own), 5.0)
            }
            Part::Camshaft(_) => (s.crank * 0.5, 2.0),
            Part::Piston(_) | Part::Rod(_) => (s.crank, 1.0),
            Part::Turbo => (s.turbo, 11.0),
            Part::Fan => (s.fan, 7.0),
            Part::ShaftIn => (s.input, 4.0),
            Part::ShaftCounter => (s.counter, 20.0),
            Part::ShaftOut | Part::Dog(_) => (s.output, 12.0),
            Part::Gear(n) => {
                let teeth = toothed(
                    &|g| {
                        g.gears
                            .get(usize::from(n))
                            .copied()
                            .flatten()
                            .map_or(30, |p| p.high)
                    },
                    30.0,
                );
                (s.input / 1.5, teeth)
            }
            Part::Idler => (s.counter, 17.0),
            Part::Propshaft => (s.output, 2.0),
            Part::Differential => (s.wheel, toothed(&|g| g.last.high, 40.0)),
            Part::SideGear(_) => (s.wheel, f64::from(SIDE_TEETH)),
            Part::Driveshaft(_) | Part::InnerRace(_) => (s.wheel, 1.0),
            Part::Cage(_) | Part::Ball(..) => (s.wheel * cage_ratio(), BALLS as f64),
            Part::Chain(chain, _) => {
                let pitch = rig.chains.get(usize::from(chain)).map_or(1.0, |c| {
                    f64::from(c.radius) * TAU / f64::from(c.length.max(1e-3))
                });
                (s.crank, pitch * LINKS as f64)
            }
            _ => (0.0, 1.0),
        }
    }

    /// Aspect de la pièce `index` à cette vitesse.
    #[must_use]
    pub fn blur(&self, rig: &Rig, index: usize) -> Blur {
        let Some(item) = rig.items.get(index) else {
            return Blur::Sharp;
        };
        let (turn, same) = self.swing(rig, item);
        if turn.abs() * same < BLURRED * TAU {
            Blur::Sharp
        } else if matches!(item.part, Part::Piston(_) | Part::Rod(_)) {
            Blur::Ghost
        } else {
            Blur::Swept
        }
    }

    /// La pièce se confond avec ses voisines, toutes pareilles : maillon ou bille lancés.
    fn is_lost(&self, rig: &Rig, item: &Item) -> bool {
        let (turn, same) = self.swing(rig, item);
        matches!(item.part, Part::Chain(..) | Part::Ball(..)) && turn.abs() * same >= BLURRED * TAU
    }

    /// Maillon ou bille lancés : de sa place à mi-chemin de la suivante. Dessiné aux deux, le train
    /// paraît continu.
    #[must_use]
    pub fn half_step(rig: &Rig, index: usize) -> Option<Mat4> {
        let item = rig.items.get(index)?;
        match item.part {
            Part::Chain(chain, link) => {
                let chain = rig.chains.get(usize::from(chain))?;
                let at = |link: f64| {
                    chain.link(f64::from(chain.length) * link / LINKS as f64, item.pivot)
                };
                Some(at(f64::from(link)).inverse() * at(f64::from(link) + 0.5))
            }
            Part::Ball(wheel, _) => {
                let center = rig.find(Part::Cage(wheel))?.pivot;
                Some(spin(center, Vec3::X, std::f32::consts::PI / BALLS as f32))
            }
            _ => None,
        }
    }

    /// La même mécanique, `share` d'image plus tôt : les positions fondues d'une pièce qui va et
    /// vient.
    #[must_use]
    pub fn earlier(&self, share: f64) -> Self {
        Self {
            crank: self.crank - self.step.crank * share,
            presses: Vec::new(),
            ..self.clone()
        }
    }

    fn cabin(&mut self, rig: &Rig, gear: &VehicleEquipment, drive: &Drive, dt: f32) {
        for (shown, to) in self
            .pedals
            .iter_mut()
            .zip([drive.gas, drive.brake, drive.clutch])
        {
            toward(shown, to.clamp(0.0, 1.0), 9.0, dt);
        }
        toward(
            &mut self.handbrake,
            f32::from(u8::from(gear.parking_brake)),
            2.6,
            dt,
        );
        let left = match drive.turn {
            Turn::Left => 1.0,
            Turn::Right => -1.0,
            Turn::None | Turn::Hazard => 0.0,
        };
        let right = match gear.wipers {
            Wipers::Off | Wipers::Auto => 0.0,
            Wipers::Pause => 0.34,
            Wipers::Slow => 0.67,
            Wipers::Fast => 1.0,
        };
        toward(&mut self.stalks[0], left, 11.0, dt);
        toward(&mut self.stalks[1], right, 11.0, dt);
        // Le levier repasse par le point mort avant de changer de rangée.
        let to = if gear.gearbox == Gearbox::Manual {
            slot_of(drive.gear)
        } else {
            // Automatique : une seule rangée, D en arrière, R devant.
            [0.0, if drive.gear < 0 { 0.6 } else { -0.4 }]
        };
        let [side, ahead] = &mut self.lever;
        if (*side - to[0]).abs() > 0.05 && dt != 0.0 {
            toward(ahead, 0.0, 12.0, dt);
            if ahead.abs() < 0.25 {
                toward(side, to[0], 16.0, dt);
            }
        } else {
            toward(side, to[0], 16.0, dt);
            toward(ahead, to[1], 12.0, dt);
        }
        let fresh = self.presses.len() != rig.items.len();
        self.presses.resize(rig.items.len(), Press::default());
        for (press, item) in self.presses.iter_mut().zip(&rig.items) {
            let Some(name) = item.control() else { continue };
            let on = gear.is_on(name);
            if on != press.on {
                press.on = on;
                press.tap = if fresh { 0.0 } else { 1.0 };
            }
            toward(&mut press.tap, 0.0, 5.0, dt);
            let value = gear.knobs.get(name).copied().map_or(0.5, share);
            toward(&mut press.value, value, 1.8, dt);
        }
    }

    /// Bascule du groupe moteur.
    #[must_use]
    pub fn rocked(&self, rig: &Rig) -> Mat4 {
        let Some(crank) = rig.find(Part::Crank) else {
            return Mat4::IDENTITY;
        };
        let tilt = self.tilt(rig);
        if rig.engine.is_some() || rig.gears.is_some() {
            // Le vilebrequin d'un moteur en long bascule la caisse de l'autre côté.
            return spin(crank.pivot, -crank.axis, -tilt);
        }
        spin(crank.pivot, Vec3::X, tilt)
    }

    /// Ligne d'échappement : tenue au moteur à un bout, à la caisse par des élastiques.
    fn hung(&self, rig: &Rig) -> Mat4 {
        let Some(crank) = rig.find(Part::Crank) else {
            return Mat4::IDENTITY;
        };
        let to = self
            .rocked(rig)
            .transform_point3(crank.pivot - Vec3::Y * 0.12);
        Mat4::from_translation((to - (crank.pivot - Vec3::Y * 0.12)) * 0.6)
    }

    /// Décalage de la crémaillère (m vers la droite) qui garde la longueur des biellettes.
    fn rack(&self, rig: &Rig, around: &Around) -> f32 {
        let side = |wheel: u8| {
            let rod = rig.find(Part::Link(Link::Steering, wheel))?;
            let far = rod.far();
            let now = around.hubs[usize::from(wheel)].transform_point3(far) - rod.pivot;
            let long = far.distance_squared(rod.pivot);
            let across = (long - now.y * now.y - now.z * now.z).max(0.0).sqrt();
            Some(now.x - across.copysign(now.x))
        };
        match (side(0), side(1)) {
            (Some(l), Some(r)) => (l + r) * 0.5,
            (one, other) => one.or(other).unwrap_or(0.0),
        }
    }

    fn link(&self, rig: &Rig, item: &Item, link: Link, wheel: u8, around: &Around) -> Mat4 {
        let to = around.hubs[usize::from(wheel)].transform_point3(item.far());
        let mut from = item.pivot;
        if link == Link::Steering {
            from.x += self.rack(rig, around);
        }
        aimed(item, from, to)
    }

    fn damper(item: &Item, wheel: u8, around: &Around) -> Mat4 {
        let far = around.hubs[usize::from(wheel)].transform_point3(item.far());
        let axis = (far - item.pivot).normalize_or(item.axis);
        aimed(item, far - axis * item.reach.1, far)
    }

    /// Pose de la pièce `item`, dans le repère de ce qui la porte (caisse, portière ou coffre).
    #[must_use]
    pub fn pose(&self, rig: &Rig, index: usize, around: &Around) -> Mat4 {
        let Some(item) = rig.items.get(index) else {
            return Mat4::IDENTITY;
        };
        let inner = self.inner(rig, index, item, around);
        if item.rocks {
            self.rocked(rig) * inner
        } else {
            inner
        }
    }

    fn inner(&self, rig: &Rig, index: usize, item: &Item, around: &Around) -> Mat4 {
        let (at, axis) = (item.pivot, item.axis);
        // Angle autour de l'axe de la pièce, pour un tour vers l'avant.
        let way = way_of(axis);
        let ahead = |angle: f64| spin(at, axis, wrapped(-angle * way));
        // Sortie d'une boîte à trois arbres : dans le sens du moteur ; à deux arbres : l'inverse.
        let out = if rig.gears.as_ref().is_some_and(|g| g.input.is_some()) {
            1.0
        } else {
            -1.0
        };
        match item.part {
            Part::Crank | Part::CrankPulley => ahead(self.crank),
            Part::Pulley => {
                let own = item.radius.max(0.005);
                let main = rig.find(Part::CrankPulley).map_or(own, |c| c.radius);
                ahead((self.crank - self.slack) * f64::from(main / own))
            }
            Part::Rod(n) => self.crank_slider(rig, n).map_or(Mat4::IDENTITY, |s| {
                let turn = Quat::from_rotation_arc(s.rest, (s.wrist - s.pin).normalize_or(s.rest));
                Mat4::from_translation(s.pin) * Mat4::from_quat(turn) * Mat4::from_translation(-at)
            }),
            Part::Piston(n) => self
                .crank_slider(rig, n)
                .map_or(Mat4::IDENTITY, |s| Mat4::from_translation(s.wrist - at)),
            Part::Camshaft(_) => ahead(self.crank * 0.5),
            Part::Valve(cams, n) => Mat4::from_translation(axis * self.lift(rig, cams, n)),
            Part::Turbo => ahead(self.turbo),
            Part::Fan => spin(at, axis, wrapped(self.fan.0)),
            Part::ShaftIn => ahead(self.input),
            Part::ShaftOut => ahead(out * self.output),
            Part::Gear(n) => ahead(out * self.gears[usize::from(n) % 9]),
            Part::Dog(low) => {
                Mat4::from_translation(self.slide(rig, item, low)) * ahead(out * self.output)
            }
            Part::ShaftCounter => ahead(-self.counter),
            Part::Idler => {
                let teeth = |pick: fn(&GearPlan) -> u32| {
                    rig.gears.as_ref().map_or(17.0, |g| f64::from(pick(g)))
                };
                ahead(out * self.counter * teeth(|g| g.reverse.low) / teeth(|g| g.idler))
            }
            Part::Propshaft => ahead(self.output),
            Part::Satellite(_) => {
                let first = rig.axle.min(2);
                let apart = (self.wheels[first + 1] - self.wheels[first]) * 0.5;
                let own = apart * f64::from(SIDE_TEETH) / f64::from(SATELLITE_TEETH);
                let carrier = rig.find(Part::Differential).map_or(at, |d| d.pivot);
                spin(carrier, Vec3::X, wrapped(-self.diff)) * spin(at, axis, wrapped(own))
            }
            Part::SideGear(wheel) => {
                spin(at, Vec3::X, wrapped(-self.wheels[usize::from(wheel) % 4]))
            }
            Part::OuterRace(wheel) => around.hubs[usize::from(wheel) % 4],
            Part::InnerRace(wheel) => {
                let w = usize::from(wheel) % 4;
                around.hubs[w] * spin(at, Vec3::X, wrapped(-self.wheels[w]))
            }
            Part::Cage(wheel) => {
                let w = usize::from(wheel) % 4;
                around.hubs[w] * spin(at, Vec3::X, wrapped(-self.wheels[w] * cage_ratio()))
            }
            Part::Ball(wheel, _) => {
                let w = usize::from(wheel) % 4;
                if self.is_lost(rig, item) {
                    return around.hubs[w];
                }
                let center = rig.find(Part::Cage(wheel)).map_or(at, |c| c.pivot);
                around.hubs[w]
                    * spin(center, Vec3::X, wrapped(-self.wheels[w] * cage_ratio()))
                    * spin(at, Vec3::X, wrapped(self.wheels[w] * ball_ratio()))
            }
            Part::Chain(chain, link) => {
                rig.chains
                    .get(usize::from(chain))
                    .map_or(Mat4::IDENTITY, |c| {
                        let lost = self.is_lost(rig, item);
                        let crank = if lost { 0.0 } else { self.crank };
                        let along = crank * f64::from(c.radius)
                            + f64::from(c.length) * f64::from(link) / LINKS as f64;
                        c.link(along, at)
                    })
            }
            Part::Exhaust => self.hung(rig),
            Part::Fork(low) => {
                let dog = rig.find(Part::Dog(low)).unwrap_or(item);
                Mat4::from_translation(self.slide(rig, dog, low))
            }
            Part::Differential => ahead(self.diff),
            Part::Rack => Mat4::from_translation(Vec3::X * self.rack(rig, around)),
            Part::Column => spin(at, axis, self.steer * STEERING_RATIO),
            Part::Link(link, wheel) => self.link(rig, item, link, wheel, around),
            Part::Damper(wheel) => Self::damper(item, wheel, around),
            Part::Strut(wheel) => {
                let damper = rig.find(Part::Damper(wheel)).unwrap_or(item);
                let far = around.hubs[usize::from(wheel)].transform_point3(damper.far());
                aimed(item, at, far)
            }
            Part::Spring(wheel) => self.spring(rig, item, wheel, around),
            Part::Driveshaft(wheel) => {
                let far = around.hubs[usize::from(wheel)].transform_point3(item.far());
                aimed(item, at, far) * ahead(self.wheels[usize::from(wheel)])
            }
            Part::Pedal(pedal) => {
                let (press, most) = match pedal {
                    Pedal::Gas => (self.pedals[0], 0.20),
                    Pedal::Brake => (self.pedals[1], 0.15),
                    Pedal::Clutch => (self.pedals[2], 0.30),
                };
                spin(at, Vec3::X, smooth(press) * most)
            }
            Part::GearLever => {
                let [side, push] = self.lever;
                let turn =
                    Quat::from_rotation_z(-side * 0.085) * Quat::from_rotation_x(-push * 0.15);
                Mat4::from_translation(at) * Mat4::from_quat(turn) * Mat4::from_translation(-at)
            }
            Part::Handbrake => spin(at, Vec3::X, smooth(self.handbrake) * 0.40),
            Part::Stalk(false) => spin(at, axis, self.stalks[0] * 0.13),
            Part::Stalk(true) => spin(at, axis, self.stalks[1] * -0.24),
            Part::Button => {
                let press = self.presses.get(index).copied().unwrap_or_default();
                // Le doigt enfonce, puis la touche revient ; allumée, elle reste un peu rentrée.
                let deep = 0.0032 * (press.tap * std::f32::consts::PI).sin().abs()
                    + 0.0008 * f32::from(u8::from(press.on));
                Mat4::from_translation(-axis * deep)
            }
            Part::Knob => {
                let value = self.presses.get(index).map_or(0.5, |p| p.value);
                spin(at, axis, (0.5 - value) * 4.7)
            }
            Part::Window(door) => self.lowered(item, self.windows[usize::from(door) % 4]),
            Part::Handle(door) => {
                // Tirée au début de l'ouverture, elle revient ensuite.
                let open = self.doors[usize::from(door) % 4];
                let pull = (open * 4.0).clamp(0.0, 1.0);
                let out = (pull * std::f32::consts::PI).sin() * 0.022;
                Mat4::from_translation(Vec3::X * out.copysign(item.center.x))
            }
            Part::Wiper => Self::swept(item, self.wiper.0, SWEEP.0),
            Part::RearWiper => Self::swept(item, self.rear_wiper.0, SWEEP.1),
            Part::GasTube(trunk) | Part::GasRod(trunk) => Self::strut(rig, item, trunk, around),
            Part::Casing | Part::Block | Part::Frame | Part::Screen | Part::Belt => Mat4::IDENTITY,
        }
    }

    /// Bielle et manivelle du cylindre `n`.
    fn crank_slider(&self, rig: &Rig, n: u8) -> Option<Slider> {
        let (crank, rod, piston) = (
            rig.find(Part::Crank)?,
            rig.find(Part::Rod(n))?,
            rig.find(Part::Piston(n))?,
        );
        let axis = crank.axis;
        // Centre du vilebrequin au droit de ce cylindre.
        let center = crank.pivot + axis * (rod.pivot - crank.pivot).dot(axis);
        let turn = wrapped(-self.crank * way_of(axis));
        let pin = center + Quat::from_axis_angle(axis, turn) * (rod.pivot - center);
        let up = {
            let to = piston.pivot - center;
            (to - axis * to.dot(axis)).try_normalize()?
        };
        let rest = piston.pivot - rod.pivot;
        let arm = pin - center;
        let along = arm.dot(up);
        let aside = arm - up * along;
        let reach = (rest.length_squared() - aside.length_squared()).max(0.0);
        Some(Slider {
            pin,
            wrist: center + up * (along + reach.sqrt()),
            rest: rest.try_normalize()?,
        })
    }

    /// Levée des soupapes du cylindre `n` (m).
    fn lift(&self, rig: &Rig, cams: Cams, n: u8) -> f32 {
        if let Some(e) = &rig.engine {
            let fire = e.cylinders.get(usize::from(n)).map_or(0.0, |c| c.fire);
            return e.lift(
                cams == Cams::Exhaust,
                self.crank.to_degrees() - f64::from(fire),
            );
        }
        let count = rig.cylinders().max(1);
        let place = firing(count).get(usize::from(n)).copied().unwrap_or(0);
        let own = self.crank - f64::from(place) * 2.0 * TAU / count as f64;
        let peak = PEAK[usize::from(cams == Cams::Exhaust)];
        // La came fait un demi-tour par tour de vilebrequin.
        let open = ((own - peak) * 0.5).cos().max(0.0);
        LIFT * (open as f32).powf(2.2)
    }

    /// Course d'un crabot vers le pignon qu'il attrape.
    fn slide(&self, rig: &Rig, dog: &Item, low: u8) -> Vec3 {
        let Some(shift) = self.dogs.get(usize::from(low / 2)).copied() else {
            return Vec3::ZERO;
        };
        let gear = low + u8::from(shift > 0.0);
        let Some(gear) = rig.find(Part::Gear(gear)).filter(|_| shift != 0.0) else {
            return Vec3::ZERO;
        };
        let to = gear.pivot - dog.pivot;
        let gap = to.length() - gear.reach.1.abs() - dog.reach.1.abs();
        // Les dents entrent de quelques millimètres dans le pignon.
        to.normalize_or_zero() * (gap.max(0.0) + 0.004) * smooth(shift.abs())
    }

    fn spring(&self, rig: &Rig, item: &Item, wheel: u8, around: &Around) -> Mat4 {
        let hub = around.hubs[usize::from(wheel)];
        // Il s'appuie sur la coupelle de l'amortisseur à l'avant, sur un bras à l'arrière.
        let seat = if let Some(link) = rig.find(Part::Link(Link::Spring, wheel)) {
            self.link(rig, link, Link::Spring, wheel, around)
        } else if let Some(damper) = rig.find(Part::Damper(wheel)) {
            Self::damper(damper, wheel, around)
        } else {
            hub
        };
        let far = item.far();
        let now = seat.transform_point3(far);
        let ratio = now.distance(item.pivot) / far.distance(item.pivot).max(1e-3);
        let a = item.axis;
        let outer = Mat3::from_cols(a * a.x, a * a.y, a * a.z);
        let stretch = Mat3::IDENTITY + outer * (ratio.clamp(0.3, 2.0) - 1.0);
        aimed(item, item.pivot, now)
            * Mat4::from_translation(item.pivot)
            * Mat4::from_mat3(stretch)
            * Mat4::from_translation(-item.pivot)
    }

    /// Vitre descendue de `open` : elle glisse par la fente de la portière et se redresse dedans.
    fn lowered(&self, item: &Item, open: f32) -> Mat4 {
        if open <= 0.0 {
            return Mat4::IDENTITY;
        }
        let long = item.reach.1 - item.reach.0;
        let slot = item.pivot + item.axis * item.reach.0;
        let down = long * 0.97 * open;
        // Dans la portière, elle suit la tôle presque droite.
        let upright = Vec3::new(item.axis.x * 0.12, 1.0, 0.0).normalize();
        let lean = item
            .axis
            .lerp(upright, smooth(open))
            .normalize_or(item.axis);
        Mat4::from_translation(slot)
            * Mat4::from_quat(Quat::from_rotation_arc(item.axis, lean))
            * Mat4::from_translation(-(slot + item.axis * down))
    }

    fn swept(item: &Item, turn: f64, most: f32) -> Mat4 {
        let angle = most * 0.5 * (1.0 - (turn * TAU).cos() as f32);
        // Du bas de la vitre vers le haut, quel que soit le sens du dessin.
        let arm = item.center - item.pivot;
        let up = item.axis.cross(arm).y;
        spin(
            item.pivot,
            item.axis,
            angle.copysign(if up == 0.0 { 1.0 } else { up }),
        )
    }

    /// Vérin : le corps tient à la caisse, la tige au capot ou au coffre.
    fn strut(rig: &Rig, item: &Item, trunk: bool, around: &Around) -> Mat4 {
        let rods = rig.items.iter().filter(|i| i.part == Part::GasRod(trunk));
        let near = |a: &&Item, b: &&Item| {
            let far = |i: &Item| i.pivot.distance_squared(item.pivot);
            far(a).total_cmp(&far(b))
        };
        let Some(rod) = rods.min_by(near) else {
            return Mat4::IDENTITY;
        };
        let far = rod.far();
        let now = if trunk { around.trunk } else { around.hood }.transform_point3(far);
        if matches!(item.part, Part::GasTube(_)) {
            return aimed(item, item.pivot, now);
        }
        let axis = (now - item.pivot).normalize_or(item.axis);
        aimed(item, now - axis * item.reach.1, now)
    }
}

struct Slider {
    pin: Vec3,
    wrist: Vec3,
    rest: Vec3,
}

/// Rapport le plus haut que sait dessiner la boîte de `p`.
#[must_use]
pub fn top_gear(p: &RealCarParams) -> i8 {
    gear_count(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, pivot: Vec3, axis: Vec3, reach: (f32, f32)) -> Item {
        Item {
            rocks: false,
            name: name.to_owned(),
            part: super::super::part(name).unwrap(),
            holder: crate::damage::Role::Body,
            pivot,
            axis,
            reach,
            radius: 0.05,
            center: pivot + axis * (reach.0 + reach.1) * 0.5,
            span: reach.1.abs(),
        }
    }

    /// Quatre cylindres de 88 mm de course, bielles de 146 mm.
    fn engine() -> Rig {
        let mut items = vec![item("engine.crankshaft", Vec3::ZERO, Vec3::X, (0.0, 0.4))];
        for (i, up) in [1.0, -1.0, -1.0, 1.0].into_iter().enumerate() {
            let x = 0.09 * i as f32;
            let pin = Vec3::new(x, 0.044 * up, 0.0);
            let n = i + 1;
            items.push(item(
                &format!("engine.rod_{n}"),
                pin,
                Vec3::X,
                (-0.01, 0.01),
            ));
            let wrist = pin + Vec3::Y * 0.146;
            items.push(item(
                &format!("engine.piston_{n}"),
                wrist,
                Vec3::X,
                (-0.03, 0.03),
            ));
            for (side, z) in [("in", -0.03), ("ex", 0.03)] {
                let at = Vec3::new(x, 0.25, z);
                items.push(item(
                    &format!("engine.valve_{side}_{n}"),
                    at,
                    Vec3::NEG_Y,
                    (0.0, 0.1),
                ));
            }
        }
        items.sort_by(|a, b| a.name.cmp(&b.name));
        Rig {
            items,
            ..Rig::default()
        }
    }

    fn at_angle(degrees: f64) -> Mechanism {
        Mechanism {
            crank: degrees.to_radians(),
            ..Mechanism::default()
        }
    }

    #[test]
    fn pistons_follow_the_exact_crank_and_rod_law() {
        let rig = engine();
        for degrees in (0..720).step_by(7) {
            let m = at_angle(f64::from(degrees));
            let a = (degrees as f32).to_radians();
            let s = m.crank_slider(&rig, 0).unwrap();
            let height = 0.044 * a.cos() + (0.146_f32.powi(2) - (0.044 * a.sin()).powi(2)).sqrt();
            assert!((s.wrist.y - height).abs() < 1e-5, "{degrees}");
            assert!((s.wrist.distance(s.pin) - 0.146).abs() < 1e-5);
            assert!(s.wrist.x.abs() < 1e-6 && s.wrist.z.abs() < 1e-6);
            // La bielle garde ses deux axes sur le maneton et sur le piston.
            let rod = rig.index("engine.rod_1").unwrap();
            let pose = m.inner(&rig, rod, &rig.items[rod], &Around::default());
            let small_end = pose.transform_point3(Vec3::new(0.0, 0.044 + 0.146, 0.0));
            assert!(small_end.distance(s.wrist) < 1e-5);
        }
        // Un et quatre montent ensemble, deux et trois à l'opposé.
        let m = at_angle(180.0);
        let y = |n| m.crank_slider(&rig, n).unwrap().wrist.y;
        assert!((y(0) - y(3)).abs() < 1e-6 && (y(1) - y(0) - 0.088).abs() < 1e-4);
    }

    #[test]
    fn valves_open_in_the_firing_order_and_never_hit_the_piston() {
        let rig = engine();
        for (n, delay) in [(0, 0.0), (2, 180.0), (3, 360.0), (1, 540.0)] {
            let lift = |degrees: f64, cams| at_angle(degrees + delay).lift(&rig, cams, n);
            assert!(lift(0.0, Cams::Intake) < 1e-3, "fermées à l'allumage");
            assert!(lift(0.0, Cams::Exhaust) < 1e-3);
            assert!((lift(250.0, Cams::Exhaust) - LIFT).abs() < 1e-5);
            assert!((lift(470.0, Cams::Intake) - LIFT).abs() < 1e-5);
        }
    }

    #[test]
    fn a_gear_change_keeps_the_teeth_together() {
        let p = RealCarParams::default();
        let mut m = Mechanism::default();
        let rig = engine();
        let drive = Drive {
            running: true,
            rpm: 2000.0,
            gear: 3,
            rolled: [0.4; 4],
            ..Drive::default()
        };
        let own = VehicleEquipment::default();
        m.advance(&rig, &own, Some(&p), &drive, 0.0);
        let before = m.clone();
        m.advance(&rig, &own, Some(&p), &drive, 0.016);
        let out = m.output - before.output;
        assert!((out - 0.4 * f64::from(p.final_drive)).abs() < 1e-5);
        // Le pignon engagé tourne avec l'arbre, les autres non.
        assert!((m.gears[2] - before.gears[2] - out).abs() < 1e-5);
        assert!((m.gears[1] - before.gears[1]) < out * 0.9);
        assert_eq!(m.dogs[1], -1.0);
    }

    #[test]
    fn slow_motion_slows_only_the_mechanics() {
        let rig = engine();
        let slow = VehicleEquipment {
            slow_motion: 0.01,
            windows: [1.0; 4],
            ..VehicleEquipment::default()
        };
        let drive = Drive {
            running: true,
            rpm: 3000.0,
            ..Drive::default()
        };
        let mut m = Mechanism::default();
        m.advance(&rig, &VehicleEquipment::default(), None, &drive, 0.0);
        for _ in 0..60 {
            m.advance(&rig, &slow, None, &drive, 1.0 / 60.0);
        }
        // Un demi-tour en une seconde au lieu de cinquante.
        assert!((m.crank_angle() - TAU * 0.5).abs() < 1e-3);
        assert!((m.windows[0] - 0.29).abs() < 0.01);
    }

    #[test]
    fn suspension_parts_stay_attached_to_the_wheel() {
        let foot = Vec3::new(0.66, -0.29, -1.35);
        let arm_at = Vec3::new(0.345, -0.27, -1.35);
        let top = Vec3::new(0.56, 0.30, -1.325);
        let knuckle = Vec3::new(0.648, -0.10, -1.345);
        let tie = (
            Vec3::new(0.335, -0.23, -1.168),
            Vec3::new(0.655, -0.24, -1.205),
        );
        let along = |a: Vec3, b: Vec3| ((b - a).normalize(), (0.0, a.distance(b)));
        let make = |name: &str, a: Vec3, b: Vec3| {
            let (axis, reach) = along(a, b);
            item(name, a, axis, reach)
        };
        let mut items = vec![
            make("chassis.arm_fr", arm_at, foot),
            make("chassis.damper_fr", top, knuckle),
            make("chassis.strut_fr", top, knuckle),
            make("chassis.spring_fr", top, top.lerp(knuckle, 0.5)),
            make("chassis.tie_rod_r", tie.0, tie.1),
        ];
        items.sort_by(|a, b| a.name.cmp(&b.name));
        let rig = Rig {
            items,
            ..Rig::default()
        };
        let (pin, axis) = rig.kingpin(1).unwrap();
        let m = Mechanism::default();
        let mut hubs = [Mat4::IDENTITY; 4];
        hubs[1] = Mat4::from_translation(Vec3::Y * 0.05) * spin(pin, axis, 0.4);
        let around = Around {
            hubs,
            ..Around::default()
        };
        for (name, near, far) in [
            ("chassis.arm_fr", arm_at, foot),
            ("chassis.tie_rod_r", tie.0, tie.1),
            ("chassis.damper_fr", top, knuckle),
        ] {
            let i = rig.index(name).unwrap();
            let pose = m.pose(&rig, i, &around);
            let end = pose.transform_point3(far);
            let hub = hubs[1].transform_point3(far);
            assert!(end.distance(hub) < 0.012, "{name} : {end} loin de {hub}");
            // Rien ne s'étire.
            let long = pose.transform_point3(near).distance(end);
            assert!((long - near.distance(far)).abs() < 1e-4, "{name}");
        }
        // Braquer à gauche pousse la crémaillère vers la droite : la biellette est derrière l'axe.
        assert!(m.rack(&rig, &around) > 0.02);
        let i = rig.index("chassis.spring_fr").unwrap();
        let pose = m.pose(&rig, i, &around);
        assert!(pose.transform_point3(top).distance(top) < 1e-5);
        let squeezed = pose.transform_point3(top.lerp(knuckle, 0.5)).distance(top);
        assert!(squeezed < top.distance(knuckle) * 0.5 - 0.02);
    }

    #[test]
    fn a_lowered_window_hides_in_the_door() {
        let axis = Vec3::new(-0.35, 0.94, 0.0).normalize();
        let glass = item(
            "body.wiper_l",
            Vec3::new(0.78, 0.65, 0.0),
            axis,
            (-0.2, 0.2),
        );
        let m = Mechanism::default();
        let head = glass.pivot + axis * 0.2;
        let slot = glass.pivot - axis * 0.2;
        assert_eq!(m.lowered(&glass, 0.0), Mat4::IDENTITY);
        let down = m.lowered(&glass, 1.0);
        assert!((down.transform_point3(head).y - slot.y).abs() < 0.02);
        let foot = down.transform_point3(slot);
        assert!(
            foot.y < slot.y - 0.35 && (foot.x - slot.x).abs() < 0.06,
            "{foot}"
        );
        // À mi-course, elle passe toujours par la fente.
        let half = m.lowered(&glass, 0.5).inverse().transform_point3(slot);
        assert!((half - slot).cross(axis).length() < 1e-4);
    }

    #[test]
    fn the_lever_goes_through_neutral() {
        assert_eq!(slot_of(1), [-1.0, 1.0]);
        assert_eq!(slot_of(4), [0.0, -1.0]);
        assert_eq!(slot_of(-1), [-2.0, 1.0]);
        let rig = Rig::default();
        let own = VehicleEquipment {
            gearbox: Gearbox::Manual,
            ..VehicleEquipment::default()
        };
        let mut m = Mechanism::default();
        let drive = |gear| Drive {
            gear,
            ..Drive::default()
        };
        m.advance(&rig, &own, None, &drive(2), 0.0);
        assert_eq!(m.lever, [-1.0, -1.0]);
        for _ in 0..120 {
            m.advance(&rig, &own, None, &drive(5), 1.0 / 120.0);
            let [side, ahead] = m.lever;
            let between = (side - side.round()).abs() > 0.06;
            assert!(!between || ahead.abs() < 0.3, "{side} {ahead}");
        }
        assert_eq!(m.lever, [1.0, 1.0]);
    }
}
