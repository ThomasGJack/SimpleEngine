//! Phase 173 : programme de l'éclairage « ultra » taillé pour la scène.
//!
//! Un GPU réserve à chaque rayon de quoi exécuter tout le programme, même les parties que la scène
//! n'utilise jamais : mesuré sur RTX, retirer le verre, les cartes, la neige ou les objets mobiles
//! d'une scène qui n'en a pas rend la lumière un tiers moins chère, avec exactement la même image.
//! Le programme général sert donc tout de suite, et celui qui ne contient que l'utile, compilé à
//! côté du jeu, le remplace dès qu'il est prêt. Une partie qui apparaît ensuite dans la scène fait
//! revenir le programme général, ou un autre qui la connaît : l'image est juste à chaque instant.

use crate::three::pipelines::{ComputePipeline, Job, Later};

/// Parties du programme, un bit chacune.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Features(u32);

/// Noms dans `trace.wgsl`, dans l'ordre des bits.
const NAMES: [&str; 20] = [
    "MOVING",
    "SUN",
    "LAMPS",
    "LAMP_SHAPES",
    "GLOW",
    "TREES",
    "CLEAR",
    "GLASS",
    "MAPS",
    "COATS",
    "PATTERNS",
    "SNOW",
    "AIMS",
    "LIVING",
    "METER",
    "WEAR",
    "CASTERS",
    "WATER",
    "PANES",
    "CAUSTICS",
];

impl Features {
    /// Objets qui bougent.
    pub(crate) const MOVING: Self = Self(1);
    pub(crate) const SUN: Self = Self(1 << 1);
    pub(crate) const LAMPS: Self = Self(1 << 2);
    /// Lampes qui ne sont pas de simples points : projecteurs, panneaux, tubes, profils.
    pub(crate) const LAMP_SHAPES: Self = Self(1 << 3);
    /// Objets lumineux.
    pub(crate) const GLOW: Self = Self(1 << 4);
    /// Sources tirées par leur arbre (`tree.rs`).
    pub(crate) const TREES: Self = Self(1 << 5);
    /// Objets que la lumière traverse, verre ou découpe.
    pub(crate) const CLEAR: Self = Self(1 << 6);
    pub(crate) const GLASS: Self = Self(1 << 7);
    /// Matières à cartes (relief, surface, émission).
    pub(crate) const MAPS: Self = Self(1 << 8);
    /// Vernis.
    pub(crate) const COATS: Self = Self(1 << 9);
    /// Motifs procéduraux (rouille, rayures…).
    pub(crate) const PATTERNS: Self = Self(1 << 10);
    pub(crate) const SNOW: Self = Self(1 << 11);
    /// Rebonds qui visent la lumière déjà trouvée (`path_aimed`).
    pub(crate) const AIMS: Self = Self(1 << 12);
    /// Peau, yeux et cheveux (phase 193).
    pub(crate) const LIVING: Self = Self(1 << 13);
    /// Luxmètre : jamais utile à l'image d'un jeu.
    pub(crate) const METER: Self = Self(1 << 14);
    /// Phase 212 : surfaces dont la lumière est lancée en photons.
    pub(crate) const CASTERS: Self = Self(1 << 16);
    /// Eau dont la lumière est lancée en photons.
    pub(crate) const WATER: Self = Self(1 << 17);
    /// Vitres plates qui renvoient le soleil : l'image de référence y lance des photons.
    pub(crate) const PANES: Self = Self(1 << 18);
    /// Lecture des photons rangés dans le monde, par l'image de référence seulement.
    pub(crate) const CAUSTICS: Self = Self(1 << 19);

    /// Objets usés (phase 206).
    pub(crate) const WEAR: Self = Self(1 << 15);

    /// Programme de référence d'une scène sans caustique.
    pub(crate) const ALL: Self = Self(Self::CAUSTICS.0 - 1);
    /// Programmes qui lancent ou lisent des photons rangés dans le monde.
    pub(crate) const PHOTONS: Self = Self(Self::ALL.0 | Self::CAUSTICS.0);
    /// Tout ce qu'un jeu peut montrer.
    pub(crate) const GAME: Self = Self(Self::ALL.0 & !Self::METER.0);

    /// Ajoute `part` si `present`.
    pub(crate) fn note(&mut self, part: Self, present: bool) {
        if present {
            self.0 |= part.0;
        }
    }

    /// Ajoute ou retire `part`.
    pub(crate) fn set(&mut self, part: Self, present: bool) {
        self.0 &= !part.0;
        self.note(part, present);
    }

    pub(crate) fn has(self, part: Self) -> bool {
        self.0 & part.0 != 0
    }

    pub(crate) fn with(self, more: Self) -> Self {
        Self(self.0 | more.0)
    }

    pub(crate) fn covers(self, needed: Self) -> bool {
        needed.0 & !self.0 == 0
    }

    /// Constantes `HAS_…` de `trace.wgsl`.
    pub(crate) fn wgsl(self) -> String {
        (NAMES.iter().enumerate())
            .map(|(bit, name)| format!("const HAS_{name}: bool = {};\n", self.0 >> bit & 1 == 1))
            .collect()
    }
}

/// Images de suite sans nouveauté avant de tailler un programme : une scène qui se charge n'en
/// demande pas un par objet.
const STEADY_FRAMES: u32 = 120;
/// Images pendant lesquelles une partie disparue compte encore : une voiture qui s'arrête un
/// instant ne change pas de programme.
const MEMORY_FRAMES: u32 = 900;
/// Programmes gardés : le jour et la nuit, l'intérieur et la rue.
const MOST_PROGRAMS: usize = 4;

struct Program {
    features: Features,
    pipeline: Later<ComputePipeline>,
    /// Dernière image éclairée avec lui.
    used: u32,
}

/// Usage des programmes taillés à cette image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fit {
    /// Le programme général seul.
    No,
    /// Le programme taillé dès qu'il est compilé, à côté du jeu.
    WhenReady,
    /// Compilé dans l'image s'il manque (bancs, tests).
    Now,
}

/// Prépare le programme de certaines parties.
type Make = dyn Fn(Features) -> Later<ComputePipeline> + Send + Sync;

/// Programmes taillés pour les scènes déjà montrées.
pub(crate) struct Fitted {
    make: Box<Make>,
    programs: Vec<Program>,
    frame: u32,
    /// Dernière image où chaque partie a servi (0 : jamais).
    seen: [u32; NAMES.len()],
    wanted: Features,
    /// Image depuis laquelle `wanted` n'a pas changé.
    since: u32,
}

impl Fitted {
    pub(crate) fn new(make: Box<Make>) -> Self {
        Self {
            make,
            programs: Vec::new(),
            frame: 0,
            seen: [0; NAMES.len()],
            wanted: Features::GAME,
            since: 0,
        }
    }

    /// Compte une image qui utilise `needed`, et range dans `jobs` le programme à compiler s'il en
    /// manque un.
    pub(crate) fn follow(&mut self, needed: Features, jobs: &mut Vec<Job>) {
        self.frame = self.frame.saturating_add(1);
        let mut wanted = Features::default();
        for (bit, seen) in self.seen.iter_mut().enumerate() {
            if needed.0 >> bit & 1 == 1 {
                *seen = self.frame;
            }
            wanted.note(
                Features(1 << bit),
                *seen > 0 && self.frame - *seen < MEMORY_FRAMES,
            );
        }
        if wanted != self.wanted {
            self.wanted = wanted;
            self.since = self.frame;
        }
        let missing =
            self.programs.iter().all(|p| p.features != wanted) && wanted != Features::GAME;
        // Un seul à la fois : le pilote met jusqu'à quatre minutes à en compiler un.
        let idle = self.programs.iter().all(|p| p.pipeline.ready());
        if !missing || !idle || self.frame - self.since < STEADY_FRAMES {
            return;
        }
        self.make_room();
        let pipeline = (self.make)(wanted);
        pipeline.plan(jobs);
        self.programs.push(Program {
            features: wanted,
            pipeline,
            used: self.frame,
        });
    }

    /// Programme fait exactement pour `needed`, compilé sur-le-champ s'il manque.
    pub(crate) fn exact(&mut self, needed: Features) -> &ComputePipeline {
        let known = self.programs.iter().position(|p| p.features == needed);
        let at = known.unwrap_or_else(|| {
            self.make_room();
            self.programs.push(Program {
                features: needed,
                pipeline: (self.make)(needed),
                used: self.frame,
            });
            self.programs.len() - 1
        });
        self.programs[at].pipeline.get()
    }

    /// Oublie le programme qui n'a pas servi depuis le plus longtemps, s'il n'y a plus de place.
    fn make_room(&mut self) {
        if self.programs.len() >= MOST_PROGRAMS
            && let Some(oldest) = (0..self.programs.len()).min_by_key(|&i| self.programs[i].used)
        {
            self.programs.swap_remove(oldest);
        }
    }

    /// Le plus petit programme prêt qui sait tout faire de `needed`.
    pub(crate) fn pick(&mut self, needed: Features) -> Option<&ComputePipeline> {
        let frame = self.frame;
        let best = (self.programs.iter_mut())
            .filter(|p| p.features.covers(needed) && p.pipeline.ready())
            .min_by_key(|p| p.features.0.count_ones())?;
        best.used = frame;
        Some(best.pipeline.get())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_reads_every_part_and_no_other() {
        let source = include_str!("trace.wgsl");
        for name in NAMES {
            assert!(
                source.contains(&format!("HAS_{name}")),
                "HAS_{name} ne sert nulle part"
            );
        }
        let known = Features::ALL.wgsl();
        for word in source.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            assert!(
                !word.starts_with("HAS_") || word == "HAS_" || known.contains(&format!(" {word}:")),
                "{word} n'existe pas ; parties connues : {NAMES:?}"
            );
        }
        assert!(Features::GAME.wgsl().contains("HAS_METER: bool = false"));
        assert!(Features::LAMPS.wgsl().contains("HAS_LAMPS: bool = true"));
        assert!(
            Features::LAMPS
                .wgsl()
                .contains("HAS_LAMP_SHAPES: bool = false")
        );
    }

    /// Programmes demandés sans jamais être compilés.
    fn asked() -> (Fitted, std::sync::Arc<std::sync::Mutex<Vec<Features>>>) {
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let list = std::sync::Arc::clone(&asked);
        let fitted = Fitted::new(Box::new(move |features| {
            if let Ok(mut list) = list.lock() {
                list.push(features);
            }
            Later::new(|| panic!("compilé dans l'image"))
        }));
        (fitted, asked)
    }

    #[test]
    fn a_program_is_asked_once_the_scene_is_steady() {
        let (mut fitted, asked) = asked();
        let mut jobs = Vec::new();
        let list = || asked.lock().map(|l| l.clone()).unwrap_or_default();
        // La scène se charge : une partie de plus toutes les 50 images.
        for part in [Features::SUN, Features::LAMPS, Features::MAPS] {
            for _ in 0..50 {
                fitted.follow(part, &mut jobs);
            }
        }
        assert!(list().is_empty() && jobs.is_empty());
        for _ in 0..200 {
            fitted.follow(Features::SUN, &mut jobs);
        }
        let mut loaded = Features::SUN;
        loaded.note(Features::LAMPS, true);
        loaded.note(Features::MAPS, true);
        assert_eq!((list(), jobs.len()), (vec![loaded], 1));
        // Tant qu'il n'est pas prêt, aucun autre n'est demandé et le programme général sert.
        for _ in 0..3 * MEMORY_FRAMES {
            fitted.follow(Features::SUN, &mut jobs);
        }
        assert_eq!(jobs.len(), 1);
        assert!(fitted.pick(Features::SUN).is_none());
    }

    #[test]
    fn a_scene_that_uses_everything_keeps_the_general_program() {
        let (mut fitted, _) = asked();
        let mut jobs = Vec::new();
        for _ in 0..2 * STEADY_FRAMES {
            fitted.follow(Features::GAME, &mut jobs);
        }
        assert!(jobs.is_empty());
    }
}
