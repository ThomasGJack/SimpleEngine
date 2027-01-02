//! Le calcul d'une machine : des rotations liées par des dents, des courroies et de l'huile.
//!
//! Les pièces reliées sans jeu (dents, arbre, chaîne) forment un groupe : une seule inconnue, quel
//! que soit leur nombre. Ce qui peut glisser ou céder (courroie, frein, butée, huile) relie les
//! groupes par une équation dont l'effort est borné. Les pertes se comptent dent par dent, dans le
//! sens où passe la puissance.
//!
//! Unités : radians, mètres, newtons, newtons-mètres. Un effort et la vitesse du même nœud se
//! multiplient toujours en watts.

/// Passages au plus pour trouver le sens de chaque perte et les liens qui cèdent.
const ROUNDS: usize = 24;
/// Un nœud qui tourne moins vite que cela (rad/s) est à l'arrêt.
pub const STILL: f64 = 1e-7;

/// Effort d'une source ou d'une charge : `push − drag × vitesse`, tenu entre `low` et `high`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    /// Effort à l'arrêt.
    pub push: f64,
    /// Ce qu'il perd par unité de vitesse.
    pub drag: f64,
    /// Effort le plus bas.
    pub low: f64,
    /// Effort le plus haut.
    pub high: f64,
}

impl Curve {
    /// Rien.
    pub const NONE: Self = Self {
        push: 0.0,
        drag: 0.0,
        low: f64::NEG_INFINITY,
        high: f64::INFINITY,
    };

    /// Effort à la vitesse `w`.
    #[must_use]
    pub fn at(&self, w: f64) -> f64 {
        (self.push - self.drag * w).max(self.low).min(self.high)
    }

    fn side(&self, w: f64) -> i8 {
        let raw = self.push - self.drag * w;
        i8::from(raw > self.high) - i8::from(raw < self.low)
    }

    /// Droite en vigueur : effort à l'arrêt et pente.
    fn line(&self, side: i8) -> (f64, f64) {
        match side {
            1 => (self.high, 0.0),
            -1 => (self.low, 0.0),
            _ => (self.push, self.drag),
        }
    }
}

/// Une chose qui tourne ou coulisse.
#[derive(Debug, Clone)]
pub struct Node {
    /// Son groupe.
    pub group: usize,
    /// Vitesse pour une unité de vitesse du groupe.
    pub ratio: f64,
    /// Nœud qui le relie à la tête du groupe ; `None` : c'est la tête.
    pub parent: Option<usize>,
    /// Part transmise quand ce nœud mène son parent ; négative ou nulle : il ne peut pas.
    pub up: f64,
    /// Part transmise quand le parent le mène.
    pub down: f64,
    /// Inertie (kg·m²) ou masse (kg).
    pub inertia: f64,
    /// Inertie de ce qu'il emmène hors de la machine.
    pub extra: f64,
    /// Source, charge ou freinage visqueux.
    pub curve: Curve,
    /// Frottement sec, ou outil qui résiste toujours autant.
    pub dry: f64,
    /// Effort constant venu du dehors : une corde, un objet poussé.
    pub pull: f64,
    /// Effort que le lien vers le parent supporte.
    pub limit: f64,
    /// Effort passé dans ce lien au dernier pas, vu de ce nœud (positif : il pousse son parent).
    pub through: f64,
    /// Perte dans ce lien au dernier pas (J).
    pub lost: f64,
    /// Effort de `curve` et de `dry` au dernier pas.
    pub effort: [f64; 2],
    way_up: bool,
    side: i8,
    pass: f64,
    weight: f64,
}

impl Node {
    /// Tête d'un groupe.
    #[must_use]
    pub fn new(group: usize, inertia: f64) -> Self {
        Self {
            group,
            ratio: 1.0,
            parent: None,
            up: 1.0,
            down: 1.0,
            inertia,
            extra: 0.0,
            curve: Curve::NONE,
            dry: 0.0,
            pull: 0.0,
            limit: f64::INFINITY,
            through: 0.0,
            lost: 0.0,
            effort: [0.0; 2],
            way_up: true,
            side: 0,
            pass: 1.0,
            weight: 1.0,
        }
    }
}

/// Une rotation indépendante.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Group {
    /// Angle (rad) ou place (m) de sa tête.
    pub angle: f64,
    /// Vitesse.
    pub speed: f64,
    /// Vitesse moyenne du dernier pas : celle qui a fait avancer `angle`.
    pub mean: f64,
    /// Bloquée : deux chemins lui demandent deux vitesses différentes.
    pub jammed: bool,
    pub(crate) way: f64,
    pub(crate) held: bool,
}

/// Bout d'un lien borné : nœud, part de sa vitesse, et part de l'effort transmise quand il reçoit.
#[derive(Debug, Clone, Copy)]
pub struct Arm {
    /// Nœud.
    pub node: usize,
    /// Coefficient.
    pub arm: f64,
    /// Part de l'effort qui arrive quand ce bout reçoit la puissance.
    pub yields: f64,
    /// Effort qu'il fournit pour un effort demandé, quand il la donne.
    pub costs: f64,
}

impl Arm {
    /// Bout sans perte.
    #[must_use]
    pub fn new(node: usize, arm: f64) -> Self {
        Self::with(node, arm, 1.0)
    }

    /// Bout de rendement `yields` dans les deux sens.
    #[must_use]
    pub fn with(node: usize, arm: f64, yields: f64) -> Self {
        Self {
            node,
            arm,
            yields,
            costs: 1.0 / yields,
        }
    }
}

/// Lien borné : `Σ bras × vitesse + mou × effort = visée`, avec un effort entre `low` et `high`.
/// L'effort `force` agit sur chaque nœud multiplié par son bras.
#[derive(Debug, Clone)]
pub struct Row {
    /// Bouts.
    pub arms: Vec<Arm>,
    /// Vitesse visée.
    pub aim: f64,
    /// Glissement par unité d'effort (fuite d'huile).
    pub soft: f64,
    /// Effort le plus bas.
    pub low: f64,
    /// Effort le plus haut.
    pub high: f64,
    /// En service.
    pub on: bool,
    /// Effort du dernier pas.
    pub force: f64,
    /// Glissement du dernier pas (somme des bras fois les vitesses moyennes).
    pub slip: f64,
    /// Perte du dernier pas (J).
    pub lost: f64,
    side: i8,
    /// Signe de l'effort retenu pour compter les pertes.
    pushes: bool,
}

impl Row {
    /// Au repos contre une de ses bornes : -1 la basse, 1 la haute, 0 ni l'une ni l'autre.
    pub(crate) fn rest_on(&mut self, side: i8) {
        self.side = side;
    }

    /// Tenu à sa borne haute (1) ou basse (-1) : il cède.
    #[must_use]
    pub fn yields(&self) -> i8 {
        if self.on { self.side } else { 0 }
    }

    /// Lien sans mou, en service.
    #[must_use]
    pub fn new(arms: Vec<Arm>, low: f64, high: f64) -> Self {
        Self {
            arms,
            aim: 0.0,
            soft: 0.0,
            low,
            high,
            on: true,
            force: 0.0,
            slip: 0.0,
            lost: 0.0,
            side: 0,
            pushes: true,
        }
    }
}

/// Énergies d'un pas (J).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tally {
    /// Fournie aux nœuds par leurs courbes (sources positives).
    pub given: f64,
    /// Prise aux nœuds par leurs courbes (charges, positive).
    pub taken: f64,
    /// Perdue dans les dents et les liens.
    pub lost: f64,
    /// Prise par le frottement sec et les outils.
    pub dry: f64,
    /// Mouvement perdu quand tout s'arrête net sur son frottement.
    pub stuck: f64,
    /// Variation de l'énergie de mouvement.
    pub moving: f64,
}

/// Une machine prête à calculer.
#[derive(Debug, Clone, Default)]
pub struct Train {
    /// Nœuds, un parent toujours avant ses enfants.
    pub nodes: Vec<Node>,
    /// Groupes.
    pub groups: Vec<Group>,
    /// Liens bornés.
    pub rows: Vec<Row>,
    scratch: Scratch,
}

#[derive(Debug, Clone, Default)]
struct Scratch {
    /// Par groupe : effort et résistance.
    sums: Vec<[f64; 2]>,
    /// Par groupe : vitesse trouvée.
    next: Vec<f64>,
    /// Effort reçu par chaque nœud de ses enfants et de lui-même.
    flow: Vec<f64>,
    /// Effort des liens bornés sur chaque nœud.
    pulls: Vec<f64>,
    /// Système des liens bornés libres.
    matrix: Vec<f64>,
    right: Vec<f64>,
    free: Vec<usize>,
}

impl Train {
    /// Vitesse d'un nœud.
    #[must_use]
    pub fn speed(&self, node: usize) -> f64 {
        let n = &self.nodes[node];
        n.ratio * self.groups[n.group].speed
    }

    /// Inertie d'un groupe, vue de sa tête.
    #[must_use]
    pub fn inertia(&self, group: usize) -> f64 {
        self.nodes
            .iter()
            .filter(|n| n.group == group)
            .map(|n| (n.inertia + n.extra) * n.ratio * n.ratio)
            .sum()
    }

    /// Énergie de mouvement (J).
    #[must_use]
    pub fn energy(&self) -> f64 {
        self.nodes
            .iter()
            .map(|n| 0.5 * (n.inertia + n.extra) * (n.ratio * self.groups[n.group].speed).powi(2))
            .sum()
    }

    /// Avance de `h` secondes.
    pub fn step(&mut self, h: f64) -> Tally {
        for g in &mut self.groups {
            g.held = g.jammed;
            g.way = if g.speed.abs() > STILL {
                g.speed.signum()
            } else {
                0.0
            };
        }
        // À l'arrêt, un premier calcul sans perte dit dans quel sens la machine veut partir.
        if self.groups.iter().any(|g| g.way == 0.0 && !g.jammed) {
            self.settle(h);
            for (g, next) in self.groups.iter_mut().zip(&self.scratch.next) {
                if g.way == 0.0 && !g.jammed {
                    g.way = if next.abs() > STILL {
                        next.signum()
                    } else {
                        g.held = true;
                        1.0
                    };
                }
            }
        }
        // Le frottement arrête, il ne fait jamais repartir dans l'autre sens.
        for _ in 0..=self.groups.len() {
            self.settle(h);
            let mut changed = false;
            for (i, g) in self.groups.iter_mut().enumerate() {
                if !g.held && self.scratch.next[i] * g.way < 0.0 {
                    let rubs = self
                        .nodes
                        .iter()
                        .any(|n| n.group == i && (n.dry > 0.0 || n.up < 1.0 || n.down < 1.0));
                    if rubs {
                        g.held = true;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        self.accept(h)
    }

    /// Cherche les vitesses de la fin du pas pour les sens de perte et les liens cédés, jusqu'à ce
    /// que plus rien ne change.
    fn settle(&mut self, h: f64) {
        for _ in 0..ROUNDS {
            self.weigh(h);
            self.solve();
            if !self.review(h) {
                return;
            }
        }
    }

    /// Ramène tous les efforts à la tête de leur groupe.
    fn weigh(&mut self, h: f64) {
        let s = &mut self.scratch;
        s.sums.clear();
        s.sums.resize(self.groups.len(), [0.0; 2]);
        for i in 0..self.nodes.len() {
            let above = self.nodes[i].parent.map_or(1.0, |p| self.nodes[p].weight);
            let n = &mut self.nodes[i];
            let g = &self.groups[n.group];
            n.pass = match (n.parent, g.way == 0.0) {
                (None, _) | (_, true) => 1.0,
                // Une vis trop plate absorbe tout ce qui veut la mener.
                _ if n.way_up => n.up.max(0.0),
                _ => 1.0 / n.down,
            };
            n.weight = above * n.pass;
            let (push, drag) = n.curve.line(n.side);
            let k = n.ratio;
            let j = (n.inertia + n.extra) * k * k / h;
            let sum = &mut s.sums[n.group];
            sum[0] += n.weight * (k * (push + n.pull) + j * g.speed - g.way * n.dry * k.abs());
            sum[1] += n.weight * (k * k * drag + j);
        }
    }

    /// Bras d'un bout : (sur la vitesse du groupe, sur l'effort ramené à la tête).
    fn lever(&self, row: &Row, arm: &Arm) -> (f64, f64) {
        let n = &self.nodes[arm.node];
        let c = arm.arm * n.ratio;
        let way = self.groups[n.group].way;
        let t = if way == 0.0 {
            1.0
        } else if (c * way > 0.0) == row.pushes {
            arm.yields
        } else {
            arm.costs
        };
        (c, n.weight * c * t)
    }

    /// Effort d'un bout sur sa propre pièce. Derrière une vis qui se bloque, plus rien ne pèse à
    /// la tête, mais la pièce le sent toujours.
    fn own(&self, row: &Row, arm: &Arm) -> f64 {
        let n = &self.nodes[arm.node];
        let c = arm.arm * n.ratio;
        let way = self.groups[n.group].way;
        if way == 0.0 {
            c
        } else if (c * way > 0.0) == row.pushes {
            c * arm.yields
        } else {
            c * arm.costs
        }
    }

    fn solve(&mut self) {
        let mut s = std::mem::take(&mut self.scratch);
        let speed = |sums: &[[f64; 2]], g: usize| -> f64 {
            if self.groups[g].held || sums[g][1].abs() < 1e-300 {
                0.0
            } else {
                sums[g][0] / sums[g][1]
            }
        };
        s.free.clear();
        for (i, r) in self.rows.iter().enumerate() {
            if !r.on {
                continue;
            }
            match r.side {
                0 => s.free.push(i),
                side => {
                    let force = if side > 0 { r.high } else { r.low };
                    for a in &r.arms {
                        let (_, t) = self.lever(r, a);
                        s.sums[self.nodes[a.node].group][0] += t * force;
                    }
                }
            }
        }
        let m = s.free.len();
        s.matrix.clear();
        s.matrix.resize(m * m, 0.0);
        s.right.clear();
        for (x, i) in s.free.iter().enumerate() {
            let r = &self.rows[*i];
            let mut aim = r.aim;
            for a in &r.arms {
                let g = self.nodes[a.node].group;
                let (c, _) = self.lever(r, a);
                aim -= c * speed(&s.sums, g);
                if self.groups[g].held {
                    continue;
                }
                for (y, k) in s.free.iter().enumerate() {
                    let other = &self.rows[*k];
                    for b in &other.arms {
                        if self.nodes[b.node].group == g {
                            s.matrix[x * m + y] += c * self.lever(other, b).1 / s.sums[g][1];
                        }
                    }
                }
            }
            // Un rien de souplesse : deux courroies parallèles se partagent l'effort.
            let own = s.matrix[x * m + x].abs();
            s.matrix[x * m + x] += r.soft + 1e-9 * own + 1e-15;
            s.right.push(aim);
        }
        gauss(&mut s.matrix, &mut s.right);
        for (x, i) in s.free.iter().enumerate() {
            self.rows[*i].force = s.right[x];
        }
        for r in &mut self.rows {
            r.force = match (r.on, r.side) {
                (false, _) => 0.0,
                (_, 0) => r.force,
                (_, side) => {
                    if side > 0 {
                        r.high
                    } else {
                        r.low
                    }
                }
            };
        }
        for i in &s.free {
            let r = &self.rows[*i];
            for a in &r.arms {
                let (_, t) = self.lever(r, a);
                s.sums[self.nodes[a.node].group][0] += t * r.force;
            }
        }
        s.next.clear();
        for g in 0..self.groups.len() {
            let v = speed(&s.sums, g);
            s.next.push(v);
        }
        self.scratch = s;
    }

    /// Relève les efforts et corrige les choix. `true` : au moins un a changé.
    fn review(&mut self, h: f64) -> bool {
        let mut s = std::mem::take(&mut self.scratch);
        let mut changed = false;
        s.pulls.clear();
        s.pulls.resize(self.nodes.len(), 0.0);
        // Un seul lien change d'état par passage : le plus en faute.
        let mut worst = (0.0, None);
        for (i, r) in self.rows.iter().enumerate() {
            if !r.on {
                continue;
            }
            let mut slip = -r.aim + r.soft * r.force;
            for a in &r.arms {
                let n = &self.nodes[a.node];
                slip += a.arm * n.ratio * s.next[n.group];
                s.pulls[a.node] += self.own(r, a) * r.force;
            }
            // Une faute se compare à la taille de ce qui est en jeu, vitesse ou effort.
            let over = |most: f64| (r.force - most).abs() / (r.force.abs() + most.abs());
            let scale: f64 = (r.arms.iter())
                .map(|a| {
                    let n = &self.nodes[a.node];
                    (a.arm * n.ratio).abs() * (s.next[n.group].abs() + STILL)
                })
                .sum::<f64>()
                + r.aim.abs()
                + 1e-300;
            let (fault, side) = match r.side {
                0 if r.force > r.high => (over(r.high), 1),
                0 if r.force < r.low => (over(r.low), -1),
                // Tenu au maximum alors qu'il faudrait moins pousser : il ne cède plus.
                1 if slip > 0.0 => (slip / scale, 0),
                -1 if slip < 0.0 => (-slip / scale, 0),
                _ => continue,
            };
            if fault > worst.0 {
                worst = (fault, Some((i, side)));
            }
        }
        for r in &mut self.rows {
            let pushes = r.force > 0.0;
            if r.on && pushes != r.pushes && r.force.abs() > 1e-12 {
                r.pushes = pushes;
                changed |= r.arms.iter().any(|a| a.yields < 1.0);
            }
        }
        if let (fault, Some((i, side))) = worst
            && fault > 1e-9
        {
            self.rows[i].side = side;
            changed = true;
        }
        s.flow.clear();
        s.flow.extend_from_slice(&s.pulls);
        for i in (0..self.nodes.len()).rev() {
            let n = &mut self.nodes[i];
            let g = &self.groups[n.group];
            let (k, w) = (n.ratio, s.next[n.group]);
            let mut side = n.curve.side(k * w);
            if side * n.side < 0 {
                // D'une borne à l'autre, on repasse par la pente : sans quoi il oscille sans fin.
                side = 0;
            }
            if side != n.side {
                n.side = side;
                changed = true;
            }
            let (push, drag) = n.curve.line(n.side);
            s.flow[i] += k * (push + n.pull - drag * k * w)
                - (n.inertia + n.extra) * k * k * (w - g.speed) / h
                - g.way * n.dry * k.abs();
            let q = s.flow[i];
            if let Some(p) = n.parent {
                let way_up = q * g.way > 0.0;
                if g.way != 0.0 && !g.held && way_up != n.way_up && q.abs() > 1e-12 {
                    n.way_up = way_up;
                    changed |= (n.up - 1.0).abs() + (n.down - 1.0).abs() > 0.0;
                }
                let pass = n.pass;
                s.flow[p] += pass * q;
            }
        }
        self.scratch = s;
        changed
    }

    /// Retient le pas et fait les comptes.
    fn accept(&mut self, h: f64) -> Tally {
        let mut t = Tally::default();
        for (g, next) in self.groups.iter_mut().zip(&self.scratch.next) {
            g.mean = 0.5 * (g.speed + next);
        }
        for i in 0..self.nodes.len() {
            let q = self.scratch.flow[i];
            let n = &mut self.nodes[i];
            let g = &self.groups[n.group];
            let next = self.scratch.next[n.group];
            let mean = n.ratio * g.mean * h;
            n.effort = [
                n.curve.at(n.ratio * next),
                if g.held {
                    0.0
                } else {
                    g.way * n.ratio.signum() * n.dry
                },
            ];
            let work = n.effort[0] * mean;
            if work > 0.0 {
                t.given += work;
            } else {
                t.taken -= work;
            }
            let work = n.pull * mean;
            if work > 0.0 {
                t.given += work;
            } else {
                t.taken -= work;
            }
            t.dry += n.effort[1] * mean;
            n.through = q / n.ratio.abs().max(1e-12) * n.ratio.signum();
            n.lost = if g.held {
                0.0
            } else {
                (q - n.pass * q) * g.mean * h
            };
            t.lost += n.lost;
            t.moving +=
                0.5 * (n.inertia + n.extra) * n.ratio * n.ratio * (next * next - g.speed * g.speed);
        }
        for i in 0..self.rows.len() {
            let r = &self.rows[i];
            let (mut slip, mut lost) = (0.0, 0.0);
            for a in r.arms.iter().filter(|_| r.on) {
                let n = &self.nodes[a.node];
                let speed = a.arm * n.ratio * self.groups[n.group].mean;
                slip += speed;
                lost -= self.own(r, a) * r.force * self.groups[n.group].mean * h;
            }
            let r = &mut self.rows[i];
            (r.slip, r.lost) = (slip, lost);
            t.lost += lost;
        }
        for (i, next) in self.scratch.next.iter().enumerate() {
            let g = &mut self.groups[i];
            if g.held {
                // Tout ce que le groupe avait encore part dans le frottement qui le tient.
                let j: f64 = (self.nodes.iter())
                    .filter(|n| n.group == i)
                    .map(|n| (n.inertia + n.extra) * n.ratio * n.ratio)
                    .sum();
                let push: f64 = (self.nodes.iter().zip(&self.scratch.pulls))
                    .filter(|(n, _)| n.group == i)
                    .map(|(n, pull)| n.ratio * (n.effort[0] + n.pull) + pull)
                    .sum();
                t.stuck += 0.5 * j * g.speed * g.speed + push * g.mean * h;
            }
            g.speed = *next;
            g.angle += g.mean * h;
        }
        t
    }
}

/// Résout un petit système plein, pivot par pivot. La solution remplace `b`.
fn gauss(a: &mut [f64], b: &mut [f64]) {
    let n = b.len();
    for i in 0..n {
        let pivot = (i..n)
            .max_by(|x, y| a[x * n + i].abs().total_cmp(&a[y * n + i].abs()))
            .unwrap_or(i);
        if a[pivot * n + i].abs() < 1e-300 {
            b[i] = 0.0;
            continue;
        }
        if pivot != i {
            for k in 0..n {
                a.swap(i * n + k, pivot * n + k);
            }
            b.swap(i, pivot);
        }
        for r in i + 1..n {
            let f = a[r * n + i] / a[i * n + i];
            if f != 0.0 {
                for k in i..n {
                    a[r * n + k] -= f * a[i * n + k];
                }
                b[r] -= f * b[i];
            }
        }
    }
    for i in (0..n).rev() {
        if a[i * n + i].abs() < 1e-300 {
            continue;
        }
        for k in i + 1..n {
            b[i] -= a[i * n + k] * b[k];
        }
        b[i] /= a[i * n + i];
    }
}
