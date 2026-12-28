//! SimpleEngine : temps que passe un ordonnancement en dehors des systèmes eux-mêmes : choisir le
//! suivant, évaluer les conditions, appliquer les commandes. Mesuré seulement quand on le demande,
//! sur le fil qui lance l'ordonnancement.

use bevy_platform::time::Instant;
use core::{cell::Cell, time::Duration};

std::thread_local! {
    /// Temps déjà passé dans les systèmes ; `None` : aucune mesure en cours sur ce fil.
    static INSIDE: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// Lance `f` et rend, avec son résultat, le temps passé hors des systèmes que `f` a lancés sur ce
/// fil. L'attente d'un système confié à un autre fil n'est pas comptée.
pub fn measure_launch_cost<R>(f: impl FnOnce() -> R) -> (R, Duration) {
    let before = INSIDE.replace(Some(Duration::ZERO));
    let start = Instant::now();
    let result = f();
    let total = start.elapsed();
    let inside = INSIDE.replace(before).unwrap_or_default();
    (result, total.saturating_sub(inside))
}

/// `true` si une mesure est en cours sur ce fil. Un ordonnancement le lit une fois au départ :
/// le demander à chaque système coûterait autant que de lancer un petit système.
pub(super) fn measuring() -> bool {
    INSIDE.get().is_some()
}

/// Le temps de `f` n'est pas un coût de lancement. Une panne de `f` ne perd pas la mesure.
#[inline]
pub(super) fn outside_launch_cost<R>(f: impl FnOnce() -> R) -> R {
    struct Pause {
        inside: Duration,
        start: Instant,
    }
    impl Drop for Pause {
        fn drop(&mut self) {
            INSIDE.set(Some(self.inside + self.start.elapsed()));
        }
    }
    // Un ordonnancement lancé par un système fait partie de ce système : il ne se mesure pas.
    let _pause = INSIDE.take().map(|inside| Pause {
        inside,
        start: Instant::now(),
    });
    f()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        prelude::World,
        schedule::{MultiThreadedExecutor, Schedule, SingleThreadedExecutor},
    };

    #[test]
    fn long_systems_are_not_launch_cost() {
        for parallel in [false, true] {
            let mut world = World::new();
            let mut schedule = Schedule::default();
            if parallel {
                schedule.set_executor(MultiThreadedExecutor::new());
            } else {
                schedule.set_executor(SingleThreadedExecutor::new());
            }
            let long = || std::thread::sleep(Duration::from_millis(40));
            schedule.add_systems((long, long, long));
            schedule.run(&mut world);
            let ((), cost) = measure_launch_cost(|| schedule.run(&mut world));
            assert!(cost > Duration::ZERO);
            assert!(cost < Duration::from_millis(20), "{parallel} : {cost:?}");
        }
    }
}
