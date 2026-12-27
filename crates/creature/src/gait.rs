//! Ce que le cerveau perçoit, ce qu'il décide, et comment ses décisions deviennent des pas.
//!
//! Le même petit réseau sert à chaque patte : il reçoit ce que sent le corps, vu du côté de la
//! patte, et où elle en est de son pas. Il marche donc avec n'importe quel nombre de pattes, et un
//! corps nouveau part de ce qu'un corps proche a déjà appris. Tout est mesuré en longueurs de
//! patte et en temps propres (√(L/g)) : une souris et un éléphant se ressemblent.

use std::f32::consts::PI;
use std::sync::Arc;

use glam::{Quat, Vec2, Vec3};
use rapier3d::prelude as rp;
use se_brain::{
    Action, BrainSpec, NetKind, Network, Precision, SEBRAIN_VERSION, Scratch, Sense, TrainingSpec,
};
use serde::{Deserialize, Serialize};

use crate::CreatureError;
use crate::plan::{CreaturePlan, Leg};
use crate::rig::{Felt, Rig};

/// Ce que perçoit une patte, dans l'ordre des entrées du réseau.
const SENSES: [&str; 25] = [
    "penche_avant",
    "penche_dehors",
    "tangage",
    "roulis",
    "lacet",
    "vitesse_avant",
    "vitesse_dehors",
    "vitesse_haut",
    "manque_avant",
    "manque_dehors",
    "consigne_avant",
    "consigne_virage",
    "pied_avant",
    "pied_dehors",
    "pied_haut",
    "pied_pose",
    "pattes_posees",
    "cycle_sin",
    "cycle_cos",
    "place_avant",
    "place_dehors",
    "nombre_pattes",
    "plante",
    "debout",
    "cote_choisi",
];

/// Ce que décide une patte : nom, plus petite et plus grande valeur.
const ACTIONS: [(&str, f32, f32); 7] = [
    ("avance", -0.45, 0.45),
    ("ecarte", -0.35, 0.35),
    ("pousse", -0.25, 0.25),
    ("leve", 0.0, 0.44),
    ("cadence", 0.5, 1.5),
    ("pointe", -0.6, 0.6),
    ("bascule", -0.4, 0.4),
];

/// Nombre de décisions.
pub(crate) const ACTION_COUNT: usize = ACTIONS.len();

/// Les mêmes sorties pendant un relevé : gestes plus amples, puis le style du relevé. Les quatre
/// dernières sont communes à toutes les pattes.
const RISING: [(f32, f32); 7] = [
    // Avance, écarte, pousse (longueurs de patte).
    (-0.6, 0.6),
    (-0.6, 0.6),
    (-0.5, 0.5),
    // Force des muscles : trop fort, elle bondit au lieu de se dresser.
    (0.4, 1.2),
    // Vivacité : longueurs de patte par temps propre, en puissance de 2.
    (-1.4, 2.6),
    // Redressement à partir duquel les pattes se glissent sous le corps.
    (0.5, 1.0),
    // Hâte à se dresser, par temps propre, en puissance de 2.
    (0.0, 10.0),
];

/// Fréquence des décisions (Hz) et des sous-pas de la physique.
pub const BRAIN_RATE: f32 = 40.0;
pub(crate) const SUBSTEP_RATE: f32 = 120.0;

/// Description du cerveau d'une patte.
#[must_use]
pub fn brain_spec(name: &str) -> BrainSpec {
    BrainSpec {
        version: SEBRAIN_VERSION,
        name: name.to_owned(),
        kind: NetKind::Mlp,
        hidden: vec![24],
        activation: se_brain::Activation::Tanh,
        precision: Precision::I8,
        rate_hz: BRAIN_RATE,
        lod: None,
        weights: String::new(),
        weights_sha256: String::new(),
        senses: SENSES
            .iter()
            .map(|n| Sense::Var {
                name: (*n).to_owned(),
                scale: 1.0,
            })
            .collect(),
        actions: ACTIONS
            .iter()
            .map(|(n, min, max)| Action::Value {
                name: (*n).to_owned(),
                min: *min,
                max: *max,
            })
            .collect(),
        training: Some(TrainingSpec::default()),
    }
}

/// Réseau qui n'a rien appris : ses décisions sont neutres.
#[must_use]
pub fn newborn(spec: &BrainSpec, seed: u64) -> Network {
    let mut net = Network::random(spec, seed);
    let mut params = net.params();
    let last = spec.hidden.last().copied().unwrap_or(spec.inputs());
    let tail = (last + 1) * spec.outputs();
    let from = params.len().saturating_sub(tail);
    params[from..].fill(0.0);
    net.set_params(&params);
    net
}

/// Ce qu'on demande à la créature.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Command {
    /// Vitesse vers l'avant (m/s).
    pub speed: f32,
    /// Vitesse vers la droite (m/s).
    pub aside: f32,
    /// Virage (rad/s), positif vers la gauche.
    pub turn: f32,
}

/// Les deux réseaux d'une créature.
#[derive(Debug, Clone)]
pub struct Brains {
    /// Tenir debout, avancer, tourner.
    pub walk: Arc<Network>,
    /// Se relever ; absent, une créature tombée reste au sol.
    pub rise: Option<Arc<Network>>,
}

/// Ce que fait la créature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stance {
    /// Debout, elle marche ou attend.
    #[default]
    Up,
    /// Tombée, elle n'a pas encore réagi.
    Down,
    /// Elle se relève.
    Rising,
}

/// Temps au sol avant de réagir, puis debout avant de repartir (en temps propres de la patte).
const DAZED: f32 = 2.5;
const STEADY: f32 = 1.0;

/// L'état du cerveau d'une créature : où elle en est de son pas.
#[derive(Debug, Clone, Default)]
pub struct Mind {
    /// Debout, tombée ou en train de se relever.
    pub stance: Stance,
    /// Chutes depuis le début.
    pub falls: u32,
    /// Temps passé dans la situation qui fera changer `stance` (temps propres).
    held: f32,
    /// Côté par lequel elle se relève.
    roll: f32,
    /// Redressement atteint, −1 sur le dos à 1 debout : monte moins vite que le corps, qui a le
    /// temps de se poser à chaque étape.
    raised: f32,
    /// Consigne suivie : elle rejoint celle du jeu sans à-coup, comme un animal qui s'élance.
    order: Command,
    /// Temps passé immobile sans être debout (temps propres).
    blocked: f32,
    /// Cycle de marche, 0 à 1.
    pub phase: f32,
    /// Décalage de chaque patte dans le cycle.
    offsets: Vec<f32>,
    instinct: Instinct,
    /// Où chaque patte s'est posée pour rattraper un écart de vitesse (m, repère du cap).
    catches: Vec<Vec3>,
    /// Où chaque patte est menée pendant un relevé (m, repère du corps).
    aims: Vec<Vec3>,
    inputs: Vec<f32>,
    outputs: Vec<f32>,
    memory: Vec<f32>,
    scratch: Scratch,
    /// Ce que le corps a senti à la dernière décision.
    pub felt: Felt,
}

/// Place de chaque patte dans le cycle.
///
/// Jusqu'à quatre pattes, elles se lèvent l'une après l'autre, d'arrière en avant puis de l'autre
/// côté : c'est le pas des quadrupèdes. Au-delà, les voisines et les vis-à-vis alternent, comme les
/// deux trépieds d'un insecte.
fn footfalls(plan: &CreaturePlan) -> Vec<f32> {
    let count = plan.legs.len();
    let mut out = vec![0.0; count];
    let rows = [-1.0, 1.0].map(|side| {
        let mut row: Vec<usize> = (0..count)
            .filter(|i| plan.legs[*i].side() == side)
            .collect();
        row.sort_by(|a, b| plan.legs[*b].hip.z.total_cmp(&plan.legs[*a].hip.z));
        row
    });
    if count <= 4 {
        for (rank, leg) in rows.iter().flatten().enumerate() {
            out[*leg] = 1.0 - rank as f32 / count as f32;
        }
        return out;
    }
    for (side, row) in rows.iter().enumerate() {
        for (rank, leg) in row.iter().enumerate() {
            out[*leg] = 0.5 * ((rank + side) % 2) as f32;
        }
    }
    out
}

/// La marche innée : ce qui tient debout avant d'avoir rien appris. Le cerveau la corrige.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Instinct {
    /// Pas par temps propre de la patte.
    cadence: f32,
    /// Part du cycle où une patte est au sol.
    duty: f32,
    /// Pied posé plus loin quand le corps va trop vite, en part de l'écart (vers l'avant, de
    /// côté). À 1, le pied tombe là où un pendule inversé s'arrête : le « point de capture ».
    catch: Vec2,
}

/// Fermeté de la cheville d'appui : elle pousse contre l'inclinaison du corps.
const ANKLE: f32 = 1.5;

impl Instinct {
    fn of(legs: usize) -> Self {
        let (cadence, duty, catch) = match legs {
            0..=2 => (0.45, 0.65, Vec2::new(1.2, 1.4)),
            3 | 4 => (0.6, 0.75, Vec2::splat(0.6)),
            _ => (0.3, 0.6, Vec2::splat(0.6)),
        };
        Self {
            cadence,
            duty,
            catch,
        }
    }
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

impl Mind {
    /// Cerveau au repos d'une créature.
    #[must_use]
    pub fn new(plan: &CreaturePlan) -> Self {
        Self {
            offsets: footfalls(plan),
            instinct: Instinct::of(plan.legs.len()),
            catches: vec![Vec3::ZERO; plan.legs.len()],
            ..Self::default()
        }
    }

    /// Remarque une chute, ou qu'elle est de nouveau debout.
    fn settle(&mut self, plan: &CreaturePlan, length: f32, dt: f32) {
        let up = self.felt.rotation.inverse() * Vec3::Y;
        let time = (length / 9.81).sqrt();
        let standing = self.felt.legs.iter().filter(|l| l.touches).count();
        let next = match self.stance {
            Stance::Up => up.y < 0.35 || self.felt.belly,
            Stance::Down => true,
            Stance::Rising => up.y > 0.93 && !self.felt.belly && 2 * standing >= plan.legs.len(),
        };
        self.held = if next { self.held + dt / time } else { 0.0 };
        let wait = match self.stance {
            Stance::Up | Stance::Rising => STEADY,
            Stance::Down => DAZED,
        };
        if self.held < wait {
            return;
        }
        self.held = 0.0;
        self.stance = match self.stance {
            Stance::Up => {
                self.falls += 1;
                Stance::Down
            }
            Stance::Down => {
                self.raised = up.y;
                self.aims.clear();
                self.aims.extend(self.felt.legs.iter().map(|l| l.foot));
                self.roll = if up.x < 0.0 { -1.0 } else { 1.0 };
                Stance::Rising
            }
            Stance::Rising => Stance::Up,
        };
    }

    /// Suit un relevé en cours, monté au plus de `haste` par temps propre. Bloquée sur le dos,
    /// elle change de côté : elle se balance.
    fn balance(&mut self, length: f32, haste: f32, dt: f32) {
        let time = (length / 9.81).sqrt();
        let up = self.felt.rotation.inverse() * Vec3::Y;
        self.raised = up.y.min(self.raised + haste * dt / time);
        let stuck = up.y < 0.6 && self.felt.spin.length() * time < 0.1;
        self.blocked = if stuck { self.blocked + dt / time } else { 0.0 };
        if self.blocked > 1.0 {
            self.blocked = 0.0;
            self.roll = -self.roll;
        }
    }

    /// Une décision : sent, réfléchit, règle les muscles pour les `dt` secondes qui viennent.
    pub fn think(
        &mut self,
        brains: &Brains,
        plan: &CreaturePlan,
        rig: &Rig,
        world: &mut rp::PhysicsWorld,
        command: Command,
        dt: f32,
    ) {
        rig.feel(world, &mut self.felt);
        self.settle(plan, rig.scale, dt);
        let rising = self.stance == Stance::Rising;
        let net = match (&brains.rise, self.stance) {
            (Some(rise), Stance::Rising) => rise,
            _ => &brains.walk,
        };
        let felt = &self.felt;
        let length = rig.scale;
        let time = (length / 9.81).sqrt();
        let pace = length / time;
        let back = felt.rotation.inverse();
        let up = back * Vec3::Y;
        let ahead = (felt.rotation * Vec3::NEG_Z)
            .with_y(0.0)
            .normalize_or(Vec3::NEG_Z);
        let right = ahead.cross(Vec3::Y);
        let velocity = Vec3::new(
            felt.velocity.dot(ahead),
            felt.velocity.dot(right),
            felt.velocity.y,
        ) / pace;
        let spin = back * felt.spin * time;
        let command = {
            let step = dt / (3.0 * time);
            let near = |from: f32, to: f32, most: f32| from + (to - from).clamp(-most, most);
            let cruise = plan.cruise_speed() * step;
            self.order = Command {
                speed: near(self.order.speed, command.speed, cruise),
                aside: near(self.order.aside, command.aside, cruise),
                turn: near(self.order.turn, command.turn, 0.3 / time * step),
            };
            self.order
        };
        let wanted = Vec2::new(command.speed, command.aside) / pace;
        let turn = command.turn * time;
        let count = plan.legs.len() as f32;
        let standing = felt.legs.iter().filter(|l| l.touches).count() as f32 / count;
        let mut rhythm = 0.0;
        self.outputs.clear();
        let mut out = Vec::with_capacity(ACTIONS.len());
        for (i, leg) in plan.legs.iter().enumerate() {
            let side = leg.side();
            let sensed = felt.legs.get(i).copied().unwrap_or_default();
            let gap = (sensed.foot - leg.foot) / length;
            let angle = 2.0 * PI * (self.phase + self.offsets[i]);
            self.inputs.clear();
            self.inputs.extend([
                // Vu de la patte : le dehors est de son côté.
                -up.z * 3.0,
                up.x * side * 3.0,
                spin.x,
                spin.z * side,
                spin.y * side,
                velocity.x,
                velocity.y * side,
                velocity.z,
                (velocity.x - wanted.x) * 2.0,
                (velocity.y - wanted.y) * side * 2.0,
                wanted.x,
                turn * side,
                -gap.z * 2.0,
                gap.x * side * 2.0,
                gap.y * 2.0,
                f32::from(u8::from(sensed.touches)),
                standing,
                angle.sin(),
                angle.cos(),
                -leg.hip.z / length,
                leg.hip.x.abs() / length,
                2.0 / count,
                f32::from(u8::from(leg.sole > 0.0)),
                up.y,
                if rising { self.roll * side } else { 0.0 },
            ]);
            net.forward(&self.inputs, &mut self.memory, &mut self.scratch, &mut out);
            let ranges = ACTIONS.iter().zip(RISING);
            for (o, ((_, min, max), wide)) in out.iter().zip(ranges) {
                let (min, max) = if rising { wide } else { (*min, *max) };
                self.outputs
                    .push(min + (max - min) * se_brain::math::sigmoid(*o));
            }
            rhythm += self.outputs[i * ACTIONS.len() + 4];
        }
        // Le style d'un relevé : la moyenne de ce que décident les pattes.
        let mut style = [0.0; 4];
        if rising {
            for o in self.outputs.as_chunks::<{ ACTIONS.len() }>().0 {
                for (s, x) in style.iter_mut().zip(&o[3..]) {
                    *s += x / count;
                }
            }
            rhythm = count;
        }
        // Écart de vitesse, et inclinaison du corps par rapport à son cap : une patte levée vise le
        // sol sous un corps droit, une patte d'appui garde sa place et redresse le corps.
        let off = velocity.truncate() - wanted;
        let heading = Quat::from_rotation_y((-ahead.x).atan2(-ahead.z));
        let lean = (back * heading).normalize();
        let part = |k: f32| Quat::from_scaled_axis(lean.to_scaled_axis() * k);
        let instinct = self.instinct;
        let still = command.speed.abs() + command.aside.abs() < 0.02 * pace && turn.abs() < 0.02;
        // À l'arrêt, une créature qui tient debout garde ses pattes au sol.
        let calm = self.stance == Stance::Down
            || !rising && still && up.y > 0.98 && felt.velocity.length() < 0.15 * pace;
        if rising {
            self.balance(length, style[3].exp2(), dt);
        }
        let rate = if calm {
            0.0
        } else {
            instinct.cadence * rhythm / count / time
        };
        self.phase = (self.phase + rate * dt).fract();
        let stance = if rate > 0.0 {
            instinct.duty / rate
        } else {
            0.0
        };
        for (i, leg) in plan.legs.iter().enumerate() {
            let side = leg.side();
            let o = &self.outputs[i * ACTIONS.len()..(i + 1) * ACTIONS.len()];
            let local = (self.phase + self.offsets[i]).fract();
            // Le sol défile sous le corps : vitesse voulue, plus le virage vu de cette patte.
            let glide = Vec3::new(command.aside, 0.0, -command.speed)
                + Vec3::Y.cross(leg.foot.with_y(0.0)) * command.turn;
            let half = (glide * (0.5 * stance)).clamp_length_max(0.55 * length);
            let (along, lift) = if rate == 0.0 || rising {
                (0.0, 0.0)
            } else if local < instinct.duty {
                (1.0 - 2.0 * local / instinct.duty, 0.0)
            } else {
                let s = (local - instinct.duty) / (1.0 - instinct.duty);
                (2.0 * smooth(s) - 1.0, (PI * s).sin())
            };
            // Tombée, elle se laisse aller avant de réagir.
            let limp = f32::from(u8::from(self.stance != Stance::Down));
            let shift = Vec3::new(o[1] * side, o[2] + lift * o[3], -o[0]) * (length * limp);
            let lifted = rate > 0.0 && local >= instinct.duty;
            let flat = leg.foot + half * along + shift;
            let target = if rising {
                let to = get_up(leg, up, (self.roll, self.raised, style[2]), length) + shift;
                // Un geste posé : trop vif, le corps sauterait au lieu de se dresser.
                let step = style[1].exp2() * length * dt / time;
                match self.aims.get_mut(i) {
                    Some(a) => {
                        *a += (to - *a).clamp_length_max(step);
                        *a
                    }
                    None => to,
                }
            } else if self.stance == Stance::Up {
                if lifted && let Some(c) = self.catches.get_mut(i) {
                    let s = smooth((local - instinct.duty) / (1.0 - instinct.duty));
                    let to = Vec3::new(off.y * instinct.catch.y, 0.0, -off.x * instinct.catch.x)
                        * length;
                    *c = c.lerp(to.clamp_length_max(0.6 * length), s);
                }
                part(f32::from(u8::from(lifted)))
                    * (flat + self.catches.get(i).copied().unwrap_or_default())
            } else {
                flat
            };
            let tilt = if rising {
                Quat::IDENTITY
            } else {
                Quat::from_rotation_x(o[5]) * Quat::from_rotation_z(-o[6] * side)
            };
            // La plante suit le corps, corrigée par le cerveau.
            let lean = match (rising, lifted) {
                (true, _) if up.y < 0.6 => 0.0,
                (false, true) => 1.0,
                _ => -ANKLE,
            };
            let sole = part(lean) * tilt;
            let effort = if rising { style[0].min(1.0) } else { 1.0 };
            rig.aim(world, i, target, sole, effort);
        }
    }
}

/// Le relevé inné : où va le bout d'une patte d'un corps qui penche (`up` : le haut du monde, vu
/// du corps).
///
/// Sur le dos, les pattes poussent du côté opposé à `roll`. Sur le flanc, celles du dessous se
/// replient et celles du dessus se tendent devant le ventre : leur poids fait basculer le tronc
/// sur le ventre. Puis toutes se glissent sous le corps et le soulèvent.
fn get_up(leg: &Leg, up: Vec3, (roll, raised, fold): (f32, f32, f32), length: f32) -> Vec3 {
    let under = if up.x.abs() > 0.3 {
        -up.x.signum()
    } else {
        -roll
    };
    let below = leg.side() == under;
    let out = Vec3::X * leg.side();
    // Vers le côté du ventre, à l'horizontale du monde.
    let flat = up.with_z(0.0).normalize_or(Vec3::Y);
    let ahead = if flat.y < 0.0 && flat.x.abs() < 0.3 {
        Vec3::X * under
    } else {
        (Vec3::NEG_Y + flat * flat.y).normalize_or(Vec3::X * under)
    };
    let reach = leg.hip + ahead * 0.5 * (leg.upper + leg.lower) + flat * 0.2 * length;
    // Sur le dos, celles du côté opposé poussent sur leurs genoux.
    let on_back = 1.0 - smooth(((raised + 0.7) * 2.0).clamp(0.0, 1.0));
    let reach = if below {
        reach
    } else {
        reach.lerp(leg.hip, on_back)
    };
    let tucked = leg.hip - out * 0.1 * length;
    let ease = |from: f32, to: f32| smooth(((raised - from) / (to - from)).clamp(0.0, 1.0));
    let low = if below {
        reach.lerp(tucked, ease(-0.7, -0.2))
    } else {
        reach
    };
    let folded = leg.foot.with_y(leg.hip.y - 0.35 * length);
    let belly = low.lerp(folded, ease(fold - 0.05, fold + 0.05));
    belly.lerp(leg.foot, ease(fold + 0.05, (fold + 0.17).min(0.99)))
}

/// Vérifie qu'un cerveau est fait pour une créature.
///
/// # Errors
/// Nombre d'entrées ou de sorties différent.
pub fn check_brain(spec: &BrainSpec) -> Result<(), CreatureError> {
    if spec.inputs() == SENSES.len() && spec.outputs() == ACTIONS.len() {
        return Ok(());
    }
    Err(CreatureError::Brain(format!(
        "« {} » a {} entrées et {} sorties ; une créature en demande {} et {} (cerveau créé par l'entraînement d'une créature)",
        spec.name,
        spec.inputs(),
        spec.outputs(),
        SENSES.len(),
        ACTIONS.len()
    )))
}
