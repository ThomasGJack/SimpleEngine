//! Recherche des meilleurs réglages : l'image la plus proche de l'ultra parmi celles qui tiennent
//! la cadence. Ce fichier ne connaît pas la carte graphique : il demande des mesures à un
//! [`Meter`].
//!
//! 1. Les quatre préréglages sont mesurés. Le meilleur qui tient sert de départ : le résultat ne
//!    peut donc pas être moins bon que lui.
//! 2. Autour du départ, chaque réglage est changé seul : ce que chaque niveau coûte, et ce qu'il
//!    change à l'image.
//! 3. Le meilleur ensemble qui tient dans le temps est calculé d'un coup (problème du sac à dos),
//!    puis mesuré en vrai : deux économies ne s'ajoutent pas toujours.
//! 4. On recommence depuis le nouveau point tant que l'image s'améliore et qu'il reste du temps.
//! 5. Le résultat est vérifié sur un essai plus long.

use std::collections::BTreeMap;

use super::knobs::{Choice, Space};

/// Part du temps d'une image que les réglages peuvent prendre : le reste absorbe l'interface et
/// les moments un peu plus chargés.
pub const MARGIN: f32 = 0.90;
/// Part à ne pas dépasser pendant la vérification.
pub const VERIFIED: f32 = 0.93;
/// Écart de temps ou d'image trop petit pour être une vraie différence.
const SAME_MS: f32 = 0.02;
const SAME_GAP: f32 = 2e-4;
/// Deux images dont les écarts diffèrent de moins sont aussi belles l'une que l'autre.
const SAME_IMAGE: f32 = 1.01;
/// Les réglages déjà en place restent tant que rien n'est plus fidèle qu'eux de cette part :
/// relancer la recherche ne change pas le jeu pour un gain à peine visible.
const KEEP: f32 = 1.10;
/// Finesse du calcul du meilleur ensemble (ms).
const STEP_MS: f32 = 0.01;
/// Ensembles essayés autour d'un même point.
const TRIES: usize = 4;
/// Points de départ successifs au plus.
const ROUNDS: usize = 8;

/// Mesure d'un choix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Temps d'une image dans la vue la plus lourde (ms).
    pub ms: f32,
    /// Écart à l'image « ultra », à l'arrêt et en mouvement (0 : la même).
    pub gap: f32,
}

/// La recherche s'arrête : annulée, ou mesure impossible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped(pub String);

/// Ce qui mesure.
pub trait Meter {
    /// Mesure de l'ultra, connue d'avance : c'est elle qui sert de référence.
    fn ultra(&self) -> Point;

    /// Mesure chaque choix.
    ///
    /// # Errors
    /// Recherche annulée ou rendu impossible.
    fn measure(&mut self, choices: &[Choice]) -> Result<Vec<Point>, Stopped>;

    /// Temps d'une image sur un essai long (ms).
    ///
    /// # Errors
    /// Voir [`Self::measure`].
    fn verify(&mut self, choice: &Choice) -> Result<f32, Stopped>;

    /// Reste-t-il du temps pour `count` mesures de plus ?
    fn time_for(&self, count: usize) -> bool;
}

/// Ce qu'un niveau changerait au réglage trouvé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Effect {
    /// Réglage (indice dans le [`Space`]).
    pub knob: usize,
    /// Niveau du réglage trouvé.
    pub kept: u8,
    /// Niveau comparé.
    pub other: u8,
    /// Temps en plus avec cet autre niveau (ms).
    pub ms: f32,
    /// Écart à l'ultra en plus avec cet autre niveau.
    pub gap: f32,
}

/// Résultat d'une recherche.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Réglages choisis.
    pub choice: Choice,
    /// Leur mesure ; le temps est celui de la vérification.
    pub point: Point,
    /// Ultra, haut, moyen, bas.
    pub presets: [Point; 4],
    /// La cadence demandée est tenue.
    pub holds: bool,
    /// Choix mesurés.
    pub tried: usize,
    /// Ce que coûtent et changent les autres niveaux.
    pub effects: Vec<Effect>,
}

/// Effet de chaque changement seul, mesuré depuis un point.
type Model = BTreeMap<(usize, u8), Point>;

/// Meilleur ensemble de changements autour de `from` : écart total le plus petit pour `budget`
/// ms de plus au plus (négatif : il faut en rendre). `strain` : les coûts sont multipliés
/// d'autant quand un essai a montré qu'ils étaient sous-estimés.
fn best_set(from: &Choice, model: &Model, budget: f32, strain: f32) -> Choice {
    let mut knobs: BTreeMap<usize, Vec<(u8, f32, f32)>> = BTreeMap::new();
    for ((knob, level), p) in model {
        let kept = from.get(*knob).copied().unwrap_or(0);
        if kept != *level {
            let ms = if p.ms > 0.0 {
                p.ms * strain
            } else {
                p.ms / strain
            };
            (knobs.entry(*knob).or_insert_with(|| vec![(kept, 0.0, 0.0)]))
                .push((*level, ms, p.gap));
        }
    }
    let knobs: Vec<_> = knobs.into_iter().collect();
    let least = |levels: &[(u8, f32, f32)]| levels.iter().map(|l| l.1).fold(f32::MAX, f32::min);
    let floor: f32 = knobs.iter().map(|(_, l)| least(l)).sum();
    let mut out = from.clone();
    if budget < floor {
        // Même au plus léger, le temps manque : tout au plus léger.
        for (knob, levels) in &knobs {
            if let Some(l) = levels.iter().min_by(|a, b| a.1.total_cmp(&b.1)) {
                out[*knob] = l.0;
            }
        }
        return out;
    }
    let cells = ((budget - floor) / STEP_MS) as usize;
    let cells = cells.min(20_000);
    // best[c] : écart le plus petit en dépensant au plus c pas.
    let mut best = vec![0.0f32; cells + 1];
    let mut picks: Vec<Vec<u8>> = Vec::with_capacity(knobs.len());
    for (_, levels) in &knobs {
        let least = least(levels);
        let mut next = vec![f32::MAX; cells + 1];
        let mut pick = vec![0u8; cells + 1];
        for (n, (_, ms, gap)) in levels.iter().enumerate() {
            let cost = ((ms - least) / STEP_MS).ceil() as usize;
            // À écart égal, le moins cher : l'image d'un joueur a des moments plus chargés.
            let gap = gap + (ms - least) * 1e-5;
            for c in cost..=cells {
                let total = best[c - cost] + gap;
                if total < next[c] {
                    next[c] = total;
                    pick[c] = n as u8;
                }
            }
        }
        best = next;
        picks.push(pick);
    }
    let mut left = cells;
    for ((knob, levels), pick) in knobs.iter().zip(&picks).rev() {
        let (level, ms, _) = levels[usize::from(pick[left])];
        out[*knob] = level;
        left -= (((ms - least(levels)) / STEP_MS).ceil() as usize).min(left);
    }
    out
}

/// Tout ce qui a été mesuré.
struct Log {
    seen: Vec<(Choice, Point)>,
}

impl Log {
    fn best(&self, goal: f32) -> Option<(Choice, Point)> {
        (self.seen.iter())
            .filter(|(_, p)| p.ms <= goal)
            .min_by(|a, b| a.1.gap.total_cmp(&b.1.gap))
            .cloned()
    }

    /// La moins chère des images aussi belles que la meilleure : à écart égal, le hasard des
    /// mesures choisirait. `known` passe devant s'il tient et fait presque aussi bien.
    fn calmest(&self, goal: f32, known: Option<&Choice>) -> Option<(Choice, Point)> {
        let (_, best) = self.best(goal)?;
        let kept = (self.seen.iter())
            .find(|(c, p)| Some(c) == known && p.ms <= goal && p.gap <= best.gap * KEEP);
        if kept.is_some() {
            return kept.cloned();
        }
        (self.seen.iter())
            .filter(|(_, p)| p.ms <= goal && p.gap <= best.gap * SAME_IMAGE)
            .min_by(|a, b| a.1.ms.total_cmp(&b.1.ms))
            .cloned()
    }

    fn fastest(&self) -> Option<(Choice, Point)> {
        (self.seen.iter())
            .min_by(|a, b| a.1.ms.total_cmp(&b.1.ms))
            .cloned()
    }

    fn measure(
        &mut self,
        meter: &mut dyn Meter,
        choices: &[Choice],
    ) -> Result<Vec<Point>, Stopped> {
        let points = meter.measure(choices)?;
        for (choice, point) in choices.iter().zip(&points) {
            self.seen.push((choice.clone(), *point));
        }
        Ok(points)
    }
}

/// Cherche les réglages les plus proches de l'ultra sous `limit` ms par image. `known` : réglages
/// trouvés auparavant, essayés d'abord.
///
/// # Errors
/// Recherche annulée ou rendu impossible.
pub fn search(
    space: &Space,
    meter: &mut dyn Meter,
    limit: f32,
    known: Option<Choice>,
) -> Result<Found, Stopped> {
    let mut log = Log { seen: Vec::new() };
    let ultra = meter.ultra();
    log.seen.push((space.preset(0), ultra));
    let mut first: Vec<Choice> = (1..4).map(|i| space.preset(i)).collect();
    first.extend(known.clone());
    let points = log.measure(meter, &first)?;
    let &[high, medium, low, ..] = points.as_slice() else {
        return Err(Stopped("préréglages non mesurés".to_owned()));
    };
    let presets = [ultra, high, medium, low];
    let mut goal = limit * MARGIN;
    let mut model = Model::new();
    let mut around = Choice::new();
    if ultra.ms > goal {
        climb(space, meter, &mut log, goal, &mut (&mut model, &mut around))?;
    }
    // Vérification longue ; un réglage trop juste laisse la place au suivant.
    let mut checked = None;
    for _ in 0..3 {
        let (choice, point) = match log.calmest(goal, known.as_ref()).or_else(|| log.fastest()) {
            Some(found) => found,
            None => return Err(Stopped("rien n'a pu être mesuré".to_owned())),
        };
        let ms = meter.verify(&choice)?;
        let holds = ms <= limit * VERIFIED;
        checked = Some((choice, Point { ms, ..point }, holds));
        if holds || point.ms > goal {
            break;
        }
        // Le temps court annonçait moins : la barre baisse d'autant.
        goal = (point.ms - SAME_MS).min(goal * limit * MARGIN / ms);
    }
    let Some((choice, point, holds)) = checked else {
        return Err(Stopped("rien n'a pu être vérifié".to_owned()));
    };
    let effects = (model.iter())
        .filter(|((knob, level), _)| {
            choice.get(*knob) == around.get(*knob) && choice.get(*knob) != Some(level)
        })
        .map(|((knob, level), p)| Effect {
            knob: *knob,
            kept: choice.get(*knob).copied().unwrap_or(0),
            other: *level,
            ms: p.ms,
            gap: p.gap,
        })
        .collect();
    Ok(Found {
        choice,
        point,
        presets,
        holds,
        tried: log.seen.len(),
        effects,
    })
}

/// Étapes 2 à 4. `known` : effets mesurés en dernier, et le point autour duquel ils l'ont été.
fn climb(
    space: &Space,
    meter: &mut dyn Meter,
    log: &mut Log,
    goal: f32,
    (model, around): &mut (&mut Model, &mut Choice),
) -> Result<(), Stopped> {
    for _ in 0..ROUNDS {
        let Some((from, start)) = log.best(goal).or_else(|| log.fastest()) else {
            return Ok(());
        };
        if from == **around {
            return Ok(());
        }
        // Les rayons, sur ce départ puis sur des préréglages plus légers s'il le faut.
        let mut lit = false;
        for base in [from.clone(), space.preset(2), space.preset(3)] {
            let sizes = space.lit_by_rays(&base);
            let Some((smallest, larger)) = sizes.split_first() else {
                break;
            };
            let new = log.seen.iter().all(|(seen, _)| seen != smallest);
            if !new || !meter.time_for(sizes.len() + 4) {
                break;
            }
            lit = true;
            let mut choices = vec![smallest.clone()];
            choices.extend(space.with_light_rays(&base));
            let mut holds = |log: &mut Log, choices: &[Choice]| {
                let points = log.measure(meter, choices)?;
                Ok::<_, Stopped>(points.first().is_some_and(|p| p.ms <= goal))
            };
            if !holds(log, &choices)? {
                continue;
            }
            // Une image plus grande coûte plus : inutile d'aller après la première qui dépasse.
            for choice in larger {
                if !holds(log, std::slice::from_ref(choice))? {
                    break;
                }
            }
            break;
        }
        if lit {
            // Le meilleur départ a pu changer.
            continue;
        }
        let too_slow = start.ms > goal;
        let mut moves = space.moves(&from);
        // Le temps peut manquer : d'abord ce qui promettait le plus, puis ce qui est inconnu.
        moves.sort_by(|a, b| {
            let worth = |m: &(usize, u8)| match model.get(m) {
                Some(p) if too_slow => p.ms,
                Some(p) => p.gap,
                None => 0.0,
            };
            // Sinon ce qui va dans le bon sens : vers l'ultra (niveau 0) s'il reste du temps.
            let wrong = |m: &(usize, u8)| (m.1 < from[m.0]) == too_slow;
            worth(a).total_cmp(&worth(b)).then(wrong(a).cmp(&wrong(b)))
        });
        **around = from.clone();
        let mut fresh = Model::new();
        for group in moves.chunks(6) {
            // Toujours de quoi essayer l'ensemble et le vérifier.
            if !meter.time_for(group.len() + 3) {
                break;
            }
            // Le départ est remesuré à chaque fois : la carte chauffe et change de fréquence.
            let mut choices = vec![from.clone()];
            choices.extend(group.iter().map(|(knob, level)| {
                let mut choice = from.clone();
                choice[*knob] = *level;
                choice
            }));
            let points = log.measure(meter, &choices)?;
            let Some((here, points)) = points.split_first() else {
                break;
            };
            for (step, p) in group.iter().zip(points) {
                let (ms, gap) = (p.ms - here.ms, p.gap - here.gap);
                let effect = Point {
                    ms: if ms.abs() < SAME_MS { 0.0 } else { ms },
                    gap: if gap.abs() < SAME_GAP { 0.0 } else { gap },
                };
                fresh.insert(*step, effect);
            }
        }
        if fresh.is_empty() {
            return Ok(());
        }
        **model = fresh;
        let mut strain = 1.0f32;
        for _ in 0..TRIES {
            let choice = best_set(&from, model, goal - start.ms, strain);
            let tried = log.seen.iter().any(|(c, _)| *c == choice);
            if tried || !meter.time_for(3) {
                break;
            }
            let Some(p) = log
                .measure(meter, std::slice::from_ref(&choice))?
                .first()
                .copied()
            else {
                break;
            };
            if p.ms <= goal {
                break;
            }
            strain *= (1.0 + (p.ms - goal) / goal * 2.0).clamp(1.08, 2.0);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::RenderSettings;

    /// Carte graphique imaginaire : chaque niveau a son coût et son écart, qui ne s'ajoutent pas
    /// tout à fait.
    struct Fake<'a> {
        space: &'a Space,
        left: usize,
        speed: f32,
        noise: u32,
        /// Lumière par rayons très chère, dont le prix suit la taille de l'image.
        rays: bool,
    }

    impl Fake<'_> {
        fn point(&mut self, choice: &Choice) -> Point {
            let (mut ms, mut gap) = (2.0, 0.0f32);
            for (i, level) in choice.iter().enumerate().skip(1) {
                let name = self.space.knob(i).unwrap().name;
                let weight = 1.0 + (name.len() * 7 % 5) as f32;
                let worst = 0.002 * (1 + name.as_bytes()[0] % 9) as f32;
                let part = 1.0 / f32::from(*level + 1);
                ms += weight * part;
                gap += (worst * f32::from(*level)).powi(2);
            }
            if self.rays {
                let post = self.space.post(choice);
                if post.ray_tracing.path_lighting {
                    ms += 40.0 * post.render_scale.powi(2);
                } else {
                    gap += 0.3f32.powi(2);
                }
            }
            self.noise = self.noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let noise = ((self.noise >> 16) % 200) as f32 / 10_000.0 - 0.01;
            Point {
                ms: ms * self.speed * (1.0 + noise),
                gap: gap.sqrt(),
            }
        }
    }

    impl Meter for Fake<'_> {
        fn ultra(&self) -> Point {
            let mut copy = Fake { ..*self };
            copy.point(&self.space.preset(0))
        }

        fn measure(&mut self, choices: &[Choice]) -> Result<Vec<Point>, Stopped> {
            self.left = self.left.saturating_sub(choices.len());
            Ok(choices.iter().map(|c| self.point(c)).collect())
        }

        fn verify(&mut self, choice: &Choice) -> Result<f32, Stopped> {
            Ok(self.point(choice).ms)
        }

        fn time_for(&self, count: usize) -> bool {
            self.left >= count
        }
    }

    fn run(speed: f32, noise: u32) -> Found {
        run_from(speed, noise, None, false)
    }

    fn run_from(speed: f32, noise: u32, known: Option<Choice>, rays: bool) -> Found {
        let space = Space::new(&RenderSettings::default(), false).unwrap();
        let mut fake = Fake {
            space: &space,
            left: 160,
            speed,
            noise,
            rays,
        };
        search(&space, &mut fake, 1000.0 / 60.0, known).unwrap()
    }

    #[test]
    fn it_beats_the_best_preset_that_holds() {
        let limit = 1000.0 / 60.0;
        for speed in [0.25, 0.3, 0.35, 0.4] {
            let mut better = 0;
            for noise in 0..24 {
                let found = run(speed, 7 + noise * 9_992);
                assert!(found.holds, "vitesse {speed} : {found:?}");
                assert!(found.point.ms <= limit);
                let preset = (found.presets.iter())
                    .filter(|p| p.ms <= limit * MARGIN)
                    .map(|p| p.gap)
                    .fold(f32::MAX, f32::min);
                assert!(found.point.gap <= preset, "vitesse {speed} : {found:?}");
                better += usize::from(found.point.gap <= preset * 0.8);
            }
            // Le bruit des mesures dépasse ici l'effet de plusieurs réglages.
            assert!(better >= 19, "vitesse {speed} : {better} sur 24");
        }
    }

    #[test]
    fn two_searches_agree() {
        // Relancer la recherche repart de ce qu'elle avait trouvé.
        let mut same = 0;
        for noise in 0..20 {
            let a = run(0.3, 7 + noise * 9_992);
            let b = run_from(0.3, 5 + noise * 7_919, Some(a.choice.clone()), false);
            let ratio = a.point.ms / b.point.ms;
            // Sinon, seulement pour une image nettement plus fidèle.
            if (ratio - 1.0).abs() < 0.05 {
                same += 1;
            } else {
                assert!(b.point.gap * KEEP < a.point.gap, "{a:?}\n{b:?}");
            }
        }
        assert!(same >= 18, "{same} sur 20");
    }

    #[test]
    fn light_by_rays_is_found_in_a_smaller_image() {
        let space = Space::new(&RenderSettings::default(), false).unwrap();
        for noise in 0..12 {
            let found = run_from(0.3, 7 + noise * 9_992, None, true);
            let post = space.post(&found.choice);
            assert!(found.holds && post.ray_tracing.path_lighting, "{found:?}");
            assert!(post.render_scale < 1.0);
        }
    }

    #[test]
    fn between_equal_images_the_cheapest_wins() {
        let seen = [(9.0, 0.0500), (6.0, 0.0504), (4.0, 0.0600), (20.0, 0.01)];
        let log = Log {
            seen: (seen.iter().enumerate())
                .map(|(i, &(ms, gap))| (vec![i as u8], Point { ms, gap }))
                .collect(),
        };
        assert_eq!(log.best(10.0).unwrap().0, vec![0]);
        assert_eq!(log.calmest(10.0, None).unwrap().0, vec![1]);
        // Déjà en place : elle reste, sauf si une autre est nettement plus fidèle.
        assert_eq!(log.calmest(10.0, Some(&vec![0])).unwrap().0, vec![0]);
        assert_eq!(log.calmest(10.0, Some(&vec![2])).unwrap().0, vec![1]);
        assert_eq!(log.calmest(7.0, Some(&vec![0])).unwrap().0, vec![1]);
        assert!(log.calmest(1.0, None).is_none());
    }

    #[test]
    fn ultra_stays_when_it_holds() {
        let found = run(0.05, 1);
        assert_eq!(found.point.gap, 0.0);
        assert_eq!(found.tried, 4);
        assert!(found.choice.iter().all(|l| *l == 0));
    }

    #[test]
    fn a_card_too_slow_gets_the_lightest_image() {
        let found = run(5.0, 1);
        assert!(!found.holds);
        assert!(found.point.ms < found.presets[3].ms * 0.99, "{found:?}");
    }

    #[test]
    fn the_best_set_respects_the_budget() {
        let from: Choice = vec![0, 1, 1, 1];
        let step = |ms, gap| Point { ms, gap };
        let model = Model::from([
            ((1, 0), step(2.0, -0.10)),
            ((2, 0), step(1.0, -0.06)),
            ((3, 0), step(1.0, -0.05)),
            ((3, 2), step(-1.0, 0.01)),
        ]);
        // Trois ms : tout le plus fin ne tient pas, sauf en rendant le troisième.
        assert_eq!(best_set(&from, &model, 2.01, 1.0), vec![0, 0, 0, 2]);
        assert_eq!(best_set(&from, &model, 1.01, 1.0), vec![0, 0, 1, 2]);
        assert_eq!(best_set(&from, &model, 5.0, 1.0), vec![0, 0, 0, 0]);
        assert_eq!(best_set(&from, &model, -1.0, 1.0), vec![0, 1, 1, 2]);
        assert_eq!(best_set(&from, &model, -3.0, 1.0), vec![0, 1, 1, 2]);
    }
}
