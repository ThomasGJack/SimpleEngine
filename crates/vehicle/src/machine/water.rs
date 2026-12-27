//! Coques dans l'eau (phase 168) : poussée d'Archimède sur la vraie forme, résistance,
//! voies d'eau, compartiments, stabilité et tenue à la pression.

use std::sync::Arc;

use glam::{Quat, Vec2, Vec3};

use super::hull::{HullForm, LANES, Lane, MAX_CELLS, Panels, Swell, Wet, cut};
use super::sim::{Loads, Motion, SUBSTEP};
use super::wave::WaveDrag;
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

/// Pente de portance d'une carène plate qui glisse sur l'eau (par radian), d'après les essais de
/// Savitsky pour une surface mouillée deux fois plus longue que large.
const PLANING_SLOPE: f32 = 0.6;
/// Assiette que prend le fond d'une coque rapide (rad) : la portance penche d'autant en arrière.
const PLANING_TRIM: f32 = 0.07;

/// Surface des arêtes d'un fond de coque rapide, en part de sa longueur au carré.
const STRAKES: f32 = 0.007;

/// Part de la portance de glissement à cette vitesse : nulle tant que la coque est prise dans sa
/// vague, entière une fois passée devant (nombre de Froude 0,5 à 1,2).
#[must_use]
pub fn planing(speed: f32, length: f32) -> f32 {
    let froude = speed / (GRAVITY * length).sqrt();
    let t = ((froude - 0.5) / 0.7).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Part des vagues qu'une coque rapide fait encore : elles croissent comme le carré de l'eau
/// qu'elle déplace, et la vitesse en porte une partie.
fn afloat(speed: f32, length: f32) -> f32 {
    (1.0 - planing(speed, length)).powi(2)
}

/// Flottaison d'un véhicule en eau calme.
#[derive(Debug, Clone, PartialEq)]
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
    /// Carène à mesure que la vitesse porte la coque : de rien à tout son poids.
    pub rising: Box<[Wet; RISES]>,
    /// Résistance de vagues.
    pub waves: WaveDrag,
}

/// Étapes de [`Hydro::rising`].
const RISES: usize = 9;

/// Part du poids portée par la vitesse à l'étape `i` : plus serrée vers la fin, où la coque ne
/// touche plus que par sa quille.
fn carried(i: usize) -> f32 {
    1.0 - (1.0 - i as f32 / (RISES - 1) as f32).powi(2)
}

impl Hydro {
    /// Carène à la vitesse `speed` (m/s), et force qui la soulève (N). `weight` : poids (N).
    pub(super) fn at_speed(&self, speed: f32, length: f32, weight: f32) -> (Wet, f32) {
        let press = 0.5 * WATER_DENSITY * speed * speed * planing(speed, length);
        // À flot, seul le dessous est mouillé : `shadow`, faite pour un corps fermé, en compte la
        // moitié.
        let press = 2.0 * press * PLANING_SLOPE * PLANING_TRIM;
        // Ce qu'il manque pour tenir à chaque étape : la coque monte jusqu'à l'équilibre.
        for (i, pair) in self.rising.windows(2).enumerate() {
            let [low, high] = pair else { continue };
            let spare = press * high.shadow.y - carried(i + 1) * weight;
            let had = press * low.shadow.y - carried(i) * weight;
            if spare <= 0.0 {
                let t = (had / (had - spare).max(1e-6)).clamp(0.0, 1.0);
                let mix = |a: f32, b: f32| a + (b - a) * t;
                let wet = Wet {
                    volume: mix(low.volume, high.volume),
                    centre: low.centre.lerp(high.centre, t),
                    area: mix(low.area, high.area),
                    shadow: low.shadow.lerp(high.shadow, t),
                    plane: mix(low.plane, high.plane),
                    inertia: mix(low.inertia, high.inertia),
                };
                return (wet, mix(carried(i), carried(i + 1)) * weight);
            }
        }
        (self.rising[RISES - 1], weight)
    }

    /// Résistance de l'eau (N) à la vitesse `speed`, coque de longueur `length`.
    pub(super) fn drag(&self, speed: f32, (length, form): (f32, f32), mass: f32) -> f32 {
        let (wet, lift) = self.at_speed(speed, length, mass * GRAVITY);
        let front = wet.shadow.z * form;
        let skin = wet.area * friction(speed, length);
        let waves = self.waves.area(speed) * afloat(speed, length);
        0.5 * WATER_DENSITY * (front + skin + waves) * speed * speed + lift * PLANING_TRIM
    }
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
        let rising = std::array::from_fn(|i| {
            self.waterline(Quat::IDENTITY, self.mass * (1.0 - carried(i)))
                .map_or(wet, |level| self.wet(Quat::IDENTITY, level))
        });
        Some(Hydro {
            draft: level - bottom,
            level,
            wet,
            // I / V + centre de carène − centre de gravité (l'origine ici).
            metacentre: wet.inertia / wet.volume + wet.centre.y,
            freeboard: rail - level,
            rising: Box::new(rising),
            waves: self.wave_drag(level),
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

    /// Volume de chaque compartiment (m³), dans l'ordre de [`MachineState::water`].
    pub fn compartments(&self) -> impl Iterator<Item = f32> + '_ {
        self.hulls()
            .flat_map(|(_, _, h)| h.form.cells.iter().map(|c| c.volume))
            .take(MAX_CELLS)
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
        // `share` : part de l'effort latéral que les lois de navire calculent déjà.
        (body, share): (&Motion, f32),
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
        let swell = flow.waves.map(|w| w.seen(middle, body.rotation));
        let depth = form.depths(up, calm - middle.y, swell.as_ref());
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
        let front = 0.5 * h.drag;
        let side = 0.5 * h.drag_side;
        let skin = friction(speed, size.z);
        let plan = (size.x * size.z * 0.8).max(1e-3);
        let heave = near * 0.5 * (WATER_DENSITY * GRAVITY * plan * self.mass).sqrt() / plan;
        // Un mouvement infime, mis au carré, donnerait des nombres dénormalisés : dix fois plus
        // lents à calculer, pour une force nulle.
        let still = |v: Vec3| Vec3::select(v.abs().cmpgt(Vec3::splat(1e-6)), v, Vec3::ZERO);
        // Rien ne porte en marche arrière.
        let plane = near * planing(-local.z, size.z) * PLANING_SLOPE;
        let skid = near * planing(local.x.abs(), size.x) * PLANING_SLOPE;
        let left = 1.0 - share;
        let stream = Stream {
            at,
            local: still(local * Vec3::new(left, 1.0, 1.0)),
            spin: still(body.spin * Vec3::new(1.0, left, 1.0)),
            up,
            side,
            front,
            skin,
            heave: 0.5 * heave,
            plane,
            skid,
        };
        for panels in &form.panels {
            stream.push(panels, &depth, !sunk, out, slow);
        }
        let wet = depth.iter().any(|d| *d > 0.0);
        if let Some(hydro) = self.hydro.as_ref().filter(|_| wet) {
            // Chaque coque en paie sa part.
            let part = form.volume / self.displacement().max(1e-6);
            let waves = near * hydro.waves.area(speed) * afloat(speed, size.z) * part;
            slow.push(
                at + form.centre,
                Vec3::NEG_Z * (0.5 * WATER_DENSITY * waves * local.z * speed),
            );
        }
        if plane > 0.0 && wet {
            // Quille et arêtes du fond tiennent le cap. L'effort passe par le centre de gravité :
            // le pilote penche sa coque vers l'intérieur, il ne la laisse pas verser.
            let edge = STRAKES * size.z * size.z;
            let side = 0.5 * WATER_DENSITY * plane * local.z.min(0.0) * local.x * edge;
            slow.force.x += side;
        }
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

/// Eau qui passe le long d'une coque, dans le repère du véhicule.
struct Stream {
    /// Centre de la coque (m).
    at: Vec3,
    /// Vitesse de la coque dans l'eau (m/s).
    local: Vec3,
    spin: Vec3,
    up: Vec3,
    /// Résistance d'une face de côté, de face, et frottement.
    side: f32,
    front: f32,
    skin: f32,
    /// Amortissement vertical par les vagues que la coque lève.
    heave: f32,
    /// Portance de glissement par radian d'attaque.
    plane: f32,
    /// La même quand la coque dérape de côté : son fond en V la soulève au lieu de la laisser
    /// trébucher sur son flanc.
    skid: f32,
}

impl Stream {
    /// Pression (`out`, si `press`) et résistance (`slow`) sur un paquet de faces.
    fn push(&self, f: &Panels, depth: &[f32], press: bool, out: &mut Loads, slow: &mut Loads) {
        let d = f
            .ids
            .map(|ids| ids.map(|i| depth.get(usize::from(i)).copied().unwrap_or(-1.0)));
        // 1 pour une face toute mouillée ; les faces coupées par la surface passent une à une.
        let mut whole = [0.0f32; LANES];
        let mut cuts = 0u8;
        for k in 0..LANES {
            let wet = [d[0][k] > 0.0, d[1][k] > 0.0, d[2][k] > 0.0];
            if wet == [true; 3] {
                whole[k] = 1.0;
            } else if wet != [false; 3] && f.area[k] > 0.0 {
                cuts |= 1 << k;
            }
        }
        if whole != [0.0; LANES] {
            if press {
                self.press(f, &d, &whole, out);
            }
            if self.plane > 0.0 || self.skid > 0.0 {
                self.drag::<true>(f, &whole, slow);
            } else {
                self.drag::<false>(f, &whole, slow);
            }
        }
        while cuts != 0 {
            let k = cuts.trailing_zeros() as usize;
            cuts &= cuts - 1;
            let corner = |c: usize| Vec3::from_array(f.corners[c].map(|axis| axis[k]));
            let corners = [corner(0), corner(1), corner(2)];
            cut(corners, [d[0][k], d[1][k], d[2][k]], |p| {
                if press {
                    let force = p.normal * (-WATER_DENSITY * GRAVITY * p.depth());
                    out.push(self.at + p.press(), force);
                }
                let c = self.at + p.centre();
                slow.push(c, self.resist(c, p.normal, p.normal.length()));
            });
        }
    }

    /// Résistance d'une face de centre `c` et de normale × aire `n`.
    fn resist(&self, c: Vec3, n: Vec3, area: f32) -> Vec3 {
        let v = self.local + self.spin.cross(c);
        let a = n.abs();
        let drag = Vec3::new(
            a.x * self.side,
            a.y * self.side,
            a.z * self.front + area * self.skin,
        );
        v * v.abs() * drag * (-0.5 * WATER_DENSITY) - self.up * (v.dot(self.up) * self.heave * a.y)
            + self.glide(v, n, area.max(1e-9))
    }

    /// Pression sur un fond qui glisse, de normale × aire `n` et d'aire `area` : elle croît avec
    /// la vitesse et l'angle d'attaque. Un fond en V y gagne aussi de quoi tenir en virage.
    fn glide(&self, v: Vec3, n: Vec3, area: f32) -> Vec3 {
        if n.y >= 0.0 {
            return Vec3::ZERO;
        }
        let ahead = (-v.z).max(0.0);
        let attack = (ahead * PLANING_TRIM + (v.x * n.x + v.y * n.y) / area).max(0.0);
        let press = 0.5 * WATER_DENSITY * self.plane * ahead * attack;
        let aside = 0.5 * WATER_DENSITY * self.skid * v.x.abs() * (v.x * n.x / area).max(0.0);
        Vec3::new(-n.x, -n.y, -n.y * PLANING_TRIM) * press - Vec3::Y * (n.y * aside)
    }

    fn press(&self, f: &Panels, d: &[Lane; 3], whole: &Lane, out: &mut Loads) {
        const SHARE: f32 = -WATER_DENSITY * GRAVITY / 12.0;
        let mut sums = [[0.0f32; LANES]; 6];
        let [n0, n1, n2] = &f.normal;
        for k in 0..LANES {
            let sum = d[0][k] + d[1][k] + d[2][k];
            let w = [d[0][k] + sum, d[1][k] + sum, d[2][k] + sum];
            // Centre de poussée × 4 fois la somme des profondeurs.
            let p = |axis: usize| {
                f.corners[0][axis][k] * w[0]
                    + f.corners[1][axis][k] * w[1]
                    + f.corners[2][axis][k] * w[2]
            };
            let (x, y, z) = (p(0), p(1), p(2));
            let n = [n0[k], n1[k], n2[k]].map(|n| n * SHARE * whole[k]);
            sums[0][k] = 4.0 * sum * n[0];
            sums[1][k] = 4.0 * sum * n[1];
            sums[2][k] = 4.0 * sum * n[2];
            sums[3][k] = y * n[2] - z * n[1];
            sums[4][k] = z * n[0] - x * n[2];
            sums[5][k] = x * n[1] - y * n[0];
        }
        let [x, y, z, mx, my, mz] = sums.map(|s| s.iter().sum::<f32>());
        out.push(self.at, Vec3::new(x, y, z));
        out.moment += Vec3::new(mx, my, mz);
    }

    /// `GLIDE` : la coque va assez vite pour glisser.
    fn drag<const GLIDE: bool>(&self, f: &Panels, whole: &Lane, slow: &mut Loads) {
        const HALF: f32 = -0.5 * WATER_DENSITY;
        let (at, spin, up, local) = (self.at, self.spin, self.up, self.local);
        let mut sums = [[0.0f32; LANES]; 6];
        for k in 0..LANES {
            let c = [
                at.x + f.centre[0][k],
                at.y + f.centre[1][k],
                at.z + f.centre[2][k],
            ];
            let v = [
                local.x + spin.y * c[2] - spin.z * c[1],
                local.y + spin.z * c[0] - spin.x * c[2],
                local.z + spin.x * c[1] - spin.y * c[0],
            ];
            let n = [
                f.normal[0][k].abs(),
                f.normal[1][k].abs(),
                f.normal[2][k].abs(),
            ];
            let rise = (v[0] * up.x + v[1] * up.y + v[2] * up.z) * self.heave * n[1];
            // Voir `glide`.
            let [nx, ny] = [f.normal[0][k], f.normal[1][k]];
            let (press, aside) = if GLIDE {
                let ahead = (-v[2]).max(0.0);
                let attack = ahead * PLANING_TRIM + (v[0] * nx + v[1] * ny) / f.area[k].max(1e-9);
                let under = f32::from(u8::from(ny < 0.0));
                let skid = (v[0] * nx / f.area[k].max(1e-9)).max(0.0);
                (
                    HALF * self.plane * ahead * attack.max(0.0) * under,
                    HALF * self.skid * v[0].abs() * skid * under,
                )
            } else {
                (0.0, 0.0)
            };
            let x =
                (v[0] * v[0].abs() * n[0] * self.side * HALF - up.x * rise + press * nx) * whole[k];
            let y = (v[1] * v[1].abs() * n[1] * self.side * HALF - up.y * rise
                + (press + aside) * ny)
                * whole[k];
            let z = (v[2] * v[2].abs() * (n[2] * self.front + f.area[k] * self.skin) * HALF
                - up.z * rise
                + press * ny * PLANING_TRIM)
                * whole[k];
            sums[0][k] = x;
            sums[1][k] = y;
            sums[2][k] = z;
            sums[3][k] = c[1] * z - c[2] * y;
            sums[4][k] = c[2] * x - c[0] * z;
            sums[5][k] = c[0] * y - c[1] * x;
        }
        let [x, y, z, mx, my, mz] = sums.map(|s| s.iter().sum::<f32>());
        slow.force += Vec3::new(x, y, z);
        slow.moment += Vec3::new(mx, my, mz);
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
    /// Lit `levels` autour de (x, z) `centre`, dans l'axe `ahead`, sur les demi-dimensions
    /// `half` (largeur, longueur). `None` si l'eau est plate à `calm`.
    #[must_use]
    pub fn read(
        centre: Vec2,
        ahead: Vec2,
        half: Vec2,
        calm: f32,
        levels: impl FnOnce(&[Vec2], &mut [Option<f32>]),
    ) -> Option<Self> {
        let side = Vec2::new(-ahead.y, ahead.x);
        let points: [Vec2; 15] = std::array::from_fn(|n| {
            let (i, j) = (n / 5, n % 5);
            centre + side * (half.x * (i as f32 - 1.0)) + ahead * (half.y * (j as f32 * 0.5 - 1.0))
        });
        let mut found = [None; 15];
        levels(&points, &mut found);
        let mut heights = [[0.0; 5]; 3];
        let mut rough = 0.0f32;
        for (h, level) in heights.iter_mut().flatten().zip(found) {
            *h = level.filter(|v| v.is_finite()).unwrap_or(calm) - calm;
            rough = rough.max(h.abs());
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

    /// Les mêmes vagues, dans le repère d'une pièce placée en `at` et tournée de `turn`.
    fn seen(&self, at: Vec3, turn: Quat) -> Swell {
        let half = self.half.max(Vec2::splat(1e-3));
        let side = Vec2::new(-self.ahead.y, self.ahead.x) / half.x;
        let ahead = self.ahead * (2.0 / half.y);
        let d = Vec2::new(at.x, at.z) - self.centre;
        let back = turn.inverse();
        Swell {
            start: Vec2::new(d.dot(side) + 1.0, d.dot(ahead) + 2.0),
            across: back * Vec3::new(side.x, 0.0, side.y),
            ahead: back * Vec3::new(ahead.x, 0.0, ahead.y),
            heights: self.heights,
        }
    }

    /// Hauteur au-dessus de l'eau calme.
    fn at(&self, p: Vec2) -> f32 {
        let s = self.seen(Vec3::new(p.x, 0.0, p.y), Quat::IDENTITY);
        s.height(s.start.x, s.start.y)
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
