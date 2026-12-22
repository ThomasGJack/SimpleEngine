//! Coques dans l'eau (phase 168) : poussée d'Archimède sur la vraie forme, résistance,
//! voies d'eau, compartiments, stabilité et tenue à la pression.

use std::sync::Arc;

use glam::{Quat, Vec2, Vec3};

use super::hull::{HullForm, MAX_CELLS, Wet};
use super::sim::{Loads, Motion, SUBSTEP};
use super::{Element, Flow, Machine, WATER_DENSITY};
use crate::physics::GRAVITY;
use crate::state::MachineState;

/// Viscosité cinématique de l'eau à 15 °C (m²/s).
const VISCOSITY: f32 = 1.14e-6;
/// Débit réel d'un trou, en part du débit idéal.
const ORIFICE: f32 = 0.6;
/// Pression de l'atmosphère, en mètres d'eau.
pub const ATMOSPHERE_HEAD: f32 = 101_325.0 / (WATER_DENSITY * GRAVITY);

/// Coque.
#[derive(Debug, Clone, PartialEq)]
pub struct Hull {
    /// Volume étanche.
    pub form: Arc<HullForm>,
    /// Traînée de forme vers l'avant, rapportée à la section immergée.
    pub drag: f32,
    /// Traînée de côté et de haut en bas.
    pub drag_side: f32,
    /// Premier compartiment dans [`MachineState::water`].
    pub first: usize,
    /// Part du volume que l'eau ne prend jamais (mousse, bois).
    pub foam: f32,
    /// Sans pont : l'eau embarque quand le bord passe dessous.
    pub open: bool,
    /// Débit des pompes (m³/s).
    pub pump: f32,
    /// Profondeur de rupture (m), pour une coque de sous-marin.
    pub crush: Option<f32>,
}

/// Une coque dans son état du moment : place et eau de chaque compartiment.
fn cells<'a>(
    h: &'a Hull,
    state: &'a [f32; MAX_CELLS],
) -> impl Iterator<Item = (usize, &'a super::hull::Cell, f32)> {
    h.form
        .cells
        .iter()
        .enumerate()
        .filter_map(move |(i, c)| state.get(h.first + i).map(|w| (h.first + i, c, *w)))
}

/// Aire d'une voie d'eau (m²) : la valeur 255 est un trou de 1 m², 26 de 1 dm².
#[must_use]
pub fn breach_area(breach: u8) -> f32 {
    (f32::from(breach) / 255.0).powi(2)
}

/// Voie d'eau d'aire `area` (m²), prête pour [`MachineState::breach`].
#[must_use]
pub fn breach_of(area: f32) -> u8 {
    (area.clamp(0.0, 1.0).sqrt() * 255.0).ceil() as u8
}

/// Coefficient de frottement de l'eau sur la coque : ligne ITTC 1957.
#[must_use]
pub fn friction(speed: f32, length: f32) -> f32 {
    let reynolds = (speed * length / VISCOSITY).max(1e4);
    0.075 / (reynolds.log10() - 2.0).powi(2)
}

/// Résistance de vagues, en multiple de la traînée de forme. Une coque lourde bute sur sa
/// propre vague quand celle-ci atteint sa longueur (nombre de Froude 0,4 à 0,5) ; plus loin,
/// elle déjauge. `volume` : volume immergé (m³).
#[must_use]
pub fn wave_factor(speed: f32, length: f32, volume: f32) -> f32 {
    let froude = speed / (GRAVITY * length).sqrt();
    // Rapport volume / longueur : 1 pour un aviron ou un croiseur, 5 pour un canot chargé.
    let heavy = (0.5 * volume / (0.1 * length).powi(3)).clamp(0.2, 4.0);
    1.0 + heavy * (-((froude - 0.5) / 0.15).powi(2)).exp()
}

/// Profondeur (m) où cède un cylindre d'acier ou d'alliage : écrasement de la tôle
/// (`σ t / r`) ou flambage entre deux couples (von Mises, forme de Windenburg et Trilling),
/// le plus faible des deux l'emportant. Longueurs en m, `young` et `strength` en Pa.
#[must_use]
pub fn crush_depth(
    radius: f32,
    thickness: f32,
    frames: f32,
    (young, poisson, strength): (f32, f32, f32),
) -> f32 {
    let slim = thickness / (2.0 * radius);
    let crush = strength * thickness / radius;
    let gap = (frames / (2.0 * radius) - 0.45 * slim.sqrt()).max(0.02);
    let buckle = 2.42 * young * slim.powf(2.5) / ((1.0 - poisson * poisson).powf(0.75) * gap);
    let pressure = 1.0 / (crush.powi(-2) + buckle.powi(-2)).sqrt();
    pressure / (WATER_DENSITY * GRAVITY)
}

/// Flottaison d'un véhicule en eau calme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hydro {
    /// Tirant d'eau (m).
    pub draft: f32,
    /// Niveau de l'eau par rapport au centre de gravité (m).
    pub level: f32,
    /// Carène.
    pub wet: Wet,
    /// Hauteur métacentrique (m) : négative, il chavire.
    pub metacentre: f32,
    /// Franc-bord (m) : hauteur du bord le plus bas au-dessus de l'eau.
    pub freeboard: f32,
}

impl Machine {
    pub(super) fn hulls(&self) -> impl Iterator<Item = (Vec3, u8, &Hull)> {
        self.elements.iter().filter_map(|(at, part, e)| match e {
            Element::Hull(h) => Some((*at, *part, h)),
            _ => None,
        })
    }

    /// Carène de toutes les coques, le véhicule tourné de `turn` et l'eau à `level` m
    /// au-dessus de son centre de gravité.
    #[must_use]
    pub fn wet(&self, turn: Quat, level: f32) -> Wet {
        let up = turn.inverse() * Vec3::Y;
        let mut out = Wet::default();
        for (at, _, h) in self.hulls() {
            let w = h.form.wet(up, level - up.dot(at));
            out.centre += (w.centre + at) * w.volume;
            out.volume += w.volume;
            out.area += w.area;
            out.shadow += w.shadow;
            out.plane += w.plane;
            out.inertia += w.inertia + w.plane * at.x * at.x;
        }
        if out.volume > 1e-9 {
            out.centre /= out.volume;
        }
        out
    }

    /// Niveau de l'eau (m au-dessus du centre de gravité) qui porte `mass`, le véhicule
    /// tourné de `turn`. `None` : il coule.
    #[must_use]
    pub fn waterline(&self, turn: Quat, mass: f32) -> Option<f32> {
        let up = turn.inverse() * Vec3::Y;
        let heights = || {
            self.hulls()
                .flat_map(|(at, _, h)| h.form.points.iter().map(move |p| up.dot(at + *p)))
        };
        let mut low = heights().fold(f32::MAX, f32::min);
        let mut high = heights().fold(f32::MIN, f32::max);
        let volume = mass / WATER_DENSITY;
        if low > high || self.displacement() < volume {
            return None;
        }
        for _ in 0..26 {
            let level = (low + high) * 0.5;
            if self.wet(turn, level).volume < volume {
                low = level;
            } else {
                high = level;
            }
        }
        Some((low + high) * 0.5)
    }

    /// Bras de levier du redressement (m) à la gîte `angle` (rad), l'assiette restant
    /// nulle : positif, le véhicule revient ; négatif, il chavire.
    #[must_use]
    pub fn righting_arm(&self, angle: f32) -> Option<f32> {
        let turn = Quat::from_rotation_z(angle);
        let level = self.waterline(turn, self.mass)?;
        Some(-(turn * self.wet(turn, level).centre).x * angle.signum())
    }

    /// Gîte (degrés) au-delà de laquelle il ne revient plus, 180 s'il revient toujours.
    #[must_use]
    pub fn capsize_angle(&self) -> Option<f32> {
        self.waterline(Quat::IDENTITY, self.mass)?;
        Some(
            (1..36)
                .map(|i| i as f32 * 5.0)
                .find(|a| {
                    self.righting_arm(a.to_radians())
                        .is_none_or(|arm| arm <= 0.0)
                })
                .unwrap_or(180.0),
        )
    }

    /// Flottaison à plat en eau calme ; `None` sans coque, ou s'il coule.
    pub(crate) fn hydrostatics(&self) -> Option<Hydro> {
        let level = self.waterline(Quat::IDENTITY, self.mass)?;
        let wet = self.wet(Quat::IDENTITY, level);
        let bottom = self
            .hulls()
            .map(|(at, _, h)| at.y + h.form.low.y)
            .fold(f32::MAX, f32::min);
        let rail = self
            .hulls()
            .flat_map(|(at, _, h)| {
                h.form
                    .cells
                    .iter()
                    .flat_map(move |c| c.rail().map(|p| (at + h.form.turn * p).y))
            })
            .fold(f32::MAX, f32::min);
        Some(Hydro {
            draft: level - bottom,
            level,
            wet,
            // I / V + centre de carène − centre de gravité (l'origine ici).
            metacentre: wet.inertia / wet.volume + wet.centre.y,
            freeboard: rail - level,
        })
    }

    /// Assiette (degrés) prise en plongée, à l'arrêt, ballasts à l'équilibre : positive, nez
    /// en l'air. Le poids se place sous le centre du volume.
    #[must_use]
    pub fn dive_trim(&self) -> Option<f32> {
        let (mut volume, mut centre) = (0.0, Vec3::ZERO);
        for (at, _, h) in self.hulls() {
            volume += h.form.volume;
            centre += (at + h.form.centre) * h.form.volume;
        }
        let (mut tanks, mut hold) = (0.0, Vec3::ZERO);
        for (at, _, e) in &self.elements {
            if let Element::Ballast { volume, .. } = e {
                tanks += volume;
                hold += *at * *volume;
            }
        }
        if volume <= 0.0 || tanks <= 0.0 {
            return None;
        }
        // Eau embarquée pour peser autant que le volume, au centre des ballasts.
        let water = (volume - self.mass / WATER_DENSITY).clamp(0.0, tanks);
        let weight = hold / tanks * (water / volume);
        let arm = centre / volume - weight;
        Some((-arm.z).atan2(arm.y).to_degrees())
    }

    /// Volume étanche (m³).
    #[must_use]
    pub fn displacement(&self) -> f32 {
        self.hulls().map(|(_, _, h)| h.form.volume).sum()
    }

    /// Profondeur de rupture (m) de la coque la plus faible.
    #[must_use]
    pub fn crush(&self) -> Option<f32> {
        self.hulls()
            .filter_map(|(_, _, h)| h.crush)
            .reduce(f32::min)
    }

    /// Masse de l'eau entrée dans les coques (kg).
    #[must_use]
    pub fn flooded(&self, water: &[f32; MAX_CELLS]) -> f32 {
        self.hulls()
            .flat_map(|(_, _, h)| cells(h, water).map(|(_, c, w)| c.volume * (1.0 - h.foam) * w))
            .sum::<f32>()
            * WATER_DENSITY
    }

    /// Poids de l'eau embarquée, là où elle s'est rassemblée.
    pub(super) fn bilge(&self, water: &[f32; MAX_CELLS], down: Vec3, out: &mut Loads) {
        for (at, _, h) in self.hulls() {
            for (_, c, w) in cells(h, water) {
                if w > 0.0 {
                    let local = h.form.turn.inverse() * -down;
                    let place = at + h.form.turn * c.bilge(w, local).centre;
                    let weight = c.volume * (1.0 - h.foam) * w * WATER_DENSITY * GRAVITY;
                    out.push(place, down * weight);
                }
            }
        }
    }

    /// Eau qui entre et sort pendant `dt` secondes : trous, bords sous l'eau, pompes. Une
    /// coque trop profonde cède. Renvoie `true` au pas où elle cède.
    pub(super) fn flood(
        &self,
        body: &Motion,
        flow: &Flow,
        state: &mut MachineState,
        dt: f32,
    ) -> bool {
        let mut burst = false;
        let up = body.rotation.inverse() * Vec3::Y;
        // Profondeur d'un point du véhicule, négative hors de l'eau.
        let depth = |p: Vec3| {
            let place = body.at + body.rotation * p;
            flow.water_at(place).map_or(f32::MIN, |w| w - place.y)
        };
        for (at, part, h) in self.hulls() {
            let turn = h.form.turn;
            let local = turn.inverse() * up;
            if h.crush.is_some_and(|limit| depth(at) > limit)
                && state.breach.iter().any(|b| *b != 255)
            {
                // Implosion : la coque s'ouvre d'un bout à l'autre.
                for (i, _) in h.form.cells.iter().enumerate() {
                    if let Some(b) = state.breach.get_mut(h.first + i) {
                        *b = 255;
                    }
                }
                if let Some(k) = state.health.get_mut(usize::from(part)) {
                    *k = 0;
                }
                burst = true;
            }
            let worn = state
                .health
                .get(usize::from(part))
                .map_or(1.0, |k| f32::from(*k) / 100.0);
            // Une coque usée ou froissée suinte : jusqu'à 2 dm² par compartiment.
            let leak = 0.02 * (1.0 - worn / 0.6).max(0.0);
            let mut wettest = None;
            for (i, c) in h.form.cells.iter().enumerate() {
                let i = h.first + i;
                let (Some(water), Some(breach)) = (state.water.get_mut(i), state.breach.get(i))
                else {
                    continue;
                };
                let room = c.volume * (1.0 - h.foam).max(0.01);
                let mut gain = 0.0;
                let area = breach_area(*breach) + leak;
                if area > 0.0 {
                    let hole = c.hole();
                    let outside = depth(at + turn * hole).max(0.0);
                    let inside = if *water > 0.0 {
                        (c.bilge(*water, local).level - local.dot(hole)).max(0.0)
                    } else {
                        0.0
                    };
                    // Coque fermée : l'air enfermé se comprime et résiste (P·V constant).
                    let air = if h.crush.is_some() {
                        ATMOSPHERE_HEAD * (1.0 / (1.0 - *water).max(1e-3) - 1.0)
                    } else {
                        0.0
                    };
                    let head = outside - inside - air;
                    let speed = (2.0 * GRAVITY * head.abs()).sqrt() * head.signum();
                    gain += ORIFICE * area * speed;
                }
                if h.open {
                    for rail in c.rail() {
                        // Déversoir : Q = ⅔ C L √(2g) h^1,5.
                        let over = depth(at + turn * rail).clamp(0.0, 1.0);
                        gain += ORIFICE
                            * (2.0 / 3.0)
                            * c.length
                            * (2.0 * GRAVITY).sqrt()
                            * over.powf(1.5);
                    }
                }
                let next = *water + gain * dt / room;
                // Un trou ne fait pas osciller l'eau au-delà de l'équilibre.
                *water = if next.is_finite() {
                    next.clamp(0.0, 1.0)
                } else {
                    *water
                };
                if *water > 0.0 && wettest.is_none_or(|(_, w, _)| *water > w) {
                    wettest = Some((i, *water, room));
                }
            }
            if let Some((i, w, room)) = wettest
                && h.pump > 0.0
                && let Some(water) = state.water.get_mut(i)
            {
                *water = (w - h.pump * dt / room).max(0.0);
            }
        }
        burst
    }

    /// Poussée d'Archimède d'une coque (`out`) et résistance de l'eau (`slow`).
    pub(super) fn float(
        &self,
        h: &Hull,
        at: Vec3,
        body: &Motion,
        flow: &Flow,
        out: &mut Loads,
        slow: &mut Loads,
    ) {
        let Some(calm) = flow.water else { return };
        let form = &h.form;
        let up = body.rotation.inverse() * Vec3::Y;
        let middle = body.at + body.rotation * at;
        let reach = form.low.abs().max(form.high.abs()).length();
        let high = flow.waves.map_or(0.0, |w| w.highest());
        if middle.y - reach > calm + high {
            return;
        }
        let depth: Vec<f32> = if flow.waves.is_some() {
            form.points
                .iter()
                .map(|p| {
                    let place = middle + body.rotation * *p;
                    flow.water_at(place).unwrap_or(calm) - place.y
                })
                .collect()
        } else {
            let level = calm - middle.y;
            form.points.iter().map(|p| level - up.dot(*p)).collect()
        };
        // Toute entière sous l'eau : le volume exact, sans différence de grands nombres.
        let sunk = depth.iter().all(|d| *d > 0.0);
        if sunk {
            out.push(
                at + form.centre,
                up * (WATER_DENSITY * GRAVITY * form.volume),
            );
        }
        let local = body.rotation.inverse() * (body.velocity - flow.stream);
        let size = form.high - form.low;
        let speed = local.z.abs();
        let deep = (calm - middle.y - 0.5 * size.y).max(0.0);
        // Sous la surface, plus de vagues : ni résistance, ni amortissement.
        let near = (-2.0 * deep / size.y.max(0.1)).exp();
        let waves =
            1.0 + near * (wave_factor(speed, size.z, self.mass / WATER_DENSITY).max(1.0) - 1.0);
        let front = 0.5 * h.drag * waves;
        let side = 0.5 * h.drag_side;
        let skin = friction(speed, size.z);
        let plan = (size.x * size.z * 0.8).max(1e-3);
        let heave = near * 0.5 * (WATER_DENSITY * GRAVITY * plan * self.mass).sqrt() / plan;
        form.wetted(&depth, |f| {
            if !sunk {
                out.push(
                    at + f.press(),
                    f.normal * (-WATER_DENSITY * GRAVITY * f.depth()),
                );
            }
            let c = at + f.centre();
            let v = local + body.spin.cross(c);
            let n = f.normal.abs();
            let area = Vec3::new(
                n.x * side,
                n.y * side,
                n.z * front + f.normal.length() * skin,
            );
            let drag = v * v.abs() * area * (-0.5 * WATER_DENSITY);
            slow.push(c, drag - up * (v.dot(up) * heave * 0.5 * n.y));
        });
    }

    /// Une résistance freine, elle ne renvoie jamais en arrière.
    pub(super) fn tame(&self, mut slow: Loads, body: &Motion) -> Loads {
        let arm = (self.inertia.max_element() / self.mass).sqrt().max(0.1);
        let most = 0.3 * self.mass / SUBSTEP * (body.velocity.length() + arm * body.spin.length());
        let force = slow.force.length().max(slow.moment.length() / arm);
        if force > most {
            slow.force *= most / force;
            slow.moment *= most / force;
        }
        slow
    }

    /// Un choc ouvre le compartiment touché. `from` : direction du point touché, `hit` :
    /// vitesse perdue (m/s).
    pub(crate) fn pierce(&self, state: &mut MachineState, from: Vec3, hit: f32) {
        // Sous 4 m/s, la coque encaisse ; à 20 m/s, elle s'ouvre de 25 dm².
        let area = 0.25 * ((hit - 4.0) / 16.0).clamp(0.0, 1.0).powi(2);
        if area <= 0.0 {
            return;
        }
        let struck = self
            .hulls()
            .flat_map(|(at, _, h)| {
                h.form.cells.iter().enumerate().map(move |(i, c)| {
                    let place = at + h.form.turn * Vec3::Z * c.middle;
                    (h.first + i, place.dot(from))
                })
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some(b) = struck.and_then(|(i, _)| state.breach.get_mut(i)) {
            *b = breach_of(breach_area(*b) + area).max(1);
        }
    }
}

/// Surface agitée autour d'un véhicule, lue une fois par pas en quinze points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Waves {
    centre: Vec2,
    ahead: Vec2,
    half: Vec2,
    heights: [[f32; 5]; 3],
}

impl Waves {
    /// Lit `level` autour de (x, z) `centre`, dans l'axe `ahead`, sur les demi-dimensions
    /// `half` (largeur, longueur). `None` si l'eau est plate à `calm`.
    #[must_use]
    pub fn read(
        centre: Vec2,
        ahead: Vec2,
        half: Vec2,
        calm: f32,
        level: impl Fn(Vec2) -> Option<f32>,
    ) -> Option<Self> {
        let side = Vec2::new(-ahead.y, ahead.x);
        let mut heights = [[0.0; 5]; 3];
        let mut rough = 0.0f32;
        for (i, row) in heights.iter_mut().enumerate() {
            for (j, h) in row.iter_mut().enumerate() {
                let p = centre
                    + side * (half.x * (i as f32 - 1.0))
                    + ahead * (half.y * (j as f32 * 0.5 - 1.0));
                *h = level(p).filter(|v| v.is_finite()).unwrap_or(calm) - calm;
                rough = rough.max(h.abs());
            }
        }
        (rough > 1e-4).then_some(Self {
            centre,
            ahead,
            half,
            heights,
        })
    }

    fn highest(&self) -> f32 {
        self.heights.iter().flatten().copied().fold(0.0, f32::max)
    }

    /// Hauteur au-dessus de l'eau calme.
    fn at(&self, p: Vec2) -> f32 {
        let d = p - self.centre;
        let side = Vec2::new(-self.ahead.y, self.ahead.x);
        let grid = |v: f32, half: f32, n: usize| {
            let g = ((v / half.max(1e-3) + 1.0) * 0.5 * (n - 1) as f32).clamp(0.0, (n - 1) as f32);
            let i = (g as usize).min(n - 2);
            (i, g - i as f32)
        };
        let (i, u) = grid(d.dot(side), self.half.x, 3);
        let (j, v) = grid(d.dot(self.ahead), self.half.y, 5);
        let mix = |a: f32, b: f32, k: f32| a + (b - a) * k;
        mix(
            mix(self.heights[i][j], self.heights[i][j + 1], v),
            mix(self.heights[i + 1][j], self.heights[i + 1][j + 1], v),
            u,
        )
    }
}

impl Flow {
    /// Niveau de l'eau à la verticale de `p`, vagues comprises.
    #[must_use]
    pub fn water_at(&self, p: Vec3) -> Option<f32> {
        self.water.map(|w| {
            w + self
                .waves
                .map_or(0.0, |waves| waves.at(Vec2::new(p.x, p.z)))
        })
    }
}
