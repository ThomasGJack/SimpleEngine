//! Une rivière qui se déplace : ses virages s'écartent, descendent la vallée et se recoupent.
//!
//! Le courant qui sort d'un virage reste plaqué contre la berge extérieure un peu plus loin que
//! lui. Ikeda, Parker et Sawai (1981) ont calculé de combien : la vitesse en trop près de la
//! berge vaut `b U [(1 + a) C̃ − C]`, où `C` est la courbure ici et `C̃` la courbure d'amont,
//! oubliée sur une longueur `H / 2 Cf`. La berge recule en proportion. La taille des méandres
//! n'est donc écrite nulle part : elle sort de la profondeur et du frottement du lit.

use glam::Vec2;

use super::regime;
use crate::exact;
use crate::noise::Rng;

/// Pente en travers du lit dans un virage, rapportée à `profondeur / rayon` : Johannesson et
/// Parker (université du Minnesota) donnent 4,82 pour une rivière typique, de 2,5 à 6 selon les
/// relevés d'Odgaard (1981).
pub const SCOUR: f32 = 4.82;
/// Rayon sur largeur où un virage recule le plus vite : Hickin et Nanson (1975, 1984).
const LIVELIEST: f32 = 2.5;
/// Deux bras plus proches que ce nombre de largeurs, d'axe en axe, se rejoignent.
pub const NECK: f32 = 1.3;
/// Écart entre deux points, en largeurs.
pub const STEP: f32 = 0.5;
/// Déplacement au plus en un pas de calcul, en largeurs.
const STRIDE: f32 = 0.05;
/// Recul moyen des berges d'une rivière mûre pour une vitesse de référence de 1.
const MEAN_PULL: f32 = 0.33;

/// Ce qui retient ou laisse filer la rivière au point numéro `k`, placé en `p` : 0 la roche, 1
/// une plaine de terre.
pub type Hold<'a> = &'a dyn Fn(usize, Vec2) -> f32;

/// Bras abandonné quand un méandre se recoupe.
#[derive(Debug, Clone, PartialEq)]
pub struct Oxbow {
    /// Axe de l'ancien lit.
    pub line: Vec<Vec2>,
    /// Âge depuis la coupure (années).
    pub age: f32,
}

/// Axe d'une rivière, de l'amont vers l'aval.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// Points tous les [`STEP`] largeurs environ.
    pub line: Vec<Vec2>,
    /// Débit à pleins bords (m³/s) en chaque point : il grossit vers l'aval.
    pub flows: Vec<f32>,
    /// Niveau de l'eau à pleins bords (m) en chaque point, zéro tant que rien ne l'a posé.
    pub levels: Vec<f32>,
    /// Débit à pleins bords (m³/s) en bas.
    pub flow: f32,
    /// Bassin (km²).
    pub area: f32,
    /// Bras abandonnés.
    pub oxbows: Vec<Oxbow>,
}

impl Channel {
    /// Rivière de débit `flow` (m³/s, à pleins bords) le long de `line`.
    #[must_use]
    pub fn new(line: &[Vec2], flow: f32, area: f32) -> Self {
        Self::growing(line, vec![flow; line.len()], area)
    }

    /// Rivière dont le débit change le long de `line` : une valeur par point.
    #[must_use]
    pub fn growing(line: &[Vec2], mut flows: Vec<f32>, area: f32) -> Self {
        let flow = flows.last().copied().unwrap_or(1.0).max(1e-3);
        flows.resize(line.len(), flow);
        let mut channel = Self {
            line: line.to_vec(),
            levels: vec![0.0; flows.len()],
            flows,
            flow,
            area,
            oxbows: Vec::new(),
        };
        channel.space_out();
        channel
    }

    /// Largeur (m).
    #[must_use]
    pub fn width(&self) -> f32 {
        regime::width(self.flow)
    }

    /// Longueur le long du lit (m).
    #[must_use]
    pub fn length(&self) -> f32 {
        self.line.windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    /// Longueur du lit rapportée à la ligne droite.
    #[must_use]
    pub fn sinuosity(&self) -> f32 {
        match (self.line.first(), self.line.last()) {
            (Some(a), Some(b)) => self.length() / a.distance(*b).max(1e-3),
            _ => 1.0,
        }
    }

    /// Petites irrégularités de départ : sans elles, une ligne parfaitement droite le reste.
    pub fn ruffle(&mut self, amount: f32, seed: u64) {
        let mut rng = Rng::new(seed);
        let reach = self.width() * amount;
        let last = self.line.len().saturating_sub(1);
        let normals: Vec<Vec2> = (0..self.line.len()).map(|k| self.left(k)).collect();
        for (k, p) in self.line.iter_mut().enumerate() {
            if k > 0 && k < last {
                *p += normals[k] * (rng.next_f32() * 2.0 - 1.0) * reach;
            }
        }
    }

    /// Direction de la gauche au point `k`, en regardant l'aval.
    #[must_use]
    pub fn left(&self, k: usize) -> Vec2 {
        let a = self.line[k.saturating_sub(1)];
        let b = self.line[(k + 1).min(self.line.len() - 1)];
        (b - a).normalize_or(Vec2::X).perp()
    }

    /// Courbure en chaque point (1/m), positive si la rivière tourne vers sa gauche.
    #[must_use]
    pub fn curvature(&self) -> Vec<f32> {
        let n = self.line.len();
        let mut out = vec![0.0; n];
        for k in 1..n.saturating_sub(1) {
            let (a, b) = (
                self.line[k] - self.line[k - 1],
                self.line[k + 1] - self.line[k],
            );
            let span = 0.5 * (a.length() + b.length());
            out[k] = exact::atan2(a.perp_dot(b), a.dot(b)) / span.max(1e-3);
        }
        out
    }

    /// Ce que le courant pousse sur la berge, par point : positif quand elle recule vers
    /// l'extérieur d'un virage à gauche. Sans unité, de l'ordre de `largeur / rayon`.
    #[must_use]
    pub fn pull(&self) -> Vec<f32> {
        let width = self.width();
        let depth = regime::depth(self.flow);
        let speed = regime::speed(self.flow);
        let froude = speed * speed / (regime::GRAVITY * depth);
        let memory = 2.0 * regime::friction(depth) / depth;
        let gain = 1.0 + 0.5 * (froude + SCOUR);
        let mut before = 0.0;
        let mut out = Vec::with_capacity(self.line.len());
        for (k, bend) in self.curvature().into_iter().enumerate() {
            let here = tight(bend * width);
            let step = if k > 0 {
                self.line[k].distance(self.line[k - 1])
            } else {
                0.0
            };
            let kept = exact::exp(-memory * step);
            before = before * kept + here * (1.0 - kept);
            out.push(gain * before - here);
        }
        out
    }

    /// Avance de `years` années. `hold` ralentit la rivière selon le sol ; ses deux bouts ne
    /// bougent pas. `moved` reçoit la rivière après chaque pas, avec la durée de ce pas.
    pub fn advance(&mut self, years: f32, hold: Hold<'_>, mut moved: impl FnMut(&Self, f32)) {
        let width = self.width();
        // Vitesse de référence : le recul moyen est alors celui qu'a mesuré Hooke.
        let pace = regime::wandering(self.area) / MEAN_PULL;
        let mut left = years;
        let mut count = 0u32;
        while left > 0.0 && self.line.len() > 3 {
            let dt = (STRIDE * width / pace).min(left);
            left -= dt;
            let pull = self.pull();
            let last = self.line.len() - 1;
            let shifts: Vec<Vec2> = (0..=last)
                .map(|k| {
                    if k == 0 || k == last {
                        return Vec2::ZERO;
                    }
                    // Près d'un bout fixe, le mouvement s'éteint sur deux largeurs.
                    let near = (k.min(last - k) as f32 * STEP / 2.0).min(1.0);
                    -self.left(k) * pull[k] * pace * dt * near * hold(k, self.line[k])
                })
                .collect();
            for (p, s) in self.line.iter_mut().zip(shifts) {
                *p += s;
            }
            for bow in &mut self.oxbows {
                bow.age += dt;
            }
            self.space_out();
            count += 1;
            if count.is_multiple_of(4) || left <= 0.0 {
                self.cut_necks();
            }
            moved(self, dt);
        }
    }

    /// Remet les points à écart régulier.
    pub fn space_out(&mut self) {
        let step = self.width() * STEP;
        let length = self.length();
        if self.line.len() < 2 || !length.is_finite() {
            return;
        }
        let count = ((length / step).round() as usize).max(2);
        let step = length / count as f32;
        let blend = |values: &[f32], k: usize, t: f32| {
            let (a, b) = (values[k], values[(k + 1).min(values.len() - 1)]);
            a + (b - a) * t
        };
        let mut out = vec![self.line[0]];
        let mut flows = vec![self.flows[0]];
        let mut levels = vec![self.levels[0]];
        let mut wanted = step;
        let mut done = 0.0;
        for (k, w) in self.line.windows(2).enumerate() {
            let span = w[0].distance(w[1]);
            while wanted <= done + span && out.len() < count {
                let t = (wanted - done) / span.max(1e-6);
                out.push(w[0].lerp(w[1], t));
                flows.push(blend(&self.flows, k, t));
                levels.push(blend(&self.levels, k, t));
                wanted += step;
            }
            done += span;
        }
        let last = self.line.len() - 1;
        out.push(self.line[last]);
        flows.push(self.flows[last]);
        levels.push(self.levels[last]);
        self.line = out;
        self.flows = flows;
        self.levels = levels;
    }

    /// Recoupe les boucles dont les deux bras se touchent.
    fn cut_necks(&mut self) {
        let width = self.width();
        let near = width * NECK;
        // Deux points voisins le long du lit sont proches sans être une boucle.
        let apart = (4.0 / STEP) as usize;
        let mut k = 0;
        while k + apart < self.line.len() {
            let here = self.line[k];
            // Le plus loin d'abord : une boucle dans une boucle part d'un seul coup.
            let mut j = self.line.len() - 1;
            let mut found = None;
            while j >= k + apart {
                let gap = self.line[j].distance(here);
                if gap < near {
                    found = Some(j);
                    break;
                }
                // Aucun point plus près que ce que la distance permet.
                j -= (((gap - near) / (width * STEP * 1.5)) as usize)
                    .max(1)
                    .min(j);
            }
            if let Some(j) = found {
                let line = self.line[k..=j].to_vec();
                self.oxbows.push(Oxbow { line, age: 0.0 });
                self.line.drain(k + 1..j);
                self.flows.drain(k + 1..j);
                self.levels.drain(k + 1..j);
            }
            k += 1;
        }
    }
}

/// Un virage serré décolle le courant de la berge : son effet baisse au lieu de monter.
fn tight(bend: f32) -> f32 {
    let limit = 1.0 / LIVELIEST;
    let size = bend.abs();
    if size <= limit {
        return bend;
    }
    // Hickin et Nanson : maximum à R/W = 2,5, puis chute en proportion du rayon.
    bend.signum() * limit * limit / size
}

/// Un méandre mesuré comme sur une carte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bend {
    /// Longueur d'un méandre complet, en ligne droite (m).
    pub wavelength: f32,
    /// Rayon au cœur du virage (m).
    pub radius: f32,
}

/// Relève les méandres de `line` : d'un point d'inflexion au surlendemain pour la longueur ; pour
/// le rayon, la partie de chaque virage qui tourne au moins à moitié autant que son sommet, là où
/// l'on pose le compas sur une carte.
#[must_use]
pub fn survey(channel: &Channel) -> Vec<Bend> {
    let raw = channel.curvature();
    let width = channel.width();
    // Moyenne sur deux largeurs : ce qu'un œil retient d'une carte.
    let reach = (1.0 / STEP) as usize;
    let smooth: Vec<f32> = (0..raw.len())
        .map(|k| {
            let span = k.saturating_sub(reach)..(k + reach + 1).min(raw.len());
            raw[span.clone()].iter().sum::<f32>() / span.len() as f32
        })
        .collect();
    let mut turns = vec![];
    let mut start = 1;
    for k in 2..smooth.len() {
        if (smooth[k] > 0.0) != (smooth[k - 1] > 0.0) {
            turns.push((start, k));
            start = k;
        }
    }
    // Une ondulation trop faible n'est pas un virage : elle prolonge ses voisins.
    let sharp = |&(a, b): &(usize, usize)| {
        smooth[a..b].iter().fold(0.0f32, |m, c| m.max(c.abs())) * width > 0.1
            && (b - a) as f32 * STEP > 1.5
    };
    let turns: Vec<_> = turns.into_iter().filter(|t| sharp(t)).collect();
    turns
        .windows(2)
        .filter(|w| w[0].1 == w[1].0)
        .map(|w| {
            let (a, b) = w[0];
            let top = raw[a..b].iter().fold(0.0f32, |m, c| m.max(c.abs()));
            let heart = raw[a..b].iter().filter(|c| c.abs() >= top * 0.5);
            let (sum, count) = heart.fold((0.0, 0.0), |(s, n), c| (s + c.abs(), n + 1.0));
            let mean: f32 = sum / count;
            Bend {
                wavelength: channel.line[a].distance(channel.line[w[1].1]),
                radius: 1.0 / mean.max(1e-6),
            }
        })
        .collect()
}

/// Valeur du milieu d'une liste, `None` si elle est vide.
#[must_use]
pub fn median(mut values: Vec<f32>) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied()
}

/// Ce que donnent des rivières libres dans une plaine, à comparer aux mesures publiées.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeanderLaws {
    /// Longueur d'un méandre sur largeur du lit.
    pub length_on_width: f32,
    /// Longueur d'un méandre sur rayon du virage.
    pub length_on_radius: f32,
    /// Rayon sur largeur, valeur du milieu.
    pub radius_on_width: f32,
    /// Part des rivières dont le rayon sur largeur est entre 1,5 et 4,3.
    pub usual: f32,
    /// Recul moyen des berges, rapporté à la loi de Hooke.
    pub pace: f32,
}

/// Fait vieillir `rivers` rivières de toutes tailles (de 1 à 3 000 m³/s) dans une plaine, comme
/// l'échantillon de Leopold et Wolman, et les mesure.
#[must_use]
pub fn plain_trial(rivers: u32, seed: u64) -> MeanderLaws {
    let numbers: Vec<u32> = (0..rivers).collect();
    let seen = se_core::par_map(&numbers, 1, |_, k| {
        let flow = exact::pow(3000.0, (*k as f32 + 0.5) / rivers as f32);
        let area = flow / regime::RUNOFF;
        let width = regime::width(flow);
        let mut channel = Channel::new(&[Vec2::ZERO, Vec2::X * width * 160.0], flow, area);
        channel.ruffle(0.2, seed ^ (u64::from(*k) + 1).wrapping_mul(0x9e37_79b9));
        // Le temps de traverser soixante largeurs à la vitesse moyenne : bien assez pour mûrir.
        let years = 60.0 * width / regime::wandering(area);
        channel.advance(years, &|_, _| 1.0, |_, _| {});
        let before = channel.pull();
        let mean = before.iter().map(|p| p.abs()).sum::<f32>() / before.len() as f32;
        let bends = survey(&channel);
        let length = median(bends.iter().map(|b| b.wavelength).collect()).unwrap_or(0.0);
        let radius = median(bends.iter().map(|b| b.radius).collect()).unwrap_or(1.0);
        (
            length / width,
            length / radius,
            radius / width,
            mean / MEAN_PULL,
            channel.sinuosity(),
        )
    });
    let of = |f: fn(&(f32, f32, f32, f32, f32)) -> f32| {
        median(seen.iter().map(f).collect()).unwrap_or(0.0)
    };
    MeanderLaws {
        length_on_width: of(|s| s.0),
        length_on_radius: of(|s| s.1),
        radius_on_width: of(|s| s.2),
        usual: seen.iter().filter(|s| (1.5..=4.3).contains(&s.2)).count() as f32
            / seen.len().max(1) as f32,
        pace: of(|s| s.3),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifty_rivers_meander_like_those_of_leopold_and_wolman() {
        let laws = plain_trial(50, 7);
        println!("{laws:?}");
        assert!((laws.length_on_width / 10.9 - 1.0).abs() < 0.3, "{laws:?}");
        assert!((laws.length_on_radius / 4.7 - 1.0).abs() < 0.3, "{laws:?}");
        assert!((1.5..=4.3).contains(&laws.radius_on_width), "{laws:?}");
        assert!((laws.pace - 1.0).abs() < 0.25, "{laws:?}");
    }
}
