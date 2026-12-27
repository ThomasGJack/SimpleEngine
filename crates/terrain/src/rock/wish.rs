//! D'une phrase à un pays de roche : la forme, la roche, les couches et la hauteur.

use glam::Vec2;

use super::land::Landscape;
use super::{Fault, Fold, Rock, Subsoil};
use crate::Side;
use crate::noise::Rng;

/// Ce qu'une phrase demande.
#[derive(Debug, Clone, PartialEq)]
pub struct RockWish {
    /// Forme.
    pub landscape: Landscape,
    /// Roche principale, si elle est nommée.
    pub rock: Option<Rock>,
    /// Couches demandées.
    pub layered: bool,
    /// Falaise à colonnes.
    pub columns: bool,
}

const ROCKS: &[(&str, Rock)] = &[
    ("granit", Rock::Granite),
    ("basalt", Rock::Basalt),
    ("volcani", Rock::Basalt),
    ("calcaire", Rock::Limestone),
    ("limestone", Rock::Limestone),
    ("karst", Rock::Limestone),
    ("craie", Rock::Chalk),
    ("chalk", Rock::Chalk),
    ("gres", Rock::Sandstone),
    ("sandstone", Rock::Sandstone),
    ("schiste", Rock::Shale),
    ("shale", Rock::Shale),
    ("ardoise", Rock::Shale),
];

/// Lit les mots d'une phrase (minuscules, sans accents). `None` : elle ne parle pas de roche.
#[must_use]
pub fn read(tokens: &[String]) -> Option<RockWish> {
    let any = |words: &[&str]| {
        tokens.iter().any(|t| {
            let t = t.strip_suffix('s').unwrap_or(t);
            words.contains(&t)
        })
    };
    let rock = (tokens.iter()).find_map(|t| {
        ROCKS
            .iter()
            .find(|(w, _)| t.starts_with(w))
            .map(|(_, r)| *r)
    });
    let columns = any(&["orgue", "colonne", "column", "prisme"]);
    let rock = rock.or(columns.then_some(Rock::Basalt));
    let layered = any(&[
        "strate", "couche", "strata", "layered", "layer", "banc", "gradin",
    ]);
    let cliff = any(&["falaise", "cliff", "escarpement", "paroi"]);
    let sea = any(&["mer", "ocean", "cote", "sea", "coast", "littoral", "plage"]);
    let mountain = any(&[
        "montagne", "mountain", "sommet", "peak", "pic", "massif", "alpe", "vallee", "valley",
    ]);
    let scree = any(&[
        "eboulis",
        "eboulement",
        "pierrier",
        "scree",
        "talu",
        "boulder",
    ]);
    let desert = any(&["desert", "monument", "western", "aride"]);
    let landscape = if any(&["dune", "erg"]) {
        Landscape::Dunes
    } else if any(&["canyon", "gorge"]) {
        Landscape::Canyon
    } else if any(&["mesa"]) || (any(&["butte"]) && (rock.is_some() || desert)) {
        Landscape::Mesas
    } else if any(&["dome"]) || (any(&["dalle", "slab"]) && rock == Some(Rock::Granite)) {
        Landscape::Domes
    } else if mountain && (rock.is_some() || layered || scree || cliff) {
        Landscape::Peaks
    } else if (cliff || columns || rock.is_some()) && sea {
        Landscape::Coast
    } else if rock.is_some() || cliff || layered || scree {
        Landscape::Scarp
    } else {
        return None;
    };
    Some(RockWish {
        landscape,
        rock,
        layered,
        columns,
    })
}

impl RockWish {
    /// Hauteur ordinaire (m) de ce relief sur une carte de côté `size`.
    #[must_use]
    pub fn relief(&self, size: f32) -> f32 {
        match self.landscape {
            Landscape::Peaks => (size * 0.4).min(1900.0),
            Landscape::Canyon => (size * 0.3).min(1200.0),
            Landscape::Mesas => (size * 0.09).clamp(60.0, 250.0),
            Landscape::Coast if self.columns => 35.0,
            Landscape::Scarp if self.columns => 45.0,
            Landscape::Coast => (size * 0.05).clamp(40.0, 110.0),
            Landscape::Scarp => (size * 0.05).clamp(40.0, 140.0),
            Landscape::Domes => (size * 0.13).clamp(60.0, 400.0),
            Landscape::Dunes => (size * 0.085).clamp(40.0, 280.0),
        }
    }

    /// Humidité du pays : 0 désert, 1 pluvieux.
    #[must_use]
    pub fn wet(&self) -> f32 {
        match self.landscape {
            Landscape::Dunes => 0.0,
            Landscape::Canyon => 0.12,
            Landscape::Mesas => 0.05,
            Landscape::Domes => 0.5,
            Landscape::Peaks => 0.7,
            Landscape::Scarp => 0.8,
            Landscape::Coast => 0.9,
        }
    }

    /// Sous-sol qui donne ce pays : la vraie pile de roches de ce genre d'endroit, à la hauteur du
    /// relief. `level` : altitude du bas.
    #[must_use]
    pub fn subsoil(&self, relief: f32, level: f32, seed: u32) -> Subsoil {
        use Rock::{Basalt, Chalk, Granite, Limestone, Sand, Sandstone, Shale};
        let mut rng = Rng::new(u64::from(seed) ^ 0x5b50);
        let mut any = |low: f32, high: f32| low + (high - low) * rng.next_f32();
        let k = relief / 100.0;
        // Deux bancs durs séparés par un tendre : ce qui fait une falaise à gradins.
        let steps = |hard: Rock| {
            vec![
                (hard, 22.0 * k),
                (Shale, 9.0 * k),
                (hard, 13.0 * k),
                (Shale, 5.0 * k),
                (hard, 30.0 * k),
                (Shale, 11.0 * k),
            ]
        };
        let beds = match (self.landscape, self.rock, self.layered) {
            (Landscape::Dunes, ..) => vec![(Sand, 1000.0)],
            // Pile du Grand Canyon, de bas en haut, à l'échelle.
            (Landscape::Canyon, None, _) => vec![
                (Granite, 24.0 * k),
                (Sandstone, 6.0 * k),
                (Shale, 11.0 * k),
                (Limestone, 17.0 * k),
                (Sandstone, 9.0 * k),
                (Shale, 6.0 * k),
                (Sandstone, 8.0 * k),
                (Shale, 5.0 * k),
                (Sandstone, 8.0 * k),
                (Limestone, 14.0 * k),
            ],
            (Landscape::Canyon, Some(rock), _) => steps(rock),
            // Une corniche dure protège l'argile du dessous.
            (Landscape::Mesas, rock, _) => vec![
                (Shale, 48.0 * k),
                (rock.unwrap_or(Sandstone), 90.0 * k),
                (Shale, 10.0 * k),
            ],
            (Landscape::Peaks, rock, true) => {
                let hard = rock.unwrap_or(Limestone);
                vec![
                    (hard, any(45.0, 70.0)),
                    (Shale, any(20.0, 35.0)),
                    (hard, any(25.0, 45.0)),
                    (Shale, any(12.0, 25.0)),
                    (hard, any(60.0, 95.0)),
                    (Shale, any(25.0, 45.0)),
                ]
            }
            (_, rock, true) => steps(rock.unwrap_or(Limestone)),
            // Un calcaire ou un grès n'est jamais d'un seul bloc : des lits de marne le coupent.
            (Landscape::Coast | Landscape::Scarp, Some(hard @ (Limestone | Sandstone)), _) => {
                let mut beds = Vec::new();
                for _ in 0..7 {
                    beds.push((hard, any(5.0, 26.0)));
                    beds.push((Shale, any(0.6, 2.4)));
                }
                beds
            }
            (Landscape::Coast | Landscape::Scarp, Some(Basalt), _) => vec![(Basalt, 400.0)],
            (Landscape::Coast, None, _) => vec![(Chalk, 400.0)],
            (Landscape::Scarp, None, _) => steps(Limestone),
            (_, rock, _) => vec![(rock.unwrap_or(Granite), 400.0)],
        };
        let mut out = Subsoil::layered(&beds);
        // Chaque banc a sa teinte.
        for bed in &mut out.beds {
            bed.shade = any(0.9, 1.1);
        }
        out.base = level;
        match self.landscape {
            Landscape::Peaks if self.layered => {
                out.dip = [any(-0.22, 0.22), any(-0.22, 0.22)];
                out.fold = Some(Fold {
                    height: any(30.0, 70.0),
                    length: any(900.0, 1500.0),
                    toward: [any(-1.0, 1.0), any(0.2, 1.0)],
                });
                out.faults = vec![Fault {
                    at: [any(-300.0, 300.0), any(-300.0, 300.0)],
                    toward: [any(-1.0, 1.0), any(-1.0, 1.0)],
                    throw: any(20.0, 45.0),
                }];
            }
            Landscape::Coast | Landscape::Scarp if self.layered => {
                out.dip = [any(-0.03, 0.03), any(-0.03, 0.03)];
            }
            _ => {}
        }
        out
    }

    /// Grottes d'un pays de calcaire : l'eau de pluie, un peu acide, le dissout.
    #[must_use]
    pub fn caves(&self) -> u32 {
        let limestone = self.rock == Some(Rock::Limestone);
        u32::from(limestone && !matches!(self.landscape, Landscape::Dunes)) * 2
    }

    /// Phrase qui dit ce qui a été compris.
    #[must_use]
    pub fn note(&self, subsoil: &Subsoil, relief: f32, open: Side) -> String {
        let mut names: Vec<&str> = subsoil.beds.iter().map(|b| b.rock.label()).collect();
        names.dedup();
        let mut seen = Vec::new();
        names.retain(|n| {
            !seen.contains(n) && {
                seen.push(n);
                true
            }
        });
        let side = Vec2::from(open.dir());
        format!(
            "pays de roche : {}, {} ({} couche(s)), relief de {relief:.0} m, ouvert vers ({:.0}, {:.0})",
            self.landscape.label(),
            names.join(" et "),
            subsoil.beds.len(),
            side.x,
            side.y
        )
    }
}
