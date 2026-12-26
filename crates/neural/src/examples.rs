//! Exemples tirés du calcul exact, et mise à l'échelle des entrées.

/// Exemples rangés ligne par ligne : ce que voit le réseau, et ce que donne le calcul exact.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Examples {
    /// Valeurs vues par exemple.
    pub inputs: usize,
    /// Valeurs à trouver par exemple.
    pub outputs: usize,
    /// Entrées, exemple après exemple.
    pub x: Vec<f32>,
    /// Sorties, exemple après exemple.
    pub y: Vec<f32>,
}

impl Examples {
    /// Aucun exemple.
    #[must_use]
    pub fn new(inputs: usize, outputs: usize) -> Self {
        Self {
            inputs,
            outputs,
            ..Self::default()
        }
    }

    /// Nombre d'exemples.
    #[must_use]
    pub fn len(&self) -> usize {
        self.x.len().checked_div(self.inputs).unwrap_or(0)
    }

    /// `true` sans exemple.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Ajoute un exemple. Une valeur qui n'est pas un nombre le fait refuser (`false`).
    pub fn push(&mut self, x: &[f32], y: &[f32]) -> bool {
        let good = x.len() == self.inputs
            && y.len() == self.outputs
            && x.iter().chain(y).all(|v| v.is_finite());
        if good {
            self.x.extend_from_slice(x);
            self.y.extend_from_slice(y);
        }
        good
    }

    /// Au plus `most` exemples, pris à intervalles réguliers.
    #[must_use]
    pub fn some(&self, most: usize) -> Self {
        let mut out = Self::new(self.inputs, self.outputs);
        for i in (0..self.len()).step_by(self.len().div_ceil(most.max(1)).max(1)) {
            out.x.extend_from_slice(self.seen(i));
            out.y.extend_from_slice(self.wanted(i));
        }
        out
    }

    /// Entrées de l'exemple `i`.
    #[must_use]
    pub fn seen(&self, i: usize) -> &[f32] {
        &self.x[i * self.inputs..(i + 1) * self.inputs]
    }

    /// Sorties de l'exemple `i`.
    #[must_use]
    pub fn wanted(&self, i: usize) -> &[f32] {
        &self.y[i * self.outputs..(i + 1) * self.outputs]
    }
}

/// Moyenne et étendue de chaque entrée, pour que le réseau voie des nombres proches de 1.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scaling {
    /// À retrancher.
    pub mean: Vec<f32>,
    /// À multiplier ensuite.
    pub scale: Vec<f32>,
}

impl Scaling {
    /// Mesurée sur les entrées de `examples`. Une entrée qui ne change jamais compte pour 0.
    #[must_use]
    pub fn of(examples: &Examples) -> Self {
        let (n, width) = (examples.len().max(1) as f64, examples.inputs);
        let mut mean = vec![0.0f64; width];
        let mut square = vec![0.0f64; width];
        for row in examples.x.chunks_exact(width.max(1)) {
            for (k, v) in row.iter().enumerate() {
                mean[k] += f64::from(*v);
                square[k] += f64::from(*v) * f64::from(*v);
            }
        }
        let scale = mean.iter().zip(&square).map(|(m, s)| {
            let m = m / n;
            let spread = (s / n - m * m).max(0.0).sqrt();
            if spread > 1e-6 {
                (1.0 / spread) as f32
            } else {
                0.0
            }
        });
        let scale = scale.collect();
        Self {
            mean: mean.iter().map(|m| (m / n) as f32).collect(),
            scale,
        }
    }

    /// Met `x` à l'échelle dans `out`.
    pub fn apply(&self, x: &[f32], out: &mut Vec<f32>) {
        out.clear();
        out.extend(
            x.iter()
                .zip(&self.mean)
                .zip(&self.scale)
                .map(|((x, m), s)| (x - m) * s),
        );
    }
}
