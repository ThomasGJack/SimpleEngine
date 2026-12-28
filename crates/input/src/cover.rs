//! Ce que l'affichage du jeu couvre déjà à l'écran (classement, compteurs, textes), pour poser
//! les boutons tactiles à côté.
//!
//! L'écran est découpé en cases. Une case compte comme prise quand quelque chose s'y affiche
//! assez longtemps, et redevient libre bien après : un texte qui passe ne déplace aucun bouton.

/// Cases dans la hauteur de l'écran.
const ROWS: usize = 45;
/// Temps entre deux lectures (s).
const PERIOD: f32 = 0.2;
/// Une case couverte pendant ce temps est prise (s).
const TAKEN_AFTER: f32 = 0.5;
/// Une case découverte pendant ce temps est libre (s).
const FREE_AFTER: f32 = 4.0;
/// Au-delà de cette part de l'écran, c'est un décor ou un voile, pas une information.
const BACKDROP: f32 = 0.35;
/// Changer de main coûte ce trajet en plus (parts de la hauteur).
const OTHER_HAND: f32 = 1.0;

/// Cases prises de l'écran.
#[derive(Debug, Clone, Default)]
pub(crate) struct ScreenCover {
    aspect: f32,
    columns: usize,
    /// Par case : 0 libre, 1 prise ; entre les deux, elle garde son dernier état.
    heat: Vec<f32>,
    taken: Vec<bool>,
    since: f32,
}

impl ScreenCover {
    /// Lit les rectangles affichés (gauche, haut, droite, bas, en parts de l'écran), `dt`
    /// secondes après la dernière fois. `true` si des cases ont changé d'état.
    pub(crate) fn read(&mut self, shown: &[[f32; 4]], aspect: f32, dt: f32) -> bool {
        let aspect = aspect.clamp(0.2, 5.0);
        let first = self.heat.is_empty() || (aspect - self.aspect).abs() > 0.001;
        self.since += dt.max(0.0);
        if !first && self.since < PERIOD {
            return false;
        }
        if first {
            self.aspect = aspect;
            self.columns = ((ROWS as f32 * aspect).round() as usize).max(1);
            self.heat = vec![0.0; ROWS * self.columns];
            self.taken = vec![false; ROWS * self.columns];
        }
        let mut covered = vec![false; self.heat.len()];
        for rect in shown {
            let [left, top, right, bottom] = rect.map(|v| v.clamp(0.0, 1.0));
            if (right - left) * (bottom - top) > BACKDROP {
                continue;
            }
            let columns = span(left, right, self.columns);
            for row in span(top, bottom, ROWS) {
                for column in columns.clone() {
                    covered[row * self.columns + column] = true;
                }
            }
        }
        let mut changed = first;
        for ((heat, taken), covered) in self.heat.iter_mut().zip(&mut self.taken).zip(covered) {
            let step = match (covered, first) {
                (true, true) => 1.0,
                (true, false) => self.since / TAKEN_AFTER,
                (false, _) => -self.since / FREE_AFTER,
            };
            *heat = (*heat + step).clamp(0.0, 1.0);
            let now = *heat >= 1.0 || (*taken && *heat > 0.0);
            changed |= now != *taken;
            *taken = now;
        }
        self.since = 0.0;
        changed
    }

    /// Un disque de ce diamètre (part de la hauteur) tient en `at` sans rien cacher.
    fn is_free(&self, at: [f32; 2], size: f32) -> bool {
        let half = size * 0.5;
        let wide = half / self.aspect;
        span(at[1] - half, at[1] + half, ROWS).all(|row| {
            span(at[0] - wide, at[0] + wide, self.columns).all(|column| {
                let [x, y] = self.center(row, column);
                ((x - at[0]) * self.aspect).hypot(y - at[1]) > half
                    || !self.taken[row * self.columns + column]
            })
        })
    }

    fn center(&self, row: usize, column: usize) -> [f32; 2] {
        [
            (column as f32 + 0.5) / self.columns as f32,
            (row as f32 + 0.5) / ROWS as f32,
        ]
    }

    /// Places des boutons `wanted` (centre, diamètre, déplaçable) : la leur si elle est libre,
    /// sinon la place libre la plus proche. Sans place libre, un bouton reste où il est.
    pub(crate) fn arrange(&self, wanted: &[([f32; 2], f32, bool)]) -> Vec<[f32; 2]> {
        let mut places: Vec<[f32; 2]> = wanted.iter().map(|(at, ..)| *at).collect();
        if self.heat.is_empty() {
            return places;
        }
        let (mut settled, moving): (Vec<usize>, Vec<usize>) = (0..wanted.len())
            .partition(|&i| !wanted[i].2 || self.is_free(wanted[i].0, wanted[i].1));
        for i in moving {
            let (from, size, _) = wanted[i];
            let half = size * 0.5;
            // Un bouton voulu au ras du bord peut y rester.
            let edge = |v: f32, half: f32| half.min(v).min(1.0 - v).max(0.0);
            let (edge_x, edge_y) = (edge(from[0], half / self.aspect), edge(from[1], half));
            let away = |a: [f32; 2], b: [f32; 2]| ((a[0] - b[0]) * self.aspect).hypot(a[1] - b[1]);
            let found = (0..ROWS)
                .flat_map(|row| (0..self.columns).map(move |column| (row, column)))
                .map(|(row, column)| self.center(row, column))
                .filter(|at| {
                    (edge_x..=1.0 - edge_x).contains(&at[0])
                        && (edge_y..=1.0 - edge_y).contains(&at[1])
                        && settled
                            .iter()
                            .all(|&j| away(places[j], *at) >= (wanted[j].1 + size) * 0.5)
                })
                .map(|at| {
                    let crossing = (at[0] < 0.5) != (from[0] < 0.5);
                    let cost = away(from, at) + if crossing { OTHER_HAND } else { 0.0 };
                    (cost, at)
                })
                .filter(|(_, at)| self.is_free(*at, size))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, at)) = found {
                places[i] = at;
            }
            settled.push(i);
        }
        places
    }
}

/// Cases touchées par l'intervalle `from`..`to` (parts de l'écran), sur `count`.
fn span(from: f32, to: f32, count: usize) -> std::ops::Range<usize> {
    let cell = |v: f32| v.clamp(0.0, 1.0) * count as f32;
    let start = (cell(from) + 0.001).floor() as usize;
    let end = ((cell(to) - 0.001).ceil().max(0.0) as usize).min(count);
    start.min(end)..end
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASPECT: f32 = 2.0;
    const RANKING: [f32; 4] = [0.0, 0.0, 0.2, 0.4];

    #[test]
    fn a_button_leaves_the_ranking_for_the_nearest_free_place() {
        let mut cover = ScreenCover::default();
        assert!(cover.read(&[RANKING], ASPECT, 0.0));
        let places = cover.arrange(&[
            ([0.055, 0.22], 0.16, true),
            ([0.24, 0.22], 0.16, true),
            ([0.1, 0.1], 0.16, false),
        ]);
        assert!(cover.is_free(places[0], 0.16), "{places:?}");
        assert!(places[0][0] < 0.35, "loin du pouce : {places:?}");
        // Une place libre, ou choisie par le joueur, ne bouge pas.
        assert_eq!(places[1..], [[0.24, 0.22], [0.1, 0.1]]);
        let gap = ((places[0][0] - 0.24) * ASPECT).hypot(places[0][1] - 0.22);
        assert!(gap >= 0.16, "deux boutons l'un sur l'autre : {places:?}");
    }

    #[test]
    fn a_passing_text_moves_nothing_and_a_backdrop_does_not_count() {
        let mut cover = ScreenCover::default();
        cover.read(&[[0.0, 0.0, 1.0, 1.0]], ASPECT, 0.0);
        assert!(cover.is_free([0.5, 0.5], 0.2));
        assert!(!cover.read(&[RANKING], ASPECT, 0.2));
        for _ in 0..30 {
            assert!(!cover.read(&[], ASPECT, 0.2));
        }
        // Un affichage qui dure compte ; caché un instant, il compte toujours.
        let changes = (0..5)
            .filter(|_| cover.read(&[RANKING], ASPECT, 0.2))
            .count();
        assert_eq!(changes, 1);
        assert!(!cover.read(&[], ASPECT, 1.0));
        assert!(!cover.is_free([0.1, 0.2], 0.1));
        assert!(cover.read(&[], ASPECT, 4.0));
        assert!(cover.is_free([0.1, 0.2], 0.1));
    }

    #[test]
    fn a_full_screen_leaves_the_buttons_in_place() {
        let mut cover = ScreenCover::default();
        let halves = [0.0, 0.25, 0.5, 0.75].map(|x| [x, 0.0, x + 0.25, 1.0]);
        cover.read(&halves, ASPECT, 0.0);
        assert_eq!(cover.arrange(&[([0.8, 0.8], 0.16, true)]), [[0.8, 0.8]]);
    }
}
