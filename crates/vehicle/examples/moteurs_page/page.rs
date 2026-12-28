//! Moteur de la page « Forge à sons », recopié équation par équation : pression et masse de gaz de
//! chaque cylindre, écoulement par les soupapes, ondes dans l'échappement et l'admission.
//!
//! Il ne sert qu'à la comparaison : le jeu garde `se_audio::motor`. Le démarreur et l'arrêt de la
//! page ne sont pas repris. Unités SI ; le résultat est la pression à un mètre (Pa).

use std::f64::consts::{PI, TAU};

use se_audio::{EngineLayout, EngineSound};

pub const RATE: f64 = 48_000.0;
const DT: f64 = 1.0 / RATE;
const AIR: f64 = 1.2;
const ATMOSPHERE: f64 = 101_325.0;
/// Constante de l'air (J/kg/K).
const GAS: f64 = 287.0;
/// Rapport des chaleurs massiques des gaz chauds.
const GAMMA: f64 = 1.33;

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0.cast_signed()) / 2_147_483_648.0
    }
}

/// Résonance du bloc.
struct Ring {
    a1: f64,
    a2: f64,
    g: f64,
    y: [f64; 2],
    x: [f64; 2],
}

impl Ring {
    fn new(hz: f64, q: f64, gain: f64) -> Self {
        let w = TAU * hz * DT;
        let r = (-w / (2.0 * q)).exp();
        Self {
            a1: 2.0 * r * w.cos(),
            a2: -r * r,
            g: (1.0 - r * r) * 0.5 * gain,
            y: [0.0; 2],
            x: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.g * (x - self.x[1]) + self.a1 * self.y[0] + self.a2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Bout ouvert d'un tuyau.
struct Mouth {
    k: f64,
    y: f64,
    z: f64,
    u: f64,
    area: f64,
    speed: f64,
    mach: f64,
    /// Les gaz qui sortent emportent une part de l'onde.
    flow: bool,
    out: f64,
}

impl Mouth {
    fn new(radius: f64, speed: f64, rho: f64, flow: bool) -> Self {
        let area = PI * radius * radius;
        let cutoff = (0.55 * speed / (TAU * radius) * 1.6).min(RATE * 0.45);
        Self {
            k: 1.0 - (-TAU * cutoff / RATE).exp(),
            y: 0.0,
            z: rho * speed / area,
            u: 0.0,
            area,
            speed,
            mach: 0.0,
            flow,
            out: 0.0,
        }
    }

    fn run(&mut self, p: f64) -> f64 {
        self.y += (p - self.y) * self.k;
        let back = -0.985 * self.y * (1.0 - (1.6 * self.mach).min(0.6));
        let u = (p - back) / self.z;
        self.out = AIR / (4.0 * PI) * (u - self.u) * RATE;
        self.u = u;
        if self.flow {
            self.mach += (u.abs() / self.area / self.speed - self.mach) * 40.0 / RATE;
        }
        back
    }
}

/// Tuyau droit : deux ondes qui se croisent. Les fortes surpressions vont plus vite.
struct Pipe {
    delay: f64,
    forward: Vec<f64>,
    backward: Vec<f64>,
    at: usize,
    gain: f64,
    k: f64,
    soft: [f64; 2],
    area: f64,
    /// Ce qui arrive au bout, ce qui revient au début.
    end: f64,
    start: f64,
}

impl Pipe {
    fn new(length: f64, speed: f64, radius: f64, loss: f64) -> Self {
        let delay = (length / speed * RATE).max(1.5);
        let count = ((delay + 40.0).ceil() as usize).next_power_of_two();
        let cutoff = (9000.0 * (radius / 0.025).sqrt() / length.max(0.2)).min(RATE * 0.45);
        Self {
            delay,
            forward: vec![0.0; count],
            backward: vec![0.0; count],
            at: 0,
            gain: (-loss * length).exp(),
            k: 1.0 - (-TAU * cutoff / RATE).exp(),
            soft: [0.0; 2],
            area: PI * radius * radius,
            end: 0.0,
            start: 0.0,
        }
    }

    fn read(line: &[f64], at: usize, delay: f64) -> f64 {
        let whole = delay.ceil();
        let t = whole - delay;
        let mask = line.len() - 1;
        let i = at + line.len() - whole as usize;
        line[i & mask] * (1.0 - t) + line[(i + 1) & mask] * t
    }

    fn take(&mut self, steep: f64) {
        let mut v = Self::read(&self.forward, self.at, self.delay);
        if steep != 0.0 {
            let s = (0.87 * v / ATMOSPHERE).clamp(-0.12, 0.35) * steep;
            let delay = (self.delay * (1.0 - s / (1.0 + s))).max(1.2);
            v = Self::read(&self.forward, self.at, delay);
        }
        self.soft[0] += (v * self.gain - self.soft[0]) * self.k;
        let r = Self::read(&self.backward, self.at, self.delay);
        self.soft[1] += (r * self.gain - self.soft[1]) * self.k;
        [self.end, self.start] = self.soft;
    }

    fn put(&mut self, forward: f64, backward: f64) {
        self.forward[self.at] = forward;
        self.backward[self.at] = backward;
        self.at = (self.at + 1) & (self.forward.len() - 1);
    }
}

/// Réglages de la page.
#[derive(Debug, Clone)]
pub struct Parts {
    pub cylinders: usize,
    /// Deux rangées : en V, ou à plat.
    pub vee: bool,
    pub flat: bool,
    pub cross: bool,
    /// Cylindrée (L).
    pub litres: f64,
    pub diesel: bool,
    pub turbo: f64,
    pub idle: f64,
    pub redline: f64,
    /// Longueurs du collecteur, de la ligne et du conduit d'admission (m).
    pub primary: f64,
    pub exhaust: f64,
    pub intake: f64,
    pub uneven: f64,
    pub muffler: f64,
    pub rough: f64,
    pub pops: f64,
    /// Écart entre les deux sorties (m).
    pub gap: f64,
    /// Place de l'oreille (0 : derrière la sortie, 1 : capot ouvert).
    pub listen: f64,
}

impl Default for Parts {
    /// La berline de la page.
    fn default() -> Self {
        Self {
            cylinders: 4,
            vee: false,
            flat: false,
            cross: false,
            litres: 1.6,
            diesel: false,
            turbo: 0.0,
            idle: 800.0,
            redline: 6500.0,
            primary: 0.4,
            exhaust: 3.2,
            intake: 0.45,
            uneven: 0.2,
            muffler: 0.6,
            rough: 0.3,
            pops: 0.0,
            gap: 0.0,
            listen: 0.0,
        }
    }
}

impl Parts {
    /// Les mêmes pièces que `design`, moteur du jeu, dans les réglages de la page.
    pub fn of(design: &EngineSound) -> Self {
        let design = design.safe();
        let line = design.exhaust.as_ref();
        let litres = f64::from(design.displacement);
        let vee = design.layout == EngineLayout::V;
        let cross = design.cross_plane && design.cylinders == 8 && vee;
        let muffler = line.map_or(design.muffler, |e| e.quiet(design.displacement));
        Self {
            cylinders: design.cylinders as usize,
            vee,
            flat: design.layout == EngineLayout::APlat,
            cross,
            litres,
            diesel: design.diesel > 0.0,
            turbo: design.turbo.into(),
            idle: design.idle_rpm.into(),
            redline: design.redline_rpm.into(),
            primary: line.map_or(0.4, |e| e.header_length.into()),
            exhaust: line.map_or(design.exhaust_length, |e| e.pipe_length).into(),
            intake: 0.45,
            uneven: if cross { 0.4 } else { 0.2 },
            muffler: muffler.into(),
            rough: design.roughness.into(),
            pops: design.crackle.into(),
            gap: if vee && !cross { 0.1 } else { 0.0 },
            listen: if design.diesel > 0.0 { 0.25 } else { 0.0 },
        }
    }

    /// Angle (degrés) et rangée de chaque explosion.
    fn firing(&self) -> Vec<(f64, usize)> {
        let n = self.cylinders;
        match n {
            1 => vec![(0.0, 0)],
            2 => vec![(0.0, 0), (if self.vee { 315.0 } else { 360.0 }, 0)],
            8 if self.vee && self.cross => (0..8)
                .map(|i| (90.0 * i as f64, [0, 1, 1, 0, 1, 0, 0, 1][i]))
                .collect(),
            _ => {
                let two = (self.vee || self.flat) && n > 4;
                (0..n)
                    .map(|i| (i as f64 * 720.0 / n as f64, if two { i % 2 } else { 0 }))
                    .collect()
            }
        }
    }
}

struct Cylinder {
    bank: usize,
    /// Remplissage, un peu différent d'un cylindre à l'autre.
    fill: f64,
    /// Angle du vilebrequin (degrés, 0 à 720).
    turn: f64,
    volume: f64,
    pressure: f64,
    mass: f64,
    heat: f64,
    strength: f64,
    premix: f64,
    missed: bool,
    pipe: Pipe,
    impedance: f64,
    jet: [f64; 2],
}

/// Ligne d'échappement d'une rangée : tuyau, pot, sortie.
struct Line {
    main: Pipe,
    muffler: Pipe,
    tail: Pipe,
    mouth: Mouth,
    soft: f64,
    soft_k: f64,
    /// Part de l'onde renvoyée à l'entrée du pot.
    turned: f64,
    pop: f64,
    bang: f64,
    hiss: f64,
    joint: f64,
}

pub struct PageEngine {
    parts: Parts,
    noise: Noise,
    pub rpm: f64,
    /// Régime demandé, et pédale (0 à 1).
    pub target: f64,
    pub gas: f64,
    throttle: f64,
    fade: f64,
    cutting: bool,
    swept: f64,
    dead_volume: f64,
    exhaust_area: f64,
    intake_area: f64,
    opens: f64,
    closes: f64,
    /// Masse volumique des gaz dans le collecteur et à la sortie.
    rho: [f64; 2],
    cylinders: Vec<Cylinder>,
    lines: Vec<Line>,
    late: usize,
    waiting: Vec<f64>,
    waiting_at: usize,
    intake: Pipe,
    intake_mouth: Mouth,
    intake_z: f64,
    intake_soft: [f64; 2],
    airbox: f64,
    block: Vec<Ring>,
    wiebe: [f64; 90],
    spark: f64,
    leak: f64,
    spin: f64,
    whistle: f64,
    whistle_noise: f64,
}

impl PageEngine {
    pub fn new(parts: &Parts) -> Self {
        const OWN: [f64; 12] = [
            0.6, -1.0, 0.3, 0.9, -0.5, -0.2, 1.0, -0.8, 0.1, 0.7, -0.6, 0.4,
        ];
        let p = parts.clone();
        let swept = p.litres / 1000.0 / p.cylinders as f64;
        let bore = (4.0 * swept / PI).cbrt();
        let piston = PI * bore * bore / 4.0;
        let ratio = if p.diesel { 17.0 } else { 10.5 };
        // Un moteur qui tourne vite a de plus grandes soupapes, ouvertes plus longtemps.
        let quick = ((p.redline - 6500.0) / 2500.0).clamp(0.0, 1.0);
        let heat = [950.0, 690.0, 500.0];
        let speed = [1.36, 1.37, 1.39];
        let speed: [f64; 3] = std::array::from_fn(|i| (speed[i] * GAS * heat[i]).sqrt());
        let rho = [ATMOSPHERE / GAS / heat[0], ATMOSPHERE / GAS / heat[2]];
        let order = p.firing();
        let banks = if order.iter().any(|o| o.1 == 1) { 2 } else { 1 };
        let (header, share) = (bore * 0.23, (p.litres / 2.0 / banks as f64).sqrt());
        let line = 0.026 * share.sqrt();
        let mut seen = [0_usize; 2];
        let cylinders = order.iter().enumerate().map(|(i, &(angle, bank))| {
            let j = seen[bank] as f64;
            seen[bank] += 1;
            let length = p.primary
                * (1.0 + p.uneven * ((j * 2.6 + i as f64 * 0.7) % 3.0 - 0.9) * 0.55)
                * (1.0 + 0.07 * OWN[(i * 5 + 2) % 12]);
            Cylinder {
                bank,
                fill: 1.0 + 0.06 * OWN[i % 12],
                turn: (720.0 - angle) % 720.0,
                volume: 0.0,
                pressure: ATMOSPHERE,
                mass: ATMOSPHERE * swept / GAS / 330.0,
                heat: 0.0,
                strength: 1.0,
                premix: 0.0,
                missed: false,
                pipe: Pipe::new(length.max(0.08), speed[0], header, 0.1),
                impedance: rho[0] * speed[0] / (PI * header * header),
                jet: [0.0; 2],
            }
        });
        let cylinders = cylinders.collect();
        let mu = p.muffler;
        let chamber = 1.0 + 5.5 * mu;
        let lines = (0..banks).map(|_| Line {
            main: Pipe::new((p.exhaust * 0.62).max(0.15), speed[1], line, 0.16),
            muffler: Pipe::new(
                0.12 + 0.42 * mu,
                speed[2],
                line * chamber.sqrt(),
                0.1 + 3.4 * mu,
            ),
            tail: Pipe::new((p.exhaust * 0.38 - 0.1).max(0.12), speed[2], line, 0.16),
            mouth: Mouth::new(line, speed[2], rho[1], true),
            soft: 0.0,
            soft_k: 1.0 - (-TAU * (14_000.0 * 0.09_f64.powf(mu)) / RATE).exp(),
            turned: (1.0 - chamber) / (1.0 + chamber),
            pop: 0.0,
            bang: 0.0,
            hiss: 0.0,
            joint: 0.0,
        });
        let throat = 0.021 * (p.litres / 1.6).sqrt();
        let size = (0.5 / (swept * 1000.0)).cbrt().powf(0.4);
        let block = [
            (430.0, 3.5, 0.5),
            (690.0, 4.0, 0.8),
            (980.0, 4.5, 1.0),
            (1290.0, 5.0, 1.0),
            (1650.0, 5.0, 1.0),
            (2080.0, 5.5, 0.9),
            (2560.0, 5.5, 0.8),
            (3150.0, 6.0, 0.6),
            (4050.0, 6.0, 0.4),
            (5300.0, 6.0, 0.25),
        ];
        // Dégagement de chaleur : une loi de Wiebe.
        let burnt = |i: usize| {
            let x = i as f64 / 90.0;
            if p.diesel {
                1.0 - (-5.0 * x.powf(1.6)).exp()
            } else {
                1.0 - (-5.0 * (x / 0.62).min(1.0).powi(3)).exp()
            }
        };
        Self {
            noise: Noise(4242),
            rpm: p.idle,
            target: p.idle,
            gas: 0.0,
            throttle: 0.0,
            fade: 0.0,
            cutting: false,
            swept,
            dead_volume: swept / (ratio - 1.0),
            exhaust_area: piston * (0.15 + 0.06 * quick),
            intake_area: piston * 0.2,
            opens: 500.0 - 22.0 * quick,
            closes: 735.0 + 14.0 * quick,
            rho,
            cylinders,
            lines: lines.collect(),
            late: ((p.gap * 0.6 / 343.0 * RATE).round() as usize).min(1000),
            waiting: vec![0.0; 1024],
            waiting_at: 0,
            intake: Pipe::new(p.intake, 343.0, throat, 0.1),
            intake_mouth: Mouth::new(throat, 343.0, AIR, false),
            intake_z: AIR * 343.0 / (PI * throat * throat),
            intake_soft: [0.0; 2],
            airbox: 1.0 - 0.8 * (mu * 1.8).min(1.0),
            block: block.map(|(hz, q, g)| Ring::new(hz * size, q, g)).into(),
            wiebe: std::array::from_fn(|i| (burnt(i + 1) - burnt(i)) / burnt(90)),
            spark: if p.diesel { 354.0 } else { 342.0 },
            leak: 0.0,
            spin: 0.0,
            whistle: 0.0,
            whistle_noise: 0.0,
            parts: p,
        }
    }

    /// Volume d'un cylindre à l'angle `turn`.
    fn volume(&self, turn: f64) -> f64 {
        let c = (turn * PI / 180.0).cos();
        self.dead_volume + self.swept * ((1.0 - c) * 0.5 + 0.3 * (1.0 - (2.0 * c * c - 1.0)) / 8.0)
    }

    /// Le moteur suit la pédale, et le rupteur coupe l'allumage au régime maximal.
    fn turn(&mut self) {
        let (top, diesel) = (self.parts.redline, self.parts.diesel);
        let over = self.target > top * 1.005;
        if over && !diesel {
            let (fall, rise) = (0.5 * top, 1.5 * top);
            let band = 1.0 / (12.0 * (1.0 / fall + 1.0 / rise));
            self.rpm += if self.cutting {
                -fall
            } else if self.rpm < top - band * 1.5 {
                2.5 * rise
            } else {
                rise
            } / RATE;
            if self.rpm >= top {
                self.cutting = true;
            } else if self.rpm < top - band {
                self.cutting = false;
            }
        } else {
            self.cutting = false;
            self.rpm += (self.target.min(top) - self.rpm) / (RATE * 0.05);
        }
        let gas = if diesel && over { 0.25 } else { self.gas };
        self.throttle += (gas - self.throttle) / (RATE * 0.03);
        self.fade += (1.0 - self.fade) / (RATE * 0.05);
    }

    /// Échantillon suivant.
    pub fn step(&mut self) -> f64 {
        self.turn();
        let (rpm, idle_rpm, redline) = (self.rpm, self.parts.idle, self.parts.redline);
        let (diesel, rough, pops) = (self.parts.diesel, self.parts.rough, self.parts.pops);
        let (muffler, turbo) = (self.parts.muffler, self.parts.turbo);
        let step = rpm * 6.0 / RATE;
        let idle = (1.0 - (rpm - idle_rpm) / 500.0).max(0.0);
        let cut = self.throttle < 0.03 && rpm > idle_rpm + 700.0;
        let load = self.throttle.max(0.1 * idle).max(0.02);
        let spin = if turbo > 0.0 {
            load * rpm / redline
        } else {
            0.0
        };
        self.spin += (spin - self.spin) / (RATE * 0.6);
        self.leak += (if cut { 0.22 } else { 0.0 } - self.leak) / (RATE * 0.05);
        let vacuum = (rpm / 700.0).min(1.0);
        let boost = 1.0 + turbo * self.spin * 1.1;
        let open = (0.28 + 0.72 * load.powf(0.6) + self.leak).min(1.0);
        let manifold = ATMOSPHERE
            * boost
            * if diesel {
                1.0
            } else {
                1.0 - vacuum * (1.0 - open)
            };
        let premix = if diesel {
            0.1 + 0.3 * (1.0 - load).powi(2)
        } else {
            0.0
        };
        let quick = (0.0011 * rpm * 6.0).clamp(3.0, 9.0);
        let (mut slam, mut ring, mut drawn) = (0.0, 0.0, 0.0);
        // Réglage à l'oreille : sans lui, le frein moteur sort plus fort que plein gaz.
        let over = 1.0 - 2.6 * self.leak;

        for line in &mut self.lines {
            line.main.take(1.0);
            line.muffler.take(0.0);
            line.tail.take(0.6);
        }
        let (mut push, mut area) = ([0.0; 2], [0.0; 2]);
        for c in &mut self.cylinders {
            c.pipe.take(0.7);
            push[c.bank] += c.pipe.area * c.pipe.end;
            area[c.bank] += c.pipe.area;
        }
        for (b, line) in self.lines.iter_mut().enumerate() {
            let main = &line.main;
            line.joint = 2.0 * (push[b] + main.area * main.start) / (area[b] + main.area);
        }
        for i in 0..self.cylinders.len() {
            let before = self.cylinders[i].turn;
            let mut turn = before + step;
            if turn >= 720.0 {
                turn -= 720.0;
            }
            let volume = self.volume(turn);
            let was = match self.cylinders[i].volume {
                0.0 => self.volume(before),
                v => v,
            };
            let c = &mut self.cylinders[i];
            c.turn = turn;
            c.volume = volume;
            let old = c.pressure;
            let mut change = -GAMMA * c.pressure * (volume - was);
            // Allumage : la chaleur dépend de l'air enfermé et varie d'un cycle à l'autre.
            if before < self.spark && turn >= self.spark {
                let low = 1.0 - load;
                let spread = rough * (0.12 + 0.5 * low * low);
                c.strength = (1.0 + spread * (self.noise.next() + self.noise.next())).max(0.1);
                let fuel = c.mass / 14.7
                    * if diesel {
                        (0.12 + 0.62 * load) * if idle > 0.0 { 0.8 } else { 1.0 }
                    } else {
                        0.92
                    };
                c.heat = if cut || self.cutting {
                    0.0
                } else {
                    fuel * 43e6 * 0.74 * c.strength * c.fill
                };
                c.premix = 1.0 + 0.5 * self.noise.next();
                c.missed = self.cutting;
            }
            // Mélange non brûlé : il s'enflamme parfois dans l'échappement.
            if c.missed && before < 520.0 && turn >= 520.0 {
                c.missed = false;
                if self.noise.next() > 0.3 - 0.9 * pops {
                    let pop = 11_000.0 * (0.6 + pops) * (1.0 + 0.5 * self.noise.next());
                    let line = &mut self.lines[c.bank];
                    line.pop = line.pop.max(pop);
                }
            }
            if turn > self.spark && turn < self.spark + 90.0 && c.heat != 0.0 {
                let since = turn - self.spark;
                let w = premix * c.premix;
                let mut burn = self.wiebe[(since as usize).min(89)] * (1.0 - w);
                if w != 0.0 && since < quick {
                    burn += w * PI / 2.0 / quick * (PI * since / quick).sin();
                }
                change += (GAMMA - 1.0) * c.heat * burn * step;
            }
            // Échappement : écoulement par la soupape, bloqué à la vitesse du son.
            let back = c.pipe.start;
            let mut blown = 0.0;
            let te = if turn < 40.0 { turn + 720.0 } else { turn };
            if te > self.opens && te < self.closes {
                let l = (PI * (te - self.opens) / (self.closes - self.opens)).sin();
                let a = self.exhaust_area * (1.5 * l * l).min(1.0);
                if a > 1e-7 {
                    let drive = c.pressure - ATMOSPHERE - 2.0 * back;
                    let rho = (c.mass / volume).max(0.15);
                    // Le gaz se détend jusqu'à la pression du tuyau : il y prend plus de place.
                    let (up, down) = if drive > 0.0 {
                        let down = (ATMOSPHERE / c.pressure).min(1.0).powf(0.75);
                        (rho, rho * down)
                    } else {
                        (self.rho[0], self.rho[0])
                    };
                    let k = (0.72 * a).powi(2) * 2.0 * up / (down * down);
                    let z = c.impedance;
                    blown = k * (-z + (z * z + 4.0 * drive.abs() / k).sqrt()) / 2.0;
                    let most =
                        0.72 * a * (GAMMA * c.pressure.max(ATMOSPHERE) / up).sqrt() * 0.58 * up
                            / down;
                    blown = blown.min(most).copysign(drive);
                    let gone = (blown * DT * down).clamp(-0.2 * c.mass, 0.2 * c.mass);
                    change -= GAMMA * c.pressure * gone / rho;
                    c.mass -= gone;
                }
            }
            let ti = if turn < 300.0 { turn + 720.0 } else { turn };
            if ti > 705.0 && ti < 940.0 {
                let l = (PI * (ti - 705.0) / 235.0).sin();
                let rho = manifold / GAS / 310.0;
                let d = manifold - c.pressure;
                let speed = (2.0 * d.abs() / rho + 25.0).sqrt() - 5.0;
                let most = volume * 0.12 * RATE;
                let u = (0.7 * self.intake_area * l * l * speed)
                    .min(most)
                    .copysign(d);
                let room = 0.25 * d.abs() * volume / (GAMMA * GAS * 330.0);
                let come = (u * DT * rho).clamp(-room, room);
                c.mass += come;
                change += GAMMA * GAS * 310.0 * come;
                drawn += come / DT / AIR;
            }
            if (te > self.closes && te - step <= self.closes) || (ti > 940.0 && ti - step <= 940.0)
            {
                slam += (rpm / 6000.0).powf(1.3);
            }
            c.pressure = (c.pressure + change / volume).max(8000.0);
            c.mass = c.mass.max(1e-7);
            ring += c.pressure - old;
            // Turbulence du jet à la soupape.
            c.jet[0] += (self.noise.next() - c.jet[0]) * 0.09;
            c.jet[1] += (c.jet[0] - c.jet[1]) * 0.09;
            let sent = back + c.impedance * blown * over * (1.0 + c.jet[1] * 0.2);
            let returned = self.lines[c.bank].joint - c.pipe.end;
            c.pipe.put(sent, returned);
        }

        let mut sound = 0.0;
        for (b, e) in self.lines.iter_mut().enumerate() {
            let mut f = e.joint - e.main.start;
            // Pétarades au lever de pied.
            if pops > 0.0
                && self.throttle < 0.06
                && rpm > redline * 0.38
                && self.noise.next().abs() < pops * 9.0 / RATE
            {
                e.pop = 26_000.0 * (0.35 + self.noise.next().abs());
            }
            if e.pop > 50.0 || e.bang > 50.0 {
                e.bang += (e.pop - e.bang) / (RATE * 0.0003);
                f += e.bang * (1.0 + 0.8 * e.hiss);
                e.pop *= (-1.0 / (RATE * 0.0011)).exp();
            }
            let first = e.turned * (e.main.end - e.muffler.start);
            let into = e.main.end + first;
            e.main.put(f, e.muffler.start + first);
            e.soft += (e.muffler.end - e.soft) * e.soft_k;
            let second = -e.turned * (e.soft - e.tail.start);
            e.muffler.put(into, e.tail.start + second);
            let speed = e.mouth.u.abs() / e.main.area;
            e.hiss += (self.noise.next() - e.hiss) * 0.06;
            let hiss = e.hiss * 0.006 * self.rho[1] * speed * speed * (1.0 - 0.55 * muffler);
            let back = e.mouth.run(e.tail.end);
            e.tail.put(e.soft + second + hiss, back);
            if b == 1 && self.late > 1 {
                self.waiting_at = (self.waiting_at + 1) & 1023;
                self.waiting[self.waiting_at] = e.mouth.out;
                sound += self.waiting[(self.waiting_at + 1024 - self.late) & 1023] * 0.9;
            } else {
                sound += e.mouth.out;
            }
        }

        // Admission : l'air aspiré par à-coups fait sonner le conduit.
        self.intake.take(0.0);
        let back = self.intake_mouth.run(self.intake.end);
        self.intake_soft[0] += (drawn - self.intake_soft[0]) * 0.3;
        self.intake_soft[1] += (self.intake_soft[0] - self.intake_soft[1]) * 0.3;
        let sent = self.intake.start - self.intake_z * self.intake_soft[1] * 0.8;
        self.intake.put(sent, back);
        let intake = self.intake_mouth.out * (0.12 + 0.88 * load) * self.airbox;

        // Bloc : la montée de pression et les soupapes font vibrer la fonte.
        let hit = ring * 6e-5 + slam * 0.22 * (0.6 + 0.4 * self.noise.next());
        let mut block = 0.0;
        for (i, r) in self.block.iter_mut().enumerate() {
            let y = r.run(hit);
            block += if i % 2 == 1 { -y } else { y };
        }
        if turbo > 0.0 {
            self.whistle += (1800.0 + 9500.0 * self.spin) / RATE;
            self.whistle_noise += (self.noise.next() - self.whistle_noise) * 0.25;
            let tone = (TAU * self.whistle + 1.5 * self.whistle_noise).sin();
            block += (tone * 0.5 + self.whistle_noise) * 0.03 * turbo * self.spin * self.spin;
        }
        let near = self.parts.listen;
        (sound * (1.0 - 0.75 * near) + intake * (0.35 + 0.65 * near) + block * (0.35 + 2.2 * near))
            * self.fade
    }
}
