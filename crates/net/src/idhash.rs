//! Hachage rapide des identifiants réseau (phase 100).
//!
//! Les tables du serveur indexées par `NetId` (entités suivies, entités connues de chaque
//! spectateur) sont lues des centaines de milliers de fois par tick avec 1000 joueurs. Le
//! hachage par défaut de Rust (SipHash) protège contre des clés choisies par un attaquant,
//! inutile ici : les `NetId` sont attribués par le serveur. Un hachage multiplicatif
//! (Fibonacci) suffit et coûte une multiplication.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Hacheur multiplicatif pour des clés entières attribuées par le serveur.
#[derive(Debug, Default, Clone, Copy)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0.rotate_left(8) ^ u64::from(*b)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.0 = (self.0 ^ u64::from(n)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0 ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// Table indexée par identifiant réseau, avec [`IdHasher`].
pub type IdMap<V> = HashMap<u32, V, BuildHasherDefault<IdHasher>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_consecutive_ids() {
        let mut map: IdMap<u32> = IdMap::default();
        for i in 0..10_000 {
            map.insert(i, i * 2);
        }
        assert_eq!(map.get(&4321), Some(&8642));
        // Les identifiants consécutifs tombent dans des seaux différents (bits hauts).
        let hash = |n: u32| {
            let mut h = IdHasher::default();
            h.write_u32(n);
            h.finish() >> 57
        };
        let buckets: std::collections::HashSet<u64> = (0..64).map(hash).collect();
        assert!(buckets.len() > 30, "{}", buckets.len());
    }
}
