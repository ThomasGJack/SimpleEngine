//! Ce que le testeur surveille pendant qu'il joue, tick après tick.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::Vec3;
use se_ecs::{EntityId, LabelAnchor, Model3d, Sprite, Transform, Transform3d, UiLabel};
use se_ui::{DEFAULT_VIRTUAL_HEIGHT, Font};

use crate::bearings::{Bearings, position};
use crate::defect::{Kind, Suspect};
use crate::game::{Game, Heard, first_id, name_of, place};
use crate::player::Player;
use crate::press::Held;
use crate::progress::Progress;
use crate::scenery::Scenery;

/// Largeur de l'écran jugé (16/9), en unités des textes.
const SCREEN: [f32; 2] = [DEFAULT_VIRTUAL_HEIGHT * 16.0 / 9.0, DEFAULT_VIRTUAL_HEIGHT];
/// Budget d'un tick pour tenir 60 images par seconde (ms).
const BUDGET_MS: f64 = 16.6;

/// Ce qui ne change pas d'une partie à l'autre.
pub struct Lens {
    /// Assets du jeu.
    pub assets: PathBuf,
    /// Commandes comprises.
    pub bearings: Bearings,
    /// Décor.
    pub scenery: Scenery,
    /// Objets creux : numéro → semblable solide.
    pub hollow: BTreeMap<u64, u64>,
    /// Police du jeu.
    pub font: Option<Font>,
    /// Noms réservés qui se dessinent sans fichier.
    pub builtin: fn(&str) -> bool,
}

impl Lens {
    /// Prépare la surveillance.
    #[must_use]
    pub fn new(
        assets: &Path,
        bearings: Bearings,
        scenery: Scenery,
        builtin: fn(&str) -> bool,
    ) -> Self {
        Self {
            builtin,
            assets: assets.to_path_buf(),
            hollow: scenery.hollow().into_iter().collect(),
            font: Font::for_project(assets).ok(),
            bearings,
            scenery,
        }
    }
}

/// Ce qui vient d'arriver au joueur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fate {
    /// Il continue.
    Alive,
    /// Il est mort ou ramené au départ, à cet endroit.
    Died(Vec3),
}

/// Surveillance d'une partie.
pub struct Watch {
    lens: Arc<Lens>,
    player: Player,
    /// Dernière position connue.
    pub hero: Option<Vec3>,
    /// Bouton « recommencer » pressé il y a peu.
    calm: u32,
    below: u32,
    outside: u32,
    inside: BTreeMap<u64, u32>,
    costs: VecDeque<f64>,
    first_cost: Option<f64>,
    first_count: usize,
    counts: VecDeque<usize>,
    looks: BTreeSet<String>,
    sounds: BTreeSet<String>,
    texts: BTreeMap<String, u32>,
    seen: BTreeSet<(Kind, String)>,
    /// La partie n'apprendra plus rien : chute sans fin, hors du monde, calcul trop lent.
    pub over: bool,
    /// Soupçons de cette partie.
    pub suspects: Vec<Suspect>,
}

fn median(values: &VecDeque<f64>) -> f64 {
    let mut sorted: Vec<f64> = values.iter().copied().collect();
    sorted.sort_by(f64::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

/// L'explication en français d'abord, le message de Luau ensuite.
fn plain_cause(message: &str) -> String {
    match message.split_once(". ") {
        Some((raw, help)) if !help.trim().is_empty() => {
            format!(
                "{}. Message exact : {raw}.",
                help.trim().trim_end_matches('.')
            )
        }
        _ => message.to_owned(),
    }
}

/// Texte sans ses nombres : la même erreur à deux moments est une seule erreur.
fn stem(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().take(160) {
        let c = if c.is_ascii_digit() { '#' } else { c };
        if c != '#' || !out.ends_with('#') {
            out.push(c);
        }
    }
    out
}

/// Mots qu'un programme écrit quand une valeur manque.
fn program_words(text: &str) -> Option<&'static str> {
    let has = |word: &str| {
        text.split(|c: char| !c.is_alphanumeric())
            .any(|part| part == word)
    };
    ["nil", "nan", "undefined"]
        .into_iter()
        .find(|w| has(w))
        .or_else(|| text.contains("table: 0x").then_some("table"))
}

/// Rectangle d'un texte à l'écran : gauche, haut, droite, bas.
fn frame(label: &UiLabel, font: &Font) -> [f32; 4] {
    let mut wide = 0.0_f32;
    let mut tall = 0.0;
    for line in label.text.split('\n') {
        let (w, h) = font.measure(line, label.size);
        wide = wide.max(w);
        tall += h;
    }
    let [mut x, mut y] = label.position;
    if label.anchor == LabelAnchor::Center {
        x += (SCREEN[0] - wide) / 2.0;
        y += (SCREEN[1] - tall) / 2.0;
    }
    [x, y, x + wide, y + tall]
}

impl Watch {
    /// Commence à regarder une partie.
    #[must_use]
    pub fn new(lens: Arc<Lens>, player: Player, game: &Game<'_>) -> Self {
        let hero = lens.bearings.hero.and_then(|h| position(game, h));
        Self {
            lens,
            player,
            hero,
            calm: 0,
            below: 0,
            outside: 0,
            inside: BTreeMap::new(),
            costs: VecDeque::new(),
            first_cost: None,
            first_count: game.engine.world.entities().len() as usize,
            counts: VecDeque::new(),
            looks: BTreeSet::new(),
            sounds: BTreeSet::new(),
            texts: BTreeMap::new(),
            seen: BTreeSet::new(),
            over: false,
            suspects: Vec::new(),
        }
    }

    /// Note un soupçon, une seule fois par partie.
    pub fn suspect(
        &mut self,
        game: &Game<'_>,
        kind: Kind,
        key: impl Into<String>,
        about: Option<u64>,
        what: String,
        cause: String,
    ) {
        let key = key.into();
        if self.seen.insert((kind, key.clone())) {
            self.suspects.push(Suspect {
                kind,
                key,
                place: self.hero.filter(|p| p.is_finite()),
                about,
                what,
                cause,
                moves: game.moves.clone(),
                player: self.player,
            });
        }
    }

    /// Regarde le tick qui vient de se jouer.
    pub fn look(&mut self, game: &mut Game<'_>, held: Held, heard: Heard) -> Fate {
        let tick = game.moves.ticks();
        self.hear(game, &heard);
        self.speed(game, &heard, tick);
        if tick.is_multiple_of(10) {
            self.positions(game);
            self.read_texts(game);
        }
        if tick % 20 == 1 {
            self.images(game);
        }
        self.follow(game, held)
    }

    fn hear(&mut self, game: &Game<'_>, heard: &Heard) {
        for (system, message) in &heard.faults {
            self.suspect(
                game,
                Kind::Crash,
                format!("{system} {}", stem(message)),
                None,
                format!("Le système « {system} » s'arrête : {message}"),
                "Une partie du moteur s'est arrêtée sur une valeur imprévue ; ce qu'elle gérait ne bouge plus.".to_owned(),
            );
        }
        for error in &heard.errors {
            let line = error.line.map_or(String::new(), |l| format!(", ligne {l}"));
            self.suspect(
                game,
                Kind::ScriptError,
                format!(
                    "{}:{} {}",
                    error.file,
                    error.line.unwrap_or(0),
                    stem(&error.message)
                ),
                None,
                format!(
                    "Le script « {} » s'arrête sur une erreur{line}.",
                    error.file
                ),
                plain_cause(&error.message),
            );
        }
        let sounds: Vec<String> = heard
            .sounds
            .iter()
            .filter(|s| self.sounds.insert((*s).clone()))
            .cloned()
            .collect();
        for sound in sounds {
            if !se_core::asset_path(&self.lens.assets, &sound).exists() {
                self.suspect(
                    game,
                    Kind::MissingSound,
                    sound.clone(),
                    None,
                    format!("Le jeu veut jouer « {sound} », mais ce son n'existe pas : on n'entend rien."),
                    "Le fichier a un autre nom, ou n'a jamais été ajouté au projet.".to_owned(),
                );
            }
        }
    }

    /// Temps de calcul et objets qui s'accumulent.
    fn speed(&mut self, game: &Game<'_>, heard: &Heard, tick: u32) {
        self.costs.push_back(heard.cost.as_secs_f64() * 1000.0);
        if self.costs.len() > 60 {
            self.costs.pop_front();
        }
        if !tick.is_multiple_of(60) {
            return;
        }
        let now = median(&self.costs);
        let first = *self.first_cost.get_or_insert(now);
        let count = game.engine.world.entities().len() as usize;
        self.counts.push_back(count);
        if self.counts.len() > 8 {
            self.counts.pop_front();
        }
        let growing = self.counts.len() == 8
            && self
                .counts
                .iter()
                .zip(self.counts.iter().skip(1))
                .all(|(a, b)| b >= a);
        if growing && count > self.first_count * 3 && count > self.first_count + 200 {
            let name = self.newest(game);
            self.suspect(
                game,
                Kind::Slow,
                "objets",
                None,
                format!(
                    "Des objets s'accumulent : {} au départ, {count} après {:.0} s de jeu, et ils ne disparaissent jamais.",
                    self.first_count,
                    f64::from(tick) * f64::from(self.lens.bearings.step)
                ),
                format!("Un script crée des objets sans les supprimer{name}. Le jeu ralentira de plus en plus."),
            );
        } else if now > BUDGET_MS && now > first * 4.0 {
            self.over = true;
            self.suspect(
                game,
                Kind::Slow,
                "calcul",
                None,
                format!("Le jeu ralentit : un pas de calcul passe de {first:.1} à {now:.1} ms."),
                "Un script ou la physique fait de plus en plus de travail à cet endroit."
                    .to_owned(),
            );
        }
    }

    /// Nom de l'objet le plus répété parmi ceux créés en jeu.
    fn newest(&self, game: &Game<'_>) -> String {
        let world = &game.engine.world;
        let mut names: BTreeMap<String, usize> = BTreeMap::new();
        for entity in world.iter_entities() {
            if let Some(id) = entity.get::<EntityId>()
                && self.lens.scenery.thing(first_id(world, *id)).is_none()
            {
                *names.entry(name_of(world, entity.id())).or_default() += 1;
            }
        }
        names
            .into_iter()
            .max_by_key(|(_, n)| *n)
            .filter(|(_, n)| *n > 10)
            .map_or(String::new(), |(name, _)| format!(" (« {name} »)"))
    }

    /// Une position qui n'est plus un nombre : l'objet disparaît de l'écran.
    fn positions(&mut self, game: &mut Game<'_>) {
        let world = &mut game.engine.world;
        let mut lost = Vec::new();
        let mut deep = world.query::<(se_ecs::entity::Entity, &Transform3d)>();
        for (entity, t) in deep.iter(world) {
            if !(t.translation.is_finite() && t.rotation.is_finite() && t.scale.is_finite()) {
                lost.push(entity);
            }
        }
        let mut flat = world.query::<(se_ecs::entity::Entity, &Transform)>();
        for (entity, t) in flat.iter(world) {
            if !(t.translation.is_finite() && t.rotation.is_finite() && t.scale.is_finite()) {
                lost.push(entity);
            }
        }
        for entity in lost {
            let id = game.engine.world.get::<EntityId>(entity).map(|i| i.0);
            let name = name_of(&game.engine.world, entity);
            self.suspect(
                game,
                Kind::Crash,
                "position",
                id,
                format!("« {name} » disparaît : sa position n'est plus un nombre."),
                "Un calcul divise par zéro, ou prend la racine d'un nombre négatif.".to_owned(),
            );
        }
    }

    fn images(&mut self, game: &mut Game<'_>) {
        let world = &mut game.engine.world;
        let mut wanted = Vec::new();
        let mut sprites = world.query::<(Option<&EntityId>, &Sprite)>();
        for (id, sprite) in sprites.iter(world) {
            if let Some(image) = Some(&sprite.image).filter(|i| !self.looks.contains(*i)) {
                wanted.push((id.map(|i| i.0), image.clone()));
            }
        }
        let mut models = world.query::<(Option<&EntityId>, &Model3d)>();
        for (id, model) in models.iter(world) {
            if !self.looks.contains(&model.model) {
                wanted.push((id.map(|i| i.0), model.model.clone()));
            }
        }
        for (id, look) in wanted {
            if !self.looks.insert(look.clone()) || look.is_empty() {
                continue;
            }
            let known = if look.starts_with('@') {
                (self.lens.builtin)(&look)
            } else {
                se_core::asset_path(&self.lens.assets, &look).exists()
            };
            if known {
                continue;
            }
            let entity = id.and_then(|i| se_ecs::find_entity(&mut game.engine.world, EntityId(i)));
            let name =
                entity.map_or_else(|| "un objet".to_owned(), |e| name_of(&game.engine.world, e));
            let at = entity.and_then(|e| place(&game.engine.world, e));
            self.suspect(
                game,
                Kind::MissingImage,
                look.clone(),
                id,
                format!("« {name} » ne s'affiche pas : « {look} » n'existe pas."),
                "Le fichier a un autre nom, ou n'a jamais été ajouté au projet.".to_owned(),
            );
            if let (Some(at), Some(last)) = (at, self.suspects.last_mut())
                && last.kind == Kind::MissingImage
            {
                last.place = Some(at);
            }
        }
    }

    fn read_texts(&mut self, game: &mut Game<'_>) {
        let lens = self.lens.clone();
        let world = &mut game.engine.world;
        let mut query = world.query::<(&EntityId, &UiLabel)>();
        let labels: Vec<(u64, UiLabel)> = query
            .iter(world)
            .filter(|(_, l)| l.visible && !l.text.trim().is_empty() && l.color[3] > 0.05)
            .map(|(id, l)| (first_id(world, *id), l.clone()))
            .collect();
        let mut now: Vec<(String, Kind, u64, String, String)> = Vec::new();
        let mut frames: Vec<(u64, [f32; 4], &UiLabel)> = Vec::new();
        for (id, label) in &labels {
            let short: String = label.text.replace('\n', " ").chars().take(40).collect();
            if let Some(word) = program_words(&label.text) {
                now.push((
                    format!("mot {id}"),
                    Kind::BrokenText,
                    *id,
                    format!("Le texte « {short} » montre « {word} » au joueur."),
                    "Le script affiche une valeur qui n'existe pas encore.".to_owned(),
                ));
            }
            let mut tallies = Progress::default();
            crate::progress::read_tallies(*id, &label.text, &mut tallies);
            if let Some(t) = tallies
                .tallies
                .iter()
                .find(|t| t.done < 0 || t.done > t.wanted)
            {
                now.push((
                    format!("compte {id}"),
                    Kind::BrokenText,
                    *id,
                    format!("Le compteur affiche {} sur {}.", t.done, t.wanted),
                    "Le script compte deux fois la même chose, ou ne s'arrête pas au total."
                        .to_owned(),
                ));
            }
            let Some(font) = &lens.font else {
                continue;
            };
            let [left, top, right, bottom] = frame(label, font);
            let cut = [
                (left < -2.0, "à gauche"),
                (top < -2.0, "en haut"),
                (right > SCREEN[0] + 2.0, "à droite"),
                (bottom > SCREEN[1] + 2.0, "en bas"),
            ];
            if let Some((_, side)) = cut.iter().find(|(out, _)| *out) {
                now.push((
                    format!("coupe {id}"),
                    Kind::CutText,
                    *id,
                    format!("Le texte « {short} » est coupé {side} de l'écran."),
                    "Sa position et sa taille le font dépasser de l'écran.".to_owned(),
                ));
            }
            frames.push((*id, [left, top, right, bottom], label));
        }
        for (i, (a, ra, la)) in frames.iter().enumerate() {
            for (b, rb, lb) in &frames[i + 1..] {
                let wide = ra[2].min(rb[2]) - ra[0].max(rb[0]);
                let tall = ra[3].min(rb[3]) - ra[1].max(rb[1]);
                let area = |r: &[f32; 4]| (r[2] - r[0]) * (r[3] - r[1]);
                if wide > 0.0 && tall > 0.0 && wide * tall > area(ra).min(area(rb)) * 0.2 {
                    let short = |l: &UiLabel| -> String {
                        l.text.replace('\n', " ").chars().take(24).collect()
                    };
                    now.push((
                        format!("recouvre {a} {b}"),
                        Kind::CutText,
                        *b,
                        format!(
                            "Les textes « {} » et « {} » se recouvrent.",
                            short(la),
                            short(lb)
                        ),
                        "Leurs positions sont trop proches.".to_owned(),
                    ));
                }
            }
        }
        // Un texte qui ne fait que passer (transition) n'est pas un défaut : une seconde au moins.
        let keys: BTreeSet<String> = now.iter().map(|n| n.0.clone()).collect();
        self.texts.retain(|key, _| keys.contains(key));
        for (key, kind, id, what, cause) in now {
            let turns = self.texts.entry(key.clone()).or_default();
            *turns += 1;
            if *turns == 3 {
                self.suspect(game, kind, key, Some(id), what, cause);
            }
        }
    }

    /// Le joueur : chute, sortie, décor traversé, mort.
    fn follow(&mut self, game: &mut Game<'_>, held: Held) -> Fate {
        let lens = self.lens.clone();
        let Some(hero) = lens.bearings.hero else {
            return Fate::Alive;
        };
        self.calm = self.calm.saturating_sub(1);
        if lens.bearings.restart.is_some_and(|r| held & r != 0) {
            self.calm = 5;
        }
        let before = self.hero;
        let now = position(game, hero).filter(|p| p.is_finite());
        let (Some(was), Some(at)) = (before, now) else {
            self.hero = now;
            // Disparu : beaucoup de jeux retirent le joueur quand il meurt.
            return match before {
                Some(was) if self.calm == 0 => Fate::Died(was),
                _ => Fate::Alive,
            };
        };
        self.hero = now;
        let stride = lens.bearings.speed * lens.bearings.step;
        let fall = if lens.bearings.gravity { 3.0 } else { 0.0 };
        if (at - was).length() > (stride * 4.0 + fall).max(3.0) {
            (self.below, self.outside) = (0, 0);
            self.inside.clear();
            return if self.calm == 0 {
                Fate::Died(was)
            } else {
                Fate::Alive
            };
        }
        self.fall(game, at, was);
        self.cross(game, at);
        Fate::Alive
    }

    fn fall(&mut self, game: &Game<'_>, at: Vec3, was: Vec3) {
        let lens = self.lens.clone();
        let scenery = &lens.scenery;
        let second = (1.0 / lens.bearings.step).max(1.0) as u32;
        if lens.bearings.gravity && at.y < scenery.low.y - 5.0 && at.y < was.y {
            self.below += 1;
            if self.below == second * 3 {
                self.over = true;
                self.suspect(
                    game,
                    Kind::EndlessFall,
                    "chute",
                    None,
                    "Le joueur tombe sous le décor et ne revient jamais.".to_owned(),
                    "Il y a un trou, ou un bord sans rien pour ramener le joueur au départ."
                        .to_owned(),
                );
            }
            return;
        }
        self.below = 0;
        let edge = (scenery.size() * 0.1).max(5.0);
        let gap = (scenery.low - at).max(at - scenery.high);
        let out = if scenery.flat && !lens.bearings.gravity {
            gap.x.max(gap.y)
        } else if scenery.flat {
            gap.x
        } else {
            gap.x.max(gap.z)
        };
        if out > edge {
            self.outside += 1;
            if self.outside == second * 2 {
                self.over = true;
                if scenery.over_water(at) {
                    // Il nage au large : rien à y découvrir, mais rien de cassé.
                    return;
                }
                self.suspect(
                    game,
                    Kind::OffMap,
                    "sortie",
                    None,
                    "Le joueur sort du monde et continue dans le vide.".to_owned(),
                    "Rien ne l'arrête au bord, et aucun script ne le ramène.".to_owned(),
                );
            }
        } else {
            self.outside = 0;
        }
    }

    fn cross(&mut self, game: &Game<'_>, at: Vec3) {
        let lens = self.lens.clone();
        for (id, model) in &lens.hollow {
            let Some(thing) = lens.scenery.thing(*id) else {
                continue;
            };
            // Sans taille connue (un arbre) : celle de la forme solide de son semblable.
            let Some(half) = thing
                .half
                .or_else(|| lens.scenery.thing(*model).and_then(|m| m.core))
            else {
                continue;
            };
            let smallest = if lens.scenery.flat {
                half.x.min(half.y)
            } else {
                half.min_element()
            };
            // Le pied d'un personnage 3D est à la base : on regarde aussi un peu plus haut.
            let body = [at, at + Vec3::Y * 0.4];
            let deep = body
                .iter()
                .any(|p| thing.holds(half, *p, (smallest * 0.3).min(0.25), lens.scenery.flat));
            if !deep {
                self.inside.remove(id);
                continue;
            }
            let ticks = self.inside.entry(*id).or_default();
            *ticks += 1;
            // Une plateforme mince se traverse en un seul tick.
            if *ticks == 1 {
                let like = lens
                    .scenery
                    .thing(*model)
                    .map_or("les autres", |t| t.name.as_str());
                self.suspect(
                    game,
                    Kind::Hole,
                    thing.name.clone(),
                    Some(*id),
                    format!(
                        "Le joueur passe à travers « {} », alors que « {like} » l'arrête.",
                        thing.name
                    ),
                    format!("« {} » n'a pas de forme solide (Collider).", thing.name),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_values_are_seen_but_not_words_that_contain_them() {
        assert_eq!(program_words("Score : nil"), Some("nil"));
        assert_eq!(program_words("Temps : -nan s"), Some("nan"));
        assert_eq!(program_words("Le Nil, une banane et un vernil"), None);
        assert_eq!(program_words("table: 0x55e1"), Some("table"));
    }

    #[test]
    fn the_same_error_twice_is_one_error() {
        assert_eq!(stem("objet 12 à 3.5 m"), stem("objet 7 à 12.25 m"));
    }
}
