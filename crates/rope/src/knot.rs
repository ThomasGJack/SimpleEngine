//! Cordes qui se touchent, entre elles ou elles-mêmes : c'est ce qui fait tenir un nœud.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

use glam::DVec3;

use crate::web::{Chain, Crossing, Web};

/// En dessous de cette longueur de corde (en rayons), deux brins d'une même corde se suivent.
const FOLLOWING: f64 = 9.0;
/// Un contact est le même qu'au pas précédent s'il a glissé de moins que cela (en rayons).
const SAME: f64 = 6.0;
/// Un contact plus près d'un point que cela (en rayons) est porté par lui.
const SNAP: f64 = 1.2;
/// Distance de deux cordes (en rayons) où leur contact est suivi.
const REACH: f64 = 2.3;
/// Vitesse (m/s) à laquelle se séparent deux cordes posées l'une dans l'autre.
const PARTING: f64 = 0.2;

/// Au-delà de ce nombre de contacts, une corde en tas n'en garde qu'un par endroit : deux brins
/// pressés l'un contre l'autre se touchent alors tous les [`PLACE`] rayons, et non partout.
const CROWD: usize = 800;
const PLACE: f64 = 4.0;
/// Brins gardés au plus autour d'un autre dans un tas.
const AROUND: usize = 6;
/// Une corde de plus de points que cela n'est plus coupée si finement à ses contacts (en rayons).
const MANY: usize = 96;
const COARSE: f64 = 3.0;
/// Ni coupée du tout à ses contacts avec d'autres cordes au-delà de ce nombre de points.
const DENSE: usize = 240;

/// Contact entre cordes gardé d'un pas à l'autre, repéré par la longueur de corde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Knot {
    /// Chaîne de chaque côté.
    pub chains: [u32; 2],
    /// Longueur de corde jusqu'au contact (m).
    pub arcs: [f64; 2],
    /// Le contact lui-même.
    pub at: Crossing,
}

/// Contacts du pas précédent, rangés par chaînes puis par longueur de corde : en tas, une corde en
/// a des centaines, cherchés pour chaque couple de brins.
struct Before(Vec<Knot>);

impl Before {
    fn new(old: &[Knot]) -> Self {
        let mut all = old.to_vec();
        all.sort_by(|a, b| {
            (a.chains.cmp(&b.chains))
                .then(a.arcs[0].total_cmp(&b.arcs[0]))
                .then(a.arcs[1].total_cmp(&b.arcs[1]))
        });
        Self(all)
    }

    /// Ceux qui ont glissé de moins de `near` depuis cet endroit.
    fn at(&self, chains: [u32; 2], arcs: [f64; 2], near: f64) -> impl Iterator<Item = &Knot> {
        let first = (self.0).partition_point(|k| {
            (k.chains.cmp(&chains)).then(k.arcs[0].total_cmp(&(arcs[0] - near))) == Ordering::Less
        });
        (self.0[first..].iter())
            .take_while(move |k| k.chains == chains && k.arcs[0] < arcs[0] + near)
            .filter(move |k| (0..2).all(|i| (k.arcs[i] - arcs[i]).abs() < near))
    }
}

/// Points les plus proches de deux segments : leurs parts.
fn closest(a: DVec3, b: DVec3, c: DVec3, d: DVec3) -> (f64, f64) {
    let (u, v, w) = (b - a, d - c, a - c);
    let (uu, uv, vv) = (
        u.length_squared().max(1e-18),
        u.dot(v),
        v.length_squared().max(1e-18),
    );
    let (uw, vw) = (u.dot(w), v.dot(w));
    let det = uu * vv - uv * uv;
    let s = if det > 1e-9 * uu * vv {
        ((uv * vw - vv * uw) / det).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let t = ((uv * s + vw) / vv).clamp(0.0, 1.0);
    (((uv * t - uw) / uu).clamp(0.0, 1.0), t)
}

/// Brin vu de loin : sa boîte, élargie de son rayon et de son élan.
struct Span {
    chain: u32,
    segment: u32,
    low: DVec3,
    high: DVec3,
    arc: f64,
}

/// Ces deux chaînes sont-elles à moins de `gap` l'une de l'autre ?
#[must_use]
pub fn near(a: &Chain, b: &Chain, gap: f64) -> bool {
    a.segments.iter().any(|s| {
        let [p, q] = s.ends.map(|e| a.nodes[e as usize].at);
        b.segments.iter().any(|t| {
            let [c, d] = t.ends.map(|e| b.nodes[e as usize].at);
            if p.min(q).cmpgt(c.max(d) + gap).any() || p.max(q).cmplt(c.min(d) - gap).any() {
                return false;
            }
            let (s, t) = closest(p, q, c, d);
            p.lerp(q, s).distance(c.lerp(d, t)) < gap
        })
    })
}

/// Contact trouvé : deux brins, la part de chacun, et la normale.
struct Found {
    spans: [usize; 2],
    shares: [f64; 2],
    away: DVec3,
}

/// Une corde qui avance toujours d'un bout vers l'autre, sans virage serré, ne peut pas se toucher
/// elle-même en `h` secondes : inutile de comparer ses brins.
fn runs_straight(chain: &Chain, h: f64) -> bool {
    let (Some(a), Some(b)) = (chain.nodes.first(), chain.nodes.last()) else {
        return true;
    };
    let way = (b.at - a.at).normalize_or_zero();
    let quick = (chain.nodes.iter())
        .map(|n| n.velocity.distance_squared(a.velocity))
        .fold(0.0, f64::max)
        .sqrt();
    let radius = chain.laws.iter().map(|l| l.radius).fold(0.0, f64::max);
    // Deux brins qui ne se suivent pas sont séparés par ce dont avance le plus court des autres.
    let apart = REACH * radius + 2.0 * quick * h;
    let mut before = way;
    chain.line
        && chain.segments.iter().all(|s| {
            let [p, q] = s.ends.map(|e| chain.nodes[e as usize].at);
            let along = q - p;
            let turns = before.dot(along) <= 0.0;
            before = along;
            !turns && along.dot(way) > apart
        })
}

/// Plus grand chemin (en sommes de rayons) que font l'un vers l'autre deux brins proches pendant
/// `h` secondes. Au-delà de la moitié, le pas doit être coupé pour qu'ils ne se traversent pas.
#[must_use]
pub fn rush<'a>(chains: impl Iterator<Item = &'a Chain> + Clone, h: f64) -> f64 {
    struct Moving {
        low: DVec3,
        high: DVec3,
        at: [DVec3; 2],
        speed: [DVec3; 2],
        radius: f64,
        place: (usize, usize),
    }
    let mut each = chains.clone();
    if each.next().is_none_or(|c| runs_straight(c, h)) && each.next().is_none() {
        return 0.0;
    }
    let mut spans: Vec<Moving> = Vec::new();
    for (k, chain) in chains.enumerate() {
        for (i, s) in chain.segments.iter().enumerate().filter(|(_, s)| !s.cut()) {
            let [a, b] = s.ends.map(|e| &chain.nodes[e as usize]);
            let radius = chain.laws[usize::from(s.law)].radius;
            let wide = radius + a.velocity.length().max(b.velocity.length()) * h;
            spans.push(Moving {
                low: a.at.min(b.at) - wide,
                high: a.at.max(b.at) + wide,
                at: [a.at, b.at],
                speed: [a.velocity, b.velocity],
                radius,
                place: (k, i),
            });
        }
    }
    spans.sort_by(|a, b| a.low.x.total_cmp(&b.low.x));
    let mut most = 0.0_f64;
    for (i, a) in spans.iter().enumerate() {
        for b in &spans[i + 1..] {
            if b.low.x > a.high.x {
                break;
            }
            let neighbours = a.place.0 == b.place.0 && a.place.1.abs_diff(b.place.1) < 2;
            if neighbours || !(a.low.cmple(b.high).all() && b.low.cmple(a.high).all()) {
                continue;
            }
            let (s, t) = closest(a.at[0], a.at[1], b.at[0], b.at[1]);
            let away = a.at[0].lerp(a.at[1], s) - b.at[0].lerp(b.at[1], t);
            let flow = a.speed[0].lerp(a.speed[1], s) - b.speed[0].lerp(b.speed[1], t);
            let sum = a.radius + b.radius;
            let closing = -flow.dot(away.normalize_or_zero()) * h;
            if closing > away.length() - sum {
                most = most.max(closing / sum);
            }
        }
    }
    most
}

impl Web {
    /// Relève les contacts entre cordes du prochain pas ; `old` : ceux du précédent.
    pub fn find_crossings(&mut self, h: f64, old: &[Knot]) {
        self.crossings.clear();
        self.arcs.clear();
        self.knotted = true;
        for node in self.chains.iter_mut().flat_map(|c| &mut c.nodes) {
            node.crossed = false;
        }
        if old.is_empty()
            && self.chains.len() < 2
            && self.chains.iter().all(|c| runs_straight(c, h))
        {
            return;
        }
        let old = &Before::new(old);
        let mut spans = self.spans(h);
        let mut found = self.pairs(&spans, h, old);
        if found.is_empty() {
            return;
        }
        // Un point là où deux cordes se touchent : c'est lui qui porte, même corde pliée en deux.
        if !self.is_late() && self.pin_down(&spans, &found) {
            spans = self.spans(h);
            found = self.pairs(&spans, h, old);
        }
        for f in &found {
            let [a, b] = f.spans.map(|i| &spans[i]);
            let mut shares = f.shares;
            for (k, x) in [a, b].into_iter().enumerate() {
                let chain = &mut self.chains[x.chain as usize];
                let s = &chain.segments[x.segment as usize];
                let near = SNAP * chain.laws[usize::from(s.law)].radius / s.rest;
                if shares[k] <= near.min(0.5) {
                    shares[k] = 0.0;
                } else if shares[k] >= 1.0 - near.min(0.5) {
                    shares[k] = 1.0;
                }
                let end = s.ends[usize::from(shares[k] > 0.5)] as usize;
                chain.nodes[end].crossed = true;
            }
            self.join([a, b], shares, f.away, (h, old));
        }
    }

    fn spans(&self, h: f64) -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        for (k, chain) in self.chains.iter().enumerate().filter(|(_, c)| c.line) {
            let mut arc = 0.0;
            for (i, s) in chain.segments.iter().enumerate() {
                let [a, b] = s.ends.map(|e| &chain.nodes[e as usize]);
                let law = &chain.laws[usize::from(s.law)];
                let speed = a.velocity.length().max(b.velocity.length());
                let wide = law.radius * REACH + speed * h;
                if !s.cut() {
                    spans.push(Span {
                        chain: k as u32,
                        segment: i as u32,
                        low: a.at.min(b.at) - wide,
                        high: a.at.max(b.at) + wide,
                        arc,
                    });
                }
                arc += s.rest;
            }
        }
        spans.sort_by(|a, b| a.low.x.total_cmp(&b.low.x));
        spans
    }

    /// Couples de brins qui se touchent ou vont se toucher, dans un ordre fixe.
    fn pairs(&self, spans: &[Span], h: f64, old: &Before) -> Vec<Found> {
        let mut out = Vec::new();
        for (i, a) in spans.iter().enumerate() {
            for (j, b) in spans.iter().enumerate().skip(i + 1) {
                if b.low.x > a.high.x {
                    break;
                }
                if a.low.cmple(b.high).all() && b.low.cmple(a.high).all() {
                    let first = (a.chain, a.segment) < (b.chain, b.segment);
                    let pair = if first { [i, j] } else { [j, i] };
                    out.extend(self.meet(spans, pair, h, old));
                }
            }
        }
        if out.len() > CROWD {
            self.thin_out(spans, &mut out);
        }
        out.sort_by_key(|f| {
            let [a, b] = f.spans.map(|i| &spans[i]);
            (a.chain, a.segment, b.chain, b.segment)
        });
        out
    }

    /// Un seul contact, le plus serré, par couple de bouts de corde de [`PLACE`] rayons.
    fn thin_out(&self, spans: &[Span], found: &mut Vec<Found>) {
        let place = |f: &Found| {
            let ends = [0, 1].map(|k| {
                let x = &spans[f.spans[k]];
                let chain = &self.chains[x.chain as usize];
                let s = &chain.segments[x.segment as usize];
                let long = PLACE * chain.laws[usize::from(s.law)].radius;
                (x.chain, ((x.arc + f.shares[k] * s.rest) / long) as u32)
            });
            (ends[0].min(ends[1]), ends[0].max(ends[1]))
        };
        let rank = |f: &Found| f.spans.map(|i| (spans[i].chain, spans[i].segment));
        let nearer = |a: &Found, b: &Found| {
            let near = a.away.length_squared().total_cmp(&b.away.length_squared());
            near.then_with(|| rank(a).cmp(&rank(b)))
        };
        // Il peut y en avoir cent mille : les trier tous coûterait plus que tout le reste.
        let mut best: HashMap<_, Found> = HashMap::new();
        for f in found.drain(..) {
            match best.entry(place(&f)) {
                Entry::Vacant(free) => {
                    free.insert(f);
                }
                Entry::Occupied(mut kept) => {
                    if nearer(&f, kept.get()).is_lt() {
                        kept.insert(f);
                    }
                }
            }
        }
        found.extend(best.into_values());
        // Autour d'un brin, il n'y a de place que pour quelques autres : les plus proches.
        found.sort_by(nearer);
        let mut around = vec![0_usize; spans.len()];
        found.retain(|f| {
            let free = f.spans.iter().all(|i| around[*i] < AROUND);
            if free {
                f.spans.iter().for_each(|i| around[*i] += 1);
            }
            free
        });
    }

    fn meet(&self, spans: &[Span], pair: [usize; 2], h: f64, old: &Before) -> Option<Found> {
        let [a, b] = pair.map(|i| &spans[i]);
        let [(ca, sa), (cb, sb)] = [a, b].map(|x| {
            let chain = &self.chains[x.chain as usize];
            (chain, &chain.segments[x.segment as usize])
        });
        let radius = [(ca, sa), (cb, sb)].map(|(c, s)| c.laws[usize::from(s.law)].radius);
        let sum = radius[0] + radius[1];
        let [p, q] = sa.ends.map(|e| &ca.nodes[e as usize]);
        let [c, d] = sb.ends.map(|e| &cb.nodes[e as usize]);
        let (s, t) = closest(p.at, q.at, c.at, d.at);
        let arcs = [a.arc + s * sa.rest, b.arc + t * sb.rest];
        if a.chain == b.chain && arcs[1] - arcs[0] < FOLLOWING * radius[0] {
            return None;
        }
        let away = p.at.lerp(q.at, s) - c.at.lerp(d.at, t);
        let flow = p.velocity.lerp(q.velocity, s) - c.velocity.lerp(d.velocity, t);
        let closing = (-flow.dot(away.normalize_or_zero())).max(0.0);
        let pressed = || {
            let mut old = old.at([a.chain, b.chain], arcs, SAME * sum);
            old.any(|k| k.at.push > 0.0)
        };
        let mut ahead = closing * h;
        if self.is_late() {
            // Dans un tas qui s'agite, regarder plus loin ferait toucher tout le monde à la fois.
            ahead = ahead.min(2.0 * sum);
        }
        (away.length() < 0.5 * REACH * sum + ahead || pressed()).then_some(Found {
            spans: pair,
            shares: [s, t],
            away,
        })
    }

    /// Coupe les brins où ils se touchent. Rend `true` si un point a été ajouté.
    fn pin_down(&mut self, spans: &[Span], found: &[Found]) -> bool {
        let mut cuts: Vec<(u32, u32, f64)> = Vec::new();
        for f in found {
            for (x, share) in f.spans.map(|i| &spans[i]).into_iter().zip(f.shares) {
                let chain = &self.chains[x.chain as usize];
                let s = &chain.segments[x.segment as usize];
                let fine = if chain.nodes.len() > MANY {
                    COARSE
                } else {
                    SNAP
                };
                let near = fine * chain.laws[usize::from(s.law)].radius;
                let one = |c: &(u32, u32, f64)| (c.0, c.1) == (x.chain, x.segment);
                if share * s.rest > near
                    && (1.0 - share) * s.rest > near
                    && chain.nodes.len() < DENSE
                    && !cuts.iter().any(one)
                {
                    cuts.push((x.chain, x.segment, share));
                }
            }
        }
        cuts.sort_by_key(|c| std::cmp::Reverse((c.0, c.1)));
        for (chain, segment, share) in &cuts {
            self.chains[*chain as usize].split(*segment as usize, *share, None);
        }
        let mut last = None;
        for (chain, ..) in &cuts {
            if last != Some(*chain) {
                self.chains[*chain as usize].renew();
                last = Some(*chain);
            }
        }
        !cuts.is_empty()
    }

    fn join(
        &mut self,
        [a, b]: [&Span; 2],
        shares: [f64; 2],
        away: DVec3,
        (h, old): (f64, &Before),
    ) {
        let (mut arcs, mut points) = ([0.0; 2], [DVec3::ZERO; 2]);
        let mut sides = [(0, 0); 2];
        let mut sum = 0.0;
        for (k, x) in [a, b].into_iter().enumerate() {
            let chain = &self.chains[x.chain as usize];
            let s = &chain.segments[x.segment as usize];
            let [p, q] = s.ends.map(|e| chain.nodes[e as usize].at);
            arcs[k] = x.arc + shares[k] * s.rest;
            points[k] = p.lerp(q, shares[k]);
            sides[k] = (x.chain, x.segment);
            sum += chain.laws[usize::from(s.law)].radius;
        }
        // Deux brins qui se suivent voient le même point : une seule fois suffit.
        let chains = [a.chain, b.chain];
        let twin = |(c, there): (&Crossing, &[f64; 2])| {
            (0..2).all(|i| (there[i] - arcs[i]).abs() < 1e-7) && c.sides.map(|s| s.0) == chains
        };
        if self.crossings.iter().zip(&self.arcs).any(twin) {
            return;
        }
        let normal = (points[0] - points[1]).normalize_or(away.normalize_or(DVec3::Y));
        let mut at = Crossing {
            sides,
            shares,
            normal,
            push: 0.0,
            rub: DVec3::ZERO,
            load: 0.0,
            gap: sum.min(points[0].distance(points[1])),
        };
        let gap = |k: &Knot| (k.arcs[0] - arcs[0]).abs() + (k.arcs[1] - arcs[1]).abs();
        if let Some(k) = old
            .at(chains, arcs, SAME * sum)
            .min_by(|x, y| gap(x).total_cmp(&gap(y)))
        {
            (at.push, at.rub, at.load) = (k.at.push, k.at.rub, k.at.load);
            at.gap = sum.min(at.gap.max(k.at.gap + PARTING * h));
            if at.normal.dot(k.at.normal) < 0.2 {
                at.normal = k.at.normal;
            }
        }
        self.crossings.push(at);
        self.arcs.push(arcs);
    }

    /// Contacts à garder pour le pas suivant.
    #[must_use]
    pub fn knots(&self) -> Vec<Knot> {
        self.crossings
            .iter()
            .zip(&self.arcs)
            .map(|(c, arcs)| Knot {
                chains: c.sides.map(|s| s.0),
                arcs: *arcs,
                at: *c,
            })
            .collect()
    }
}
