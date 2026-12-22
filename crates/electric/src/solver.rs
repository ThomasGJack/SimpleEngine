//! Lois d'Ohm et de Kirchhoff : tensions de tous les nœuds d'un réseau.
//!
//! Chaque élément est une [`Branch`] : un courant `i = g × (Σ aₖ·vₖ + e)`. Une résistance a deux
//! bouts (`a = 1, -1`), une source garde sa résistance interne et sa force électromotrice `e`,
//! un transformateur relie quatre nœuds. La somme des courants à chaque nœud est nulle :
//! `Aᵀ·g·(A·v + e) = 0`, un système symétrique défini positif résolu par une factorisation
//! `L·D·Lᵀ` creuse. Un réseau de distribution est presque un arbre : le calcul y grandit comme
//! le nombre d'appareils.

/// Élément de circuit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Branch {
    /// Nœuds et coefficients ; un coefficient nul est ignoré.
    ends: [(usize, f64); 4],
    /// Conductance (S).
    pub conductance: f64,
    /// Force électromotrice (V), positive quand elle pousse du premier bout vers le second.
    pub emf: f64,
}

impl Branch {
    /// Résistance entre `a` et `b`.
    #[must_use]
    pub fn resistor(a: usize, b: usize, ohms: f64) -> Self {
        Self::source(a, b, 0.0, ohms)
    }

    /// Source de `volts` à vide, borne positive en `plus`, et de résistance interne `ohms`.
    #[must_use]
    pub fn source(plus: usize, minus: usize, volts: f64, ohms: f64) -> Self {
        Self {
            ends: [(plus, 1.0), (minus, -1.0), (0, 0.0), (0, 0.0)],
            conductance: conductance(ohms),
            emf: -volts,
        }
    }

    /// Transformateur : `primary` et `secondary` sont les deux bornes de chaque côté, `ratio` la
    /// tension du primaire divisée par celle du secondaire, `ohms` ses pertes vues du primaire.
    #[must_use]
    pub fn transformer(primary: [usize; 2], secondary: [usize; 2], ratio: f64, ohms: f64) -> Self {
        Self {
            ends: [
                (primary[0], 1.0),
                (primary[1], -1.0),
                (secondary[0], -ratio),
                (secondary[1], ratio),
            ],
            conductance: conductance(ohms),
            emf: 0.0,
        }
    }

    /// Tension entre le premier et le second bout (V).
    #[must_use]
    pub fn volts(&self, nodes: &[f64]) -> f64 {
        nodes[self.ends[0].0] - nodes[self.ends[1].0]
    }

    /// Courant (A) qui traverse l'élément du premier bout vers le second.
    #[must_use]
    pub fn amps(&self, nodes: &[f64]) -> f64 {
        let drop: f64 = self.used().map(|(n, a)| a * nodes[n]).sum();
        self.conductance * (drop + self.emf)
    }

    fn used(&self) -> impl Iterator<Item = (usize, f64)> + '_ {
        self.ends.iter().copied().filter(|(_, a)| *a != 0.0)
    }
}

/// Conductance d'une résistance, bornée : un fil parfait garde 1 µΩ.
fn conductance(ohms: f64) -> f64 {
    1.0 / ohms.max(1e-6)
}

const NONE: usize = usize::MAX;

/// Réseau dont la forme est fixe : changer une valeur ne refait que les nombres.
#[derive(Debug, Clone, Default)]
pub struct Network {
    /// Éléments. Leur nombre et leurs nœuds ne changent qu'avec [`Network::new`].
    pub branches: Vec<Branch>,
    /// Tension de chaque nœud (V), écrite par [`Network::solve`].
    pub volts: Vec<f64>,
    /// Place de chaque nœud dans l'élimination ; `NONE` : nœud à 0 V.
    place: Vec<usize>,
    /// Début de chaque colonne de `L` dans `rows` et `lower`.
    start: Vec<usize>,
    rows: Vec<usize>,
    lower: Vec<f64>,
    diagonal: Vec<f64>,
    /// Où chaque élément ajoute sa conductance : place dans `lower`, ou `!place` dans `diagonal`.
    stamps: Vec<(u32, isize, f64)>,
    /// Bouts libres de chaque élément, pour le second membre.
    loads: Vec<(u32, usize, f64)>,
    /// Mises à jour de l'élimination : pour chaque colonne, cible de chaque paire de lignes.
    targets: Vec<isize>,
    right: Vec<f64>,
    /// Conductances de la dernière factorisation.
    factored: Vec<f64>,
}

impl Network {
    /// Prépare un réseau de `nodes` nœuds. Dans chaque partie reliée par des conducteurs, un
    /// nœud sert de référence (0 V) : `earth` s'il en fait partie, sinon le premier.
    #[must_use]
    pub fn new(nodes: usize, branches: Vec<Branch>, earth: Option<usize>) -> Self {
        let mut network = Self {
            volts: vec![0.0; nodes],
            ..Self::default()
        };
        let grounded = references(nodes, &branches, earth);
        network.place = elimination_order(nodes, &branches, &grounded);
        network.branches = branches;
        network.layout();
        network
    }

    /// Prépare les places de `L` : elles ne dépendent que de la forme du réseau.
    fn layout(&mut self) {
        let n = self.place.iter().filter(|p| **p != NONE).count();
        let mut columns: Vec<Vec<usize>> = vec![Vec::new(); n];
        for branch in &self.branches {
            let ends: Vec<usize> = self.free(branch).map(|(p, _)| p).collect();
            for (i, a) in ends.iter().enumerate() {
                for b in &ends[i + 1..] {
                    if a != b {
                        columns[*a.min(b)].push(*a.max(b));
                    }
                }
            }
        }
        // Remplissage : éliminer une colonne relie entre elles ses lignes. Il suffit de passer
        // la colonne à son parent, sa première ligne.
        for j in 0..n {
            columns[j].sort_unstable();
            columns[j].dedup();
            if let Some((&parent, rest)) = columns[j].split_first() {
                let rest = rest.to_vec();
                columns[parent].extend(rest);
            }
        }
        self.start = Vec::with_capacity(n + 1);
        self.start.push(0);
        self.rows.clear();
        for column in &columns {
            self.rows.extend_from_slice(column);
            self.start.push(self.rows.len());
        }
        self.targets.clear();
        for column in &columns {
            for (i, a) in column.iter().enumerate() {
                self.targets.push(!(*a as isize));
                for b in &column[i + 1..] {
                    self.targets.push(self.cell(*a, *b));
                }
            }
        }
        self.stamps.clear();
        self.loads.clear();
        for (index, branch) in self.branches.iter().enumerate() {
            let ends: Vec<(usize, f64)> = self.free(branch).collect();
            for (i, (p, a)) in ends.iter().enumerate() {
                self.loads.push((index as u32, *p, *a));
                self.stamps.push((index as u32, !(*p as isize), a * a));
                for (q, b) in &ends[i + 1..] {
                    if p == q {
                        self.stamps
                            .push((index as u32, !(*p as isize), 2.0 * a * b));
                    } else {
                        self.stamps
                            .push((index as u32, self.cell(*p.min(q), *p.max(q)), a * b));
                    }
                }
            }
        }
        self.lower = vec![0.0; self.rows.len()];
        self.diagonal = vec![0.0; n];
        self.right = vec![0.0; n];
        self.factored.clear();
    }

    fn free<'a>(&'a self, branch: &'a Branch) -> impl Iterator<Item = (usize, f64)> + 'a {
        branch
            .used()
            .map(|(n, a)| (self.place[n], a))
            .filter(|(p, _)| *p != NONE)
    }

    /// Place de la ligne `row` dans la colonne `column` de `L`.
    fn cell(&self, column: usize, row: usize) -> isize {
        let from = self.start[column];
        let rows = &self.rows[from..self.start[column + 1]];
        // Le remplissage contient toujours cette ligne.
        (from + rows.partition_point(|r| *r < row)) as isize
    }

    /// Calcule les tensions. Ne refait la factorisation que si une conductance a changé.
    pub fn solve(&mut self) {
        let same = self.factored.len() == self.branches.len()
            && self
                .factored
                .iter()
                .zip(&self.branches)
                .all(|(g, b)| *g == b.conductance);
        if !same {
            self.factor();
        }
        self.right.fill(0.0);
        for (index, place, a) in &self.loads {
            let b = &self.branches[*index as usize];
            self.right[*place] -= a * b.conductance * b.emf;
        }
        let n = self.diagonal.len();
        for j in 0..n {
            let x = self.right[j];
            for k in self.start[j]..self.start[j + 1] {
                self.right[self.rows[k]] -= self.lower[k] * x;
            }
        }
        for j in (0..n).rev() {
            let mut x = self.right[j] / self.diagonal[j];
            for k in self.start[j]..self.start[j + 1] {
                x -= self.lower[k] * self.right[self.rows[k]];
            }
            self.right[j] = x;
        }
        for (volts, place) in self.volts.iter_mut().zip(&self.place) {
            *volts = self.right.get(*place).copied().unwrap_or(0.0);
        }
    }

    fn factor(&mut self) {
        self.lower.fill(0.0);
        self.diagonal.fill(0.0);
        for (index, at, weight) in &self.stamps {
            let value = self.branches[*index as usize].conductance * weight;
            if *at < 0 {
                self.diagonal[!*at as usize] += value;
            } else {
                self.lower[*at as usize] += value;
            }
        }
        let mut next = 0;
        for j in 0..self.diagonal.len() {
            let d = self.diagonal[j].max(1e-15);
            self.diagonal[j] = d;
            let (from, to) = (self.start[j], self.start[j + 1]);
            for a in from..to {
                let share = self.lower[a] / d;
                for b in a..to {
                    let change = share * self.lower[b];
                    let at = self.targets[next];
                    next += 1;
                    if at < 0 {
                        self.diagonal[!at as usize] -= change;
                    } else {
                        self.lower[at as usize] -= change;
                    }
                }
            }
            for value in &mut self.lower[from..to] {
                *value /= d;
            }
        }
        self.factored.clear();
        self.factored
            .extend(self.branches.iter().map(|b| b.conductance));
    }

    /// Nombre de nœuds.
    #[must_use]
    pub fn nodes(&self) -> usize {
        self.volts.len()
    }
}

/// Nœuds de référence : un par partie reliée. Un transformateur ne relie pas ses deux côtés.
fn references(nodes: usize, branches: &[Branch], earth: Option<usize>) -> Vec<bool> {
    let mut groups = Groups::new(nodes);
    for branch in branches {
        for pair in branch.ends.chunks(2) {
            if pair[0].1 != 0.0 && pair[1].1 != 0.0 {
                groups.join(pair[0].0, pair[1].0);
            }
        }
    }
    let mut done = vec![false; nodes];
    let mut reference = vec![false; nodes];
    for node in earth.into_iter().chain(0..nodes) {
        let root = groups.root(node);
        if !std::mem::replace(&mut done[root], true) {
            reference[node] = true;
        }
    }
    reference
}

/// Parties reliées.
#[derive(Debug, Clone)]
pub(crate) struct Groups(Vec<usize>);

impl Groups {
    pub(crate) fn new(count: usize) -> Self {
        Self((0..count).collect())
    }

    pub(crate) fn root(&mut self, mut at: usize) -> usize {
        while self.0[at] != at {
            self.0[at] = self.0[self.0[at]];
            at = self.0[at];
        }
        at
    }

    pub(crate) fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        // Le plus petit reste la racine : le même réseau donne toujours les mêmes parties.
        self.0[a.max(b)] = a.min(b);
    }
}

/// Ordre d'élimination : à chaque étape, le nœud qui a le moins de voisins.
fn elimination_order(nodes: usize, branches: &[Branch], reference: &[bool]) -> Vec<usize> {
    let mut near: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    for branch in branches {
        for (a, _) in branch.used() {
            for (b, _) in branch.used() {
                if a != b && !reference[a] && !reference[b] {
                    near[a].push(b);
                }
            }
        }
    }
    for list in &mut near {
        list.sort_unstable();
        list.dedup();
    }
    let mut queue: std::collections::BTreeSet<(usize, usize)> = (0..nodes)
        .filter(|n| !reference[*n])
        .map(|n| (near[n].len(), n))
        .collect();
    let mut place = vec![NONE; nodes];
    let mut next = 0;
    while let Some((_, node)) = queue.pop_first() {
        place[node] = next;
        next += 1;
        let around = std::mem::take(&mut near[node]);
        for a in &around {
            queue.remove(&(near[*a].len(), *a));
            let list = &mut near[*a];
            list.extend(around.iter().filter(|b| *b != a));
            list.sort_unstable();
            list.dedup();
            list.retain(|b| *b != node);
            queue.insert((list.len(), *a));
        }
    }
    place
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(got: f64, want: f64) {
        assert!(
            (got - want).abs() <= 1e-6 * want.abs().max(1.0),
            "{got} au lieu de {want}"
        );
    }

    #[test]
    fn a_cube_of_resistors_is_five_sixths() {
        let mut branches = Vec::new();
        for a in 0..8_usize {
            for bit in [1, 2, 4] {
                if a & bit == 0 {
                    branches.push(Branch::resistor(a, a | bit, 1.0));
                }
            }
        }
        branches.push(Branch::source(7, 0, 1.0, 1e-6));
        let mut net = Network::new(8, branches, None);
        net.solve();
        // Moins le microohm de la source.
        close(-1.0 / net.branches[12].amps(&net.volts) - 1e-6, 5.0 / 6.0);
    }

    #[test]
    fn a_transformer_keeps_the_power() {
        let mut net = Network::new(
            4,
            vec![
                Branch::source(1, 0, 230.0, 1e-6),
                Branch::transformer([1, 0], [3, 2], 230.0 / 12.0, 1e-6),
                Branch::resistor(3, 2, 1.2),
            ],
            Some(0),
        );
        net.solve();
        close(net.branches[2].volts(&net.volts), 12.0);
        close(net.branches[2].amps(&net.volts), 10.0);
        close(net.branches[1].amps(&net.volts), 120.0 / 230.0);
    }

    #[test]
    fn a_changed_value_gives_the_same_result_as_a_new_network() {
        // Grille 12 × 12 : pas un arbre, donc du remplissage.
        let build = |hot: f64| {
            let at = |x: usize, y: usize| y * 12 + x;
            let mut list = vec![Branch::source(0, 143, 48.0, 0.1)];
            for y in 0..12 {
                for x in 0..12 {
                    let ohms = 1.0 + ((x * 7 + y * 13) % 5) as f64;
                    if x < 11 {
                        list.push(Branch::resistor(at(x, y), at(x + 1, y), ohms));
                    }
                    if y < 11 {
                        list.push(Branch::resistor(at(x, y), at(x, y + 1), ohms * hot));
                    }
                }
            }
            list
        };
        let mut net = Network::new(144, build(1.0), Some(143));
        net.solve();
        net.branches = build(3.0);
        net.solve();
        let mut fresh = Network::new(144, build(3.0), Some(143));
        fresh.solve();
        assert_eq!(net.volts, fresh.volts);
        // Kirchhoff : rien ne se perd à aucun nœud.
        let mut sum = vec![0.0; 144];
        for b in &net.branches {
            let i = b.amps(&net.volts);
            sum[b.ends[0].0] += i;
            sum[b.ends[1].0] -= i;
        }
        assert!(sum.iter().all(|s| s.abs() < 1e-9), "{sum:?}");
    }

    #[test]
    fn a_floating_part_does_not_disturb_the_rest() {
        let mut net = Network::new(
            5,
            vec![
                Branch::source(1, 0, 12.0, 0.01),
                Branch::resistor(1, 0, 5.99),
                Branch::resistor(1, 2, 1e9),
                Branch::resistor(2, 3, 10.0),
            ],
            None,
        );
        net.solve();
        close(net.volts[1], 11.98);
        close(net.volts[2], 11.98);
        close(net.volts[4], 0.0);
    }
}
