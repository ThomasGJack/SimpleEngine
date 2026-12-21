//! Horloge des mesures de temps CPU du rendu.
//!
//! `std::time::Instant::now()` panique dans le navigateur (`wasm32-unknown-unknown`, phase 38) :
//! là, les mesures CPU valent zéro (les profils restent remplis, sans durée).

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use std::time::Instant;

/// Instant factice du navigateur : toutes les durées valent zéro.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Instant;

#[cfg(target_arch = "wasm32")]
impl Instant {
    pub(crate) fn now() -> Self {
        Self
    }

    pub(crate) fn elapsed(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}

#[cfg(target_arch = "wasm32")]
impl std::ops::Sub for Instant {
    type Output = std::time::Duration;

    fn sub(self, _: Self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}
