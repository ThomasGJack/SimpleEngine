//! Écrasement de la tôle : la loi des essais de choc (phase 187).
//!
//! La structure résiste par tranches de profondeur : pare-chocs et absorbeurs, longerons, puis
//! le bloc moteur, puis l'habitacle. [`Law`] donne cette résistance pour une face, à partir de
//! la masse de la voiture et de la longueur de son avant ; [`Strips`] dit quelle largeur de tôle
//! l'obstacle engage ; [`shock`] fait avancer le choc par pas d'un cinquième de milliseconde.
//!
//! Les courbes sont réglées sur de vrais essais, pas sur les vidéos calculées :
//! `docs/references-calculees/docs/12_choc.md`, « Mesuré sur de vraies voitures ».

use glam::Vec3;

use crate::params::VehicleParams;
use crate::physics::GRAVITY;

/// Pas du calcul d'un choc (s).
pub const STEP: f32 = 2e-4;
/// Durée la plus longue d'un choc (s) : un choc très lent s'arrête là.
const LONGEST: f32 = 0.3;
/// Vitesse d'approche (m/s) qu'un pare-chocs encaisse sans marque : 4 km/h, comme l'exige le
/// règlement européen (CEE-ONU R42).
pub const BUMPER: f32 = 1.1;
/// L'acier résiste plus quand on le plie vite : part gagnée à [`FAST`] m/s.
const RATE: f32 = 0.3;
const FAST: f32 = 15.0;
/// Détente : la force tombe comme `(1 − u)^FALL`, puis traîne à cette part de la force finale
/// (silentblocs du moteur, joints, plastiques), le temps que la voiture reparte.
const FALL: f32 = 6.5;
const TAIL: f32 = 0.13;
/// Largeur des bandes de tôle (m).
const STRIP: f32 = 0.1;
/// Longueur de l'avant (m), du pare-chocs au tablier, de la voiture moyenne des essais.
const COMMON_FRONT: f32 = 1.23;
/// Points du contour d'une caisse vue de dessus.
const OUTLINE: usize = 64;

/// Face d'une caisse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// Avant.
    Front,
    /// Arrière.
    Rear,
    /// Flanc.
    Side,
}

impl Face {
    /// Face poussée vers `push`, dans le repère du véhicule.
    #[must_use]
    pub fn of(push: Vec3) -> Self {
        if push.x.abs() > push.z.abs() {
            Self::Side
        } else if push.z > 0.0 {
            Self::Front
        } else {
            Self::Rear
        }
    }
}

/// Résistance (g de décélération de la voiture) selon l'enfoncement (m).
type Curve = [(f32, f32); 8];

/// Avant, sur toute sa largeur : absorbeurs, longerons, bosse du moteur qui s'arrête contre
/// l'obstacle, tablier, puis l'habitacle.
const FRONT: Curve = [
    (0.0, 8.0),
    (0.1, 13.0),
    (0.25, 14.0),
    (0.455, 15.0),
    (0.495, 42.0),
    (0.56, 28.0),
    (0.75, 42.0),
    (1.0, 95.0),
];
/// Arrière : pas de moteur, le coffre se tasse.
const REAR: Curve = [
    (0.0, 7.0),
    (0.1, 11.0),
    (0.25, 13.0),
    (0.45, 15.0),
    (0.55, 18.0),
    (0.65, 24.0),
    (0.8, 42.0),
    (1.05, 95.0),
];
/// Flanc, par mètre de large : portière, puis bas de caisse et pied milieu, puis le plancher.
const SIDE: Curve = [
    (0.0, 1.5),
    (0.05, 3.0),
    (0.12, 5.0),
    (0.2, 6.5),
    (0.28, 6.5),
    (0.4, 6.5),
    (0.55, 14.0),
    (0.8, 40.0),
];

/// Loi d'écrasement d'une face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Law {
    curve: Curve,
    /// Force (N) d'un g de la courbe.
    unit: f32,
    /// Étirement de la courbe : un avant court s'écrase sur moins de longueur, plus fort.
    stretch: f32,
    /// Largeur (m) à laquelle la courbe se rapporte.
    across: f32,
    /// Largeur (m) que les poutres font travailler même sous un obstacle étroit.
    beam: f32,
    /// La tôle voisine d'un obstacle étroit est entraînée : retard (m) par mètre d'écart.
    drag: f32,
    /// Part d'un grand enfoncement qui reste, une fois la tôle détendue.
    pub kept: f32,
}

/// Enfoncement (m) où le pare-chocs et la tôle ne rendent plus que la moitié de leur part.
const SPRING: f32 = 0.04;

impl Law {
    /// Loi de la face `face` d'une voiture de `mass` kg, large de `width` m, dont l'avant fait
    /// `front` m. `stiffness` : 1 pour une voiture de série.
    #[must_use]
    pub fn new(face: Face, mass: f32, width: f32, front: f32, stiffness: f32) -> Self {
        let stretch = if face == Face::Side {
            1.0
        } else {
            (front / COMMON_FRONT).clamp(0.4, 2.0)
        };
        let common = Self {
            curve: FRONT,
            unit: mass.max(1.0) * GRAVITY * stiffness.max(0.01) / stretch,
            stretch,
            across: width.max(0.3),
            beam: 0.0,
            drag: 1.25,
            kept: 0.67,
        };
        match face {
            Face::Front => common,
            Face::Rear => Self {
                curve: REAR,
                ..common
            },
            Face::Side => Self {
                curve: SIDE,
                across: 1.0,
                beam: 1.8,
                drag: 1.0,
                kept: 0.92,
                ..common
            },
        }
    }

    /// Loi du véhicule `params` sur la face poussée vers `push` (repère du véhicule).
    #[must_use]
    pub fn of(params: &VehicleParams, push: Vec3, stiffness: f32) -> Self {
        Self::new(
            Face::of(push),
            params.mass(),
            params.width(),
            front_length(params),
            stiffness,
        )
    }

    /// Enfoncement (m) qui reste d'un enfoncement `most` : petit, la tôle revient presque.
    #[must_use]
    pub fn left(&self, most: f32) -> f32 {
        self.kept * most * most * most / (most * most + SPRING * SPRING)
    }

    fn at(&self, depth: f32) -> f32 {
        let d = depth / self.stretch;
        let next = self.curve.iter().position(|p| p.0 > d);
        match next {
            Some(0) => self.curve[0].1,
            Some(i) => {
                let ((x0, y0), (x1, y1)) = (self.curve[i - 1], self.curve[i]);
                y0 + (y1 - y0) * (d - x0) / (x1 - x0)
            }
            None => self.curve[self.curve.len() - 1].1,
        }
    }

    /// Force (N) des bandes `strips` enfoncées de `depth`, sur une tôle déjà enfoncée de `from`.
    #[must_use]
    pub fn force(&self, strips: &Strips, from: f32, depth: f32) -> f32 {
        let wide: f32 = strips
            .gaps
            .iter()
            .filter(|g| depth > **g)
            .map(|g| self.at(from + depth - g))
            .sum();
        let beam = self.beam * self.at(from + depth);
        self.unit * (wide * strips.each + beam) / self.across
    }

    /// Travail (J) qui enfonce lentement ces bandes de `depth`.
    #[must_use]
    pub fn work(&self, strips: &Strips, depth: f32) -> f32 {
        const PARTS: usize = 64;
        let each = depth.max(0.0) / PARTS as f32;
        (0..PARTS)
            .map(|i| self.force(strips, 0.0, (i as f32 + 0.5) * each) * each)
            .sum()
    }
}

/// Longueur (m) de l'avant d'un véhicule, du pare-chocs au tablier : réglée, sinon déduite.
#[must_use]
pub fn front_length(params: &VehicleParams) -> f32 {
    match params.real_car() {
        Some(p) if p.front_length > 0.0 => p.front_length,
        // Fourgon ou camion : cabine avancée, capot court.
        None if params.built().is_some_and(|b| b.size.y > 2.1) => 0.85,
        _ => (0.28 * params.length()).clamp(0.6, 1.6),
    }
}

/// Contour d'une caisse de coins `low` et `high` vue de dessus, à la hauteur `y`, coins
/// arrondis comme ceux d'un pare-chocs.
#[must_use]
pub fn outline(low: Vec3, high: Vec3, y: f32) -> Vec<Vec3> {
    let (c, half) = ((low + high) * 0.5, (high - low) * 0.5);
    let round = |v: f32| v.signum() * v.abs().powf(0.3);
    (0..OUTLINE)
        .map(|i| {
            let (sin, cos) = (i as f32 / OUTLINE as f32 * std::f32::consts::TAU).sin_cos();
            Vec3::new(c.x + half.x * round(cos), y, c.z + half.z * round(sin))
        })
        .collect()
}

/// Tôle qu'un obstacle rencontre, par bandes côte à côte.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Strips {
    /// Enfoncement (m) avant que chaque bande travaille.
    gaps: Vec<f32>,
    /// Largeur d'une bande (m).
    each: f32,
    /// Bandes que l'obstacle touche vraiment : place en travers (m) et retard.
    met: Vec<(f32, f32)>,
    /// Place de la première tôle touchée, le long de la poussée (m).
    pub start: f32,
}

impl Strips {
    /// Bandes du contour `outline` face à un obstacle poussé vers `flat` (unitaire, à plat), au
    /// point `at`, large de `reach` à gauche et à droite. `None` : il passe à côté.
    #[must_use]
    pub fn new(
        law: &Law,
        outline: &[Vec3],
        flat: Vec3,
        at: Vec3,
        reach: (f32, f32),
    ) -> Option<Self> {
        let side = flat.cross(Vec3::Y);
        let points: Vec<(f32, f32)> = (outline.iter())
            .map(|p| (p.dot(side), p.dot(flat)))
            .collect();
        // Première tôle rencontrée à la place `s`.
        let first = |s: f32| {
            let next = points.iter().cycle().skip(1);
            (points.iter().zip(next))
                .filter(|(a, b)| (a.0 <= s) != (b.0 <= s))
                .map(|(a, b)| a.1 + (b.1 - a.1) * (s - a.0) / (b.0 - a.0))
                .reduce(f32::min)
        };
        let (left, right) = points
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, r), p| (l.min(p.0), r.max(p.0)));
        let contact = at.dot(side);
        let (from, to) = (contact + reach.0, contact + reach.1);
        let (from, to) = (from.max(left), to.min(right));
        if to <= from {
            return None;
        }
        // Les bandes tombent juste sur les bords de l'obstacle.
        let count = ((to - from) / STRIP).ceil().clamp(1.0, 80.0);
        let each = ((to - from) / count).max(0.02);
        let met: Vec<(f32, f32)> = (0..count as usize)
            .filter_map(|i| {
                let s = from + (i as f32 + 0.5) * each;
                first(s).map(|x| (s, x))
            })
            .collect();
        let start = met.iter().map(|m| m.1).reduce(f32::min)?;
        let mut gaps: Vec<f32> = met.iter().map(|m| m.1 - start).collect();
        let met = met.into_iter().map(|(s, x)| (s, x - start)).collect();
        // Les voisines, entraînées de plus en plus tard.
        for (edge, way, room) in [(from, -1.0, from - left), (to, 1.0, right - to)] {
            let far = (room / each).floor().min(1.2 / law.drag / each) as usize;
            for i in 0..far {
                let away = (i as f32 + 0.5) * each;
                if let Some(x) = first(edge + way * away) {
                    gaps.push((x - start).max(0.0) + law.drag * away);
                }
            }
        }
        Some(Self {
            gaps,
            each,
            met,
            start,
        })
    }

    /// Bouts (m, en travers) de la tôle que l'obstacle touche une fois enfoncé de `depth`.
    #[must_use]
    pub fn touched(&self, depth: f32) -> Option<(f32, f32)> {
        let met = || self.met.iter().filter(|m| m.1 < depth.max(0.005));
        let left = met().map(|m| m.0).reduce(f32::min)?;
        let right = met().map(|m| m.0).reduce(f32::max)?;
        Some((left - 0.5 * self.each, right + 0.5 * self.each))
    }
}

/// Une tôle dans un choc.
#[derive(Debug, Clone, Copy)]
pub struct Sheet<'a> {
    /// Sa résistance.
    pub law: &'a Law,
    /// Ce que l'autre en touche.
    pub strips: &'a Strips,
    /// Enfoncement (m) qu'elle avait déjà : elle ne redevient pas tendre.
    pub from: f32,
}

/// Ce qu'une tôle a pris dans un choc.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Taken {
    /// Enfoncement ajouté au plus fort (m).
    pub most: f32,
    /// Enfoncement ajouté qui reste (m).
    pub left: f32,
    /// Énergie gardée (J).
    pub energy: f32,
}

/// Déroulé d'un choc, un nombre tous les [`STEP`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pulse {
    /// Force entre les deux corps (N).
    pub force: Vec<f32>,
    /// Enfoncement ajouté de chaque tôle (m).
    pub depth: [Vec<f32>; 2],
    /// Ce que chaque tôle a pris.
    pub taken: [Taken; 2],
    /// Moment où les deux corps ne se rapprochent plus (s).
    pub stop: f32,
}

impl Pulse {
    /// Moment où ils se séparent (s).
    #[must_use]
    pub fn end(&self) -> f32 {
        self.force.len() as f32 * STEP
    }
}

/// Énergie (J) que la tôle garde quand deux corps se rapprochent à `closing` m/s, `ease` étant
/// leur facilité à bouger au point de contact (1/kg).
#[must_use]
pub fn absorbed(closing: f32, ease: f32) -> f32 {
    let e = crate::impact::restitution(closing);
    0.5 * closing * closing / ease.max(1e-9) * (1.0 - e * e)
}

/// Écrase une ou deux tôles l'une contre l'autre (contre un obstacle rigide avec une seule), à
/// `closing` m/s ; `ease` : facilité des deux corps à bouger au contact (1/kg). Rien ne se plie
/// sous [`BUMPER`].
#[must_use]
pub fn shock(sheets: &[Sheet<'_>], closing: f32, ease: f32) -> Pulse {
    let mut pulse = Pulse::default();
    if closing <= BUMPER || ease <= 0.0 || sheets.is_empty() {
        return pulse;
    }
    let sheets = &sheets[..sheets.len().min(2)];
    let mut depth = [0.0f32; 2];
    let mut work = [0.0f32; 2];
    let push = |i: usize, d: f32| sheets[i].law.force(sheets[i].strips, sheets[i].from, d);
    let mut force = [0.0f32; 2];
    for (i, f) in force.iter_mut().enumerate().take(sheets.len()) {
        *f = push(i, 1e-4);
    }
    // Ce que chacune a montré de plus dur : le bloc moteur passé, elle ne redevient pas tendre.
    let mut hard = force;
    let mut speed = closing;
    let mut last = 0.0;
    while speed > 0.0 && pulse.end() < LONGEST {
        // La même force plie les deux : à chaque instant, la plus tendre cède. À résistance
        // égale, la moins enfoncée : deux voitures semblables se partagent le choc.
        let i = usize::from(match hard[1] / hard[0] {
            _ if sheets.len() < 2 => false,
            ratio if (0.95..1.05).contains(&ratio) => depth[1] < depth[0],
            ratio => ratio < 1.0,
        });
        let now = force[i] * (1.0 + RATE * speed / FAST);
        let slower = (speed - now * ease * STEP).max(0.0);
        let more = 0.5 * (speed + slower) * STEP;
        depth[i] += more;
        work[i] += now * more;
        force[i] = push(i, depth[i]);
        hard[i] = hard[i].max(force[i]);
        speed = slower;
        last = now;
        pulse.force.push(now);
        for (kept, d) in pulse.depth.iter_mut().zip(depth) {
            kept.push(d);
        }
    }
    pulse.stop = pulse.end();
    let most = depth;
    // Détente : la tôle rend ce que la restitution mesurée demande, pas plus.
    let away = crate::impact::restitution(closing) * closing;
    let back = 0.5 * away * away / ease;
    let share = |d: f32| d / (most[0] + most[1]).max(1e-9);
    if last > 0.0 {
        let length = back / (last * ((1.0 - TAIL) / (FALL + 1.0) + TAIL));
        let (mut gone, mut speed) = (0.0f32, 0.0f32);
        while gone < length && pulse.end() < 2.0 * LONGEST {
            let now = last * ((1.0 - TAIL) * (1.0 - gone / length).powf(FALL) + TAIL);
            let faster = speed + now * ease * STEP;
            gone += 0.5 * (speed + faster) * STEP;
            speed = faster;
            pulse.force.push(now);
            for (kept, d) in pulse.depth.iter_mut().zip(most) {
                kept.push((d - gone * share(d)).max(0.0));
            }
        }
    }
    let spent = (work[0] + work[1]).max(1e-9);
    for (i, sheet) in sheets.iter().enumerate() {
        pulse.taken[i] = Taken {
            most: most[i],
            left: sheet.law.left(most[i]),
            energy: work[i] - back * work[i] / spent,
        };
    }
    pulse
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOW: Vec3 = Vec3::new(-0.9, -0.35, -2.2);
    const HIGH: Vec3 = Vec3::new(0.9, 0.95, 2.2);

    fn hit(face: Face, push: Vec3, at: Vec3, half: f32, kmh: f32) -> Pulse {
        let law = Law::new(face, 1500.0, 1.8, COMMON_FRONT, 1.0);
        let strips = Strips::new(&law, &outline(LOW, HIGH, 0.2), push, at, (-half, half)).unwrap();
        let sheet = Sheet {
            law: &law,
            strips: &strips,
            from: 0.0,
        };
        shock(&[sheet], kmh / 3.6, 1.0 / 1500.0)
    }

    fn front(half: f32, kmh: f32) -> Pulse {
        hit(Face::Front, Vec3::Z, Vec3::new(0.0, 0.2, -2.2), half, kmh)
    }

    #[test]
    fn the_sheet_takes_what_the_car_loses() {
        for kmh in [5.0, 20.0, 50.0, 90.0, 200.0] {
            let p = front(2.0, kmh);
            let lost = absorbed(kmh / 3.6, 1.0 / 1500.0);
            let ratio = p.taken[0].energy / lost;
            assert!((ratio - 1.0).abs() < 0.03, "{kmh} km/h : {ratio}");
            let impulse: f32 = p.force.iter().map(|f| f * STEP).sum();
            let e = crate::impact::restitution(kmh / 3.6);
            let change = impulse / 1500.0 * 3.6 / kmh;
            assert!((change - 1.0 - e).abs() < 0.02, "{kmh} km/h : {change}");
        }
    }

    #[test]
    fn a_parking_knock_leaves_almost_nothing() {
        assert!(front(2.0, 5.0).taken[0].left < 0.012);
    }

    /// Essais sur poteau instrumenté : trois à six fois moins de résistance que contre un mur
    /// tant que le poteau n'a pas touché le moteur, et 0,5 m d'enfoncement vers 36 km/h.
    #[test]
    fn a_pole_meets_less_metal_than_a_wall() {
        let (pole, wall) = (front(0.127, 40.0), front(2.0, 40.0));
        assert!(pole.taken[0].left > 1.4 * wall.taken[0].left);
        let left = front(0.15, 36.0).taken[0].left;
        assert!((0.35..0.6).contains(&left), "{left}");
    }

    #[test]
    fn a_wide_hit_on_the_flank_goes_less_deep_than_a_pole() {
        let side =
            |half| hit(Face::Side, Vec3::X, Vec3::new(-0.9, 0.2, 0.0), half, 32.0).taken[0].left;
        assert!(
            side(0.127) > 1.2 * side(0.9),
            "{} {}",
            side(0.127),
            side(0.9)
        );
    }

    #[test]
    fn a_crushed_front_does_not_go_soft_again() {
        let law = Law::new(Face::Front, 1500.0, 1.8, COMMON_FRONT, 1.0);
        let strips = Strips::new(
            &law,
            &outline(LOW, HIGH, 0.2),
            Vec3::Z,
            Vec3::new(0.0, 0.2, -2.2),
            (-2.0, 2.0),
        )
        .unwrap();
        let again = |from| {
            let sheet = Sheet {
                law: &law,
                strips: &strips,
                from,
            };
            shock(&[sheet], 8.0, 1.0 / 1500.0).taken[0].most
        };
        assert!(again(0.5) < 0.6 * again(0.0));
    }

    #[test]
    fn two_sheets_share_the_energy_and_the_stiffer_bends_less() {
        let soft = Law::new(Face::Front, 1500.0, 1.8, COMMON_FRONT, 1.0);
        let hard = Law::new(Face::Front, 1500.0, 1.8, COMMON_FRONT, 3.0);
        let strips = Strips::new(
            &soft,
            &outline(LOW, HIGH, 0.2),
            Vec3::Z,
            Vec3::new(0.0, 0.2, -2.2),
            (-0.9, 0.9),
        )
        .unwrap();
        let sheet = |law| Sheet {
            law,
            strips: &strips,
            from: 0.0,
        };
        let same = shock(&[sheet(&soft), sheet(&soft)], 30.0, 2.0 / 1500.0);
        assert!((same.taken[0].most - same.taken[1].most).abs() < 0.02);
        let p = shock(&[sheet(&soft), sheet(&hard)], 30.0, 2.0 / 1500.0);
        assert!(p.taken[1].most < 0.5 * p.taken[0].most, "{:?}", p.taken);
        let lost = absorbed(30.0, 2.0 / 1500.0);
        let sum = p.taken[0].energy + p.taken[1].energy;
        assert!((sum / lost - 1.0).abs() < 0.03, "{sum} {lost}");
    }
}
