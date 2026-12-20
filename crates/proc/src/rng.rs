//! Hasard déterministe : même graine, même suite de nombres, sur toutes les machines.
//!
//! Générateur SplitMix64 (pas de dépendance externe, aucun flottant dans l'état). Chaque nœud
//! d'un graphe reçoit sa propre graine dérivée de la graine du graphe et de l'identifiant du
//! nœud ([`sub_seed`]) : ajouter un nœud ne change pas le résultat des autres.

/// Générateur pseudo-aléatoire déterministe (SplitMix64).
#[derive(Debug, Clone)]
pub struct ProcRng {
    state: u64,
}

/// Graine dérivée de `seed` et d'une étiquette (FNV-1a puis mélange SplitMix64).
#[must_use]
pub fn sub_seed(seed: u64, label: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in label.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    mix(seed ^ h.rotate_left(17))
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl ProcRng {
    /// Générateur initialisé avec `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            state: mix(seed.wrapping_add(0x9e37_79b9_7f4a_7c15)),
        }
    }

    /// Générateur indépendant pour une étiquette (`sub_seed` de l'état courant).
    #[must_use]
    pub fn fork(&self, label: &str) -> Self {
        Self::new(sub_seed(self.state, label))
    }

    /// Entier 64 bits suivant.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.state)
    }

    /// Flottant dans `[0, 1)`.
    pub fn f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Flottant dans `[lo, hi)`.
    pub fn range_f32(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f32()
    }

    /// Entier dans `[0, n)` (0 si `n == 0`).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            ((u128::from(self.next_u64()) * n as u128) >> 64) as usize
        }
    }

    /// Entier dans `[lo, hi]` (bornes comprises).
    pub fn range_usize(&mut self, lo: usize, hi: usize) -> usize {
        if hi <= lo {
            lo
        } else {
            lo + self.below(hi - lo + 1)
        }
    }

    /// `true` avec la probabilité `p`.
    pub fn chance(&mut self, p: f32) -> bool {
        self.f32() < p
    }

    /// Mélange une tranche (Fisher-Yates).
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i + 1);
            items.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_sequence() {
        let mut a = ProcRng::new(42);
        let mut b = ProcRng::new(42);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        assert_ne!(sub_seed(1, "foret"), sub_seed(1, "donjon"));
        assert_ne!(sub_seed(1, "foret"), sub_seed(2, "foret"));
    }

    #[test]
    fn ranges_stay_inside() {
        let mut r = ProcRng::new(7);
        for _ in 0..1000 {
            let v = r.f32();
            assert!((0.0..1.0).contains(&v));
            assert!(r.below(5) < 5);
            let u = r.range_usize(3, 6);
            assert!((3..=6).contains(&u));
        }
    }
}
