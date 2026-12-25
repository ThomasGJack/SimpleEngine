//! Essais des lois exactes, sans moteur autour : chaînette, corde vibrante, cabestan, rupture et
//! palan. Les tests et le tableau de fidélité (`se_fidelity`) lisent les mêmes mesures.

use glam::{DMat3, DQuat, DVec3};
use se_ecs::RopeKind;
use se_physics::rapier3d::prelude as rp;

use crate::matter::RopeMatter;
use crate::mesh::Grain;
use crate::reeve::{Reeve, Wheel};
use crate::solid::Solid;
use crate::web::{Body, Chain, Hold, Law, Pin, Web};

/// Grandeur mesurée, et ce que dit la loi.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trial {
    /// Mesurée.
    pub measured: f64,
    /// Attendue.
    pub expected: f64,
}

impl Trial {
    fn new(measured: f64, expected: f64) -> Self {
        Self { measured, expected }
    }

    /// Écart relatif, signé.
    #[must_use]
    pub fn error(&self) -> f64 {
        self.measured / self.expected - 1.0
    }
}

const G: f64 = 9.81;

fn cable() -> Law {
    Law {
        mass: 0.359,
        stretch: 3.67e6,
        bend: 0.0,
        lag: 1e-4,
        loss: 0.0,
        radius: 0.005,
        firmness: 2e9,
        friction: 0.3,
        strength: 58.4e3,
        strands: 6.0,
        wear: 0.0,
        section: 3.3e-5,
        sheath: None,
        rigid: false,
    }
}

fn pin(node: u32, at: DVec3) -> Pin {
    Pin {
        ends: [Hold::Node(0, node), Hold::World(at, DVec3::ZERO)],
        firmness: 1e10,
        force: DVec3::ZERO,
    }
}

fn hung(a: DVec3, b: DVec3, length: f64, n: usize, law: Law) -> Web {
    let sag = (0.375 * a.distance(b) * (length - a.distance(b)).max(0.0)).sqrt();
    let at: Vec<DVec3> = (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            a.lerp(b, t) - DVec3::Y * (4.0 * sag * t * (1.0 - t))
        })
        .collect();
    let mut w = Web::default();
    w.gravity = DVec3::Y * -G;
    w.chains.push(Chain::line(&at, law, Some(length)));
    w.pins = vec![pin(0, a), pin(n as u32, b)];
    w
}

/// Câble de 23 m entre deux appuis à 20 m et 3 m de haut : flèche (m), puis tension à chaque bout
/// (N), avec `n` brins.
#[must_use]
pub fn catenary(n: usize) -> [Trial; 3] {
    let (a, b) = (DVec3::ZERO, DVec3::new(20.0, 3.0, 0.0));
    let mut w = hung(
        a,
        b,
        23.0,
        n,
        Law {
            stretch: 1e9,
            ..cable()
        },
    );
    for _ in 0..3000 {
        w.step(1.0 / 60.0, &[], 0.0);
        for x in &mut w.chains[0].nodes {
            x.velocity *= 0.98;
        }
    }
    // √(L² − v²) = 2 c sinh(h / 2c)
    let goal = (23.0f64 * 23.0 - 9.0).sqrt();
    let (mut lo, mut hi) = (0.5, 200.0);
    for _ in 0..200 {
        let c = 0.5 * (lo + hi);
        if 2.0 * c * (10.0f64 / c).sinh() > goal {
            lo = c
        } else {
            hi = c
        }
    }
    let c = lo;
    let mid = 10.0 - c * (3.0f64 / 23.0).atanh();
    let y = |x: f64| c * ((x - mid) / c).cosh();
    let low = y(0.0) - c;
    let ends = [0.359 * G * y(0.0), 0.359 * G * y(20.0)];
    let got = w.chains[0]
        .nodes
        .iter()
        .map(|n| -n.at.y)
        .fold(0.0, f64::max);
    let pulls = [w.pins[0].force.length(), w.pins[1].force.length()];
    [
        Trial::new(got, low),
        Trial::new(pulls[0], ends[0]),
        Trial::new(pulls[1], ends[1]),
    ]
}

/// Fréquence (Hz) d'un câble de 30 m tendu à deux tonnes, avec `n` brins et `rate` pas par seconde.
#[must_use]
pub fn pitch(n: usize, rate: f64) -> Trial {
    let length = 30.0;
    let law = cable();
    let tension = 20_000.0;
    let mut w = hung(
        DVec3::ZERO,
        DVec3::X * length,
        length / (1.0 + tension / law.stretch),
        n,
        law,
    );
    w.gravity = DVec3::ZERO;
    for (i, x) in w.chains[0].nodes.iter_mut().enumerate() {
        x.at.y = 0.02 * (std::f64::consts::PI * i as f64 / n as f64).sin();
    }
    let (mut last, mut ups, mut t, mut high) = (1.0, vec![], 0.0, 0.0f64);
    for _ in 0..(rate * 5.0) as usize {
        w.step(1.0 / rate, &[], 0.0);
        t += 1.0 / rate;
        let y = w.chains[0].nodes[n / 2].at.y;
        if last < 0.0 && y >= 0.0 {
            ups.push(t - y / (y - last) / rate);
        }
        if t > 4.0 {
            high = high.max(y);
        }
        last = y;
    }
    let f = match ups.as_slice() {
        [first, .., last] => (ups.len() - 1) as f64 / (last - first),
        _ => 0.0,
    };
    let real = (tension / 0.359).sqrt() / (2.0 * length);
    Trial::new(f, real)
}

/// Rapport des tensions quand une corde enroulée de `turns` tours autour d'un poteau glisse, pour un
/// frottement de 0,3.
#[must_use]
pub fn capstan(turns: f64, radius: f64) -> Trial {
    let law = Law {
        mass: 0.1,
        stretch: 1.5e5,
        lag: 2e-3,
        loss: 0.0,
        firmness: 5e7,
        ..cable()
    };
    let r = radius + law.radius;
    let post = Solid::fixed(
        1,
        rp::SharedShape::cylinder(2.0, radius),
        DVec3::ZERO,
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        0.3,
    );
    // Hélice autour du poteau, puis deux bouts droits.
    let full = turns * std::f64::consts::TAU;
    let steps = 12.0 * turns;
    let back = DVec3::new(0.0, 1.0, 0.0035 / r);
    let mut at = vec![DVec3::X * -r - back, DVec3::X * -r - back * 0.5];
    for i in 0..=steps as usize {
        let a = full * i as f64 / steps;
        at.push(DVec3::new(-r * a.cos(), r * a.sin(), 0.0035 * a));
    }
    let last = at[at.len() - 1];
    // Les bouts partent dans l'axe de l'hélice : rien ne pousse la corde de côté.
    let away = DVec3::new(full.sin(), full.cos(), 0.0035 / r);
    at.push(last + away * 0.5);
    at.push(last + away * 1.0);
    let mut w = Web::default();
    w.chains.push(Chain::line(&at, law, None));
    w.chains[0].nodes[0].held = true;
    let hold = 100.0;
    let h = 1.0 / 240.0;
    let mut pull = hold;
    let mut slipped = 0.0;
    let expected = hold * (0.3 * full).exp();
    let (mut worst, mut passes, mut start, mut mean) = (0, 0, 0.0, 0.0);
    for step in 0..6000 {
        let c = &mut w.chains[0];
        let grain = Grain {
            longest: 0.5,
            shortest: 0.5,
        };
        c.refine(grain);
        c.watch(std::slice::from_ref(&post), &[], (h, 0.0), [None, None]);
        let n = c.nodes.len() - 1;
        c.nodes[0].load = back * -hold;
        if step > 500 {
            pull += expected / 4000.0;
        }
        c.nodes[n].load = away * pull;
        let e = w.step(h, std::slice::from_ref(&post), 0.0);
        worst = worst.max(e.passes);
        passes += e.passes;
        let place = w.chains[0].nodes[0].at.y;
        if step % 60 == 0 {
            start = place;
        }
        if step > 500 && place - start > 0.0025 {
            slipped = pull;
            mean = passes as f64 / step as f64;
            break;
        }
    }
    Trial::new(slipped / hold, expected / hold)
}

/// Charge (N) qui casse une corde ordinaire de ce genre ; zéro si elle tient encore.
///
/// # Errors
/// Matière refusée.
pub fn rupture(kind: RopeKind) -> Result<Trial, String> {
    let size = f64::from(kind.usual());
    let law = kind.law(size, None)?;
    let mut w = hung(DVec3::ZERO, DVec3::Y * -4.0, 4.0, 8, law);
    w.pins.pop();
    let expected = kind.stress() * 1e0 * law.section;
    let (mut load, mut seen, mut broken) = (0.0, 0.0f64, None);
    for step in 0..40_000 {
        load = expected * step as f64 / 20_000.0;
        let chain = &mut w.chains[0];
        chain.nodes[8].load = DVec3::Y * -load;
        for n in &mut chain.nodes {
            n.velocity *= 0.99;
        }
        w.step(1.0 / 240.0, &[], 0.0);
        seen = seen.max(w.chains[0].tension());
        broken = w.chains[0].wear();
        if broken.is_some() {
            break;
        }
    }
    Ok(Trial::new(
        if broken.is_some() { load } else { 0.0 },
        expected,
    ))
}

/// Grue qui lève une tonne par quatre brins : effort du treuil (N), puis montée (m). `loss` :
/// frottement des axes.
///
/// # Errors
/// Matière refusée.
pub fn four_strands(loss: f64) -> Result<[Trial; 2], String> {
    let law = RopeKind::SteelCable.law(0.012, None)?;
    let wide = 0.212;
    let at = |i: f64, y: f64| DVec3::new(wide * i, y, 0.0);
    let mut w = Web::default();
    w.gravity = DVec3::Y * -G;
    let inertia = DMat3::from_diagonal(DVec3::splat(100.0));
    w.bodies
        .push(Body::new(at(2.0, -0.4), DQuat::IDENTITY, 1000.0, inertia));
    w.bodies[0].pull[0] = w.gravity;
    let still = DVec3::ZERO;
    let centers = [at(1.0, 0.0), at(2.0, 4.0), at(3.0, 0.0), at(4.0, 4.0)];
    let ends = [at(0.5, 4.0), at(4.5, 0.0)];
    let mut path = vec![ends[0]];
    path.extend(centers);
    path.push(ends[1]);
    let wheels = (0..4).map(|i| Wheel {
        hold: if i % 2 == 0 {
            Hold::Body(0, centers[i] - at(2.0, -0.4))
        } else {
            Hold::World(centers[i], still)
        },
        axis: DVec3::Z,
        radius: 0.106,
        side: Wheel::side(path[i], path[i + 1], path[i + 2], DVec3::Z),
        friction: loss,
        tangents: [still; 2],
        center: still,
        turned: DVec3::Z,
    });
    // Le dernier brin descend au treuil : il ne porte pas le crochet.
    let mut reeve = Reeve::new(
        [Hold::World(ends[0], still), Hold::World(ends[1], still)],
        wheels.collect(),
        law,
        1.0,
    );
    reeve.rest = w.reeved_length(&reeve);
    w.reeves.push(reeve);
    let h = 1.0 / 120.0;
    let (mut mean, mut passes) = (0.0, 0);
    for step in 0..1200 {
        let speed = 0.1 * ((step as f64 - 240.0) / 120.0).clamp(0.0, 1.0);
        w.reeves[0].feed(-speed * h);
        passes += w.step(h, &[], 0.0).passes;
        if step >= 960 {
            mean += w.reeves[0].tension[4] / 240.0;
        }
    }
    let quarter = 1000.0 * G / 4.0;
    Ok([
        Trial::new(mean, quarter),
        Trial::new(w.bodies[0].at.y + 0.4, 0.1875),
    ])
}
