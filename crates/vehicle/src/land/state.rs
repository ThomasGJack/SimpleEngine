//! État des engins terrestres, et son encodage pour la prédiction du conducteur.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use super::arm::{ArmState, MAX_LINKS};
use super::trailer::{MAX_TRAILERS, TowState};
use super::train::{CarOnRail, Link, MAX_CARS, MAX_TURNOUTS, RailState};
use bevy_ecs::component::Component;

/// Ce que garde un engin terrestre d'un pas à l'autre, en plus de l'état commun.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LandState {
    /// Moto : vitesse des roues avant et arrière (rad/s). Chenilles : vitesse des bandes
    /// gauche et droite (m/s).
    pub wheels: [f32; 2],
    /// Moto : déplacement du pilote (m, positif à droite).
    pub rider: f32,
    /// Moto couchée au sol.
    pub fallen: bool,
    /// Eau et neige sur la route (0 à 1).
    pub road: [f32; 2],
    /// Bras hydraulique.
    pub arm: ArmState,
    /// Remorques, de la première à la dernière.
    pub tows: [TowState; MAX_TRAILERS],
    /// Train sur sa voie.
    #[serde(skip_serializing_if = "off_rail")]
    pub rail: RailState,
}

fn off_rail(rail: &RailState) -> bool {
    *rail == RailState::default()
}

const WHEELS: u8 = 1;
const ARM: u8 = 2;
const RAIL: u8 = 4;
const TOWS: u8 = 3;

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn float(&mut self) -> Option<f32> {
        self.take().map(f32::from_le_bytes)
    }

    fn vec(&mut self) -> Option<Vec3> {
        Some(Vec3::new(self.float()?, self.float()?, self.float()?))
    }
}

impl LandState {
    /// `true` si le véhicule n'a rien d'un engin terrestre.
    #[must_use]
    pub fn is_new(&self) -> bool {
        *self == Self::default()
    }

    /// Seules les parties utiles voyagent, derrière un masque.
    pub fn encode(&self, out: &mut Vec<u8>) {
        let straight = TowState::default();
        let tows = self
            .tows
            .iter()
            .rposition(|t| *t != straight)
            .map_or(0, |i| i + 1);
        let rolling =
            self.wheels != [0.0; 2] || self.rider != 0.0 || self.fallen || self.road != [0.0; 2];
        let arm = self.arm != ArmState::default();
        let rail = !off_rail(&self.rail);
        let flag = |on: bool, bit: u8| if on { bit } else { 0 };
        out.push(flag(rolling, WHEELS) | flag(arm, ARM) | flag(rail, RAIL) | (tows as u8) << TOWS);
        let mut float = |v: f32| out.extend_from_slice(&v.to_le_bytes());
        if rolling {
            let f = [self.wheels[0], self.wheels[1], self.rider];
            f.into_iter().chain(self.road).for_each(&mut float);
        }
        if arm {
            float(self.arm.slew);
            self.arm.links.into_iter().for_each(&mut float);
            float(self.arm.payload);
            float(self.arm.soil);
        }
        for t in &self.tows[..tows] {
            for v in [t.turn, t.spin] {
                v.to_array().into_iter().for_each(&mut float);
            }
        }
        if rolling {
            out.push(u8::from(self.fallen));
        }
        if rail {
            let r = &self.rail;
            let still = CarOnRail::default();
            let cars = r
                .cars
                .iter()
                .rposition(|c| *c != still)
                .map_or(0, |i| i + 1);
            out.extend_from_slice(&r.rail.to_le_bytes());
            out.push(u8::from(r.backward));
            for v in [r.at, r.gas, r.tipped] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            let links = r.links.iter().take_while(|l| l.rail != 0).count();
            out.push(cars as u8);
            out.push(links as u8);
            for l in &r.links[..links] {
                out.extend_from_slice(&l.rail.to_le_bytes());
                out.push(u8::from(l.backward));
                out.extend_from_slice(&l.join.to_le_bytes());
                out.extend_from_slice(&l.left.to_le_bytes());
            }
            for c in &r.cars[..cars] {
                out.extend_from_slice(&c.gap.to_le_bytes());
                out.extend_from_slice(&c.speed.to_le_bytes());
                out.extend_from_slice(&c.pipe.to_le_bytes());
                out.extend_from_slice(&c.brake.to_le_bytes());
            }
        }
    }

    /// Relit [`Self::encode`] et rend les octets qui suivent.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<(Self, &[u8])> {
        let mut r = Reader(bytes);
        let [mask] = r.take()?;
        let mut s = Self::default();
        if mask & WHEELS != 0 {
            s.wheels = [r.float()?, r.float()?];
            s.rider = r.float()?;
            s.road = [r.float()?, r.float()?];
        }
        if mask & ARM != 0 {
            s.arm.slew = r.float()?;
            for v in &mut s.arm.links {
                *v = r.float()?;
            }
            s.arm.payload = r.float()?;
            s.arm.soil = r.float()?;
        }
        for t in s.tows.get_mut(..usize::from(mask >> TOWS))? {
            t.turn = r.vec()?;
            t.spin = r.vec()?;
        }
        if mask & WHEELS != 0 {
            s.fallen = r.take::<1>()? != [0];
        }
        if mask & RAIL != 0 {
            s.rail.rail = u32::from_le_bytes(r.take()?);
            s.rail.backward = r.take::<1>()? != [0];
            s.rail.at = r.float()?;
            s.rail.gas = r.float()?;
            s.rail.tipped = r.float()?;
            let [cars, links] = r.take()?;
            for l in s.rail.links.get_mut(..usize::from(links))? {
                *l = Link {
                    rail: u32::from_le_bytes(r.take()?),
                    backward: r.take::<1>()? != [0],
                    join: r.float()?,
                    left: r.float()?,
                };
            }
            for c in s.rail.cars.get_mut(..usize::from(cars))? {
                *c = CarOnRail {
                    gap: i16::from_le_bytes(r.take()?),
                    speed: i16::from_le_bytes(r.take()?),
                    pipe: u16::from_le_bytes(r.take()?),
                    brake: u16::from_le_bytes(r.take()?),
                };
            }
        }
        Some((s, r.0))
    }
}

impl LandState {
    /// Pose affichée entre deux pas (`k` de 0 à 1).
    #[must_use]
    pub fn between(&self, next: &Self, k: f32) -> Self {
        let mut s = *next;
        let mix = |a: f32, b: f32| a + crate::physics::wrap_angle(b - a) * k;
        for (t, a) in s.tows.iter_mut().zip(&self.tows) {
            t.turn = Vec3::from_array(std::array::from_fn(|i| mix(a.turn[i], t.turn[i])));
        }
        s.arm.slew = mix(self.arm.slew, s.arm.slew);
        for (v, a) in s.arm.links.iter_mut().zip(self.arm.links) {
            *v = mix(a, *v);
        }
        let (a, b) = (&self.rail, &mut s.rail);
        // Une boucle repasse par zéro : pas de retour en arrière affiché.
        if a.rail == b.rail && a.backward == b.backward && (b.at - a.at).abs() < 20.0 {
            b.at = a.at + (b.at - a.at) * k;
            b.tipped = a.tipped + (b.tipped - a.tipped) * k;
        }
        s
    }
}

/// Pas des angles de [`Rigging`] (rad).
const FINE: f32 = 1e-3;
/// Pas de l'assiette d'une moto (rad) : les autres joueurs la devinent, sauf quand elle cabre
/// ou tombe.
const COARSE: f32 = 0.02;

/// Pose des parties mobiles d'un véhicule, pour ceux qui ne le conduisent pas : angles des
/// remorques et du bras. Répliquée seulement quand elle change.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rigging {
    /// Lacet, tangage, roulis de chaque remorque (mrad).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tows: Vec<[i16; 3]>,
    /// Tourelle et segments du bras (mrad).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub arm: Vec<i16>,
    /// Tangage et roulis d'une moto cabrée ou tombée (cinquantièmes de radian).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<[i16; 2]>,
    /// Train couché (mrad).
    #[serde(skip_serializing_if = "is_zero")]
    pub tipped: i16,
    /// Terre dans le godet ou devant la lame (dizaines de kg).
    #[serde(skip_serializing_if = "is_empty")]
    pub soil: u16,
    /// Voie de la tête d'un train qui franchit un aiguillage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rail: Option<(u32, bool)>,
    /// Voies où roule encore l'arrière de ce train.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_empty(v: &u16) -> bool {
    *v == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(v: &i16) -> bool {
    *v == 0
}

fn round(v: f32, step: f32) -> i16 {
    (v / step).round().clamp(-32_000.0, 32_000.0) as i16
}

impl Rigging {
    /// Pose de l'état `s` : `tows` remorques, un bras de `links` segments (0 = pas de bras).
    #[must_use]
    pub fn of(s: &LandState, tows: usize, links: usize, (pitch, roll): (f32, f32)) -> Self {
        let arm = if links == 0 {
            Vec::new()
        } else {
            std::iter::once(s.arm.slew)
                .chain(s.arm.links)
                .take(links + 1)
                .map(|v| round(v, FINE))
                .collect()
        };
        Self {
            tows: s
                .tows
                .iter()
                .take(tows)
                .map(|t| t.turn.to_array().map(|v| round(v, FINE)))
                .collect(),
            arm,
            body: (s.fallen || pitch.abs() > 0.12)
                .then(|| [round(pitch, COARSE), round(roll, COARSE)]),
            tipped: round(s.rail.tipped, FINE),
            soil: (s.arm.soil * 0.1).round().clamp(0.0, 65_535.0) as u16,
            rail: (s.rail.links[0].rail != 0).then_some((s.rail.rail, s.rail.backward)),
            links: s
                .rail
                .links
                .iter()
                .take_while(|l| l.rail != 0)
                .copied()
                .collect(),
        }
    }

    /// `true` si rien ne bouge par rapport au plan.
    #[must_use]
    pub fn is_rest(&self) -> bool {
        self.body.is_none()
            && self.tipped == 0
            && self.soil == 0
            && self.rail.is_none()
            && self.arm.iter().all(|v| *v == 0)
            && self.tows.iter().all(|t| *t == [0; 3])
    }

    /// État affiché, en se rapprochant de cette pose depuis `shown` d'une part `k` (0 à 1).
    #[must_use]
    pub fn blend(&self, shown: &LandState, k: f32) -> LandState {
        let mut s = *shown;
        let near = |now: f32, goal: i16| {
            now + crate::physics::wrap_angle(f32::from(goal) * FINE - now) * k
        };
        for (t, goal) in s.tows.iter_mut().zip(&self.tows) {
            t.turn = Vec3::new(
                near(t.turn.x, goal[0]),
                near(t.turn.y, goal[1]),
                near(t.turn.z, goal[2]),
            );
        }
        if let Some((slew, links)) = self.arm.split_first() {
            s.arm.slew = near(s.arm.slew, *slew);
            for (v, goal) in s.arm.links.iter_mut().zip(links).take(MAX_LINKS) {
                *v = near(*v, *goal);
            }
        }
        s.arm.soil += (f32::from(self.soil) * 10.0 - s.arm.soil) * k;
        s.rail.tipped = near(s.rail.tipped, self.tipped);
        if self.tipped == 0 && s.rail.tipped.abs() < 1e-3 {
            s.rail.tipped = 0.0;
        }
        // Sans abscisse : la locomotive affichée dit où il en est sur ces voies.
        (s.rail.rail, s.rail.backward) = self.rail.unwrap_or_default();
        s.rail.at = f32::NAN;
        s.rail.links = [Link::default(); MAX_TURNOUTS];
        for (link, seen) in s.rail.links.iter_mut().zip(&self.links) {
            *link = *seen;
        }
        s
    }

    /// Tangage et roulis (rad) d'une moto cabrée ou tombée.
    #[must_use]
    pub fn attitude(&self) -> Option<(f32, f32)> {
        self.body
            .map(|[p, r]| (f32::from(p) * COARSE, f32::from(r) * COARSE))
    }
}

const _: () = assert!(MAX_TRAILERS < 32 && MAX_CARS < 256);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_travels_exactly() {
        let mut s = LandState {
            wheels: [12.5, -3.25],
            rider: 0.1,
            fallen: true,
            road: [0.5, 0.0],
            ..LandState::default()
        };
        s.arm.links[2] = -0.75;
        s.tows[1].spin.y = 0.3;
        s.rail.rail = 7;
        s.rail.at = 1234.5;
        s.rail.cars[20].gap = -200;
        s.rail.links[0] = Link {
            rail: 9,
            backward: true,
            join: 4.5,
            left: 80.25,
        };
        let check = |s: LandState| {
            let mut out = Vec::new();
            s.encode(&mut out);
            out.push(99);
            assert_eq!(LandState::decode(&out), Some((s, &[99u8][..])));
            for cut in 0..out.len() - 1 {
                assert_eq!(LandState::decode(&out[..cut]), None);
            }
        };
        check(s);
        check(LandState {
            fallen: false,
            wheels: [0.0; 2],
            ..s
        });
        check(LandState::default());
        assert!(LandState::decode(&[0xff; 400]).is_none());
    }

    #[test]
    fn others_see_the_same_pose() {
        let mut s = LandState::default();
        s.tows[0].turn = Vec3::new(0.5, 0.01, -0.02);
        s.arm.slew = -1.0;
        s.arm.links[1] = 0.3;
        let seen = Rigging::of(&s, 1, 2, (0.0, 0.3));
        assert_eq!((seen.arm.len(), seen.body), (3, None));
        let shown = seen.blend(&LandState::default(), 1.0);
        assert!((shown.tows[0].turn - s.tows[0].turn).length() < 1e-3);
        assert!((shown.arm.slew + 1.0).abs() < 1e-3);
        assert!(Rigging::of(&s, 0, 0, (0.0, 0.3)).is_rest());
        s.fallen = true;
        let (_, roll) = Rigging::of(&s, 0, 0, (0.0, 1.3))
            .attitude()
            .unwrap_or_default();
        assert!((roll - 1.3).abs() < 0.011);
    }
}
