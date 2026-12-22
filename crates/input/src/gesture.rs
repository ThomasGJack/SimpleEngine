//! Gestes au doigt (phase 132) : toucher bref, double, long, glissés dans quatre directions,
//! pincer et écarter. Un geste se lie à une action comme une touche (`Touch:SwipeLeft`).
//!
//! Positions en parts de l'écran, distances en parts de sa hauteur, temps en secondes de jeu.

/// Un doigt immobile bouge un peu : déplacement permis.
const STILL: f32 = 0.03;
/// Durée d'un toucher bref (s).
const TAP_SECS: f32 = 0.25;
/// Délai entre les deux touchers d'un double (s), et écart permis entre eux.
const DOUBLE_SECS: f32 = 0.35;
const DOUBLE_GAP: f32 = 0.1;
/// Durée d'un appui long (s).
const HOLD_SECS: f32 = 0.5;
/// Longueur minimale d'un glissé, et durée au plus (s).
const SWIPE_LENGTH: f32 = 0.12;
const SWIPE_SECS: f32 = 0.6;
/// Écarter les doigts du double de leur distance vaut quatre crans, comme à la molette.
const PINCH_NOTCHES: f32 = 4.0;
/// Distance entre deux doigts sous laquelle un pincement n'a plus de sens.
const PINCH_MIN: f32 = 0.05;

/// Geste reconnu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gesture {
    /// Toucher bref.
    Tap,
    /// Deux touchers brefs au même endroit.
    DoubleTap,
    /// Appui long, sans bouger.
    Hold,
    /// Glissé rapide vers la gauche.
    SwipeLeft,
    /// Vers la droite.
    SwipeRight,
    /// Vers le haut.
    SwipeUp,
    /// Vers le bas.
    SwipeDown,
    /// Deux doigts se rapprochent.
    PinchIn,
    /// Deux doigts s'écartent.
    PinchOut,
}

const GESTURES: [(&str, Gesture); 9] = [
    ("Tap", Gesture::Tap),
    ("DoubleTap", Gesture::DoubleTap),
    ("Hold", Gesture::Hold),
    ("SwipeLeft", Gesture::SwipeLeft),
    ("SwipeRight", Gesture::SwipeRight),
    ("SwipeUp", Gesture::SwipeUp),
    ("SwipeDown", Gesture::SwipeDown),
    ("PinchIn", Gesture::PinchIn),
    ("PinchOut", Gesture::PinchOut),
];

/// Noms acceptés après `Touch:`.
#[must_use]
pub fn gesture_names() -> Vec<&'static str> {
    GESTURES.iter().map(|(n, _)| *n).collect()
}

impl Gesture {
    /// Nom dans `input.toml`.
    #[must_use]
    pub fn name(self) -> &'static str {
        GESTURES
            .iter()
            .find(|(_, g)| *g == self)
            .map_or("Tap", |(n, _)| n)
    }

    /// Geste de ce nom.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        GESTURES.iter().find(|(n, _)| *n == name).map(|(_, g)| *g)
    }
}

#[derive(Debug, Clone, Copy)]
struct Track {
    id: u64,
    from: [f32; 2],
    at: [f32; 2],
    since: f32,
    /// A trop bougé, a servi à pincer ou a déjà donné un appui long.
    used: bool,
}

/// Reconnaît les gestes des doigts qui ne tiennent aucune commande.
#[derive(Debug, Clone, Default)]
pub(crate) struct Gestures {
    tracks: Vec<Track>,
    /// Dernier toucher bref : moment et endroit.
    last_tap: Option<(f32, [f32; 2])>,
    found: Vec<(Gesture, f32)>,
}

fn apart(a: [f32; 2], b: [f32; 2], aspect: f32) -> f32 {
    ((a[0] - b[0]) * aspect).hypot(a[1] - b[1])
}

impl Gestures {
    pub(crate) fn start(&mut self, id: u64, at: [f32; 2], now: f32) {
        self.tracks.retain(|t| t.id != id);
        self.tracks.push(Track {
            id,
            from: at,
            at,
            since: now,
            used: false,
        });
        // À deux doigts, on pince : ni toucher, ni glissé.
        if self.tracks.len() > 1 {
            for t in &mut self.tracks {
                t.used = true;
            }
        }
    }

    pub(crate) fn moved(&mut self, id: u64, at: [f32; 2], aspect: f32) {
        let spread = |tracks: &[Track]| match tracks {
            [a, b] => Some(apart(a.at, b.at, aspect)),
            _ => None,
        };
        let before = spread(&self.tracks);
        let Some(track) = self.tracks.iter_mut().find(|t| t.id == id) else {
            return;
        };
        track.at = at;
        if let (Some(before), Some(after)) = (before, spread(&self.tracks))
            && before > PINCH_MIN
            && after > PINCH_MIN
        {
            let notches = (after / before).log2() * PINCH_NOTCHES;
            let gesture = if notches > 0.0 {
                Gesture::PinchOut
            } else {
                Gesture::PinchIn
            };
            if notches != 0.0 {
                self.found.push((gesture, notches.abs()));
            }
        }
    }

    pub(crate) fn end(&mut self, id: u64, now: f32, aspect: f32) {
        let Some(place) = self.tracks.iter().position(|t| t.id == id) else {
            return;
        };
        let t = self.tracks.remove(place);
        if t.used {
            return;
        }
        let (length, secs) = (apart(t.from, t.at, aspect), now - t.since);
        if length <= STILL && secs <= TAP_SECS {
            let twice = self.last_tap.is_some_and(|(when, at)| {
                now - when <= DOUBLE_SECS + TAP_SECS && apart(at, t.at, aspect) <= DOUBLE_GAP
            });
            self.found.push((Gesture::Tap, 1.0));
            if twice {
                self.found.push((Gesture::DoubleTap, 1.0));
            }
            // Un troisième toucher recommence un double.
            self.last_tap = (!twice).then_some((now, t.at));
        } else if length >= SWIPE_LENGTH && secs <= SWIPE_SECS {
            let (x, y) = ((t.at[0] - t.from[0]) * aspect, t.at[1] - t.from[1]);
            let gesture = match (x.abs() > y.abs(), x > 0.0, y > 0.0) {
                (true, true, _) => Gesture::SwipeRight,
                (true, false, _) => Gesture::SwipeLeft,
                (false, _, true) => Gesture::SwipeDown,
                (false, _, false) => Gesture::SwipeUp,
            };
            self.found.push((gesture, 1.0));
        }
    }

    /// Oublie un doigt : le système a repris le geste (volet des notifications, paume…).
    pub(crate) fn cancel(&mut self, id: u64) {
        self.tracks.retain(|t| t.id != id);
    }

    /// Gestes depuis le dernier appel, avec leur ampleur (crans pour un pincement, sinon 1).
    pub(crate) fn take(&mut self, now: f32, aspect: f32) -> Vec<(Gesture, f32)> {
        for t in &mut self.tracks {
            if !t.used && now - t.since >= HOLD_SECS && apart(t.from, t.at, aspect) <= STILL {
                t.used = true;
                self.found.push((Gesture::Hold, 1.0));
            }
        }
        std::mem::take(&mut self.found)
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Doigts libres, dans l'ordre où ils se sont posés.
    pub(crate) fn fingers(&self) -> impl Iterator<Item = (u64, [f32; 2])> {
        self.tracks.iter().map(|t| (t.id, t.at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASPECT: f32 = 2.0;

    /// Un doigt va de `from` à `to` en `secs` secondes.
    fn stroke(g: &mut Gestures, now: &mut f32, from: [f32; 2], to: [f32; 2], secs: f32) {
        g.start(1, from, *now);
        *now += secs;
        g.moved(1, to, ASPECT);
        g.end(1, *now, ASPECT);
    }

    fn names(found: Vec<(Gesture, f32)>) -> Vec<Gesture> {
        found.into_iter().map(|(g, _)| g).collect()
    }

    #[test]
    fn taps_swipes_and_holds_are_told_apart() {
        let (mut g, mut now) = (Gestures::default(), 0.0);
        let mid = [0.5, 0.5];
        stroke(&mut g, &mut now, mid, mid, 0.1);
        assert_eq!(names(g.take(now, ASPECT)), [Gesture::Tap]);
        now += 0.1;
        stroke(&mut g, &mut now, mid, [0.505, 0.5], 0.1);
        assert_eq!(
            names(g.take(now, ASPECT)),
            [Gesture::Tap, Gesture::DoubleTap]
        );
        now += 0.1;
        stroke(&mut g, &mut now, mid, mid, 0.1);
        assert_eq!(names(g.take(now, ASPECT)), [Gesture::Tap]);
        for (to, wanted) in [
            ([0.3, 0.55], Gesture::SwipeLeft),
            ([0.7, 0.45], Gesture::SwipeRight),
            ([0.55, 0.2], Gesture::SwipeUp),
            ([0.45, 0.8], Gesture::SwipeDown),
        ] {
            now += 2.0;
            stroke(&mut g, &mut now, mid, to, 0.2);
            assert_eq!(names(g.take(now, ASPECT)), [wanted]);
        }
        // Lentement, ce n'est pas un glissé ; sans bouger, c'est un appui long, une seule fois.
        stroke(&mut g, &mut now, mid, [0.2, 0.5], 1.5);
        assert!(g.take(now, ASPECT).is_empty());
        g.start(1, mid, now);
        assert!(g.take(now + 0.3, ASPECT).is_empty());
        assert_eq!(names(g.take(now + 0.6, ASPECT)), [Gesture::Hold]);
        g.end(1, now + 0.7, ASPECT);
        assert!(g.take(now + 0.8, ASPECT).is_empty());
    }

    #[test]
    fn pinching_counts_notches_like_a_wheel() {
        let mut g = Gestures::default();
        g.start(1, [0.4, 0.5], 0.0);
        g.start(2, [0.6, 0.5], 0.0);
        g.moved(1, [0.3, 0.5], ASPECT);
        g.moved(2, [0.7, 0.5], ASPECT);
        let total: f32 = g
            .take(0.1, ASPECT)
            .iter()
            .map(|(gesture, n)| {
                assert_eq!(*gesture, Gesture::PinchOut);
                n
            })
            .sum();
        // Deux fois plus loin : quatre crans.
        assert!((total - 4.0).abs() < 1e-3, "{total}");
        g.moved(1, [0.5, 0.5], ASPECT);
        assert_eq!(names(g.take(0.2, ASPECT)), [Gesture::PinchIn]);
        g.end(1, 0.2, ASPECT);
        g.end(2, 0.2, ASPECT);
        assert!(g.take(0.3, ASPECT).is_empty(), "ni toucher ni glissé");
    }
}
