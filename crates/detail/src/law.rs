//! Loi d'un système : ce qu'un niveau de plus gagne en erreur et coûte en travail.

/// Niveaux au plus, le plus grossier compris.
pub const MAX_LEVELS: u8 = 12;

/// Erreur et travail de chaque niveau, par rapport au niveau 0, le plus grossier.
#[derive(Debug, Clone, PartialEq)]
pub struct Law {
    /// Logarithme en base 2 de l'erreur de chaque niveau ; décroissant, 0 en premier.
    pub(crate) error: Vec<f32>,
    /// Travail de chaque niveau ; croissant, 1 en premier.
    pub(crate) work: Vec<f32>,
}

impl Law {
    /// Niveaux réguliers : chacun divise l'erreur par `finer` et multiplie le travail par
    /// `dearer`. Une maille deux fois plus fine dans les trois sens, d'ordre deux :
    /// `Law::new(n, 4.0, 8.0)`.
    #[must_use]
    pub fn new(levels: u8, finer: f32, dearer: f32) -> Self {
        let steps = (0..levels.clamp(1, MAX_LEVELS)).map(i32::from);
        Self::table(steps.map(|l| (finer.max(1.01).powi(-l), dearer.max(1.0).powi(l))))
    }

    /// Niveaux mesurés un par un : `(erreur, travail)` rapportés au niveau 0, du plus grossier au
    /// plus fin. Pour ce qui ne suit pas une loi régulière (préréglages d'image, voix audibles…).
    ///
    /// Un niveau qui ne gagne rien sur le précédent est gardé, mais jamais choisi seul. Le
    /// dernier est le calcul complet : le socle le tient pour exact.
    #[must_use]
    pub fn table(levels: impl IntoIterator<Item = (f32, f32)>) -> Self {
        let (mut error, mut work) = (Vec::new(), Vec::new());
        for (e, w) in levels.into_iter().take(usize::from(MAX_LEVELS)) {
            let last = error.last().copied().unwrap_or(0.0);
            error.push(log2(e.max(1e-9)).min(last));
            work.push(w.max(work.last().copied().unwrap_or(0.0)));
        }
        if error.is_empty() {
            error.push(0.0);
            work.push(1.0);
        }
        Self { error, work }
    }

    /// Nombre de niveaux.
    #[must_use]
    pub fn levels(&self) -> u8 {
        self.error.len() as u8
    }

    /// Niveau du calcul complet.
    #[must_use]
    pub fn finest(&self) -> u8 {
        self.levels() - 1
    }

    /// Premier niveau dont l'erreur (`error` au niveau 0, en logarithme) tient sous `tolerance`
    /// (en logarithme aussi).
    pub(crate) fn needed(&self, error: f32, tolerance: f32) -> u8 {
        let fits = |e: &f32| error + e <= tolerance;
        let level = self.error.iter().position(fits);
        level.map_or(self.finest(), |l| l as u8)
    }

    /// Travail du niveau `level`, pour `1` au niveau 0.
    #[must_use]
    pub fn work(&self, level: u8) -> f32 {
        self.work[usize::from(level.min(self.finest()))]
    }

    /// Erreur du niveau `level`, pour `1` au niveau 0 ; nulle au calcul complet.
    #[must_use]
    pub fn error(&self, level: u8) -> f32 {
        if level >= self.finest() {
            0.0
        } else {
            exp2(self.error[usize::from(level)])
        }
    }
}

/// Logarithme en base 2, à 0,0001 près. Que des additions et des multiplications : la même valeur
/// sur toutes les machines, contrairement à celui du système.
#[must_use]
pub(crate) fn log2(x: f32) -> f32 {
    // Négatif, nul ou invalide : la plus petite erreur possible.
    if x.is_nan() || x < f32::MIN_POSITIVE {
        return -126.0;
    }
    // x = m 2^k, m entre √½ et √2. ln(m) = 2 atanh((m - 1) / (m + 1)).
    const LEAST: u32 = std::f32::consts::FRAC_1_SQRT_2.to_bits();
    let above = x.min(f32::MAX).to_bits().wrapping_sub(LEAST) as i32;
    let whole = above >> 23;
    let m = f32::from_bits((above & 0x007f_ffff) as u32 + LEAST);
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let ln = 2.0 * t * (1.0 + t2 * (1.0 / 3.0 + t2 * (0.2 + t2 / 7.0)));
    whole as f32 + ln * std::f32::consts::LOG2_E
}

/// Puissance de deux, réciproque de [`log2`] et comme elle identique partout.
#[must_use]
pub(crate) fn exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 127.0);
    let whole = x.floor();
    let t = (x - whole) * std::f32::consts::LN_2;
    let part = 1.0
        + t * (1.0
            + t * (0.5 + t * (1.0 / 6.0 + t * (1.0 / 24.0 + t * (1.0 / 120.0 + t / 720.0)))));
    part * f32::from_bits(((whole as i32 + 127) as u32) << 23)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logarithm_and_power_are_close_to_the_real_ones() {
        for i in 1..4000 {
            let x = i as f32 * 0.037;
            assert!((log2(x) - x.log2()).abs() < 1e-4, "{x}");
            assert!((exp2(log2(x)) / x - 1.0).abs() < 1e-4, "{x}");
        }
        assert_eq!(log2(0.0), -126.0);
        assert_eq!(log2(f32::NAN), -126.0);
        assert!(log2(f32::INFINITY).is_finite());
    }

    #[test]
    fn a_zone_takes_the_first_level_that_is_good_enough() {
        let law = Law::new(4, 4.0, 8.0);
        let need = |e: f32| law.needed(log2(e), 0.0);
        assert_eq!(
            [0.5, 1.0, 3.9, 6.0, 50.0, 1e6].map(need),
            [0, 0, 1, 2, 3, 3]
        );
        assert_eq!((law.work(2), law.error(3)), (64.0, 0.0));
    }

    #[test]
    fn a_table_never_gets_worse_or_cheaper_with_detail() {
        let law = Law::table([(1.0, 1.0), (1.5, 0.5), (0.1, 4.0)]);
        assert_eq!(law.work, [1.0, 1.0, 4.0]);
        assert!(law.error.windows(2).all(|w| w[1] <= w[0]));
        assert_eq!(Law::table([]).levels(), 1);
    }
}
