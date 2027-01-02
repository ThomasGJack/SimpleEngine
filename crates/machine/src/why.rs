//! Ce que fait une machine, en clair : efforts de chaque pièce, et pourquoi elle ralentit.

use std::f64::consts::TAU;

use se_ecs::{EntityId, PartKind};
use serde::Serialize;

use crate::machine::{Machine, RowKind, is_source, law};

/// Une pièce en marche.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartReport {
    /// Entité.
    pub id: EntityId,
    /// Nom affiché.
    pub name: String,
    /// Genre.
    pub kind: &'static str,
    /// Tours par minute, pour une pièce qui tourne.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rpm: Option<f64>,
    /// Vitesse (m/s) et place (m), pour une pièce qui coulisse.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sliding: Option<[f64; 2]>,
    /// Vitesse de cette pièce pour un tour de la première source : 0,2 = cinq fois moins vite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
    /// Couple (N·m) ou force (N) reçu de la pièce qui la mène, ou donné par une source.
    pub effort: f64,
    /// Effort qui la casse ou fait sauter ses dents.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub breaks_at: Option<f64>,
    /// Puissance qui la traverse (W).
    pub watts: f64,
    /// Pression (bar), température de l'huile (°C), débit de la soupape (l/min).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oil: Option<[f64; 3]>,
    /// Ce qu'il faut savoir d'elle : elle patine, elle est serrée, elle est vide…
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Une machine en marche.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MachineReport {
    /// Pièce qui porte son mouvement.
    pub lead: EntityId,
    /// Pièces.
    pub parts: Vec<PartReport>,
    /// Puissance reçue, utile et perdue, en moyenne sur une seconde (W).
    pub watts: [f64; 3],
    /// Vitesse d'il y a une minute au plus, et d'aujourd'hui (part de cette vitesse).
    pub pace: f64,
    /// `true` : immobile, elle ne coûte plus rien.
    pub asleep: bool,
    /// Pourquoi elle ralentit, s'arrête ou tourne à cette vitesse.
    pub why: String,
}

fn number(x: f64) -> String {
    if x.abs() >= 100.0 {
        format!("{x:.0}")
    } else if x.abs() >= 1.0 {
        format!("{x:.1}")
    } else {
        format!("{x:.2}")
    }
    .replace('.', ",")
}

impl Machine {
    /// Ce qu'il faut savoir de la pièce `i`, s'il y a quelque chose à dire.
    fn note(&self, i: usize) -> Option<String> {
        let spec = &self.pieces[i].spec;
        if spec.broken {
            return Some("cassée : la réparer ou la remplacer".into());
        }
        let feed = &self.units[i].feed;
        for (r, k) in self.train.rows.iter().zip(&self.kinds) {
            match k {
                RowKind::Belt { a, b } if (*a == i || *b == i) && r.yields() != 0 => {
                    return Some(format!(
                        "la courroie patine ({} m/s de glissement) : elle ne passe pas plus de {} N",
                        number(r.slip.abs()),
                        number(r.high)
                    ));
                }
                RowKind::Teeth { a, b, .. } if *a == i || *b == i => {
                    return Some(format!(
                        "les dents sautent ({} jusqu'ici, elles cassent à 10)",
                        number(self.units[*b].skipped)
                    ));
                }
                RowKind::Ratchet { at } if *at == i && r.on && r.force > 1e-9 => {
                    return Some("le cliquet retient la charge".into());
                }
                _ => {}
            }
        }
        match spec.part {
            PartKind::Motor { on: 0.0, .. } => Some("coupé".into()),
            PartKind::Motor { .. } if feed.power < 0.05 => Some("sans courant".into()),
            PartKind::Motor { .. } if feed.power < 0.9 => Some(format!(
                "tension basse : {} % de son couple",
                number(100.0 * feed.power * feed.power)
            )),
            PartKind::Engine { throttle: 0.0, .. } => Some("gaz coupés".into()),
            PartKind::Handle { turn: 0.0, .. } => Some("personne ne la tourne".into()),
            PartKind::WaterWheel { flow, .. }
                if flow.unwrap_or(0.0) <= 0.0 && feed.depth * feed.stream.abs() < 1e-6 =>
            {
                Some(
                    "pas d'eau : la poser dans un cours d'eau, ou lui donner un débit (flow)"
                        .into(),
                )
            }
            PartKind::Windmill { .. } if feed.stream.abs() < 0.5 => Some(format!(
                "pas assez de vent ({} m/s)",
                number(feed.stream.abs())
            )),
            PartKind::Spring { .. } if self.units[i].store <= 0.0 => {
                Some("détendu : le remonter".into())
            }
            PartKind::Spring { .. } => {
                Some(format!("{} tours restants", number(self.units[i].store)))
            }
            PartKind::Brake { on, .. } if on > 0.0 => {
                Some(format!("serré à {} %", number(100.0 * f64::from(on))))
            }
            PartKind::Valve { open: 0.0, .. } => Some("fermé".into()),
            PartKind::Pump { max_bar, .. } => self.oil(i).filter(|o| o[2] > 0.01).map(|o| {
                format!(
                    "la soupape est ouverte à {max_bar} bar : {} l/min repartent au réservoir",
                    number(o[2])
                )
            }),
            _ => self.at_stop(i),
        }
    }

    fn at_stop(&self, i: usize) -> Option<String> {
        self.train
            .rows
            .iter()
            .zip(&self.kinds)
            .find_map(|(r, k)| match k {
                RowKind::Stop { at, high }
                    if *at == i
                        && r.on
                        // Arrivée au bout, la pièce peut y être tenue un instant par son frottement
                        // seul, sans appuyer sur la butée.
                        && (r.force.abs() > 1e-9
                            || (*high && r.aim == 0.0 && self.speed(i).abs() < 1e-4)) =>
                {
                    Some(if *high {
                        "en butée, au bout de sa course".into()
                    } else {
                        "en butée, au début de sa course".into()
                    })
                }
                _ => None,
            })
    }

    /// Première source, ou première pièce : celle dont la vitesse sert de repère.
    fn pilot(&self) -> usize {
        (self.pieces.iter())
            .position(|p| is_source(&p.spec.part) && !p.spec.broken)
            .unwrap_or(0)
    }

    /// Le compte rendu de la machine.
    #[must_use]
    pub fn report(&self) -> MachineReport {
        let pilot = self.pilot();
        let head = self.units[pilot].nodes[0].map(|n| &self.train.nodes[n]);
        let parts = (0..self.pieces.len())
            .map(|i| {
                let p = &self.pieces[i];
                let node = self.units[i].nodes[0].map(|n| &self.train.nodes[n]);
                let speed = self.speed(i);
                let slides = self.turn(i).is_some_and(|t| t.slides);
                let effort = if matches!(p.spec.part, PartKind::Cylinder { .. }) {
                    self.thrust(i)
                } else {
                    self.effort(i)
                };
                PartReport {
                    id: p.id,
                    name: p.name.clone(),
                    kind: p.spec.part.label(),
                    rpm: (!slides).then_some(speed * 60.0 / TAU),
                    sliding: slides.then(|| [speed, self.place(i)]),
                    ratio: node
                        .zip(head)
                        .filter(|(n, h)| n.group == h.group && self.units[i].vary.is_none())
                        .map(|(n, h)| n.ratio / h.ratio),
                    effort,
                    breaks_at: Some(self.limit(i)).filter(|l| l.is_finite()),
                    watts: effort * speed,
                    oil: self.oil(i),
                    note: self.note(i),
                }
            })
            .collect();
        MachineReport {
            lead: self.lead(),
            parts,
            watts: self.watts,
            pace: self.pace(),
            asleep: self.asleep(),
            why: self.why(),
        }
    }

    /// Vitesse de la première source, en part de la plus haute de la dernière minute.
    fn pace(&self) -> f64 {
        let i = self.pilot();
        let best = (self.samples.iter())
            .map(|s| f64::from(s[i][1]).abs())
            .fold(0.0, f64::max);
        if best < 1e-6 {
            1.0
        } else {
            (self.speed(i).abs() / best).min(1.0)
        }
    }

    /// Pourquoi elle ralentit, en une phrase ou deux.
    #[must_use]
    pub fn why(&self) -> String {
        if let Some(g) = self.train.groups.iter().position(|g| g.jammed) {
            let first = (self.units.iter())
                .position(|u| u.nodes[0].is_some_and(|n| self.train.nodes[n].group == g))
                .unwrap_or(0);
            return format!(
                "Elle est bloquée : autour de {}, deux chemins d'engrenages demandent deux \
                 vitesses différentes. Voir les montages à corriger.",
                self.pieces[first].called()
            );
        }
        if let Some(p) = self.pieces.iter().find(|p| p.spec.broken) {
            return format!(
                "{} est cassé : ce qui suit n'est plus entraîné.",
                p.called()
            );
        }
        if !self.pieces.iter().any(|p| is_source(&p.spec.part)) {
            return "Rien ne la fait tourner : lui ajouter un moteur, une manivelle, une roue à eau, \
                    des ailes ou un ressort."
                .into();
        }
        let pilot = self.pilot();
        let pace = self.pace();
        let rpm = number(self.speed(pilot).abs() * 60.0 / TAU);
        let state = if self.speed(pilot).abs() < 1e-4 {
            format!("{} est à l'arrêt", self.pieces[pilot].called())
        } else if pace < 0.97 {
            format!(
                "{} tourne à {rpm} tr/min, {} % de moins qu'avant",
                self.pieces[pilot].called(),
                number(100.0 * (1.0 - pace))
            )
        } else {
            format!("{} tourne à {rpm} tr/min", self.pieces[pilot].called())
        };
        match self.culprit() {
            Some(text) => format!("{state} : {text}."),
            None if self.speed(pilot).abs() < 1e-4 => {
                format!("{state} : ses sources ne vainquent pas la charge et les frottements.")
            }
            None => format!(
                "{state}, sans rien qui la freine ; {} W reçus, {} W utiles, {} W perdus.",
                number(self.watts[0]),
                number(self.watts[1]),
                number(self.watts[2])
            ),
        }
    }

    /// La cause la plus forte : une source affaiblie, une charge plus lourde, un lien qui cède.
    fn culprit(&self) -> Option<String> {
        // Au bout de sa course, tout le reste (courroie qui patine, moteur calé) en découle.
        for (i, p) in self.pieces.iter().enumerate() {
            let ends = matches!(
                p.spec.part,
                PartKind::Drum { .. } | PartKind::Cylinder { .. } | PartKind::Rack { .. }
            );
            if ends && let Some(note) = self.at_stop(i) {
                return Some(format!("{} est {note}", p.called()));
            }
        }
        // Ce qui cède ou serre se voit tout de suite.
        for (i, p) in self.pieces.iter().enumerate() {
            let slips = matches!(
                p.spec.part,
                PartKind::Wheel { .. } | PartKind::Gear { .. } | PartKind::Flywheel { .. }
            );
            if slips && let Some(note) = self.note(i) {
                return Some(format!("sur {}, {note}", p.called()));
            }
            if matches!(p.spec.part, PartKind::Brake { on, .. } if on > 0.0) {
                return Some(format!("{} est {}", p.called(), self.note(i)?));
            }
        }
        // Le meilleur moment de la dernière minute, comparé aux mêmes pièces à la même vitesse.
        let pilot = self.pilot();
        let best = self
            .samples
            .iter()
            .max_by(|a, b| a[pilot][1].abs().total_cmp(&b[pilot][1].abs()))?;
        let pilot_speed = f64::from(best[pilot][1]).abs().max(1e-9);
        let mut worst = (0.0, None);
        let mut whole = 0.0_f64;
        for (i, p) in self.pieces.iter().enumerate() {
            let [old, speed] = best[i].map(f64::from);
            let Some(n) = self.units[i].nodes[0].map(|n| &self.train.nodes[n]) else {
                continue;
            };
            let (curve, dry) = law(&self.units[i], &p.spec.part, speed, 0.05);
            // Un tambour n'a ni courbe ni outil : sa charge est dans `pull` et dans le frottement.
            let dry = if matches!(p.spec.part, PartKind::Drum { .. }) {
                n.dry
            } else {
                dry + self.units[i].rub
            };
            let now = curve.at(speed) + n.pull - dry;
            // En puissance, vue de la source : ce qu'elle apporte en moins à l'ancienne vitesse.
            let arm = (speed / pilot_speed).abs().max(n.ratio.abs() * 1e-3);
            let less = (old - now) * arm;
            whole = whole.max(old.abs() * arm);
            if less > worst.0 {
                worst = (less, Some(i));
            }
        }
        if let (less, Some(i)) = worst
            && less > 0.02 * whole
            && self.pace() < 0.97
        {
            let p = &self.pieces[i];
            return Some(if is_source(&p.spec.part) {
                let note = self.note(i).map(|n| format!(" ({n})")).unwrap_or_default();
                format!("{} pousse moins fort{note}", p.called())
            } else {
                let [old, speed] = best[i].map(f64::from);
                let (curve, dry) = law(&self.units[i], &p.spec.part, speed, 0.05);
                let pull = self.units[i].nodes[0].map_or(0.0, |n| self.train.nodes[n].pull);
                format!(
                    "{} résiste davantage, {} {} au lieu de {}",
                    p.called(),
                    number((curve.at(speed) + pull - dry).abs()),
                    if p.spec.part.slides() { "N" } else { "N·m" },
                    number(old.abs())
                )
            });
        }
        // Rien n'a changé : ce qui la limite.
        let (i, p) = (self.pieces.iter().enumerate()).find(|(i, p)| {
            is_source(&p.spec.part)
                && self.note(*i).is_some()
                && !matches!(p.spec.part, PartKind::Spring { .. } if self.units[*i].store > 0.0)
        })?;
        Some(format!("{}, {}", p.called(), self.note(i)?))
    }
}
