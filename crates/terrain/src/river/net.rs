//! Les rivières d'un terrain : trouvées sur le relief, creusées dedans, puis vieillies.
//!
//! Le même lit sert à la création et au « temps long » : [`Rivers::found`] suit l'eau de la
//! source à la mer, [`Rivers::carve`] creuse le lit, [`Rivers::advance`] laisse passer les
//! années. Chaque mètre cube arraché est compté : il finit dans un banc, dans le delta ou au
//! large.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use super::drain::{Drainage, soften};
use super::meander::{Channel, Oxbow, SCOUR, STEP};
use super::regime;
use super::valley::smooth;
use crate::noise::Fbm;
use crate::spline::{SplineKind, TerrainSpline, stamp_distances};
use crate::{Heightmap, TerrainError, exact};

/// Part du débit à pleins bords qui coule un jour ordinaire.
pub const USUAL: f32 = 0.2;
/// Bras secondaires au plus.
const BRANCHES: usize = 14;
/// Part de la charge qui se dépose au delta ; le reste, plus fin, part au large.
const TRAPPED: f32 = 0.6;
/// Reptation d'un versant (m² par an) : Fernandes et Dietrich (1997), collines humides.
const CREEP: f32 = 0.004;

/// Ce qu'est un cours d'eau dans le réseau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// La rivière principale.
    Main,
    /// Un affluent.
    Branch,
    /// Un bras du delta.
    Arm,
    /// Un bras mort : une boucle coupée, devenue lac.
    Oxbow,
}

/// Une chute d'eau.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fall {
    /// Pied de la chute (x, z).
    pub at: [f32; 2],
    /// Hauteur (m).
    pub height: f32,
}

/// Le delta, qui grandit avec ce que la rivière apporte.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    /// Pointe amont (x, z).
    pub apex: [f32; 2],
    /// Direction du large.
    pub out: [f32; 2],
    /// Rayon (m).
    pub radius: f32,
}

/// Ce que l'eau a déplacé (m³), compté au fil du calcul.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    /// Arraché aux berges, au fond et aux versants.
    pub dug: f64,
    /// Déposé dans les virages, les bras morts, au pied des versants et au delta.
    pub laid: f64,
    /// Parti en suspension au large.
    pub offshore: f64,
}

impl Ledger {
    /// Part de la matière arrachée qui manque à l'appel.
    #[must_use]
    pub fn lost(&self) -> f64 {
        (self.dug - self.laid - self.offshore).abs() / self.dug.max(1e-9)
    }

    fn note(&mut self, volume: f64) {
        if volume > 0.0 {
            self.laid += volume;
        } else {
            self.dug -= volume;
        }
    }
}

/// La rivière demandée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiverWish {
    /// Pluie, rapportée à une montagne humide ordinaire.
    pub rain: f32,
    /// Largeur voulue en bas (m) ; sans elle, c'est la pluie qui décide.
    pub width: Option<f32>,
    /// Âge des méandres, en temps que la rivière met à se déplacer de sa largeur.
    pub age: f32,
    /// Cascades.
    pub falls: u32,
    /// Hauteur d'une cascade (m).
    pub fall_height: f32,
    /// Graine.
    pub seed: u32,
}

impl Default for RiverWish {
    fn default() -> Self {
        Self {
            rain: 2.0,
            width: None,
            age: 7.0,
            falls: 2,
            fall_height: 9.0,
            seed: 1,
        }
    }
}

/// Toutes les rivières d'un terrain, la principale d'abord.
#[derive(Debug, Clone, PartialEq)]
pub struct Rivers {
    /// Rôle et lit de chaque cours d'eau.
    pub list: Vec<(Role, Channel)>,
    /// Niveau de la mer (m).
    pub sea: f32,
    /// Delta, si la rivière principale atteint la mer.
    pub delta: Option<Delta>,
    /// Années passées depuis la création.
    pub years: f32,
}

/// Niveau d'un lit sans remontée vers l'aval.
fn never_climb(levels: &mut [f32]) {
    let mut low = f32::INFINITY;
    for level in levels {
        low = low.min(*level);
        *level = low;
    }
}

/// Pente du lit au point `k`, mesurée sur quelques largeurs.
fn slope(channel: &Channel, k: usize) -> f32 {
    let reach = (4.0 / STEP) as usize;
    let (a, b) = (
        k.saturating_sub(reach),
        (k + reach).min(channel.line.len() - 1),
    );
    let far: f32 = channel.line[a..=b]
        .windows(2)
        .map(|w| w[0].distance(w[1]))
        .sum();
    (channel.levels[a] - channel.levels[b]).max(0.0) / far.max(1e-3)
}

impl Channel {
    /// Niveau de l'eau un jour ordinaire, en chaque point : jamais plus haut vers l'aval, jamais
    /// sous la mer.
    #[must_use]
    pub fn usual_water(&self, sea: f32) -> Vec<f32> {
        let mut out: Vec<f32> = (0..self.line.len())
            .map(|k| {
                let flow = self.flows[k];
                let depth = regime::depth(flow);
                let water = regime::steady_depth(flow * USUAL, regime::width(flow), slope(self, k));
                (self.levels[k] - depth + water.clamp(depth * 0.35, depth * 0.85)).max(sea)
            })
            .collect();
        never_climb(&mut out);
        out
    }

    /// Chutes d'au moins deux mètres.
    #[must_use]
    pub fn falls(&self) -> Vec<Fall> {
        let mut out: Vec<Fall> = Vec::new();
        for k in 1..self.line.len() {
            let drop = self.levels[k - 1] - self.levels[k];
            if drop > 2.0 && drop > self.line[k].distance(self.line[k - 1]) {
                out.push(Fall {
                    at: self.line[k].to_array(),
                    height: drop,
                });
            }
        }
        out
    }

    /// Taille des galets du lit (m) au point `k` : la plus grosse que la crue fait encore rouler,
    /// d'après la pente et la profondeur.
    #[must_use]
    pub fn pebble(&self, k: usize) -> f32 {
        regime::pebble(self.flows[k], slope(self, k))
    }
}

impl Rivers {
    /// Suit l'eau sur `map` et en tire la rivière principale et ses affluents. `rain` multiplie
    /// le débit de chaque km² ; `width`, si elle est donnée, le règle pour que la rivière fasse cette
    /// largeur (m) en bas.
    ///
    /// # Errors
    /// Aucun bassin assez grand pour porter un ruisseau de la largeur d'une maille.
    pub fn found(
        map: &Heightmap,
        sea: f32,
        rain: f32,
        width: Option<f32>,
        seed: u32,
    ) -> Result<Self, TerrainError> {
        let (cols, rows) = (map.cols(), map.rows());
        let heights = map.data();
        let border = |at: usize| {
            let (i, j) = (at % cols, at / cols);
            i == 0 || j == 0 || i == cols - 1 || j == rows - 1
        };
        // La mer touche le bord de la carte ; un lac de montagne n'en est pas une.
        let wet = heights
            .iter()
            .enumerate()
            .filter(|(at, h)| **h <= sea && border(*at));
        let coast = wet.count() > (cols + rows) / 10;
        let net = Drainage::new(map, |at| {
            if coast {
                heights[at] <= sea
            } else {
                border(at)
            }
        });
        let finest = map.spacing() * 0.9;
        let outlet = (0..heights.len())
            .filter(|at| {
                let to = net.into[*at] as usize;
                if coast {
                    heights[*at] > sea && heights[to] <= sea
                } else {
                    to == *at
                }
            })
            .max_by(|a, b| net.area[*a].total_cmp(&net.area[*b]).then(b.cmp(a)))
            .unwrap_or(0);
        let most = net.area[outlet];
        let runoff = width.map_or(regime::RUNOFF * rain, |w| {
            regime::flow_of(w) / (most / 1.0e6)
        });
        let least = regime::flow_of(finest) / runoff * 1.0e6;
        if most < least * 3.0 {
            return Err(TerrainError::Invalid(format!(
                "aucune rivière possible : le plus grand bassin fait {:.3} km², il en faut {:.3} \
                     pour un ruisseau de {finest:.1} m (agrandir le terrain, ajouter une montagne \
                     ou augmenter la pluie)",
                most / 1.0e6,
                least * 3.0 / 1.0e6
            )));
        }
        let mut on = vec![false; heights.len()];
        let main = net.trunk(map, outlet, least);
        let mut list = vec![(Role::Main, Self::follow(map, &net, &main, runoff, seed))];
        for at in &main {
            on[*at] = true;
        }
        let mut heads: Vec<usize> = (0..heights.len())
            .filter(|at| {
                let to = net.into[*at] as usize;
                !on[*at] && to != *at && on[to] && net.area[*at] >= least
            })
            .collect();
        heads.sort_by(|a, b| net.area[*b].total_cmp(&net.area[*a]).then(a.cmp(b)));
        for head in heads.into_iter().take(BRANCHES) {
            let path = net.trunk(map, head, least);
            if (path.len() as f32) < 12.0 * finest {
                continue;
            }
            let seed = seed ^ head as u32;
            let mut branch = Self::follow(map, &net, &path, runoff, seed);
            let mouth = net.into[head] as usize;
            branch.line.push(map.sample_pos(mouth % cols, mouth / cols));
            branch.flows.push(branch.flow);
            branch.levels.push(0.0);
            branch.space_out();
            list.push((Role::Branch, branch));
        }
        let mut rivers = Self {
            list,
            sea,
            delta: None,
            years: 0.0,
        };
        for (_, channel) in &mut rivers.list {
            settle(map, channel, sea);
        }
        if coast {
            let main = &rivers.list[0].1;
            let last = main.line.len() - 1;
            let back = last.saturating_sub((14.0 / STEP) as usize);
            let out = (main.line[last] - main.line[back]).normalize_or(Vec2::X);
            rivers.delta = Some(Delta {
                apex: main.line[last].to_array(),
                out: out.to_array(),
                radius: 0.0,
            });
        }
        Ok(rivers)
    }

    /// Lit qui suit les points `path` de la grille.
    fn follow(map: &Heightmap, net: &Drainage, path: &[usize], runoff: f32, seed: u32) -> Channel {
        let cols = map.cols();
        let raw: Vec<Vec2> = path
            .iter()
            .map(|at| map.sample_pos(at % cols, at / cols))
            .collect();
        // La surface saute à chaque confluence : la rivière, elle, grossit sans marche.
        let mut most = 0.0f32;
        let flows: Vec<f32> = path
            .iter()
            .map(|at| {
                most = most.max(net.area[*at] / 1.0e6);
                most * runoff
            })
            .collect();
        let end = flows.last().copied().unwrap_or(1.0);
        let reach = (regime::width(end) * 1.5 / map.spacing()).ceil().max(3.0) as usize;
        let mut channel = Channel::growing(&soften(&raw, reach), flows, end / runoff);
        channel.ruffle(0.12, u64::from(seed) + 1);
        channel
    }

    /// La rivière principale.
    #[must_use]
    pub fn main(&self) -> &Channel {
        &self.list[0].1
    }

    /// Fait tomber la rivière principale en `count` cascades, là où elle descend fort : une
    /// barre de roche dure la retient, et l'aval s'enfonce en gorge.
    pub fn add_falls(&mut self, count: usize, height: f32) {
        let channel = &mut self.list[0].1;
        let steep: Vec<usize> = (4..channel.line.len().saturating_sub(4))
            .filter(|k| slope(channel, *k) > 0.05)
            .collect();
        for n in 0..count {
            // Réparties dans la descente, la dernière près du pied : c'est elle qu'on rencontre.
            let place = steep.len() * (3 * n + 2) / (3 * count.max(1));
            let Some(k) = steep.get(place) else {
                return;
            };
            let grade = slope(channel, *k) * 0.72;
            let mut low = channel.levels[*k - 1] - height;
            for j in *k..channel.line.len() {
                if low >= channel.levels[j] {
                    break;
                }
                channel.levels[j] = low.max(self.sea + 0.1);
                let next = channel.line[(j + 1).min(channel.line.len() - 1)];
                low -= grade * channel.line[j].distance(next);
            }
        }
    }

    /// Ce qui retient la rivière principale : la roche des pentes raides et des gorges d'un
    /// côté, rien dans la plaine. Une rivière trop raide se tresse au lieu de serpenter.
    fn holds(&self, map: &Heightmap) -> Vec<f32> {
        let channel = self.main();
        let width = channel.width();
        (0..channel.line.len())
            .map(|k| {
                let flow = channel.flows[k];
                let steep = slope(channel, k) / regime::braiding_slope(flow);
                let side = channel.left(k) * width * 2.5;
                let p = channel.line[k];
                let depth = regime::depth(flow);
                let over = [p + side, p - side]
                    .map(|q| map.height_at(q.x, q.y) - channel.levels[k])
                    .into_iter()
                    .fold(0.0f32, f32::max);
                let bank = depth / (depth + (over - depth).max(0.0));
                (1.0 - smooth(0.8, 1.6, steep)) * bank
            })
            .collect()
    }

    /// Laisse les méandres naître avant la première image : `spans` fois le temps qu'il faut à
    /// la rivière pour se déplacer de sa largeur.
    pub fn ripen(&mut self, map: &Heightmap, spans: f32, seed: u32) {
        self.sway(map, seed);
        let ground = Ground::new(map, self);
        let channel = &mut self.list[0].1;
        let years = spans * channel.width() / regime::wandering(channel.area);
        channel.advance(years, &|_, p| ground.gives(p), |_, _| {});
        keep_oxbows(channel);
        settle(map, channel, self.sea);
        self.join();
    }

    /// Écarts de départ, à l'échelle des méandres : arbres couchés, rochers et vieux bancs font
    /// déjà tourner la rivière partout, pas seulement en bas.
    fn sway(&mut self, map: &Heightmap, seed: u32) {
        let holds = self.holds(map);
        let channel = &mut self.list[0].1;
        let width = channel.width();
        let chance = Fbm {
            seed: seed ^ 0x5a1e,
            octaves: 2,
            frequency: 1.0 / (6.0 * width),
            lacunarity: 2.0,
            gain: 0.4,
        };
        let last = channel.line.len() - 1;
        let shifts: Vec<Vec2> = (0..=last)
            .map(|k| {
                let along = k as f32 * STEP * width;
                let ends = (k.min(last - k) as f32 * STEP / 8.0).min(1.0);
                let push = chance.sample(Vec2::new(along, 0.0)) * width * 3.0;
                channel.left(k) * push * ends * holds[k].max(0.3)
            })
            .collect();
        for (p, s) in channel.line.iter_mut().zip(shifts) {
            *p += s;
        }
        channel.space_out();
    }

    /// 0 au bord de la carte, 1 à l'intérieur.
    fn inside(map: &Heightmap, margin: f32) -> impl Fn(Vec2) -> f32 + use<> {
        let (low, high) = (map.origin(), map.origin() + map.size());
        move |p: Vec2| {
            let gap = (p - low).min(high - p).min_element();
            smooth(margin * 0.3, margin, gap)
        }
    }

    /// Raccorde chaque affluent au lit principal, qui a bougé.
    fn join(&mut self) {
        let (main, rest) = self.list.split_at_mut(1);
        let main = &main[0].1;
        for (role, channel) in rest {
            if *role != Role::Branch || channel.line.len() < 4 {
                continue;
            }
            let near = |p: Vec2| {
                main.line
                    .iter()
                    .enumerate()
                    .map(|(k, q)| (k, q.distance(p)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap_or((0, 0.0))
            };
            // Coupé où il touche le lit, sinon prolongé jusqu'à lui.
            let touch = main.width() * 0.4;
            let cut = channel.line.iter().position(|p| near(*p).1 < touch);
            let keep = cut.map_or(channel.line.len(), |k| (k + 1).max(3));
            channel.line.truncate(keep);
            channel.flows.truncate(keep);
            channel.levels.truncate(keep);
            let last = channel.line.len() - 1;
            let (k, _) = near(channel.line[last]);
            // Un peu vers l'aval : un affluent n'arrive jamais à contre-courant.
            let k = (k + 1).min(main.line.len() - 1);
            channel.line.push(main.line[k]);
            channel.flows.push(channel.flows[last]);
            channel.levels.push(main.levels[k]);
            channel.space_out();
            never_climb(&mut channel.levels);
            for level in &mut channel.levels {
                *level = level.max(main.levels[k]);
            }
        }
    }

    /// Creuse toutes les rivières dans `map`, aplanit leur plaine et bâtit le delta. À la
    /// création seulement ; ensuite, [`Self::advance`] suffit.
    pub fn carve(&mut self, map: &mut Heightmap) {
        let mut ledger = Ledger::default();
        let main = self.main().clone();
        flatten_plain(map, &main);
        for bow in &main.oxbows {
            leave_oxbow(map, &main, &bow.line);
        }
        if let Some(delta) = &mut self.delta {
            delta.radius = main.width() * 18.0;
            fill_delta(map, delta, self.sea, &mut ledger);
        }
        self.reach_sea();
        self.dig(map, &mut ledger);
    }

    /// Prolonge la rivière jusqu'au bord du delta et ouvre ses bras.
    fn reach_sea(&mut self) {
        let Some(delta) = self.delta else { return };
        let sea = self.sea;
        self.list.retain(|(role, _)| *role != Role::Arm);
        let main = &mut self.list[0].1;
        let (apex, out) = (Vec2::from(delta.apex), Vec2::from(delta.out));
        let width = main.width();
        let depth = regime::depth(main.flow);
        // La pointe seule est refaite : au-dessus, la rivière garde ses virages.
        let last = main.line.len() - 1;
        let start = (0..=last)
            .rev()
            .take_while(|k| (main.line[*k] - apex).dot(out) > -width)
            .last()
            .unwrap_or(last)
            .max(2);
        main.line.truncate(start);
        main.flows.truncate(start);
        main.levels.truncate(start);
        let from = main.line[start - 1];
        let floor = sea + depth * 0.25;
        let level = main.levels[start - 1].max(floor);
        let flow = main.flow;
        let fan = |turn: f32, share: f32| {
            let count = 14;
            let head = Vec2::new(exact::cos(turn), exact::sin(turn)).rotate(out);
            (0..=count)
                .map(|n| {
                    let t = n as f32 / count as f32;
                    // Le bras part dans le sens du courant, puis s'ouvre.
                    let dir = out.lerp(head, smooth(0.0, 0.5, t)).normalize_or(out);
                    let sway = head.perp() * exact::sin(t * 7.0 + turn * 9.0) * width * 0.5 * t;
                    let p = from + dir * (delta.radius * 1.12 + width) * t + sway;
                    (p, flow * share, level + (floor - level) * t)
                })
                .collect::<Vec<_>>()
        };
        for (p, q, level) in fan(0.0, 1.0).into_iter().skip(1) {
            main.line.push(p);
            main.flows.push(q);
            main.levels.push(level);
        }
        main.space_out();
        never_climb(&mut main.levels);
        let area = main.area;
        for (turn, share) in [(0.62f32, 0.3f32), (-0.72, 0.22)] {
            let points = fan(turn, share);
            let line: Vec<Vec2> = points.iter().map(|p| p.0).collect();
            let mut arm = Channel::growing(&line, vec![flow * share; line.len()], area * share);
            arm.levels = resample(&arm.line, &line, |k| points[k].2);
            self.list.push((Role::Arm, arm));
        }
    }

    /// Creuse le lit de chaque rivière, la principale d'abord.
    fn dig(&self, map: &mut Heightmap, ledger: &mut Ledger) -> Vec<bool> {
        let mut wet = vec![false; map.data().len()];
        for (role, channel) in &self.list {
            section(map, channel, *role, self.sea, &mut wet, ledger);
        }
        wet
    }

    /// Laisse passer `years` années : les berges extérieures reculent, les bancs les suivent,
    /// les boucles se coupent, les versants descendent et le delta avance.
    pub fn advance(&mut self, map: &mut Heightmap, years: f32) -> Ledger {
        let mut ledger = Ledger::default();
        if years <= 0.0 || self.list.is_empty() {
            return ledger;
        }
        let cell = f64::from(map.spacing()).powi(2);
        let main = self.main();
        let pace = regime::wandering(main.area);
        // Assez court pour que le lit suivant touche encore le précédent.
        let rounds = (years * pace / (main.width() * 0.4))
            .ceil()
            .clamp(1.0, 400.0);
        let span = years / rounds;
        let mut wet = self.dig(map, &mut ledger);
        for _ in 0..rounds as usize {
            let before = ledger;
            let old = self.main().clone();
            let ground = Ground::new(map, self);
            let channel = &mut self.list[0].1;
            let bows = channel.oxbows.len();
            channel.advance(span, &|_, p| ground.gives(p), |_, _| {});
            relax(&mut channel.levels);
            let cut: Vec<Vec<Vec2>> = channel.oxbows[bows.min(channel.oxbows.len())..]
                .iter()
                .map(|b| b.line.clone())
                .collect();
            self.join();
            let was = wet;
            wet = self.dig(map, &mut ledger);
            let banks = Banks::new(map, &old, &cut);
            let need: f64 = banks
                .fill(map, &was, &wet)
                .map(|(_, rise)| f64::from(rise) * cell)
                .sum();
            let load = (ledger.dug - ledger.laid) - (before.dug - before.laid);
            let share = (load.max(0.0) / need.max(1e-9)).min(1.0) as f32;
            let rises: Vec<(usize, f32)> = banks.fill(map, &was, &wet).collect();
            for (at, rise) in rises {
                map.data_mut()[at] += rise * share;
                ledger.note(f64::from(rise * share) * cell);
            }
            creep(map, &wet, span, self.sea, &mut ledger);
            // Le reste descend jusqu'à la mer.
            let load = (ledger.dug - ledger.laid) - (before.dug - before.laid);
            if load > 0.0
                && let Some(delta) = &mut self.delta
            {
                let mut kept = load * f64::from(TRAPPED);
                let cap = delta.radius + old.width() * 4.0;
                while kept > 0.0 && delta.radius < cap {
                    let laid = ledger.laid;
                    delta.radius += map.spacing() * 0.5;
                    fill_delta(map, delta, self.sea, &mut ledger);
                    kept -= ledger.laid - laid;
                }
            }
            self.reach_sea();
            keep_oxbows(&mut self.list[0].1);
            self.years += span;
        }
        self.dig(map, &mut ledger);
        ledger.offshore = (ledger.dug - ledger.laid).max(0.0);
        ledger
    }
}

/// Ce que le sol oppose à la rivière, figé le temps d'un pas : la ligne bouge pendant le calcul.
struct Ground<E> {
    line: Vec<Vec2>,
    holds: Vec<f32>,
    edge: E,
    shore: Option<(Vec2, Vec2)>,
    width: f32,
    soil: Fbm,
}

impl Ground<()> {
    fn new(map: &Heightmap, rivers: &Rivers) -> Ground<impl Fn(Vec2) -> f32 + use<>> {
        let main = rivers.main();
        let width = main.width();
        Ground {
            line: main.line.clone(),
            holds: rivers.holds(map),
            edge: Rivers::inside(map, width * 3.0),
            shore: rivers
                .delta
                .map(|d| (Vec2::from(d.apex), Vec2::from(d.out))),
            width,
            soil: Fbm {
                seed: 0x50a1,
                octaves: 2,
                frequency: 1.0 / (9.0 * width),
                lacunarity: 2.0,
                gain: 0.5,
            },
        }
    }
}

impl<E: Fn(Vec2) -> f32> Ground<E> {
    /// 0 : rien ne bouge ; 1 : une plaine de terre.
    fn gives(&self, p: Vec2) -> f32 {
        // La mer retient la pointe : elle ne bouge qu'avec le delta.
        let sea = self.shore.map_or(1.0, |(apex, out)| {
            smooth(self.width * 2.0, self.width * 16.0, (apex - p).dot(out))
        });
        // Argile ici, sable là : une berge n'est jamais la même partout.
        let soil = (1.0 + 1.2 * self.soil.sample(p)).clamp(0.2, 2.0);
        let hold = self
            .line
            .iter()
            .zip(&self.holds)
            .map(|(q, h)| (q.distance_squared(p), *h))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(1.0, |(_, h)| h);
        hold * (self.edge)(p) * sea * soil
    }
}

/// Valeur de `of` au point de `from` le plus proche de chaque point de `line`.
fn resample(line: &[Vec2], from: &[Vec2], of: impl Fn(usize) -> f32) -> Vec<f32> {
    let mut out: Vec<f32> = line
        .iter()
        .map(|p| {
            let k = (0..from.len())
                .min_by(|a, b| from[*a].distance(*p).total_cmp(&from[*b].distance(*p)))
                .unwrap_or(0);
            of(k)
        })
        .collect();
    never_climb(&mut out);
    out
}

/// Pose le niveau à pleins bords d'après le fond de la vallée.
fn settle(map: &Heightmap, channel: &mut Channel, sea: f32) {
    let raw: Vec<f32> = channel
        .line
        .iter()
        .map(|p| map.height_at(p.x, p.y))
        .collect();
    let reach = (3.0 / STEP) as usize;
    channel.levels = (0..raw.len())
        .map(|k| {
            let r = reach.min(k).min(raw.len() - 1 - k);
            raw[k - r..=k + r].iter().sum::<f32>() / (2 * r + 1) as f32
        })
        .collect();
    never_climb(&mut channel.levels);
    for (level, flow) in channel.levels.iter_mut().zip(&channel.flows) {
        *level = level.max(sea + regime::depth(*flow) * 0.25);
    }
}

/// Une boucle coupée raidit la rivière d'un coup : la pente se répartit ensuite. Les chutes, sur
/// la roche, restent en place.
fn relax(levels: &mut [f32]) {
    for _ in 0..8 {
        let old = levels.to_vec();
        for k in 1..old.len().saturating_sub(1) {
            if old[k - 1] - old[k + 1] < 1.0 {
                levels[k] = old[k] + 0.25 * (old[k - 1] + old[k + 1] - 2.0 * old[k]);
            }
        }
    }
    never_climb(levels);
}

/// Côté (positif à gauche) et place d'un échantillon par rapport au lit.
struct Stamp {
    dist: Vec<f32>,
    near: Vec<u32>,
}

impl Stamp {
    fn new(map: &Heightmap, line: &[Vec2], reach: f32) -> Self {
        let (dist, near) = stamp_distances(map, line, reach);
        Self { dist, near }
    }

    /// (échantillon, distance, point du lit) à moins de `reach`.
    fn cells(&self, reach: f32) -> impl Iterator<Item = (usize, f32, usize)> + '_ {
        self.dist
            .iter()
            .enumerate()
            .filter(move |(_, d)| **d <= reach)
            .map(|(at, d)| (at, *d, self.near[at] as usize))
    }
}

/// Creuse le lit : plus profond à l'extérieur des virages, avec un banc à l'intérieur, une
/// mouille au pied des chutes, et des berges que leur pente laisse debout.
fn section(
    map: &mut Heightmap,
    channel: &Channel,
    role: Role,
    sea: f32,
    wet: &mut [bool],
    ledger: &mut Ledger,
) {
    let n = channel.line.len();
    if n < 3 {
        return;
    }
    let cell = f64::from(map.spacing()).powi(2);
    let finest = map.spacing() * 0.6;
    let half_of = |k: usize| (regime::width(channel.flows[k]) * 0.5).max(finest);
    let widest = (0..n).map(half_of).fold(0.0f32, f32::max);
    let walls = 45.0f32.max(widest * 2.0);
    let stamp = Stamp::new(map, &channel.line, widest + walls);
    let raw = channel.curvature();
    let bend: Vec<f32> = (0..n)
        .map(|k| {
            let (a, b) = (k.saturating_sub(2), (k + 3).min(n));
            raw[a..b].iter().sum::<f32>() / (b - a) as f32
        })
        .collect();
    let plunge: Vec<f32> = (0..n)
        .map(|k| {
            let a = k.saturating_sub(3).max(1);
            (a..=k)
                .map(|j| channel.levels[j - 1] - channel.levels[j])
                .fold(0.0f32, f32::max)
        })
        .collect();
    let steep: Vec<f32> = (0..n).map(|k| slope(channel, k)).collect();
    let cols = map.cols();
    let mut mine = Vec::new();
    for (at, d, k) in stamp.cells(widest + walls) {
        let half = half_of(k);
        let depth = regime::depth(channel.flows[k]);
        let level = channel.levels[k];
        let h = map.data()[at];
        // La berge tient sur un pas de la carte : plus raide, sa ligne d'eau serait en dents de scie.
        let verge = (map.spacing() * 0.75).min((half - map.spacing()).max(0.0));
        let bed = |d: f32| {
            let p = map.sample_pos(at % cols, at / cols);
            let side = (p - channel.line[k]).dot(channel.left(k)).signum();
            let across = side * d;
            let flat = 1.0 - exact::pow(d / half, 4.0) * 0.55;
            // L'extérieur d'un virage à gauche est à droite.
            let lean = (1.0 - SCOUR * bend[k] * across).clamp(0.25, 2.4);
            let pool = if plunge[k] > 2.0 {
                1.0 + (plunge[k] * 0.25).min(3.0)
            } else {
                1.0
            };
            // Entre deux échantillons d'un torrent, le fond monte d'un demi-pas de pente.
            let bed = level - depth * flat * lean * pool - steep[k].min(1.0) * finest;
            if role == Role::Main && !wet[at] {
                bed
            } else {
                bed.min(h)
            }
        };
        let bank = |d: f32| {
            let e = d - half;
            // Terre d'un côté, roche de l'autre : la gorge tient presque debout.
            let stand = 0.45 + 1.3 * smooth(0.02, 0.12, steep[k]);
            let wall = h.min(level + depth * 0.1 + e * stand);
            // Au bout de la portée, le versant reprend sa forme sans marche.
            wall + (h - wall) * smooth(0.55, 1.0, e / walls)
        };
        if d <= half {
            mine.push(at);
        }
        let target = if d <= half - verge {
            bed(d)
        } else if d >= half + verge {
            bank(d)
        } else {
            let (low, high) = (bed(half - verge), bank(half + verge));
            low + (high - low) * (d - half + verge) / (2.0 * verge)
        };
        if wet[at] && target > h {
            continue;
        }
        // Sous la mer, le lit s'efface : le large n'est pas une rivière.
        let target = if h < sea - depth { h } else { target };
        if (target - h).abs() > 1e-4 {
            map.data_mut()[at] = target;
            ledger.note(f64::from(target - h) * cell);
        }
    }
    for at in mine {
        wet[at] = true;
    }
}

/// La plaine que la rivière a bâtie : presque plate de part et d'autre du lit.
fn flatten_plain(map: &mut Heightmap, channel: &Channel) {
    let width = channel.width();
    let reach = width * 7.0;
    let stamp = Stamp::new(map, &channel.line, reach);
    for (at, d, k) in stamp.cells(reach) {
        let depth = regime::depth(channel.flows[k]);
        let floor = channel.levels[k] + depth * 0.12;
        let h = map.data()[at];
        let gentle = 1.0 - smooth(0.02, 0.06, slope(channel, k));
        let close = 1.0 - smooth(1.0, 4.0, (h - floor).abs());
        let share = (1.0 - smooth(width * 2.0, reach, d)) * gentle * close;
        map.data_mut()[at] = h + (floor - h) * share;
    }
}

/// Bras morts encore visibles : les plus jeunes, assez longs, et que la rivière n'a pas repris.
fn keep_oxbows(channel: &mut Channel) {
    let near = channel.width() * 1.2;
    let line = &channel.line;
    channel.oxbows.retain(|bow| {
        let plug = ((3.0 / STEP) as usize).min(bow.line.len() / 3);
        let heart = &bow.line[plug..bow.line.len() - plug];
        heart.len() as f32 * STEP > 5.0
            && heart
                .iter()
                .all(|p| line.iter().all(|q| q.distance(*p) > near))
    });
    let extra = channel.oxbows.len().saturating_sub(5);
    channel.oxbows.drain(..extra);
}

/// Un bras mort : le lit d'avant, un peu comblé, bouché aux deux bouts.
fn leave_oxbow(map: &mut Heightmap, channel: &Channel, line: &[Vec2]) {
    let width = channel.width();
    let depth = regime::depth(channel.flow);
    if line.len() < 4 {
        return;
    }
    let levels = resample(line, &channel.line, |k| channel.levels[k]);
    let level = levels.iter().copied().fold(f32::INFINITY, f32::min);
    let plug = (2.0 / STEP) as usize;
    let stamp = Stamp::new(map, line, width * 0.5);
    for (at, d, k) in stamp.cells(width * 0.5) {
        let ends = (k.min(line.len() - 1 - k) as f32 / plug as f32).min(1.0);
        let shape = 1.0 - (d / (width * 0.5)).powi(2);
        let h = map.data()[at];
        map.data_mut()[at] = h.min(level - depth * 1.1 * shape * ends * ends);
    }
}

/// Remplit la mer autour de l'embouchure jusqu'au rayon du delta.
fn fill_delta(map: &mut Heightmap, delta: &Delta, sea: f32, ledger: &mut Ledger) {
    let cell = f64::from(map.spacing()).powi(2);
    let (apex, out) = (Vec2::from(delta.apex), Vec2::from(delta.out));
    let lobes = Fbm {
        seed: 77,
        octaves: 2,
        frequency: 0.9,
        lacunarity: 2.0,
        gain: 0.5,
    };
    let Some((i0, j0, i1, j1)) = map.sample_rect(apex.x, apex.y, delta.radius * 1.6 + 40.0) else {
        return;
    };
    let cols = map.cols();
    for j in j0..=j1 {
        for i in i0..=i1 {
            let to = map.sample_pos(i, j) - apex;
            let far = to.length();
            let dir = to.normalize_or(out);
            // Un éventail : loin devant, court sur les côtés, bordé de lobes.
            let ahead = smooth(-0.35, 0.75, dir.dot(out));
            let edge = delta.radius * ahead * (1.0 + 0.3 * lobes.sample(dir * 1.7));
            let past = far - edge;
            let top = if past < 0.0 {
                sea + 0.08 + 0.3 * (-past / delta.radius).min(1.0)
            } else {
                sea + 0.08 - past * 0.12
            };
            let at = j * cols + i;
            let h = map.data()[at];
            if h < top && h < sea + 0.1 {
                map.data_mut()[at] = top;
                ledger.note(f64::from(top - h) * cell);
            }
        }
    }
}

/// Où la rivière laisse sa charge : le lit qu'elle quitte se comble, sauf les boucles coupées.
struct Banks {
    stamp: Stamp,
    levels: Vec<f32>,
    bows: Vec<f32>,
    reach: f32,
    half: f32,
}

impl Banks {
    fn new(map: &Heightmap, old: &Channel, cut: &[Vec<Vec2>]) -> Self {
        let half = old.width() * 0.5;
        let reach = half + map.spacing();
        let mut bows = vec![f32::INFINITY; map.data().len()];
        for line in cut {
            // Les deux bouts se bouchent vite : le courant y entre et y perd ses galets.
            let plug = ((2.0 / STEP) as usize).min(line.len() / 3);
            let stamp = Stamp::new(map, &line[plug..line.len() - plug], reach);
            for (at, d, _) in stamp.cells(reach) {
                bows[at] = bows[at].min(d);
            }
        }
        let depth = regime::depth(old.flow);
        Self {
            stamp: Stamp::new(map, &old.line, reach),
            levels: old.levels.iter().map(|l| l - depth * 0.08).collect(),
            bows,
            reach,
            half,
        }
    }

    /// (échantillon, montée) de chaque point quitté par l'eau.
    fn fill<'a>(
        &'a self,
        map: &'a Heightmap,
        was: &'a [bool],
        now: &'a [bool],
    ) -> impl Iterator<Item = (usize, f32)> + 'a {
        self.stamp.cells(self.reach).filter_map(move |(at, _, k)| {
            let rise = self.levels[k] - map.data()[at];
            (was[at] && !now[at] && self.bows[at] > self.half && rise > 0.0).then_some((at, rise))
        })
    }
}

/// Les versants descendent lentement : pluie, gel et racines déplacent la terre vers le bas.
fn creep(map: &mut Heightmap, wet: &[bool], years: f32, sea: f32, ledger: &mut Ledger) {
    let cell = f64::from(map.spacing()).powi(2);
    let (cols, rows) = (map.cols(), map.rows());
    let total = CREEP * years / (map.spacing() * map.spacing());
    let passes = (total / 0.2).ceil().max(1.0);
    let share = total / passes;
    for _ in 0..passes as usize {
        let old = map.data().to_vec();
        for j in 1..rows - 1 {
            for i in 1..cols - 1 {
                let at = j * cols + i;
                if wet[at] || old[at] < sea {
                    continue;
                }
                // Ce qui passe d'un point à l'autre quitte l'un et arrive à l'autre.
                let mut rise = 0.0;
                for to in [at - 1, at + 1, at - cols, at + cols] {
                    let inner = {
                        let (x, y) = (to % cols, to / cols);
                        x > 0 && y > 0 && x < cols - 1 && y < rows - 1
                    };
                    if inner && !wet[to] && old[to] >= sea {
                        rise += old[to] - old[at];
                    }
                }
                let rise = rise * share;
                if rise != 0.0 {
                    map.data_mut()[at] = old[at] + rise;
                    ledger.note(f64::from(rise) * cell);
                }
            }
        }
    }
}

fn thousandth(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

/// Lit enregistré avec le terrain : tout ce qu'il faut pour le dessiner et le faire vieillir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiverBed {
    /// Rôle dans le réseau.
    pub role: Role,
    /// Bassin (km²).
    pub area: f32,
    /// Débit à pleins bords (m³/s) à chaque point.
    pub flows: Vec<f32>,
    /// Niveau à pleins bords (m) à chaque point.
    pub levels: Vec<f32>,
    /// Niveau de l'eau un jour ordinaire (m) à chaque point.
    pub water: Vec<f32>,
    /// Années depuis la création (rivière principale) ou depuis la coupure (bras mort).
    #[serde(default)]
    pub years: f32,
    /// Delta de la rivière principale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<Delta>,
    /// À partir de ce point, l'eau est calculée en jeu (`LiquidFlow`) : elle n'est plus dans le
    /// maillage du terrain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_from: Option<u32>,
}

/// Rectangle du monde où l'eau est calculée en jeu.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveWater {
    /// Coin le plus petit (x, z).
    pub min: [f32; 2],
    /// Coin le plus grand (x, z).
    pub max: [f32; 2],
}

impl RiverBed {
    /// Vérifie que chaque point a ses valeurs.
    ///
    /// # Errors
    /// Listes de longueurs différentes, ou valeur infinie.
    pub fn validate(&self, points: usize) -> Result<(), TerrainError> {
        for (what, list) in [
            ("flows", &self.flows),
            ("levels", &self.levels),
            ("water", &self.water),
        ] {
            if list.len() != points {
                return Err(TerrainError::Invalid(format!(
                    "lit de rivière : {} valeurs dans « {what} » pour {points} points",
                    list.len()
                )));
            }
            if let Some(bad) = list.iter().find(|v| !v.is_finite()) {
                return Err(TerrainError::Invalid(format!(
                    "lit de rivière : valeur {bad} invalide dans « {what} »"
                )));
            }
        }
        Ok(())
    }

    /// Demi-largeur du lit (m) au point `k`.
    #[must_use]
    pub fn half_width(&self, k: usize) -> f32 {
        regime::width(self.flows.get(k).copied().unwrap_or(0.0)) * 0.5
    }

    /// Eau au point `p` : le lit le plus proche de `points`, s'il passe là.
    #[must_use]
    pub fn water_at(&self, points: &[[f32; 2]], p: Vec2) -> Option<f32> {
        let mut best: Option<(f32, f32)> = None;
        for (k, w) in points.windows(2).enumerate() {
            let (a, b) = (Vec2::from(w[0]), Vec2::from(w[1]));
            let half = self.half_width(k).max(self.half_width(k + 1)) + 0.5;
            let low = a.min(b) - half;
            let high = a.max(b) + half;
            if p.x < low.x || p.y < low.y || p.x > high.x || p.y > high.y {
                continue;
            }
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
            let far = p.distance(a + ab * t);
            if far <= half && best.is_none_or(|(d, _)| far < d) {
                let (x, y) = (*self.water.get(k)?, *self.water.get(k + 1)?);
                best = Some((far, x + (y - x) * t));
            }
        }
        best.map(|(_, level)| level)
    }
}

impl Rivers {
    /// Écrit le réseau sous forme de rivières de terrain.
    #[must_use]
    pub fn to_splines(&self) -> Vec<TerrainSpline> {
        let write = |role: Role, channel: &Channel, water: &[f32], years: f32| TerrainSpline {
            kind: SplineKind::River,
            points: channel
                .line
                .iter()
                .map(|p| [thousandth(p.x), thousandth(p.y)])
                .collect(),
            width: channel.width().max(0.6),
            depth: regime::depth(channel.flow).max(0.2),
            water_levels: Vec::new(),
            bed: Some(RiverBed {
                role,
                area: channel.area,
                flows: channel.flows.iter().map(|v| thousandth(*v)).collect(),
                levels: channel.levels.iter().map(|v| thousandth(*v)).collect(),
                water: water.iter().map(|v| thousandth(*v)).collect(),
                years,
                delta: self.delta.filter(|_| role == Role::Main),
                live_from: None,
            }),
        };
        let mut out: Vec<TerrainSpline> = self
            .list
            .iter()
            .map(|(role, c)| write(*role, c, &c.usual_water(self.sea), self.years))
            .collect();
        let main = self.main();
        let depth = regime::depth(main.flow);
        for bow in &main.oxbows {
            let mut lake = Channel::new(&bow.line, main.flow, main.area);
            let level = resample(&bow.line, &main.line, |k| main.levels[k])
                .into_iter()
                .fold(f32::INFINITY, f32::min);
            lake.levels.fill(level);
            let water = vec![(level - depth * 0.35).max(self.sea); lake.line.len()];
            out.push(write(Role::Oxbow, &lake, &water, bow.age));
        }
        out
    }

    /// Relit le réseau enregistré dans les rivières d'un terrain. `None` s'il n'y en a pas.
    #[must_use]
    pub fn from_splines(splines: &[TerrainSpline], sea: f32) -> Option<Self> {
        let mut rivers = Self {
            list: Vec::new(),
            sea,
            delta: None,
            years: 0.0,
        };
        let mut bows = Vec::new();
        for spline in splines {
            let Some(bed) = &spline.bed else { continue };
            let line: Vec<Vec2> = spline.points.iter().map(|p| Vec2::from(*p)).collect();
            if bed.validate(line.len()).is_err() || line.len() < 4 {
                continue;
            }
            if bed.role == Role::Oxbow {
                bows.push(Oxbow {
                    line,
                    age: bed.years,
                });
                continue;
            }
            let channel = Channel {
                flow: bed.flows.last().copied().unwrap_or(1.0),
                flows: bed.flows.clone(),
                levels: bed.levels.clone(),
                area: bed.area,
                oxbows: Vec::new(),
                line,
            };
            if bed.role == Role::Main {
                rivers.delta = bed.delta;
                rivers.years = bed.years;
                rivers.list.insert(0, (bed.role, channel));
            } else {
                rivers.list.push((bed.role, channel));
            }
        }
        if rivers.list.first()?.0 != Role::Main {
            return None;
        }
        rivers.list[0].1.oxbows = bows;
        Some(rivers)
    }
}
