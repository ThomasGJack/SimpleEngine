//! Entraînement de dictionnaires.

use std::io;

use structured_zstd::dictionary::{FastCoverOptions, FinalizeOptions, optimize_fastcover_dict};

/// Entraîne un dictionnaire d'au plus `max_size` octets sur `samples` (un exemple par
/// message), avec la recherche FastCOVER de `zstd --train`.
///
/// # Errors
/// Trop peu d'exemples, ou `max_size` trop petit.
pub fn from_samples<S: AsRef<[u8]>>(samples: &[S], max_size: usize) -> io::Result<Vec<u8>> {
    let sizes: Vec<usize> = samples.iter().map(|s| s.as_ref().len()).collect();
    let data: Vec<u8> = samples.iter().flat_map(|s| s.as_ref()).copied().collect();
    optimize_fastcover_dict(
        &data,
        &sizes,
        max_size,
        &FastCoverOptions::default(),
        FinalizeOptions::default(),
    )
    .map(|(dictionary, _)| dictionary)
}
