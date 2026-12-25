//! Temps local : les zones agitées avancent à petits pas, les autres à grands pas, et toutes se
//! retrouvent à la fin du tick.

/// Cadence d'une zone : `2^rang` pas dans le tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Rhythm(pub u8);

impl Rhythm {
    /// Cadence la plus lente dont les pas ne dépassent pas `stable` secondes, dans un tick de
    /// `tick` secondes, sans dépasser `finest`.
    #[must_use]
    pub fn of(stable: f32, tick: f32, finest: Self) -> Self {
        let mut rank = 0;
        // Un pas à peine trop long ne vaut pas de doubler le travail.
        while rank < finest.0 && tick / (1_u32 << rank) as f32 > stable * 1.001 {
            rank += 1;
        }
        Self(rank)
    }

    /// Pas dans le tick.
    #[must_use]
    pub fn steps(self) -> u32 {
        1 << self.0.min(16)
    }
}

/// Avancée d'un tick, découpé au pas de la zone la plus rapide.
///
/// ```
/// # use se_detail::{Beat, Rhythm};
/// // Une zone à 4 pas, une à 1 pas : la lente avance au dernier temps, quand tout se recale.
/// let slow: Vec<u32> = Beat::over(Rhythm(2)).filter(|b| b.plays(Rhythm(0))).map(|b| b.now).collect();
/// assert_eq!(slow, [3]);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Beat {
    /// Temps en cours, de 0 à `2^rang - 1`.
    pub now: u32,
    finest: Rhythm,
}

impl Beat {
    /// Tous les temps d'un tick dont la zone la plus rapide suit `finest`.
    pub fn over(finest: Rhythm) -> impl Iterator<Item = Self> {
        (0..finest.steps()).map(move |now| Self { now, finest })
    }

    /// `true` si une zone de cadence `rhythm` finit un de ses pas à ce temps.
    #[must_use]
    pub fn plays(self, rhythm: Rhythm) -> bool {
        let gap = self.finest.0.saturating_sub(rhythm.0);
        (self.now + 1).is_multiple_of(1 << gap.min(16))
    }

    /// `true` si une zone de cadence `rhythm` commence un de ses pas à ce temps : elle calcule
    /// ce qu'elle donne aux autres, qui le gardent jusqu'à son pas suivant.
    #[must_use]
    pub fn starts(self, rhythm: Rhythm) -> bool {
        let gap = self.finest.0.saturating_sub(rhythm.0);
        self.now.is_multiple_of(1 << gap.min(16))
    }

    /// Part du tick déjà passée à la fin de ce temps ; vaut exactement 1 au dernier.
    #[must_use]
    pub fn progress(self) -> f32 {
        (self.now + 1) as f32 / self.finest.steps() as f32
    }
}

/// Rapproche les cadences de zones voisines : un rang d'écart au plus, sinon ce que l'une envoie
/// à l'autre pendant un grand pas ne serait plus juste. Seules les lentes accélèrent.
pub fn balance(rhythms: &mut [Rhythm], links: &[(u32, u32)]) {
    let finest = rhythms.iter().max().map_or(0, |r| r.0);
    for _ in 0..finest {
        let mut moved = false;
        for (a, b) in links {
            let (a, b) = (*a as usize, *b as usize);
            let floor = rhythms[a].0.max(rhythms[b].0).saturating_sub(1);
            for k in [a, b] {
                if rhythms[k].0 < floor {
                    rhythms[k].0 = floor;
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_zone_meets_the_others_at_the_end_of_the_tick() {
        for rank in 0..=3 {
            let r = Rhythm(rank);
            let begun = Beat::over(Rhythm(3)).filter(|b| b.starts(r));
            assert_eq!(begun.count() as u32, r.steps());
            assert!(Beat::over(Rhythm(3)).next().is_some_and(|b| b.starts(r)));
            let played = Beat::over(Rhythm(3)).filter(|b| b.plays(r));
            assert_eq!(played.count() as u32, r.steps());
            let last = Beat::over(Rhythm(3)).last().unwrap();
            assert!(last.plays(r) && last.progress() == 1.0);
        }
    }

    #[test]
    fn a_nervous_zone_takes_more_steps_and_wakes_its_neighbours() {
        let of = |s| Rhythm::of(s, 0.05, Rhythm(4));
        assert_eq!([1.0, 0.05, 0.03, 0.001].map(of), [0, 0, 1, 4].map(Rhythm));
        let mut line = [4, 0, 0, 0, 0].map(Rhythm);
        balance(&mut line, &[(0, 1), (1, 2), (2, 3), (3, 4)]);
        assert_eq!(line, [4, 3, 2, 1, 0].map(Rhythm));
    }
}
