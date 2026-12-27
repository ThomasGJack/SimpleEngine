//! Avions et bateaux face aux essais réels (phase 208) : une seule table pour l'éditeur, l'IA et
//! le tableau de fidélité, et les trajectoires à superposer.

use serde::Serialize;

use super::light;
use super::replay::{self, Replay};
use super::sea_trials::Basin;
use super::yacht;
use super::{Built, Core, Element};
use crate::flight::foil::{Foil, FoilSetting};
use crate::flight::section::Section;
use crate::workshop::example;

/// Une grandeur face à sa référence.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    /// Essai : identifiant court, stable.
    pub id: String,
    /// Ce qui est mesuré.
    pub name: String,
    /// Unité.
    pub unit: &'static str,
    /// Valeur du moteur.
    pub measured: f32,
    /// Valeur de référence ; 0 pour un écart.
    pub expected: f32,
    /// Écart le plus grand permis, dans l'unité.
    pub allowed: f32,
    /// Dans la tolérance.
    pub ok: bool,
    /// D'où vient la référence.
    pub source: &'static str,
}

/// Deux courbes à superposer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Overlay {
    /// Essai.
    pub id: String,
    /// Titre.
    pub name: String,
    /// Axes et unités.
    pub axes: [&'static str; 2],
    /// Courbe du moteur.
    pub engine: Vec<[f32; 2]>,
    /// Points de la référence.
    pub reference: Vec<[f32; 2]>,
}

/// Étendue d'une courbe, pour la dessiner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    /// Plus petites valeurs.
    pub low: [f32; 2],
    /// Plus grandes valeurs.
    pub high: [f32; 2],
}

impl Bounds {
    /// Place d'un point, de 0 à 1 sur chaque axe.
    #[must_use]
    pub fn share(&self, p: &[f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| (p[i] - self.low[i]) / (self.high[i] - self.low[i]))
    }
}

impl Overlay {
    /// Étendue des deux courbes. Deux axes de même unité gardent la même échelle.
    #[must_use]
    pub fn bounds(&self) -> Bounds {
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in self.engine.iter().chain(&self.reference) {
            for i in 0..2 {
                low[i] = low[i].min(p[i]);
                high[i] = high[i].max(p[i]);
            }
        }
        let unit = |i: usize| self.axes[i].split_once('(').map(|a| a.1);
        let same = unit(0) == unit(1);
        let span: [f32; 2] = std::array::from_fn(|i| high[i] - low[i]);
        let widest = span[0].max(span[1]);
        for i in 0..2 {
            let wanted = if same { widest } else { span[i] }.max(1e-3);
            let middle = 0.5 * (low[i] + high[i]);
            low[i] = middle - 0.5 * wanted;
            high[i] = middle + 0.5 * wanted;
        }
        Bounds { low, high }
    }
}

/// Résultat d'une comparaison.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Comparison {
    /// Mesures.
    pub lines: Vec<Line>,
    /// Courbes.
    pub overlays: Vec<Overlay>,
}

const NASA: &str = "cas d'essai de la NASA, NASA/TM-2015-218675";
const LADSON: &str = "soufflerie NASA Langley, Ladson, NASA TM 4074 (1988)";
const ABBOTT: &str = "soufflerie NACA, Abbott et autres, NACA Report 824 (1945)";
const MANUAL: &str = "manuel de vol du Cessna 172S, 2 550 livres, niveau de la mer";
const ORC: &str = "certificat de jauge ORC du Finngulf 28 NOR 10861 (data.orc.org)";
const HIROSHIMA: &str = "bassin de Hiroshima, maquette du KVLCC2, moyenne des deux bords";
const IMO: &str = "limite de l'Organisation maritime internationale, résolution MSC.137(76)";

/// Échelle de la maquette de Hiroshima (2,91 m pour 320 m).
const TANK_SCALE: f32 = 110.0;

/// Giration du KVLCC2 mesurée en bassin, barre à 35° : avance et diamètre, en longueurs.
pub const KVLCC2_TURN: [f32; 2] = [3.025, 3.175];

/// Essais disponibles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// Vols de la NASA rejoués.
    Flights,
    /// Profils d'aile en soufflerie.
    Sections,
    /// Performances d'un quadriplace d'école.
    Light,
    /// Voilier de croisière face à son certificat de jauge.
    Yacht,
    /// Manœuvres du pétrolier KVLCC2.
    Tanker,
}

impl Subject {
    /// Tous.
    pub const ALL: [Self; 5] = [
        Self::Flights,
        Self::Sections,
        Self::Light,
        Self::Yacht,
        Self::Tanker,
    ];

    /// Nom dans les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Flights => "flights",
            Self::Sections => "sections",
            Self::Light => "light",
            Self::Yacht => "yacht",
            Self::Tanker => "tanker",
        }
    }

    /// Essai d'après son nom.
    ///
    /// # Errors
    /// Nom inconnu : le message liste les essais.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|s| s.name() == name)
            .ok_or_else(|| {
                format!(
                    "essai « {name} » inconnu ; essais : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Ce que ce véhicule permet de comparer. Vide : aucune donnée réelle ne lui ressemble.
    #[must_use]
    pub fn of(built: &Built) -> Vec<Self> {
        let Core::Machine(m) = &built.core else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if m.airframes().next().is_some() {
            out.push(Self::Flights);
        }
        if m.has_sails() {
            out.push(Self::Yacht);
            return out;
        }
        if m.elements
            .iter()
            .any(|(_, _, e)| matches!(e, Element::Wing(w) if w.section != Section::Thin))
        {
            out.push(Self::Light);
            out.push(Self::Sections);
        }
        out
    }

    /// Compare le moteur à ces essais.
    ///
    /// # Errors
    /// Fichier de référence illisible.
    pub fn compare(self, out: &mut Comparison) -> Result<(), String> {
        match self {
            Self::Flights => {
                for flight in replay::replay_all()? {
                    out.flight(&flight);
                }
            }
            Self::Sections => {
                for section in [Section::Naca0012, Section::Naca2412] {
                    out.section(section);
                }
            }
            Self::Light => out.light()?,
            Self::Yacht => out.yacht()?,
            Self::Tanker => {
                // La maquette du bassin, pas le navire : l'eau y frotte plus, l'hélice pousse
                // davantage et son jet donne plus de force au gouvernail.
                let tanker = example("petrolier")?
                    .scaled(TANK_SCALE.powi(-3))
                    .assemble()?;
                // 15,5 nœuds à cette échelle.
                let mut basin = Basin::new(&tanker, 0.76)?;
                basin.rate = 15.8f32.to_radians();
                let turn = basin.turning(35f32.to_radians());
                let [advance, diameter] = KVLCC2_TURN;
                out.line(
                    ("tanker/advance", "KVLCC2, avance à 35° de barre"),
                    "longueurs",
                    [turn.advance, advance, 0.1 * advance],
                    HIROSHIMA,
                );
                out.line(
                    (
                        "tanker/diameter",
                        "KVLCC2, diamètre de giration à 35° de barre",
                    ),
                    "longueurs",
                    [turn.diameter, diameter, 0.1 * diameter],
                    HIROSHIMA,
                );
                out.overlays.push(Overlay {
                    id: "tanker/turn".into(),
                    name: "Giration du KVLCC2, barre à 35°".into(),
                    axes: ["écart (longueurs)", "avance (longueurs)"],
                    engine: turn.path,
                    // Le bassin publie les deux cotes, pas la courbe.
                    reference: vec![[0.0, 0.0], [diameter * 0.5, advance], [diameter, 0.0]],
                });
            }
        }
        Ok(())
    }
}

impl Comparison {
    /// Tout est dans les tolérances.
    #[must_use]
    pub fn ok(&self) -> bool {
        !self.lines.is_empty() && self.lines.iter().all(|l| l.ok)
    }

    fn line(
        &mut self,
        (id, name): (&str, &str),
        unit: &'static str,
        [measured, expected, allowed]: [f32; 3],
        source: &'static str,
    ) {
        self.lines.push(Line {
            id: id.into(),
            name: name.into(),
            unit,
            measured,
            expected,
            allowed,
            ok: (measured - expected).abs() <= allowed,
            source,
        });
    }

    fn flight(&mut self, flight: &Replay) {
        let (id, name) = (&flight.reference.id, &flight.reference.name);
        self.line(
            (
                &format!("flights/{id}/position"),
                &format!("{name} : écart de position"),
            ),
            "% du trajet",
            [flight.position * 100.0, 0.0, 1.0],
            NASA,
        );
        let steered = flight.attitude > 0.0;
        if steered {
            self.line(
                (
                    &format!("flights/{id}/attitude"),
                    &format!("{name} : écart d'attitude"),
                ),
                "°",
                [flight.attitude, 0.0, 1.0],
                NASA,
            );
        }
        // Vue de dessus pour un avion, de côté pour une boule qui retombe.
        let seen = |p: &replay::Waypoint| {
            if steered {
                [p[1], p[2]]
            } else {
                [p[1].hypot(p[2]), p[3]]
            }
        };
        self.overlays.push(Overlay {
            id: format!("flights/{id}"),
            name: name.clone(),
            axes: if steered {
                ["est (m)", "nord (m)"]
            } else {
                ["distance (m)", "altitude (m)"]
            },
            engine: flight.path.iter().map(seen).collect(),
            reference: flight.reference.path.iter().map(seen).collect(),
        });
    }

    /// Au-delà de 12 nœuds, un équipage réduit la toile et la mer se forme : la courbe le montre,
    /// aucune ligne ne le juge.
    fn yacht(&mut self) -> Result<(), String> {
        const JUDGED: usize = 2;
        let real = &yacht::FINNGULF_28;
        let sailed = yacht::sail(&yacht::finngulf()?.assemble()?);
        for (w, wind) in real.winds.iter().enumerate() {
            let speed = |i: usize| sailed[i][w].0 / yacht::KNOT;
            if w < JUDGED {
                for (i, angle) in real.angles.iter().enumerate() {
                    let expected = real.speeds[i][w];
                    self.line(
                        (
                            &format!("yacht/{wind}/{angle}"),
                            &format!("Finngulf 28, vent de {wind} nœuds à {angle}°"),
                        ),
                        "nœuds",
                        [speed(i), expected, 0.1 * expected],
                        ORC,
                    );
                }
            }
            let curve = |speed: &dyn Fn(usize) -> f32| -> Vec<[f32; 2]> {
                (real.angles.iter().enumerate())
                    .map(|(i, angle)| [*angle, speed(i)])
                    .collect()
            };
            self.overlays.push(Overlay {
                id: format!("yacht/{wind}"),
                name: format!("Finngulf 28 sous {wind} nœuds de vent"),
                axes: ["angle au vent (°)", "vitesse (nœuds)"],
                engine: curve(&speed),
                reference: curve(&|i| real.speeds[i][w]),
            });
        }
        Ok(())
    }

    fn light(&mut self) -> Result<(), String> {
        let trainer = example("avion-ecole")?.assemble()?;
        let found = light::fly(&trainer)?;
        for (id, name, unit, measured, expected, part) in [
            (
                "stall",
                "décrochage, volets rentrés",
                "m/s",
                found.stall,
                27.3,
                0.05,
            ),
            (
                "top",
                "vitesse maximale en palier",
                "m/s",
                found.top,
                64.8,
                0.05,
            ),
            ("climb", "montée", "m/s", found.climb, 3.71, 0.15),
            (
                "roll",
                "roulement au décollage",
                "m",
                found.roll,
                293.0,
                0.15,
            ),
        ] {
            self.line(
                (&format!("light/{id}"), &format!("Avion d'école : {name}")),
                unit,
                [measured, expected, part * expected],
                MANUAL,
            );
        }
        // Finesse de la polaire publiée : ½ √(1 ÷ (Cx₀ k)), Cx₀ = 0,031 et k = 0,054.
        self.line(
            ("light/glide", "Avion d'école : finesse, hélice arrêtée"),
            "",
            [found.glide, 12.2, 1.83],
            "polaire du Cessna 172 du modèle de vol de l'université de l'Illinois",
        );
        let (first, climb) = (found.path[0][1], 3.71);
        self.overlays.push(Overlay {
            id: "light/climb".into(),
            name: "Avion d'école, montée à plein gaz".into(),
            axes: ["temps (s)", "altitude (m)"],
            reference: (0..=10)
                .map(|i| i as f32 * 5.0)
                .map(|t| [t, first + climb * t])
                .collect(),
            engine: found.path,
        });
        Ok(())
    }

    fn section(&mut self, section: Section) {
        let (Some(foil), (points, stall)) = (Foil::of(section), section.tunnel()) else {
            return;
        };
        let endless = FoilSetting {
            aspect: 1e6,
            ..FoilSetting::default()
        };
        let (id, source) = match section {
            Section::Naca2412 => ("naca2412", ABBOTT),
            _ => ("naca0012", LADSON),
        };
        let name = section.name();
        let at = |degrees: f32| foil.coefficients(degrees.to_radians(), &endless);
        let worst = |of: &dyn Fn(&[f32; 3]) -> f32| {
            100.0 * points.iter().map(|p| of(p).abs()).fold(0.0, f32::max)
        };
        self.line(
            (
                &format!("sections/{id}/lift"),
                &format!("{name} : plus grand écart de portance avant le décrochage"),
            ),
            "%",
            [worst(&|p| at(p[0]).lift / p[1] - 1.0), 0.0, 5.0],
            source,
        );
        self.line(
            (
                &format!("sections/{id}/drag"),
                &format!("{name} : plus grand écart de traînée avant le décrochage"),
            ),
            "%",
            [worst(&|p| at(p[0]).drag / p[2] - 1.0), 0.0, 15.0],
            source,
        );
        self.line(
            (
                &format!("sections/{id}/stall"),
                &format!("{name} : angle de décrochage"),
            ),
            "°",
            [foil.stall_angle(&endless).to_degrees(), stall, 1.0],
            source,
        );
        self.overlays.push(Overlay {
            id: format!("sections/{id}"),
            name: format!("{name}, portance selon l'angle"),
            axes: ["angle (°)", "coefficient de portance"],
            engine: (-8..=44)
                .map(|i| i as f32 * 0.5)
                .map(|a| [a, at(a).lift])
                .collect(),
            reference: points.iter().map(|p| [p[0], p[1]]).collect(),
        });
    }

    /// Essais à la mer de n'importe quel navire, face aux limites que tout navire doit tenir.
    ///
    /// # Errors
    /// Ce n'est pas un navire, voir [`Basin::new`].
    pub fn sea_trials(&mut self, built: &Built, knots: f32) -> Result<(), String> {
        let basin = Basin::new(built, knots * 0.514_444)?;
        let turn = basin.turning(35f32.to_radians());
        let zigzag = basin.zigzag(10f32.to_radians());
        // Une limite haute : la référence est le milieu de ce qu'elle permet.
        let mut under = |id: &str, name: &str, unit, measured: f32, most: f32| {
            self.line((id, name), unit, [measured, 0.5 * most, 0.5 * most], IMO);
        };
        under(
            "ship/advance",
            "avance à 35° de barre (4,5 au plus)",
            "longueurs",
            turn.advance,
            4.5,
        );
        under(
            "ship/diameter",
            "diamètre de giration (5 au plus)",
            "longueurs",
            turn.diameter,
            5.0,
        );
        under(
            "ship/overshoot",
            "premier dépassement du zigzag 10°/10°",
            "°",
            zigzag.overshoots.first().copied().unwrap_or(f32::NAN),
            // La règle laisse plus de temps à un navire long et lent.
            (5.0 + 0.5 * basin.length() / basin.speed).clamp(10.0, 20.0),
        );
        under(
            "ship/stop",
            "arrêt d'urgence (15 au plus)",
            "longueurs",
            basin.stopping(),
            15.0,
        );
        self.overlays.push(Overlay {
            id: "ship/turn".into(),
            name: "Giration, barre à 35°".into(),
            axes: ["écart (longueurs)", "avance (longueurs)"],
            engine: turn.path,
            reference: Vec::new(),
        });
        self.overlays.push(Overlay {
            id: "ship/zigzag".into(),
            name: "Zigzag 10°/10°".into(),
            axes: ["temps (s)", "cap (°)"],
            engine: zigzag.heading,
            reference: Vec::new(),
        });
        Ok(())
    }
}
