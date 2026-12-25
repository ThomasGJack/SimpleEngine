//! Passage d'une maille à l'autre sans rien perdre : masse, élan et position du centre.

use glam::Vec3;

/// Lien entre une maille grossière et une maille fine : chaque point fin est une moyenne pondérée
/// de points grossiers.
///
/// Les poids d'un point fin font toujours 1 : une maille qui se déplace ou tourne d'un bloc donne
/// exactement le même mouvement à l'autre, et le passage de la grossière à la fine ne bouge aucun
/// point à l'image.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Weave {
    starts: Vec<u32>,
    parents: Vec<(u32, f32)>,
    coarse: usize,
}

impl Weave {
    /// Lien vers une maille grossière de `coarse` points.
    #[must_use]
    pub fn new(coarse: usize) -> Self {
        Self {
            starts: vec![0],
            parents: Vec::new(),
            coarse,
        }
    }

    /// Ajoute le point fin suivant. Les poids sont ramenés à une somme de 1 ; un parent hors de la
    /// maille est ignoré.
    pub fn push(&mut self, parents: &[(u32, f32)]) {
        let known = |p: &&(u32, f32)| (p.0 as usize) < self.coarse;
        let sum: f32 = parents.iter().filter(known).map(|p| p.1).sum();
        if sum.abs() > 1e-6 {
            let scaled = parents.iter().filter(known).map(|p| (p.0, p.1 / sum));
            self.parents.extend(scaled);
        }
        self.starts.push(self.parents.len() as u32);
    }

    /// Points fins.
    #[must_use]
    pub fn fine(&self) -> usize {
        self.starts.len() - 1
    }

    /// Points grossiers.
    #[must_use]
    pub fn coarse(&self) -> usize {
        self.coarse
    }

    /// Parents et poids du point fin `i`.
    #[must_use]
    pub fn parents(&self, i: usize) -> &[(u32, f32)] {
        &self.parents[self.starts[i] as usize..self.starts[i + 1] as usize]
    }

    /// Du grossier au fin : positions ou vitesses.
    #[must_use]
    pub fn refine(&self, coarse: &[Vec3]) -> Vec<Vec3> {
        (0..self.fine())
            .map(|i| {
                let parts = self.parents(i).iter();
                parts.map(|(p, w)| coarse[*p as usize] * *w).sum()
            })
            .collect()
    }

    /// Masses de la maille grossière : la masse totale ne change pas.
    #[must_use]
    pub fn gather_mass(&self, fine: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; self.coarse];
        for (i, m) in fine.iter().enumerate() {
            for (p, w) in self.parents(i) {
                out[*p as usize] += m * w;
            }
        }
        out
    }

    /// Vitesses de la maille grossière : l'élan total ne change pas.
    #[must_use]
    pub fn gather_velocity(&self, mass: &[f32], velocity: &[Vec3]) -> Vec<Vec3> {
        let mut push = vec![Vec3::ZERO; self.coarse];
        for (i, (m, v)) in mass.iter().zip(velocity).enumerate() {
            for (p, w) in self.parents(i) {
                push[*p as usize] += *v * (m * w);
            }
        }
        let weight = self.gather_mass(mass);
        push.iter()
            .zip(weight)
            .map(|(p, m)| if m > 0.0 { *p / m } else { Vec3::ZERO })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mass_and_momentum_survive_a_round_trip() {
        let mut weave = Weave::new(3);
        weave.push(&[(0, 1.0)]);
        weave.push(&[(0, 0.5), (1, 0.5)]);
        weave.push(&[(1, 3.0)]);
        weave.push(&[(1, 0.2), (2, 0.8), (9, 4.0)]);
        weave.push(&[(2, 1.0)]);
        let mass = [1.0, 2.0, 0.5, 3.0, 1.5];
        let speed: Vec<Vec3> = (0..5).map(|i| Vec3::new(i as f32, -1.0, 0.3)).collect();
        let total = |m: &[f32], v: &[Vec3]| m.iter().zip(v).map(|(m, v)| *v * *m).sum::<Vec3>();
        let m = weave.gather_mass(&mass);
        let v = weave.gather_velocity(&mass, &speed);
        assert!((m.iter().sum::<f32>() - 8.0).abs() < 1e-5);
        assert!(total(&m, &v).distance(total(&mass, &speed)) < 1e-5);
        assert!(total(&mass, &weave.refine(&v)).distance(total(&mass, &speed)) < 1e-5);
    }
}
