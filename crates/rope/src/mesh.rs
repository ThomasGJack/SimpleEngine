//! Finesse des cordes : peu de points quand la corde est droite, beaucoup là où elle tourne ou
//! touche. Ajouter ou retirer un point ne change ni la longueur, ni la masse, ni la tension.

use glam::DVec3;

use crate::solid::{Near, Solid};
use crate::web::{Body, Chain, Node, Segment, TOUCHES, Touch};

/// Angle (rad) dont la corde peut tourner entre deux points posés sur une surface.
const TURN: f64 = 0.5;
/// En dessous, un point posé entre deux autres ne sert plus.
const FLAT: f64 = 0.45;
/// Raccourcissement admis (part de la longueur) quand un point est retiré d'une corde lâche.
const SHORTER: f64 = 1e-4;
/// Même chose pour une corde tendue, en part de son allongement.
const LOOSER: f64 = 0.02;
/// Écart au trait (en rayons) en dessous duquel un point ne sert plus.
const STRAIGHT: f64 = 0.2;
/// Cosinus de l'angle (0,3 rad) entre deux brins qui pendent au-delà duquel ils sont coupés.
const SHARP: f64 = 0.955;
/// Écart (m) entre une corde et son attache qu'aucun mouvement ne fait en un pas.
const JUMP: f64 = 0.5;
/// Allongement (m) d'un seul brin qui ne peut pas être une erreur de calcul.
const HAND: f64 = 0.1;
/// Points au plus d'une corde coupée à chacun de ses contacts avec un solide.
const MOST_TOUCHING: usize = 480;
/// Points d'une corde au plus.
pub const MOST_NODES: usize = 1200;

/// Rayon des boucles d'une corde qui se love en tombant, en rayons de corde.
const COIL: f64 = 12.0;
/// Vitesse (m/s) à partir de laquelle une corde qui arrive de bout se love.
const LANDING: f64 = 1.0;
/// Part verticale à partir de laquelle un brin arrive « de bout ».
const UPRIGHT: f64 = 0.7;
/// Une corde de plus de points que cela ne se love plus : son tas est déjà assez détaillé.
const COILED: usize = 240;

/// Finesse demandée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grain {
    /// Plus long brin (m).
    pub longest: f64,
    /// Plus court brin créé là où la corde tourne sans rien toucher (m).
    pub shortest: f64,
}

fn pose_now(solid: &Solid, bodies: &[Body], now: f64) -> se_physics::rapier3d::prelude::Pose {
    match solid.body {
        Some(b) => {
            let b = &bodies[b as usize];
            solid.carried(b.at, b.turn)
        }
        None => solid.pose(now),
    }
}

fn speed_of(solid: &Solid, bodies: &[Body], p: DVec3, now: f64) -> DVec3 {
    match solid.body {
        Some(b) => {
            let b = &bodies[b as usize];
            b.velocity + b.spin.cross(p - b.at)
        }
        None => solid.velocity_at(p, now),
    }
}

/// Écart parcouru au plus vers un solide pendant un pas, plus une marge.
fn reach(radius: f64, speed: f64, h: f64) -> f64 {
    radius * 1.5 + 0.002 + speed * h * 1.5
}

impl Chain {
    /// Relève ce que chaque point peut toucher pendant le prochain pas de `h` secondes et ajoute
    /// un point là où un brin va rencontrer un solide. `skip` : solides ignorés près de chaque
    /// bout (celui où la corde est attachée).
    pub fn watch(
        &mut self,
        solids: &[Solid],
        bodies: &[Body],
        (h, now): (f64, f64),
        skip: [Option<u64>; 2],
    ) {
        self.watched = Some(skip);
        if solids.is_empty() {
            for n in &mut self.nodes {
                n.touch = [None; TOUCHES];
            }
            return;
        }
        let poses: Vec<_> = solids.iter().map(|s| pose_now(s, bodies, now)).collect();
        let hidden = self.hidden(solids, &poses, skip);
        let mut added = false;
        for round in 0..3 {
            self.look(solids, bodies, &poses, (h, now), &hidden);
            if round == 2 || !self.line || !self.meet(solids, bodies, &poses, (h, now), &hidden) {
                break;
            }
            added = true;
        }
        if added {
            self.renew();
        }
        for s in &mut self.segments {
            s.arc = 1.0;
            let [a, b] = s.ends.map(|e| &self.nodes[e as usize]);
            let ([a, b], [p, q]) = ([&a.touch, &b.touch], [a.at, b.at]);
            // Tout près de la surface suffit : un contact qui tremble ne change pas la longueur.
            let near = 1.3 * self.laws[usize::from(s.law)].radius;
            let on = |t: &Touch, p: DVec3| t.normal.dot(p - t.point()) < near;
            for t in a.iter().flatten().filter(|t| on(t, p)) {
                if let Some(u) = b.iter().flatten().find(|u| u.key == t.key && on(u, q)) {
                    let half = 0.5 * t.normal.angle_between(u.normal);
                    if (1e-3..0.6).contains(&half) {
                        s.arc = half / half.sin();
                    }
                }
            }
        }
    }

    /// Un solide qui va à `speed` peut-il rencontrer la corde pendant un pas de `h` secondes ?
    #[must_use]
    pub fn meets(&self, solid: &Solid, speed: DVec3, h: f64) -> bool {
        let radius = self.laws[0].radius;
        self.segments.iter().any(|s| {
            let [a, b] = s.ends.map(|e| &self.nodes[e as usize]);
            let quick = (a.velocity - speed)
                .length()
                .max((b.velocity - speed).length());
            let far = reach(radius, quick, h) + 0.01;
            let (low, high) = (a.at.min(b.at) - far, a.at.max(b.at) + far);
            solid.low.cmple(high).all() && solid.high.cmpge(low).all()
        })
    }

    /// Chemin (m) parcouru au plus en `h` secondes par un point près d'un solide, par rapport à lui.
    /// Au-delà de quelques centimètres, le pas doit être coupé pour bien contourner les arêtes.
    #[must_use]
    pub fn haste(&self, solids: &[Solid], bodies: &[Body], (h, now): (f64, f64)) -> f64 {
        let mut most = 0.0_f64;
        for s in &self.segments {
            let [a, b] = s.ends.map(|e| &self.nodes[e as usize]);
            let (low, high) = (a.at.min(b.at), a.at.max(b.at));
            for solid in solids {
                let speed = speed_of(solid, bodies, a.at.midpoint(b.at), now);
                let [p, q] = [a, b].map(|n| (n.velocity - speed) * h);
                let far = p.length().max(q.length());
                if far <= most {
                    continue;
                }
                let low = low.min(low + p.min(q)) - 0.05 - speed.length() * now;
                let high = high.max(high + p.max(q)) + 0.05 + speed.length() * now;
                if solid.low.cmple(high).all() && solid.high.cmpge(low).all() {
                    most = far;
                }
            }
        }
        most
    }

    /// Points de chaque bout cachés dans l'objet où la corde est attachée : (solide, premier point
    /// visible, dernier point visible).
    fn hidden(
        &self,
        solids: &[Solid],
        poses: &[se_physics::rapier3d::prelude::Pose],
        skip: [Option<u64>; 2],
    ) -> Vec<(usize, usize, usize)> {
        let last = self.nodes.len() - 1;
        let mut out = Vec::new();
        for (k, solid) in solids.iter().enumerate() {
            if !skip.contains(&Some(solid.owner)) {
                continue;
            }
            let radius = self.laws[0].radius;
            let inside = |n: &Node| {
                solid
                    .nearest(&poses[k], n.at, DVec3::ZERO)
                    .is_none_or(|p| p.distance < radius)
            };
            let first = if skip[0] == Some(solid.owner) {
                1 + self.nodes[1..].iter().take_while(|n| inside(n)).count()
            } else {
                0
            };
            let end = if skip[1] == Some(solid.owner) && first < last {
                let back = self.nodes[first..last].iter().rev();
                // Toute la corde peut être posée contre cet objet : il lui reste un point.
                (last - 1).saturating_sub(back.take_while(|n| inside(n)).count())
            } else {
                last
            };
            out.push((k, first, end));
        }
        out
    }

    fn look(
        &mut self,
        solids: &[Solid],
        bodies: &[Body],
        poses: &[se_physics::rapier3d::prelude::Pose],
        (h, now): (f64, f64),
        hidden: &[(usize, usize, usize)],
    ) {
        for (i, node) in self.nodes.iter_mut().enumerate() {
            let radius = self.laws[0].radius;
            let near = |solid: &Solid| {
                let speed = speed_of(solid, bodies, node.at, now);
                let far = reach(radius, (node.velocity - speed).length(), h);
                let close = solid.within(node.at, far + speed.length() * (now + h));
                close.then_some((speed, far))
            };
            let seen = |k: usize| !hidden.iter().any(|x| x.0 == k && !(x.1..=x.2).contains(&i));
            if !(solids.iter().enumerate()).any(|(k, solid)| seen(k) && near(solid).is_some()) {
                // Le cas courant : rien autour.
                node.touch.iter_mut().for_each(|t| *t = None);
                continue;
            }
            let old = node.touch;
            let mut found: [Option<(f64, Touch)>; TOUCHES] = [None; TOUCHES];
            for (k, solid) in solids.iter().enumerate() {
                let Some((speed, far)) = near(solid).filter(|_| seen(k)) else {
                    continue;
                };
                let before = old.iter().flatten().find(|t| t.key == solid.key);
                let side = before.map_or(DVec3::ZERO, |t| t.normal);
                let Some(mut near) = solid.nearest(&poses[k], node.at, side) else {
                    continue;
                };
                if let Some(t) = before.filter(|t| t.push > 0.0 && near.distance < 0.0)
                    && near.normal.dot(t.normal) < 0.0
                {
                    // Trop enfoncé : la surface la plus proche serait celle d'en face.
                    let point = t.point() + speed * h;
                    let distance = t.normal.dot(node.at - point);
                    near = Near {
                        point,
                        normal: t.normal,
                        distance,
                    };
                }
                if near.distance > far {
                    continue;
                }
                let mut touch = Touch::new(solid.key, k as u32, near.point, near.normal);
                if let Some(b) = before {
                    touch.follow(b);
                }
                let closing = (speed - node.velocity).dot(near.normal).max(0.0);
                let due = 0.5 * radius + 2.0 * closing * h;
                touch.rise(before, (radius - near.distance, due), h);
                // Les plus proches d'abord.
                let mut entry = Some((near.distance, touch));
                for slot in &mut found {
                    let closer = match (&entry, &slot) {
                        (Some(e), Some(s)) => e.0 < s.0,
                        (Some(_), None) => true,
                        _ => false,
                    };
                    if closer {
                        std::mem::swap(&mut entry, slot);
                    }
                }
            }
            node.touch = found.map(|f| f.map(|(_, t)| t));
        }
    }

    /// Ajoute les points où un brin rencontre un solide, et ceux qui manquent sur une surface
    /// ronde. Rend `true` s'il y en a.
    fn meet(
        &mut self,
        solids: &[Solid],
        bodies: &[Body],
        poses: &[se_physics::rapier3d::prelude::Pose],
        (h, now): (f64, f64),
        hidden: &[(usize, usize, usize)],
    ) -> bool {
        let radius = self.laws[0].radius;
        let least = 1.2 * radius;
        let mut cuts: Vec<(usize, f64, Option<DVec3>)> = Vec::new();
        for (i, s) in self.segments.iter().enumerate() {
            if s.cut() || self.nodes.len() + cuts.len() >= MOST_TOUCHING {
                continue;
            }
            let (a, b) = (&self.nodes[i], &self.nodes[i + 1]);
            let length = a.at.distance(b.at);
            // Un brin étiré par un choc n'a pas plus de corde à donner.
            if length < 2.0 * least || (length > 1.5 * s.rest && s.rest < 5.0 * least) {
                continue;
            }
            let (low, high) = (a.at.min(b.at), a.at.max(b.at));
            let mut best: Option<(f64, f64, Near)> = None;
            for (k, solid) in solids.iter().enumerate() {
                let middle = a.at.midpoint(b.at);
                let speed = speed_of(solid, bodies, middle, now);
                let quick = (a.velocity - speed)
                    .length()
                    .max((b.velocity - speed).length());
                let far = reach(radius, quick, h);
                let wide = far + speed.length() * (now + h);
                if solid.low.cmpgt(high + wide).any() || solid.high.cmplt(low - wide).any() {
                    continue;
                }
                if hidden.iter().any(|x| x.0 == k && !(x.1..x.2).contains(&i)) {
                    continue;
                }
                let on = |n: &Node| {
                    n.touch
                        .iter()
                        .flatten()
                        .find(|t| t.key == solid.key)
                        .copied()
                };
                let (ta, tb) = (on(a), on(b));
                if let (Some(ta), Some(tb)) = (ta, tb) {
                    // Les deux bouts sont posés : un point de plus seulement si la corde tourne.
                    let pressed = ta.push > 0.0 && tb.push > 0.0;
                    let turn = ta.normal.angle_between(tb.normal);
                    if pressed && turn > 0.02 {
                        let out = (ta.normal + tb.normal).normalize_or(ta.normal);
                        // Relevé du dehors : au coin d'une caisse, c'est l'arête qui répond.
                        let near = solid.nearest(&poses[k], middle + out * length, out);
                        if turn > TURN
                            && let Some(near) = near
                        {
                            let gap = near.normal.dot(middle - near.point);
                            best = Some((0.5, gap, near));
                        }
                        continue;
                    }
                }
                let edge = 2.0 * least / length.min(1.5 * s.rest);
                let faces = |end: &Touch, near: &Near| end.normal.angle_between(near.normal);
                let mut consider = |t: f64, near: Near, limit: f64| {
                    // Brin trop court pour un point de plus.
                    if edge >= 0.5 {
                        return;
                    }
                    // Une arête tout près d'un bout : le point se met aussi près d'elle qu'il peut.
                    let clamped = t.clamp(edge, 1.0 - edge);
                    let (t, near) = if clamped == t {
                        (t, near)
                    } else {
                        let at = a.at.lerp(b.at, clamped);
                        let end = if t < 0.5 { ta } else { tb };
                        match solid.nearest(&poses[k], at, DVec3::ZERO) {
                            // Rien à ajouter si ce bout est déjà posé sur la même face.
                            Some(near) if end.is_none_or(|e| faces(&e, &near) > 0.3) => {
                                (clamped, near)
                            }
                            _ => return,
                        }
                    };
                    if near.distance < limit && best.is_none_or(|b| near.distance < b.1) {
                        best = Some((t, near.distance, near));
                    }
                };
                let pressed = [ta, tb].iter().flatten().any(|t| t.push > 0.0);
                let limit = if pressed { 0.8 } else { 1.2 } * radius;
                let most = limit + quick * h * 1.5;
                if let Some((t, near)) = solid.closest_on(&poses[k], (a.at, b.at), most) {
                    let nearing = (speed - a.velocity.lerp(b.velocity, t)).dot(near.normal);
                    consider(t, near, limit + nearing.max(0.0) * h * 1.5);
                }
                // Là où le brin sera à la fin du pas : un coup de fouet traverserait entre deux.
                if quick * h > radius {
                    let [p, q] = [a, b].map(|n| n.at + (n.velocity - speed) * h);
                    if let Some((t, there)) = solid.closest_on(&poses[k], (p, q), limit)
                        && there.distance < limit
                        && let Some(near) =
                            solid.nearest(&poses[k], a.at.lerp(b.at, t), DVec3::ZERO)
                    {
                        consider(t, near, f64::MAX);
                    }
                }
            }
            if let Some((t, distance, near)) = best {
                // Déjà enfoncé de peu : le point naît sur la surface.
                let at = a.at.lerp(b.at, t);
                let lift = (distance < radius && radius - distance < 0.2 * length)
                    .then(|| at + near.normal * (radius - distance));
                cuts.push((i, t, lift));
            }
        }
        for (i, t, at) in cuts.iter().rev() {
            self.split(*i, *t, *at);
        }
        !cuts.is_empty()
    }

    /// Ajoute un point au milieu du brin `i`, à la part `t`. `at` : sa place, sur le trait sinon.
    /// Appeler [`Chain::renew`] ensuite.
    pub fn split(&mut self, i: usize, t: f64, at: Option<DVec3>) {
        let mut node = Node::between(&self.nodes[i], &self.nodes[i + 1], t);
        // Il reçoit la même force normale que ses voisins, pour ne pas lâcher d'un coup.
        for touch in self.nodes[i].touch.iter().flatten() {
            let mut other = self.nodes[i + 1].touch.iter().flatten();
            if let Some(o) = other.rfind(|o| o.key == touch.key) {
                let mut mean = *touch;
                mean.push = 0.5 * (touch.push + o.push);
                mean.rub = 0.5 * (touch.rub + o.rub);
                if let Some(slot) = node.touch.iter_mut().find(|s| s.is_none()) {
                    *slot = Some(mean);
                }
            }
        }
        if let Some(at) = at {
            node.at = at;
        }
        self.nodes.insert(i + 1, node);
        let old = self.segments[i];
        self.segments[i].rest = old.rest * t;
        self.segments.insert(
            i + 1,
            Segment {
                rest: old.rest * (1.0 - t),
                ..old
            },
        );
    }

    /// Retire le point `i` (ni le premier, ni le dernier). Appeler [`Chain::renew`] ensuite.
    pub fn merge(&mut self, i: usize) {
        self.nodes.remove(i);
        let gone = self.segments.remove(i);
        let kept = &mut self.segments[i - 1];
        kept.whole = kept.whole.min(gone.whole);
        kept.rest += gone.rest;
        kept.tension = 0.5 * (kept.tension + gone.tension);
    }

    /// Ajuste le nombre de points à la finesse `grain`. Rend `true` si quelque chose a changé.
    pub fn refine(&mut self, grain: Grain) -> bool {
        if !self.line {
            return false;
        }
        let mut changed = false;
        let mut i = 0;
        while i < self.segments.len() {
            let s = &self.segments[i];
            if s.rest > 1.5 * grain.longest && !s.cut() && self.nodes.len() < MOST_NODES {
                self.split(i, 0.5, None);
                changed = true;
                continue;
            }
            i += 1;
        }
        changed |= self.round_off(grain);
        let mut i = 1;
        while i + 1 < self.nodes.len() {
            if self.useless(i, grain) {
                self.merge(i);
                changed = true;
                // Pas deux voisins du même coup.
            }
            i += 1;
        }
        // En dernier : ses points neufs, encore presque alignés, seraient repris aussitôt.
        changed |= self.coil(grain);
        if changed {
            self.renew();
        }
        changed
    }

    /// Une corde qui tombe de bout sur le sol ne s'y empile pas sur elle-même : elle flambe et se
    /// love. Le brin qui arrive est coupé juste au-dessus du sol, et son nouveau point part de côté
    /// aussi vite que la corde descend, en tournant d'un tour de boucle à l'autre.
    fn coil(&mut self, grain: Grain) -> bool {
        let mut changed = false;
        let mut arc = 0.0;
        let mut i = 0;
        while i < self.segments.len() && self.nodes.len() < COILED {
            let s = &self.segments[i];
            let (rest, radius) = (s.rest, self.laws[usize::from(s.law)].radius);
            let loops = (COIL * radius).max(grain.shortest);
            let [a, b] = [&self.nodes[i], &self.nodes[i + 1]];
            let way = b.at - a.at;
            let along = way.normalize_or_zero();
            let closing = (a.velocity - b.velocity).dot(along);
            let down = [a, b].map(|n| n.touches() || n.crossed);
            // Dressé au-dessus de son appui : une corde qui retombe de part et d'autre d'une barre
            // ne se love pas.
            let (steep, under) = if down[0] { (along.y, a) } else { (-along.y, b) };
            // Sur son tas : des points proches y touchent déjà le sol.
            let piled = || {
                let near = |n: &Node| n.touches() && n.at.distance(under.at) < loops;
                under.touches() || self.nodes.iter().any(near)
            };
            if !s.cut()
                && rest > 1.5 * loops
                && closing > LANDING
                && (0.5..1.0).contains(&(way.length() / rest))
                && down[0] != down[1]
                && steep > UPRIGHT
                && piled()
            {
                let t = if down[0] { loops } else { rest - loops } / rest;
                let side = along.any_orthonormal_vector();
                let turn = (arc + t * rest) / loops;
                let aside = side * turn.cos() + along.cross(side) * turn.sin();
                self.split(i, t, None);
                let node = &mut self.nodes[i + 1];
                node.at += aside * (0.5 * radius);
                node.velocity += aside * closing;
                node.fresh = true;
                changed = true;
                arc += t * rest;
                i += 1;
            }
            arc += self.segments[i].rest;
            i += 1;
        }
        if changed {
            self.renew();
        }
        changed
    }

    /// Coupe les brins de part et d'autre d'un angle trop vif pour une corde qui pend.
    fn round_off(&mut self, grain: Grain) -> bool {
        let mut cuts = Vec::new();
        for i in 1..self.nodes.len() - 1 {
            let [a, b, c] = [i - 1, i, i + 1].map(|k| &self.nodes[k]);
            let (before, after) = (&self.segments[i - 1], &self.segments[i]);
            if b.crossed || b.touches() || before.cut() || after.cut() {
                continue;
            }
            let (p, q) = (b.at - a.at, c.at - b.at);
            if p.dot(q) > SHARP * p.length() * q.length() {
                continue;
            }
            for (k, s) in [(i - 1, before), (i, after)] {
                if s.rest > 2.0 * grain.shortest && cuts.last() != Some(&k) {
                    cuts.push(k);
                }
            }
        }
        if self.nodes.len() + cuts.len() > MOST_NODES {
            return false;
        }
        for k in cuts.iter().rev() {
            self.split(*k, 0.5, None);
        }
        if !cuts.is_empty() {
            self.renew();
        }
        !cuts.is_empty()
    }

    fn useless(&self, i: usize, grain: Grain) -> bool {
        let node = &self.nodes[i];
        let (before, after) = (&self.segments[i - 1], &self.segments[i]);
        let together = before.rest + after.rest;
        if node.held
            || node.crossed
            || before.cut()
            || after.cut()
            || before.whole != after.whole
            || together > grain.longest
        {
            return false;
        }
        let (a, b) = (&self.nodes[i - 1], &self.nodes[i + 1]);
        if node.touches() {
            // Sur une surface : ses deux voisins y sont aussi, presque du même côté.
            return node
                .touch
                .iter()
                .flatten()
                .filter(|t| t.push > 0.0)
                .all(|t| {
                    let on = |n: &Node| {
                        n.touch
                            .iter()
                            .flatten()
                            .find(|u| u.key == t.key && u.push > 0.0)
                            .map(|u| u.normal)
                    };
                    matches!((on(a), on(b)), (Some(p), Some(q)) if p.angle_between(q) < FLAT)
                });
        }
        if node.touch.iter().any(Option::is_some) {
            return false;
        }
        let (p, q) = (a.at.distance(node.at), node.at.distance(b.at));
        let shorter = (p + q - a.at.distance(b.at)) / together;
        let law = &self.laws[usize::from(before.law)];
        let strain = 0.5 * (before.tension + after.tension) / law.stretch;
        // Écart au trait qui joint ses voisins : invisible, il ne vaut pas un point de plus.
        let line = b.at - a.at;
        let off = (node.at - a.at).cross(line).length() / line.length().max(1e-9);
        if off < STRAIGHT * law.radius
            && line.dot(node.at - a.at) > 0.0
            && line.dot(b.at - node.at) > 0.0
        {
            return true;
        }
        shorter < SHORTER.min(LOOSER * strain).max(1e-9) || (strain == 0.0 && shorter < SHORTER)
    }

    /// Déroule (`metres` > 0) ou enroule la corde par son premier bout.
    pub fn feed(&mut self, metres: f64, grain: Grain) {
        if !self.line || self.segments.is_empty() {
            return;
        }
        let least = (0.2 * grain.longest).max(4.0 * self.laws[0].radius);
        let first = &mut self.segments[0];
        first.rest = (first.rest + metres).max(1e-4);
        let clear = |n: &Node| !n.held && n.touch.iter().all(Option::is_none);
        if metres < 0.0
            && self.segments[0].rest < least
            && self.nodes.len() > 3
            && clear(&self.nodes[1])
        {
            self.merge(1);
        }
        self.renew();
    }

    /// Une attache déplacée d'un coup (objet posé ailleurs à la main) emporte son bout de corde :
    /// tiré jusqu'à elle en un seul pas, il la repousserait comme un boulet.
    pub(crate) fn follow_jump(&mut self, end: usize, hold: DVec3) {
        let n = if end == 0 { 0 } else { self.nodes.len() - 1 };
        let node = &mut self.nodes[n];
        if node.at.distance(hold) > JUMP {
            (node.at, node.velocity, node.fresh) = (hold, DVec3::ZERO, true);
        }
    }

    /// Ses deux attaches sont-elles si loin l'une de l'autre qu'elle a forcément cassé (objet déplacé
    /// à la main, choc énorme) ?
    pub(crate) fn is_torn(&self, [a, b]: [DVec3; 2]) -> bool {
        a.distance(b) > self.rest() * (1.0 + self.laws[0].longest_strain())
            && !self.segments.iter().any(Segment::cut)
    }

    /// Fait lâcher le bout le plus étiré, sans attendre d'équilibre.
    pub(crate) fn tear(&mut self, [a, b]: [DVec3; 2]) {
        let last = self.segments.len() - 1;
        let gaps = [
            a.distance(self.nodes[0].at),
            b.distance(self.nodes[last + 1].at),
        ];
        let torn = if gaps[0] > gaps[1] { 0 } else { last };
        self.segments[torn].whole = 0.0;
        for s in &mut self.segments {
            s.tension = 0.0;
        }
        self.renew();
    }

    /// Ce brin est-il étiré bien au-delà de sa rupture, et de plus d'une largeur de main ? Sa place
    /// le dit, même quand l'équilibre n'a pas été trouvé.
    fn overdrawn(&self, s: &Segment) -> bool {
        let [a, b] = s.ends.map(|e| self.nodes[e as usize].at);
        let most = 1.0 + 2.0 * self.laws[usize::from(s.law)].longest_strain();
        let length = a.distance(b);
        !s.cut() && length > s.rest * most && length - s.rest > HAND
    }

    /// Un brin au moins est-il étiré bien au-delà de sa rupture ?
    pub(crate) fn is_stretched(&self) -> bool {
        self.segments.iter().any(|s| self.overdrawn(s))
    }

    /// Fait lâcher ces brins. Rend `true` s'il y en a.
    pub(crate) fn tear_stretched(&mut self) -> bool {
        let torn: Vec<usize> = (0..self.segments.len())
            .filter(|i| self.overdrawn(&self.segments[*i]))
            .collect();
        for i in &torn {
            (self.segments[*i].whole, self.segments[*i].tension) = (0.0, 0.0);
        }
        if !torn.is_empty() {
            self.renew();
        }
        !torn.is_empty()
    }

    /// Tire `share` fois moins fort, ou de nouveau comme avant avec l'inverse.
    pub(crate) fn soften(&mut self, share: f64) {
        for s in &mut self.segments {
            s.whole *= share;
        }
    }

    /// Fait lâcher les brins trop tendus, un à un, et use ceux qui frottent. Rend la place (rang
    /// de brin) d'une coupure faite pendant ce pas.
    pub fn wear(&mut self) -> Option<usize> {
        let mut cut = None;
        let mut weaker = false;
        for i in 0..self.nodes.len() {
            let node = &self.nodes[i];
            let mut work = 0.0;
            for t in node.touch.iter().flatten().filter(|t| t.slips) {
                work += t.rub.length() * t.slide();
            }
            if work <= 0.0 || !self.line {
                continue;
            }
            let near = [i.checked_sub(1), (i < self.segments.len()).then_some(i)];
            for k in near.into_iter().flatten() {
                let s = &mut self.segments[k];
                let law = &self.laws[usize::from(s.law)];
                let length = s.rest.min(8.0 * law.radius);
                let lost = 0.5 * law.wear * work / (law.section * length);
                if lost > 0.0 && !s.cut() {
                    s.whole = (s.whole - lost).max(0.0);
                    weaker |= s.cut();
                    cut = cut.or(s.cut().then_some(k));
                }
            }
        }
        for (i, s) in self.segments.iter_mut().enumerate() {
            let law = &self.laws[usize::from(s.law)];
            if s.cut() || law.rigid || s.tension <= law.strength * s.whole * 0.99 {
                continue;
            }
            // Un brin lâche : les autres portent davantage, et suivent.
            s.whole -= 1.0 / law.strands;
            weaker = true;
            if s.whole < 0.5 / law.strands {
                s.whole = 0.0;
                cut = Some(i);
            }
        }
        if weaker {
            self.renew();
        }
        cut
    }
}
