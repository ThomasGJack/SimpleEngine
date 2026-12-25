//! Table rangée par case de grille, ou par une autre petite clé calculée par le moteur.
//!
//! Le hachage par défaut de Rust (SipHash) protège contre des clés choisies par un attaquant.
//! Les cases viennent des positions du monde, jamais du réseau : un hachage multiplicatif suffit
//! et coûte dix fois moins.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Hacheur multiplicatif pour de petites clés entières que le moteur calcule lui-même.
#[derive(Debug, Default, Clone, Copy)]
pub struct CellHasher(u64);

impl CellHasher {
    fn mix(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

impl Hasher for CellHasher {
    fn finish(&self) -> u64 {
        // La table lit les bits du bas et ceux du haut ; la multiplication ne mêle bien que
        // ceux du haut.
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.mix(u64::from(*b));
        }
    }

    fn write_u8(&mut self, n: u8) {
        self.mix(u64::from(n));
    }

    fn write_u32(&mut self, n: u32) {
        self.mix(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.mix(n);
    }

    fn write_usize(&mut self, n: usize) {
        self.mix(n as u64);
    }
}

/// Table indexée par case (`(i32, i32)`…), avec [`CellHasher`]. Son ordre de parcours n'a pas de
/// sens : la lire par clé, jamais en boucle, dans ce qui décide du jeu.
pub type CellMap<K, V> = HashMap<K, V, BuildHasherDefault<CellHasher>>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::hash::{BuildHasher, BuildHasherDefault};

    #[test]
    fn neighbouring_cells_are_spread() {
        let build = BuildHasherDefault::<CellHasher>::default();
        let mut hashes = HashSet::new();
        let mut buckets = vec![0u32; 1 << 12];
        for x in -32i32..32 {
            for z in -32i32..32 {
                let hash = build.hash_one((x, z));
                hashes.insert(hash);
                buckets[(hash & 0xFFF) as usize] += 1;
            }
        }
        assert_eq!(
            hashes.len(),
            64 * 64,
            "aucune collision entre cases voisines"
        );
        let most = buckets.iter().max().copied().unwrap_or_default();
        assert!(most <= 12, "{most} cases dans le même seau");
    }
}
