//! Sol qu'une roue rencontre pendant un pas de la physique.
//!
//! Un pas dure 50 ms : à 50 km/h, la roue avance de 70 cm. Lire le sol au début et à la fin
//! suffit sur une route, pas sur des pavés, de la tôle ondulée ou un coussin berlinois. La route
//! est donc sondée entre les deux, et relue finement seulement là où elle n'est pas lisse.

/// Morceaux d'un trajet relu finement.
const PIECES: usize = 16;
/// Longueur visée d'un morceau (m) : un pavé en fait deux.
const PIECE: f32 = 0.08;
/// Écart à la ligne droite (m) à partir duquel la route est relue finement.
const SMOOTH: f32 = 0.002;
/// Saut de vitesse verticale (m/s) à partir duquel une bosse se calcule finement : l'amortisseur
/// y répond par une force de l'ordre du dixième du poids.
const JOLT: f32 = 0.15;
/// Avance (m) en dessous de laquelle le début et la fin suffisent.
const SHORT: f32 = 0.05;
/// Marche (part du rayon de la roue) à partir de laquelle ce n'est plus de la route.
const WALL: f32 = 0.6;
/// Points lus avant le début et après la fin : ce que le pneu touche en avance et en retard.
const AROUND: usize = 2;

/// Hauteur du sol sous une roue pendant un pas.
#[derive(Debug, Clone, Copy)]
pub(super) struct Road {
    heights: [f32; PIECES + 1],
    pieces: usize,
    dt: f32,
    /// Plus grand saut de vitesse verticale (m/s) d'un morceau au suivant.
    jolt: f32,
}

impl Road {
    /// Sol plat à la hauteur zéro.
    pub(super) const FLAT: Self = Self {
        heights: [0.0; PIECES + 1],
        pieces: 1,
        dt: 1.0,
        jolt: 0.0,
    };

    /// Lit la route d'une roue de rayon `radius` qui avance de `length` mètres pendant `dt`.
    /// `height` : hauteur du sol à une part du trajet, de 0 (début) à 1 (fin). `coarse` : 1 de
    /// près, plus pour une voiture lointaine, qui ne relit finement que les vraies bosses.
    pub(super) fn read(
        length: f32,
        radius: f32,
        (dt, coarse): (f32, f32),
        height: impl Fn(f32) -> f32,
    ) -> Self {
        let mut road = Self::FLAT;
        road.dt = dt;
        let (start, end) = (height(0.0), height(1.0));
        road.heights[0] = start;
        road.heights[1] = end;
        if length < SHORT || !length.is_finite() {
            return road;
        }
        let bumpy = |part: f32| {
            let line = start + (end - start) * part;
            (height(part) - line).abs() > SMOOTH * coarse * coarse
        };
        // Deux sondes à des parts sans rapport simple : une tôle ondulée ne passe pas entre.
        if !bumpy(0.37) && !bumpy(0.71) {
            return road;
        }
        let pieces = ((length / PIECE).ceil() as usize).clamp(2, PIECES);
        let step = length / pieces as f32;
        let mut raw = [0.0f32; PIECES + 1 + 2 * AROUND];
        for (i, h) in raw.iter_mut().take(pieces + 1 + 2 * AROUND).enumerate() {
            *h = height((i as f32 - AROUND as f32) / pieces as f32);
        }
        // Une marche trop haute pour la roue est un mur : c'est la carrosserie qui le heurte.
        let steps = raw[..pieces + 1 + 2 * AROUND].windows(2);
        if steps
            .into_iter()
            .any(|w| (w[1] - w[0]).abs() > WALL * radius)
        {
            return road;
        }
        // Un pneu rond passe sur les trous étroits et monte sur une arête avant de l'atteindre.
        for i in 0..=pieces {
            let mut top = f32::NEG_INFINITY;
            for (j, h) in raw[i..=i + 2 * AROUND].iter().enumerate() {
                let away = (j as f32 - AROUND as f32) * step;
                if away.abs() < radius {
                    top = top.max(h - (radius - (radius * radius - away * away).sqrt()));
                }
            }
            road.heights[i] = top;
        }
        road.pieces = pieces;
        let pace = pieces as f32 / dt;
        road.jolt = road.heights[..=pieces]
            .windows(3)
            .map(|h| (h[2] - 2.0 * h[1] + h[0]).abs() * pace)
            .fold(0.0, f32::max);
        road
    }

    /// `true` si la roue suit ce sol sans secousse : une route plate, ou une colline.
    pub(super) fn is_smooth(&self) -> bool {
        self.jolt < JOLT
    }

    /// Hauteur du sol au début du pas.
    pub(super) fn start(&self) -> f32 {
        self.heights[0]
    }

    /// Hauteur du sol (m) et vitesse à laquelle il monte sous la roue (m/s) à l'instant `time`.
    pub(super) fn at(&self, time: f32) -> (f32, f32) {
        let pace = self.pieces as f32 / self.dt;
        let along = (time * pace).max(0.0);
        let i = (along as usize).min(self.pieces - 1);
        let rise = self.heights[i + 1] - self.heights[i];
        (self.heights[i] + rise * (along - i as f32), rise * pace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_slope_is_read_four_times() {
        let reads = std::cell::Cell::new(0);
        let road = Road::read(0.8, 0.33, (0.05, 1.0), |part| {
            reads.set(reads.get() + 1);
            part * 0.1
        });
        assert_eq!(reads.get(), 4);
        let (height, rate) = road.at(0.025);
        assert!((height - 0.05).abs() < 1e-5 && (rate - 2.0).abs() < 1e-4);
    }

    /// Une bosse plus courte que l'avance de la roue pendant un pas est sentie.
    #[test]
    fn a_short_bump_is_not_jumped_over() {
        let bump = |part: f32| {
            if (0.3..0.45).contains(&part) {
                0.04
            } else {
                0.0
            }
        };
        let road = Road::read(0.8, 0.33, (0.05, 1.0), bump);
        let most = (0..=50)
            .map(|i| road.at(0.001 * i as f32).0)
            .fold(0.0, f32::max);
        assert!((most - 0.04).abs() < 0.002, "{most}");
        assert!(road.start().abs() < 1e-3);
        assert!(road.at(0.05).0.abs() < 1e-3);
    }

    /// Un trou étroit ne fait pas tomber un pneu dedans.
    #[test]
    fn a_tyre_bridges_a_narrow_gap() {
        let gap = |part: f32| {
            if (0.36..0.42).contains(&part) {
                -0.1
            } else {
                0.0
            }
        };
        let road = Road::read(0.8, 0.33, (0.05, 1.0), gap);
        let low = (0..=50)
            .map(|i| road.at(0.001 * i as f32).0)
            .fold(0.0, f32::min);
        assert!(low > -0.02, "{low}");
    }
}
