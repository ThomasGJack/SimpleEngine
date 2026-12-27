//! Plan d'une mécanique : cylindres, ordre d'allumage, nombres de dents, roulements. Rien n'est
//! dessiné ici ; chaque valeur se déduit de la voiture réglée par le jeu.

use se_audio::motor::{EngineLayout, EngineSound, Exhaust};
use serde::{Deserialize, Serialize};

use crate::real::RealCarParams;
use crate::real::engine::gears;

/// Cylindres au plus d'un moteur visible.
pub const MOST_CYLINDERS: u32 = 16;
/// Cylindres au plus sur une seule rangée : au-delà, le moteur ne tient plus dans une voiture.
pub const MOST_IN_LINE: u32 = 12;
/// Bielle rapportée à la course, celle du moteur de référence (145,5 mm pour 86).
const ROD: f32 = 145.5 / 86.0;
/// Inclinaison la plus faible d'une rangée de V (degrés).
const LEAST_LEAN: f32 = 15.0;
/// Ouverture et fermeture des soupapes d'admission puis d'échappement, en degrés de vilebrequin
/// après l'allumage (moteur de référence, fiche 17).
pub const VALVES: [(f32, f32); 2] = [(350.0, 594.0), (128.0, 372.0)];
/// Levée des soupapes d'admission puis d'échappement, en part de l'alésage (9,5 et 9,0 mm pour 86).
pub const LIFTS: [f32; 2] = [9.5 / 86.0, 9.0 / 86.0];

/// Temps d'un cylindre à quatre temps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stroke {
    /// Le mélange brûle et pousse le piston.
    Power,
    /// Les gaz brûlés sortent.
    Exhaust,
    /// L'air frais entre.
    Intake,
    /// Le piston comprime le mélange.
    Compression,
}

impl Stroke {
    /// Temps à `degrees` de vilebrequin après l'allumage du cylindre.
    #[must_use]
    pub fn at(degrees: f64) -> Self {
        match degrees.rem_euclid(720.0) {
            d if d < 180.0 => Self::Power,
            d if d < 360.0 => Self::Exhaust,
            d if d < 540.0 => Self::Intake,
            _ => Self::Compression,
        }
    }

    /// Clé de traduction de son nom.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Power => "mechanics.stroke.power",
            Self::Exhaust => "mechanics.stroke.exhaust",
            Self::Intake => "mechanics.stroke.intake",
            Self::Compression => "mechanics.stroke.compression",
        }
    }
}

/// Un cylindre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cylinder {
    /// Rangée : 0, ou 1 pour la seconde d'un V ou d'un moteur à plat.
    pub bank: usize,
    /// Place le long du vilebrequin, depuis la distribution.
    pub slot: usize,
    /// Allumage, en degrés de vilebrequin (0 à 720).
    pub fire: f32,
}

/// Moteur à pistons.
#[derive(Debug, Clone, PartialEq)]
pub struct EnginePlan {
    /// Disposition.
    pub layout: EngineLayout,
    /// Cylindres, du premier au dernier.
    pub cylinders: Vec<Cylinder>,
    /// Inclinaison de chaque rangée depuis la verticale (rad).
    pub banks: Vec<f32>,
    /// Alésage (m).
    pub bore: f32,
    /// Course (m).
    pub stroke: f32,
    /// Bielle, d'axe en axe (m).
    pub rod: f32,
    /// Turbo visible.
    pub turbo: bool,
    /// Compresseur mécanique visible.
    pub blower: bool,
    /// Pièces de la ligne d'échappement.
    pub exhaust: Exhaust,
}

/// Ordre des allumages d'une rangée de `n` cylindres, par place : 1-3-4-2, 1-5-3-6-2-4…
fn order(n: usize) -> Vec<usize> {
    match n {
        3 => vec![0, 2, 1],
        4 => vec![0, 2, 3, 1],
        5 => vec![0, 1, 3, 4, 2],
        6 => vec![0, 4, 2, 5, 1, 3],
        8 => vec![0, 5, 2, 4, 7, 1, 6, 3],
        _ => (0..n).collect(),
    }
}

impl EnginePlan {
    /// Moteur qui fait ce bruit : mêmes cylindres, même ordre d'allumage. `None` : électrique.
    #[must_use]
    pub fn of_sound(sound: &EngineSound) -> Option<Self> {
        if sound.electric() {
            return None;
        }
        let most = if sound.layout == EngineLayout::EnLigne {
            MOST_IN_LINE
        } else {
            MOST_CYLINDERS
        };
        let sound = EngineSound {
            cylinders: sound.cylinders.clamp(1, most),
            ..sound.clone()
        }
        .safe();
        let fires = sound.fires();
        let each = sound.displacement * 1e-3 / fires.len() as f32;
        // Un diesel a une longue course, un moteur qui monte haut une courte.
        let long = if sound.diesel > 0.3 {
            1.1
        } else if sound.redline_rpm > 7500.0 {
            0.86
        } else {
            1.0
        };
        let bore = (each * 4.0 / std::f32::consts::PI / long).cbrt();
        let stroke = bore * long;
        let rows = sound.rows();
        let lean = match sound.layout {
            EngineLayout::APlat => 90.0_f32,
            // Plus fermé, les deux rangées se rentreraient dedans à l'image.
            _ => (sound.vee() * 0.5).clamp(LEAST_LEAN, 90.0),
        }
        .to_radians();
        let banks = if rows == 1 {
            vec![0.0]
        } else {
            vec![-lean, lean]
        };
        let mut cylinders = Vec::with_capacity(fires.len());
        for bank in 0..rows {
            let own: Vec<_> = (fires.iter())
                .filter(|f| rows == 1 || f.bank == bank)
                .collect();
            // Un ordre choisi par le jeu nomme ses cylindres : la première rangée, puis l'autre.
            let first = bank * fires.len().div_ceil(2);
            let mut row: Vec<Cylinder> = (order(own.len()).into_iter())
                .zip(own)
                .map(|(slot, f)| Cylinder {
                    bank,
                    slot: f.cylinder.map_or(slot, |c| c.saturating_sub(first)),
                    fire: f.angle,
                })
                .collect();
            row.sort_by_key(|c| c.slot);
            cylinders.extend(row);
        }
        Some(Self {
            layout: sound.layout,
            cylinders,
            banks,
            bore,
            stroke,
            rod: stroke * ROD,
            turbo: sound.turbo > 0.05,
            blower: sound.supercharger > 0.05,
            exhaust: sound.exhaust_parts(),
        })
    }

    /// Cylindrée (L).
    #[must_use]
    pub fn displacement(&self) -> f32 {
        let area = std::f32::consts::PI * self.bore * self.bore * 0.25;
        area * self.stroke * self.cylinders.len() as f32 * 1e3
    }

    /// Numéros des cylindres, à partir de 1, dans l'ordre où ils allument.
    #[must_use]
    pub fn firing_order(&self) -> Vec<usize> {
        let mut all: Vec<usize> = (0..self.cylinders.len()).collect();
        all.sort_by(|a, b| {
            let fire = |i: usize| self.cylinders[i].fire;
            fire(*a).total_cmp(&fire(*b))
        });
        all.into_iter().map(|i| i + 1).collect()
    }

    /// Cylindres le long du vilebrequin.
    #[must_use]
    pub fn slots(&self) -> usize {
        self.cylinders.iter().map(|c| c.slot + 1).max().unwrap_or(1)
    }

    /// Hauteur du piston au-dessus du vilebrequin (m), à `degrees` après l'allumage.
    #[must_use]
    pub fn piston_height(&self, degrees: f64) -> f32 {
        let a = degrees.to_radians();
        let r = f64::from(self.stroke) * 0.5;
        let l = f64::from(self.rod);
        (r * a.cos() + (l * l - (r * a.sin()).powi(2)).sqrt()) as f32
    }

    /// Levée d'une soupape (m), à `degrees` de vilebrequin après l'allumage de son cylindre.
    #[must_use]
    pub fn lift(&self, exhaust: bool, degrees: f64) -> f32 {
        let i = usize::from(exhaust);
        let (open, shut) = VALVES[i];
        let own = degrees.rem_euclid(720.0) as f32;
        if own <= open || own >= shut {
            return 0.0;
        }
        // Accélération nulle aux deux bouts : la soupape se pose sans claquer.
        let t = (own - open) / (shut - open);
        let bump = (t * std::f32::consts::PI).sin();
        LIFTS[i] * self.bore * bump * bump
    }
}

/// Dents d'un couple : celle du bas (intermédiaire ou primaire), puis le pignon fou.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Pair {
    /// Pignon qui mène.
    pub low: u32,
    /// Pignon mené.
    pub high: u32,
}

impl Pair {
    fn ratio(self) -> f32 {
        self.high as f32 / self.low as f32
    }
}

/// Boîte de vitesses et pont, en dents.
#[derive(Debug, Clone, PartialEq)]
pub struct GearPlan {
    /// Couple d'entrée d'une boîte à trois arbres ; `None` : boîte à deux arbres d'une traction.
    pub input: Option<Pair>,
    /// Rapports avant ; `None` : prise directe.
    pub gears: Vec<Option<Pair>>,
    /// Marche arrière, avec un pignon de renvoi entre les deux.
    pub reverse: Pair,
    /// Dents du renvoi.
    pub idler: u32,
    /// Pignon d'attaque et couronne.
    pub last: Pair,
    /// Somme des dents d'un couple : l'écart entre les arbres est le même partout.
    pub sum: u32,
    /// Rapport dont des dents manquent : −1, 1 à 8 ; 0 : aucun.
    pub chipped: i8,
}

/// Couple dont la somme vaut `sum` et le rapport approche `wanted`. Une dent de plus ou de moins,
/// rattrapée par la forme des dents comme sur une vraie boîte, seulement s'il le faut.
fn pair(wanted: f32, sum: u32) -> Pair {
    let of = |sum: u32| {
        let low = (sum as f32 / (1.0 + wanted)).round().max(8.0) as u32;
        let low = low.min(sum - 8);
        Pair {
            low,
            high: sum - low,
        }
    };
    let miss = |p: Pair| (p.ratio() / wanted - 1.0).abs();
    let own = of(sum);
    if miss(own) < 0.008 {
        return own;
    }
    [own, of(sum - 1), of(sum + 1)]
        .into_iter()
        .min_by(|a, b| miss(*a).total_cmp(&miss(*b)))
        .unwrap_or(own)
}

/// Rapport confondu avec la prise directe.
fn is_direct(ratio: f32) -> bool {
    (ratio - 1.0).abs() < 0.012
}

impl GearPlan {
    /// Boîte de la voiture `p`. Trois arbres et prise directe quand le moteur est en long, deux
    /// arbres quand il est en travers.
    #[must_use]
    pub fn of(p: &RealCarParams) -> Self {
        let ratios: Vec<f32> = gears(p).into_iter().take_while(|g| *g > 0.0).collect();
        let long = lengthwise(p);
        let build = |input: Option<Pair>, sum: u32| {
            let first = input.map_or(1.0, Pair::ratio);
            let made: Vec<Option<Pair>> = (ratios.iter())
                .map(|g| (!(long && is_direct(*g))).then(|| pair(g / first, sum)))
                .collect();
            let error = (made.iter().zip(&ratios))
                .map(|(p, g)| p.map_or(1.0, |p| first * p.ratio()) / g - 1.0)
                .fold(0.0, |worst: f32, e| worst.max(e.abs()));
            let thin = made.iter().flatten().any(|p| p.low < 11);
            (made, if thin { error + 1.0 } else { error })
        };
        let candidates: Vec<(Option<Pair>, u32)> = if long {
            // Le couple relevé sur la voiture de référence d'abord : 27 et 37 dents.
            std::iter::once((27, 64))
                .chain((58..=96).flat_map(|sum| (sum * 2 / 5..=sum / 2).map(move |low| (low, sum))))
                .map(|(low, sum)| {
                    let high = sum - low;
                    (Some(Pair { low, high }), sum)
                })
                .collect()
        } else {
            (56..=110).map(|sum| (None, sum)).collect()
        };
        // Écart, puis dents de l'entrée, somme des dents et paires.
        let mut best = (f32::INFINITY, None, 64, Vec::new());
        for (input, sum) in candidates {
            let (made, error) = build(input, sum);
            if error < best.0 {
                best = (error, input, sum, made);
            }
            if error < 0.004 {
                break;
            }
        }
        let (_, input, sum, gears) = best;
        let wanted = p.reverse_gear.max(0.5) / input.map_or(1.0, Pair::ratio);
        // Plus petits que les autres : ils laissent passer le renvoi.
        let reverse = (12..=20)
            .map(|low| Pair {
                low,
                high: ((low as f32 * wanted).round() as u32).max(8),
            })
            .filter(|p| p.low + p.high <= sum - 6)
            .min_by(|a, b| {
                let miss = |p: &Pair| (p.ratio() / wanted - 1.0).abs();
                miss(a).total_cmp(&miss(b))
            })
            .unwrap_or_else(|| pair(wanted, sum - 6));
        let last = (11..=19)
            .map(|low| Pair {
                low,
                high: ((low as f32 * p.final_drive).round() as u32).max(low),
            })
            .min_by(|a, b| {
                let miss = |x: &Pair| (x.ratio() / p.final_drive.max(0.5) - 1.0).abs();
                miss(a).total_cmp(&miss(b))
            })
            .unwrap_or(Pair { low: 13, high: 50 });
        Self {
            input,
            gears,
            reverse,
            idler: 17,
            last,
            sum,
            chipped: 0,
        }
    }

    /// Démultiplication du rapport `gear` telle que la font les dents : négative en marche
    /// arrière, `None` au point mort.
    #[must_use]
    pub fn ratio(&self, gear: i8) -> Option<f64> {
        let of = |p: Pair| f64::from(p.high) / f64::from(p.low);
        let first = self.input.map_or(1.0, of);
        match gear {
            0 => None,
            i8::MIN..=-1 => Some(-first * of(self.reverse)),
            n => {
                let gear = self.gears.get(usize::try_from(n).ok()? - 1)?;
                Some(gear.map_or(1.0, |p| first * of(p)))
            }
        }
    }

    /// Démultiplication du pont.
    #[must_use]
    pub fn last_ratio(&self) -> f64 {
        f64::from(self.last.high) / f64::from(self.last.low)
    }
}

/// Moteur en long, la boîte derrière ; sinon en travers entre les roues avant.
#[must_use]
pub fn lengthwise(p: &RealCarParams) -> bool {
    p.front_drive < 0.75
}

/// Roulement de roue : bille rapportée au diamètre du cercle des billes.
pub const BALL: f64 = 0.1766;
/// Billes d'un roulement.
pub const BALLS: usize = 11;
/// Dents des planétaires et des satellites du différentiel.
pub const SIDE_TEETH: u32 = 16;
/// Dents d'un satellite.
pub const SATELLITE_TEETH: u32 = 10;

/// Tours de la cage pour un tour du moyeu : 0,41.
#[must_use]
pub fn cage_ratio() -> f64 {
    (1.0 - BALL) * 0.5
}

/// Tours d'une bille sur elle-même pour un tour du moyeu : 2,75.
#[must_use]
pub fn ball_ratio() -> f64 {
    (1.0 - BALL * BALL) / (2.0 * BALL)
}

/// Bruit du moteur visible choisi par le jeu : `cylinders` et `layout` remplacent ceux de la
/// voiture, la cylindrée suit le couple. Un moteur complet, dont l'échappement est décrit, garde
/// la sienne.
#[must_use]
pub fn sized(sound: &EngineSound, p: &RealCarParams) -> EngineSound {
    // Un moteur atmosphérique donne une centaine de newtons-mètres par litre.
    let known = sound.exhaust.is_some() || sound.turbo > 0.05 || sound.supercharger > 0.05;
    let displacement = if known || sound.diesel > 0.3 {
        sound.displacement
    } else {
        (p.torque_nm / 102.0 * 10.0).round() / 10.0
    };
    EngineSound {
        displacement,
        ..sound.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reference_engine_fires_1342_every_half_turn() {
        let e = EnginePlan::of_sound(&EngineSound {
            displacement: 1.998,
            ..EngineSound::default()
        })
        .unwrap();
        assert!((e.bore - 0.086).abs() < 1e-4 && (e.stroke - 0.086).abs() < 1e-4);
        assert!((e.rod - 0.1455).abs() < 2e-4);
        assert_eq!(e.firing_order(), [1, 3, 4, 2]);
        let mut fires: Vec<f32> = e.cylinders.iter().map(|c| c.fire).collect();
        fires.sort_by(f32::total_cmp);
        assert_eq!(fires, [0.0, 180.0, 360.0, 540.0]);
    }

    #[test]
    fn every_engine_from_one_to_twelve_cylinders_stands() {
        for layout in [EngineLayout::EnLigne, EngineLayout::V, EngineLayout::APlat] {
            for cylinders in 1..=12 {
                let e = EnginePlan::of_sound(&EngineSound {
                    cylinders,
                    layout,
                    ..EngineSound::default()
                })
                .unwrap();
                assert_eq!(e.cylinders.len(), cylinders as usize);
                assert!((e.displacement() - 1.8).abs() < 1e-3);
                // Deux cylindres d'une même rangée n'ont jamais la même place.
                let mut places: Vec<_> = e.cylinders.iter().map(|c| (c.bank, c.slot)).collect();
                places.sort_unstable();
                places.dedup();
                assert_eq!(places.len(), e.cylinders.len(), "{layout:?} {cylinders}");
                let banks = e.slots() * e.banks.len();
                assert!(banks <= e.cylinders.len() + 2, "{layout:?} {cylinders}");
            }
        }
    }

    #[test]
    fn the_teeth_give_the_ratios_of_the_reference_box() {
        let p = RealCarParams::preset("propulsion").unwrap();
        let g = GearPlan::of(&p);
        assert_eq!(g.input, Some(Pair { low: 27, high: 37 }));
        let teeth: Vec<_> = g.gears.iter().map(|p| p.map(|p| (p.low, p.high))).collect();
        assert_eq!(
            teeth,
            [
                Some((18, 46)),
                Some((26, 38)),
                Some((32, 32)),
                None,
                Some((40, 24))
            ]
        );
        for (gear, wanted) in (1..).zip([3.50, 2.00, 1.37, 1.00, 0.82]) {
            let r = g.ratio(gear).unwrap();
            assert!((r / wanted - 1.0).abs() < 0.01, "{gear} : {r}");
        }
        assert_eq!((g.last.low, g.last.high), (13, 50));
        assert!(g.ratio(0).is_none() && g.ratio(-1).unwrap() < 0.0);
    }

    #[test]
    fn every_ready_made_car_has_teeth_within_one_percent() {
        for (name, _) in crate::PRESETS {
            let p = RealCarParams::preset(name).unwrap();
            let plan = GearPlan::of(&p);
            for (gear, wanted) in (1..).zip(gears(&p).into_iter().take_while(|g| *g > 0.0)) {
                let r = plan.ratio(gear).unwrap();
                assert!(
                    (r / f64::from(wanted) - 1.0).abs() < 0.01,
                    "{name} {gear} : {r}"
                );
            }
            let back = -plan.ratio(-1).unwrap() / f64::from(p.reverse_gear);
            assert!((back - 1.0).abs() < 0.04, "{name} : {back}");
            let last = plan.last_ratio() / f64::from(p.final_drive);
            assert!((last - 1.0).abs() < 0.01, "{name} : {last}");
        }
    }

    #[test]
    fn a_wheel_bearing_turns_as_measured() {
        assert!((cage_ratio() - 0.41).abs() < 0.005, "{}", cage_ratio());
        assert!((ball_ratio() - 2.75).abs() < 0.02, "{}", ball_ratio());
    }

    #[test]
    fn valves_never_touch_the_piston() {
        let e = EnginePlan::of_sound(&EngineSound::default()).unwrap();
        // Les deux soupapes sont entrouvertes au croisement, piston en haut.
        assert!(e.lift(true, 360.0) < 0.001 && e.lift(false, 360.0) < 0.001);
        assert!((e.lift(false, 472.0) - LIFTS[0] * e.bore).abs() < 1e-5);
        assert_eq!(e.lift(true, 0.0) + e.lift(false, 0.0), 0.0);
        assert_eq!(Stroke::at(10.0), Stroke::Power);
        assert_eq!(Stroke::at(-10.0), Stroke::Compression);
    }
}
