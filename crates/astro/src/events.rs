//! Levers et couchers.

use crate::bodies::Ephemeris;
use crate::view::{Place, Seen, SkyView};

/// Passage de l'horizon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Crossing {
    /// À cet instant (jour julien, temps universel).
    At(f64),
    /// Pas dans les 24 heures.
    None,
}

impl Crossing {
    /// Instant du passage.
    #[must_use]
    pub fn time(self) -> Option<f64> {
        match self {
            Self::At(t) => Some(t),
            Self::None => None,
        }
    }
}

/// Premier lever et premier coucher après un instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiseSet {
    /// Lever.
    pub rise: Crossing,
    /// Coucher.
    pub set: Crossing,
    /// Au-dessus de l'horizon au départ : sans passage, l'astre reste levé ou couché.
    pub up: bool,
}

/// Lever et coucher de l'astre choisi par `pick`, dans les 24 heures après `from` (jour julien) :
/// son bord supérieur touche un horizon dégagé, avec les 34′ de réfraction des almanachs.
#[must_use]
pub fn rise_and_set(place: Place, from: f64, pick: fn(&SkyView) -> Seen) -> RiseSet {
    const STEPS: u32 = 144;
    let height = |ut: f64| {
        let seen = pick(&SkyView::new(&Ephemeris::at(ut), place, ut));
        seen.height() + 34.0 / 60.0 + seen.radius.to_degrees()
    };
    let mut out = RiseSet {
        rise: Crossing::None,
        set: Crossing::None,
        up: false,
    };
    let mut before = height(from);
    out.up = before > 0.0;
    for step in 1..=STEPS {
        let at = |k: u32| from + f64::from(k) / f64::from(STEPS);
        let now = height(at(step));
        if (now > 0.0) != (before > 0.0) {
            let (mut a, mut b) = (at(step - 1), at(step));
            for _ in 0..14 {
                let middle = 0.5 * (a + b);
                if (height(middle) > 0.0) == (before > 0.0) {
                    a = middle;
                } else {
                    b = middle;
                }
            }
            let slot = if now > 0.0 {
                &mut out.rise
            } else {
                &mut out.set
            };
            if *slot == Crossing::None {
                *slot = Crossing::At(0.5 * (a + b));
            }
        }
        before = now;
    }
    out
}
