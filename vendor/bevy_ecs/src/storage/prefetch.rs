//! SimpleEngine : demande de lecture anticipée. Quand une adresse est connue bien avant d'être
//! lue, le processeur va la chercher en mémoire pendant que le reste du travail continue.

/// En dessous de ce nombre d'entités, tout tient dans le cache : demander d'avance coûterait plus
/// que cela ne rapporte.
pub(crate) const WORTH_IT: u32 = 16_384;

/// Demande la ligne de cache de `ptr`. Ne lit rien : l'adresse n'a même pas à être valide.
#[inline(always)]
pub(crate) fn prefetch<T>(ptr: *const T) {
    #[cfg(all(target_arch = "x86_64", target_feature = "sse", not(miri)))]
    // SAFETY: une demande anticipée n'accède pas à la mémoire du point de vue du programme et ne
    // peut pas échouer, quelle que soit l'adresse ; `sse` est vérifié ci-dessus.
    unsafe {
        use core::arch::x86_64::{_mm_prefetch, _MM_HINT_T0};
        _mm_prefetch::<_MM_HINT_T0>(ptr.cast::<i8>());
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "sse", not(miri))))]
    let _ = ptr;
}
