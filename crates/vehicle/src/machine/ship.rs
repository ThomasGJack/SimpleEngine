//! Manœuvre d'un navire (phase 208) : carène, hélice et gouvernail selon la méthode MMG,
//! la norme des bassins d'essai (Yasukawa et Yoshimura, *J. Mar. Sci. Technol.* 20, 2015).
//!
//! Une carène longue qui dérape porte comme une aile, tourne sur l'eau qu'elle entraîne, et
//! ralentit celle qui arrive à son hélice. Les coefficients viennent de lois publiées qui ne
//! demandent que la forme de la coque :
//! - forces de carène : Kijima et autres (1990) ; résistance en dérive et effet du gouvernail
//!   sur la carène : Yoshimura et Masumoto (2012) ;
//! - eau entraînée : Clarke, Gedling et Hine (1983), Söding (1982) ;
//! - sillage et succion de l'hélice : Taylor, Hirano (1980).
//!
//! Une carène essayée en bassin remplace ces lois par ses mesures (voir [`Tank`]).

use glam::Vec3;

use super::water::planing;
use super::{Machine, WATER_DENSITY, Wing};

/// Longueur sur largeur où les lois de navire commencent à valoir, et où elles valent
/// entièrement : en dessous, un canot suit l'écoulement traversier seul.
const SLENDER: (f32, f32) = (3.5, 4.5);

/// Mesures d'une carène en bassin, sans dimension : force divisée par ½ρU²Ld, moment par ½ρU²L²d.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tank {
    /// Nom du navire.
    pub name: &'static str,
    /// Force longitudinale : v'², v'r', r'², v'⁴.
    along: [f32; 4],
    /// Force latérale : v', r', v'³, v'²r', v'r'², r'³.
    side: [f32; 6],
    /// Moment de lacet, mêmes termes.
    turn: [f32; 6],
    /// Eau entraînée en avant, de côté (½ρL²d) et en rotation (½ρL⁴d).
    added: [f32; 3],
    /// Succion, sillage à l'hélice, et sillage du gouvernail rapporté à celui-ci.
    wake: [f32; 3],
    /// Part de l'écart de route vue par le gouvernail, et son bras.
    flow: [f32; 2],
    /// Traînée du gouvernail récupérée, effort ajouté à la carène et son bras.
    rudder: [f32; 3],
}

/// Pétrolier KVLCC2, 320 m : maquette de 2,91 m essayée à Hiroshima, coefficients publiés
/// (thèse en accès libre, <https://ir.lib.hiroshima-u.ac.jp/46934>, et Yasukawa et Yoshimura,
/// 2015). γR : moyenne des deux bords, l'hélice du modèle tournant toujours à droite.
pub const KVLCC2: Tank = Tank {
    name: "KVLCC2",
    along: [-0.040, 0.002, 0.011, 0.771],
    side: [-0.315, 0.083, -1.607, 0.379, -0.391, 0.008],
    turn: [-0.137, -0.049, -0.030, -0.294, 0.055, -0.013],
    added: [0.022, 0.223, 0.011],
    wake: [0.20, 0.40, 1.09],
    flow: [0.5175, -0.71],
    rudder: [0.387, 0.312, -0.464],
};

impl Tank {
    /// Carène d'après son numéro : 2 pour le KVLCC2.
    #[must_use]
    pub fn numbered(number: f32) -> Option<Self> {
        (number.round() as i32 == 2).then_some(KVLCC2)
    }
}

/// Forces de carène.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Law {
    /// Lois publiées, d'après la forme.
    Shape {
        /// Allongement 2d/L.
        k: f32,
        /// Cb·B/L.
        full: f32,
        /// (1 − Cb)·d/B.
        fine: f32,
        /// d·Cb/B.
        deep: f32,
        /// Masse et eau entraînée de côté, sans dimension : `m' + m'x`.
        carried: f32,
    },
    /// Mesures en bassin.
    Measured(Tank),
}

/// Navire : ce que sa carène fait à son mouvement, à son hélice et à son gouvernail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ship {
    /// Milieu de la coque, par rapport au centre de gravité (m).
    pub middle: Vec3,
    /// Longueur, largeur, tirant d'eau (m).
    pub size: Vec3,
    /// Part de la boîte immergée que remplit la carène (Cb).
    pub block: f32,
    /// Part de ces lois, de 0 (canot) à 1 (navire).
    pub fit: f32,
    /// Masse d'eau entraînée en avant et de côté (kg), et en rotation (kg·m²).
    pub added: [f32; 3],
    law: Law,
    wake: f32,
    suction: f32,
    /// Sillage au gouvernail rapporté à celui de l'hélice.
    behind: f32,
    straight: f32,
    arm: f32,
    /// Voir [`Tank::rudder`].
    rudder: [f32; 3],
}

/// Eau qui passe le long de la carène.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Way {
    /// Vitesse vers l'avant, vers la droite (m/s), et rotation vers la droite (rad/s).
    ahead: f32,
    aside: f32,
    turn: f32,
    speed: f32,
    /// Part des lois de navire à cette vitesse.
    pub share: f32,
    /// Sillage à l'hélice : la dérive l'en écarte.
    wake: f32,
}

impl Ship {
    /// Navire porté par la plus longue coque de `m` ; `None` pour un canot, un sous-marin ou
    /// ce qui coule.
    pub(crate) fn of(m: &Machine, tank: Option<Tank>) -> Option<Self> {
        let hydro = m.hydro.as_ref()?;
        let (at, _, hull) = m.hulls().max_by(|a, b| {
            let long = |h: &super::Hull| h.form.high.z - h.form.low.z;
            long(a.2).total_cmp(&long(b.2))
        })?;
        if m.hulls().count() > 1 || hull.crush.is_some() {
            return None;
        }
        let whole = hull.form.high - hull.form.low;
        let (length, beam, draft) = (whole.z, whole.x, hydro.draft.max(1e-3));
        let slender = length / beam.max(1e-3);
        let fit = ((slender - SLENDER.0) / (SLENDER.1 - SLENDER.0)).clamp(0.0, 1.0);
        if fit <= 0.0 {
            return None;
        }
        let volume = hydro.wet.volume;
        let block = (volume / (length * beam * draft)).clamp(0.2, 1.0);
        let full = block * beam / length;
        let unit = 0.5 * WATER_DENSITY * length * length * draft;
        let round = std::f32::consts::PI * draft / length;
        let ratio = beam / length;
        // Clarke : de côté et en rotation ; Söding : en avant.
        let added = tank.map_or(
            [
                2.7 * volume.powf(5.0 / 3.0) / (length * length) * WATER_DENSITY / unit,
                round * (1.0 + 0.16 * block * beam / draft - 5.1 * ratio * ratio),
                round * (1.0 / 12.0 + 0.017 * block * beam / draft - 0.33 * ratio).max(0.0),
            ],
            |t| t.added,
        );
        let wake = (0.5 * block - 0.05).clamp(0.0, 0.5);
        Some(Self {
            middle: at + hull.form.turn * Vec3::ZERO,
            size: Vec3::new(length, beam, draft),
            block,
            fit,
            added: [
                added[0] * unit,
                added[1] * unit,
                added[2] * unit * length * length,
            ],
            law: tank.map_or(
                Law::Shape {
                    k: 2.0 * draft / length,
                    full,
                    fine: (1.0 - block) * draft / beam,
                    deep: draft * block / beam,
                    carried: m.mass / unit + added[0],
                },
                Law::Measured,
            ),
            wake: tank.map_or(wake, |t| t.wake[1]),
            suction: tank.map_or(0.6 * wake, |t| t.wake[0]),
            behind: tank.map_or(2.26 - 1.82 * (1.0 - wake), |t| t.wake[2]),
            straight: tank.map_or(2.06 * full + 0.14, |t| t.flow[0]),
            arm: tank.map_or(-0.9, |t| t.flow[1]),
            rudder: tank.map_or([0.39, 3.6 * full, -0.4], |t| t.rudder),
        })
    }

    /// Nom de la carène mesurée en bassin.
    #[must_use]
    pub fn tank(&self) -> Option<&'static str> {
        match self.law {
            Law::Measured(t) => Some(t.name),
            Law::Shape { .. } => None,
        }
    }

    /// Eau vue par la carène : `local` et `spin`, vitesse et rotation dans l'eau, repère du
    /// véhicule. `wet` : part encore à flot (0 à 1).
    pub(super) fn way(&self, local: Vec3, spin: Vec3, wet: f32) -> Way {
        let v = local + spin.cross(self.middle);
        let (ahead, aside, turn) = (-v.z, v.x, -spin.y);
        let speed = ahead.hypot(aside).max(1e-3);
        // En marche arrière ou en travers, l'écoulement décolle partout : traversier seul.
        let bow = (ahead / speed).clamp(0.0, 1.0);
        let along = (bow * 2.0).min(1.0);
        let share = self.fit * wet * along * (1.0 - planing(ahead, self.size.x));
        let drift = (-aside).atan2(ahead.max(1e-3)) + 0.5 * turn * self.size.x / speed;
        Way {
            ahead,
            aside,
            turn,
            speed,
            share,
            wake: match self.law {
                // Mesuré : 1 − w croît vers 1,35 fois sa valeur en route droite (moyenne des
                // deux bords, 1,6 et 1,1).
                Law::Measured(_) => {
                    1.0 - (1.0 - self.wake) * (1.0 + 0.35 * (1.0 - (-2.0 * drift.abs()).exp()))
                }
                Law::Shape { .. } => self.wake * (-4.0 * drift * drift).exp(),
            },
        }
    }

    /// Force au milieu de la carène et moment de lacet, repère du véhicule. La résistance en
    /// ligne droite n'y est pas : la coque la calcule déjà.
    pub(super) fn hull(&self, way: &Way) -> (Vec3, f32) {
        let [length, draft] = [self.size.x, self.size.z];
        let v = way.aside / way.speed;
        let r = way.turn * length / way.speed;
        let (x, y, n) = match self.law {
            Law::Shape {
                k,
                full,
                fine,
                deep,
                carried,
            } => {
                let half = std::f32::consts::FRAC_PI_2;
                let side = -(half * k + 1.4 * full) * v + (carried - 1.5 * full) * r
                    - (2.5 * fine + 0.5) * v * v.abs()
                    + (0.343 * deep - 0.07) * r * r.abs()
                    + (1.5 * deep - 0.65) * v * v * r
                    - 5.95 * fine * v * r * r;
                let turn = -k * v + (k * k - 0.54 * k) * r - (0.066 - 0.96 * fine) * v * v.abs()
                    + (0.5 * full - 0.09) * r * r.abs()
                    - (57.5 * full * full - 18.4 * full + 1.6) * v * v * r
                    + (0.5 * full - 0.05) * v * r * r;
                let along = (1.15 * full - 0.18) * v * v
                    + (1.91 * full - 0.08) * v * r
                    + (0.008 - 0.085 * full) * r * r
                    + (1.10 - 6.68 * full) * v.powi(4);
                (along, side, turn)
            }
            Law::Measured(t) => {
                let terms = [v, r, v * v * v, v * v * r, v * r * r, r * r * r];
                let sum = |c: &[f32; 6]| c.iter().zip(terms).map(|(c, t)| c * t).sum::<f32>();
                let [vv, vr, rr, v4] = t.along;
                (
                    vv * v * v + vr * v * r + rr * r * r + v4 * v.powi(4),
                    sum(&t.side),
                    sum(&t.turn),
                )
            }
        };
        let press = 0.5 * WATER_DENSITY * way.speed * way.speed * length * draft * way.share;
        (Vec3::new(y, 0.0, -x) * press, -n * length * press)
    }

    /// Vitesse de l'eau à l'hélice (m/s), et part de sa poussée que la succion laisse.
    pub(super) fn propeller(&self, way: &Way) -> (f32, f32) {
        (
            way.ahead * (1.0 - way.wake * way.share),
            1.0 - self.suction * way.share,
        )
    }

    /// Effort du gouvernail `w` braqué de `angle` (rad, positif vers sa normale), derrière une
    /// hélice de rayon `radius` qui pousse de `thrust` (N) : force au gouvernail, puis effort
    /// qu'elle fait naître sur la carène et son point d'application.
    pub(super) fn rudder(
        &self,
        way: &Way,
        w: &Wing,
        angle: f32,
        (thrust, radius): (f32, f32),
    ) -> (Vec3, (Vec3, Vec3)) {
        let height = w.length();
        let own = way.ahead * (1.0 - way.wake);
        let race = if radius > 0.0 {
            let disc = std::f32::consts::PI * radius * radius;
            let far = (own * own + 2.0 * thrust.max(0.0) / (WATER_DENSITY * disc)).sqrt();
            // Le jet n'a pas fini d'accélérer quand il atteint le gouvernail (Yoshimura).
            own + 0.55 / self.behind * (far - own)
        } else {
            own
        };
        let covered = (2.0 * radius / height).min(1.0);
        let ahead = self.behind * (covered * race * race + (1.0 - covered) * own * own).sqrt();
        let aside = self.straight * (way.aside + self.arm * self.size.x * way.turn);
        // Vitesse du gouvernail vers sa normale.
        let toward = aside * w.normal.x;
        let attack = angle - toward.atan2(ahead);
        let aspect = w.whole_aspect();
        let slope = 6.13 * aspect / (aspect + 2.25);
        let press = 0.5 * WATER_DENSITY * w.area * (ahead * ahead + toward * toward);
        let force = press * slope * attack.sin();
        let [spared, added, at] = self.rudder;
        let across = w.normal * (force * angle.cos());
        let back = w.along * (-force * angle.sin() * (1.0 - spared));
        (
            across + back,
            (self.middle - Vec3::Z * (at * self.size.x), across * added),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workshop::example;

    #[test]
    fn a_measured_hull_pushes_against_its_drift() {
        assert!(Tank::numbered(0.0).is_none());
        let tanker = example("petrolier").unwrap().assemble().unwrap();
        let ship = tanker.ship().unwrap();
        assert_eq!(ship.tank(), Some("KVLCC2"));
        let push = |aside: f32| {
            let way = ship.way(Vec3::new(aside, 0.0, -7.0), Vec3::ZERO, 1.0);
            ship.hull(&way).0.x
        };
        assert!(push(0.7) < 0.0 && push(0.0).abs() < 1.0);
        assert!((push(0.7) + push(-0.7)).abs() < 1e-3 * push(0.7).abs());
    }
}
