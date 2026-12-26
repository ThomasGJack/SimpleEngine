//! Plantages identiques réunis en une fiche, avec la ligne en cause.

use std::collections::{BTreeMap, VecDeque};

use se_debug::crash::CrashReport;
use serde::{Deserialize, Serialize};

use crate::anonymize::anonymize;
use crate::strict::{strict, strict_names};
use crate::{is_hex, sha256_hex};

/// Rapport envoyé au créateur : le strict nécessaire, sans donnée personnelle. Les derniers
/// messages du jeu n'en font pas partie (ils peuvent contenir une discussion).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrashUpload {
    /// Numéro au hasard du rapport : un second envoi est ignoré.
    pub id: String,
    /// Numéro au hasard du joueur.
    pub player: String,
    /// Version du jeu.
    pub game_version: String,
    /// Système et architecture.
    pub system: String,
    /// Date (secondes Unix).
    pub time: u64,
    /// Message.
    pub message: String,
    /// `fichier:ligne:colonne` donné par le programme.
    pub location: Option<String>,
    /// Pile d'appels.
    pub backtrace: String,
    /// Scène ouverte.
    pub scene: Option<String>,
    /// Carte graphique (éditeur du moteur seulement).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<String>,
    /// Dernières étapes, écrites par le moteur (éditeur seulement).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
}

/// Limites d'un rapport reçu (octets).
const MAX_MESSAGE: usize = 8 * 1024;
const MAX_BACKTRACE: usize = 200 * 1024;
const MAX_STEPS: usize = 100;
/// Pile d'appels gardée d'un rapport de l'éditeur.
const MAX_ENGINE_BACKTRACE: usize = 24 * 1024;

fn cut(mut text: String, max: usize) -> String {
    if text.len() > max {
        let at = (0..=max).rev().find(|i| text.is_char_boundary(*i));
        text.truncate(at.unwrap_or(0));
    }
    text
}

impl CrashUpload {
    /// Prépare l'envoi d'un rapport local.
    #[must_use]
    pub fn from_report(report: &CrashReport, id: String, player: &str) -> Self {
        Self {
            id,
            player: player.to_owned(),
            game_version: report.app_version.clone(),
            system: format!("{} {}", report.os, report.arch),
            time: report.time_unix,
            message: cut(anonymize(&report.message), MAX_MESSAGE),
            location: report.location.as_deref().map(anonymize),
            backtrace: cut(anonymize(&report.backtrace), MAX_BACKTRACE),
            scene: report.scene.as_deref().map(|s| file_name(&anonymize(s))),
            gpu: None,
            steps: Vec::new(),
        }
    }

    /// Prépare l'envoi d'un rapport de l'éditeur à l'équipe du moteur. Ni scène, ni jeu, ni
    /// console ne partent ; `names` (session, ordinateur, projets) sont effacés du reste.
    #[must_use]
    pub fn from_engine(report: &CrashReport, id: String, player: &str, names: &[String]) -> Self {
        // La pile est récrite : fonctions et lignes du code du moteur, rien d'autre.
        let mut trace = String::new();
        for (n, step) in steps(&report.backtrace).iter().enumerate() {
            trace.push_str(&format!("{n:4}: {}\n", step.function));
            if let Some(at) = &step.at {
                trace.push_str(&format!("             at {}\n", strict(at, names)));
            }
        }
        Self {
            id,
            player: player.to_owned(),
            game_version: report.app_version.clone(),
            system: format!("{} {}", report.os, report.arch),
            time: report.time_unix,
            message: cut(strict(&report.message, names), MAX_MESSAGE / 4),
            location: report
                .location
                .as_deref()
                .map(|l| strict(&clean_path(l), names)),
            backtrace: cut(strict_names(&trace, names), MAX_ENGINE_BACKTRACE),
            scene: None,
            gpu: report.gpu.as_ref().map(|g| cut(g.clone(), 120)),
            steps: report.steps.clone(),
        }
    }

    /// Vérifie un rapport reçu par le réseau.
    ///
    /// # Errors
    /// Le champ en cause et sa limite.
    pub fn check(&self) -> Result<(), String> {
        for (what, id) in [("id", &self.id), ("player", &self.player)] {
            if !is_hex(id, 32) {
                return Err(format!("« {what} » : 32 chiffres hexadécimaux attendus"));
            }
        }
        let sizes = [
            ("message", self.message.len(), MAX_MESSAGE),
            ("backtrace", self.backtrace.len(), MAX_BACKTRACE),
            ("game_version", self.game_version.len(), 120),
            ("system", self.system.len(), 120),
            (
                "location",
                self.location.as_ref().map_or(0, String::len),
                400,
            ),
            ("scene", self.scene.as_ref().map_or(0, String::len), 400),
            ("gpu", self.gpu.as_ref().map_or(0, String::len), 200),
            ("steps", self.steps.len(), MAX_STEPS),
            (
                "steps",
                self.steps.iter().map(String::len).max().unwrap_or(0),
                200,
            ),
        ];
        match sizes.into_iter().find(|(_, size, max)| size > max) {
            Some((what, size, max)) => Err(format!("« {what} » : {size}, {max} au plus")),
            None => Ok(()),
        }
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

/// Une étape de la pile d'appels.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    function: String,
    at: Option<String>,
}

/// Fonctions de Rust ou du rapport lui-même, qui ne disent rien du bug.
const NOISE: [&str; 14] = [
    "std::",
    "core::",
    "alloc::",
    "<alloc::",
    "<core::",
    "<std::",
    "backtrace",
    "rust_",
    "__rust",
    "_rust",
    "se_debug::crash",
    "<unknown>",
    "__libc",
    "_start",
];

/// Étapes utiles d'une pile d'appels Rust (`  12: fonction` puis `at fichier:ligne:colonne`).
fn steps(backtrace: &str) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    for line in backtrace.lines() {
        let line = line.trim();
        if let Some(at) = line.strip_prefix("at ") {
            if let Some(step) = steps.last_mut() {
                step.at.get_or_insert_with(|| clean_path(at));
            }
        } else if let Some((n, function)) = line.split_once(": ")
            && n.bytes().all(|b| b.is_ascii_digit())
        {
            steps.push(Step {
                function: clean_function(function),
                at: None,
            });
        }
    }
    steps.retain(|s| !NOISE.iter().any(|n| s.function.starts_with(n)));
    steps
}

/// Sans l'empreinte ajoutée par le compilateur (`::h0123456789abcdef`).
fn clean_function(function: &str) -> String {
    match function.rsplit_once("::h") {
        Some((name, hash)) if is_hex(hash, 16) => name.to_owned(),
        _ => function.to_owned(),
    }
}

/// Chemin court et identique d'un PC à l'autre.
fn clean_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = path.trim_start_matches("./");
    for (mark, skip) in [("/registry/src/", true), ("/git/checkouts/", true)] {
        if let Some((_, rest)) = path.split_once(mark) {
            return rest
                .split_once('/')
                .filter(|_| skip)
                .map_or(rest, |r| r.1)
                .to_owned();
        }
    }
    path.find("crates/")
        .map_or(path, |at| &path[at..])
        .to_owned()
}

fn in_rust_library(location: &str) -> bool {
    location.starts_with("/rustc/") || location.starts_with("library/")
}

/// Ligne d'un script citée dans le message (`regles.luau:12`).
fn script_line(message: &str) -> Option<String> {
    let at = message.find(".luau:")?;
    let start = message[..at]
        .rfind(|c: char| c.is_whitespace() || "«\"'([`".contains(c))
        .map_or(0, |i| {
            i + message[i..].chars().next().map_or(1, char::len_utf8)
        });
    let digits = &message[at + 6..];
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    (end > 0).then(|| format!("{}.luau:{}", &message[start..at], &digits[..end]))
}

/// Message sans ce qui change d'une fois à l'autre : nombres et textes entre guillemets.
fn message_shape(message: &str) -> String {
    let mut out = String::new();
    let mut close = None;
    let mut digit = false;
    for c in message.chars().take(400) {
        if let Some(end) = close {
            if c == end {
                close = None;
                out.push(c);
            }
            continue;
        }
        if c.is_ascii_digit() {
            if !digit {
                out.push('#');
            }
            digit = true;
            continue;
        }
        digit = false;
        out.push(c);
        close = match c {
            '«' => Some('»'),
            '"' => Some('"'),
            '`' => Some('`'),
            _ => None,
        };
    }
    out
}

/// Où le jeu s'est arrêté.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cause {
    /// `fichier:ligne`.
    pub line: String,
    /// Fonction, quand la pile d'appels la donne.
    pub function: Option<String>,
    /// Empreinte commune aux plantages identiques.
    pub key: String,
}

/// Cherche la ligne en cause et l'empreinte d'un rapport.
///
/// L'empreinte garde le fichier, la fonction et la forme du message ; la ligne n'y entre que si
/// la fonction est inconnue, pour qu'un bug garde sa fiche quand le fichier bouge un peu.
#[must_use]
pub fn cause(crash: &CrashUpload) -> Cause {
    let steps = steps(&crash.backtrace);
    let told = crash.location.as_deref().map(clean_path);
    let script = script_line(&crash.message);
    let from_script = script.is_some();
    let line = script
        .or_else(|| told.clone().filter(|l| !in_rust_library(l)))
        .or_else(|| {
            let mut places = steps.iter().filter_map(|s| s.at.clone());
            places.find(|l| !in_rust_library(l))
        })
        .or(told)
        .unwrap_or_else(|| "ligne inconnue".to_owned());
    // Sans la colonne.
    let line = match line.rsplit_once(':') {
        Some((head, column))
            if column.bytes().all(|b| b.is_ascii_digit())
                && head.rsplit_once(':').is_some_and(|(_, l)| {
                    !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit())
                }) =>
        {
            head.to_owned()
        }
        _ => line,
    };
    let file = line.rsplit_once(':').map_or(line.as_str(), |(f, _)| f);
    let function = (!from_script)
        .then(|| {
            let same = steps
                .iter()
                .find(|s| s.at.as_deref().is_some_and(|a| a.starts_with(file)));
            same.or_else(|| steps.first()).map(|s| s.function.clone())
        })
        .flatten();
    let place = function.clone().unwrap_or_else(|| line.clone());
    let shape = message_shape(&crash.message);
    let key = sha256_hex(format!("{file}\n{place}\n{shape}").as_bytes())[..12].to_owned();
    Cause {
        line,
        function,
        key,
    }
}

/// Fiche d'un plantage : tous les rapports identiques.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashCard {
    /// Empreinte.
    pub id: String,
    /// Message du dernier rapport.
    pub message: String,
    /// Ligne en cause, dans la dernière version touchée.
    pub line: String,
    /// Fonction.
    pub function: Option<String>,
    /// Nombre de plantages.
    pub count: u32,
    /// Première et dernière fois (secondes Unix).
    pub first: u64,
    /// Dernière fois.
    pub last: u64,
    /// Plantages par version du jeu.
    pub versions: BTreeMap<String, u32>,
    /// Plantages par système.
    pub systems: BTreeMap<String, u32>,
    /// Plantages par scène.
    pub scenes: BTreeMap<String, u32>,
    /// Plantages par carte graphique, quand le rapport la donne.
    #[serde(default)]
    pub gpus: BTreeMap<String, u32>,
    /// Tâche GitHub ouverte par l'équipe pour cette fiche.
    #[serde(default)]
    pub issue: bool,
    /// Le créateur l'a marqué corrigé ; un nouveau plantage le rouvre.
    #[serde(default)]
    pub fixed: bool,
    /// Pile d'appels du dernier rapport.
    pub backtrace: String,
    /// Dernières étapes du dernier rapport.
    #[serde(default)]
    pub steps: Vec<String>,
    /// Plantages par joueur (jamais montré : sert à compter et à effacer).
    pub(crate) players: BTreeMap<String, u32>,
    /// Ce que chaque joueur a ajouté aux totaux (jamais montré).
    #[serde(default)]
    parts: BTreeMap<String, Part>,
    /// Joueur du dernier rapport : le message et la pile viennent de lui.
    #[serde(default)]
    author: String,
}

/// Part d'un joueur dans une fiche.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Part {
    last: u64,
    versions: BTreeMap<String, u32>,
    systems: BTreeMap<String, u32>,
    scenes: BTreeMap<String, u32>,
    gpus: BTreeMap<String, u32>,
}

/// Texte montré quand le dernier rapport d'une fiche a été effacé.
const ERASED: &str = "(rapport effacé à la demande de la personne)";

fn take_away(total: &mut BTreeMap<String, u32>, part: &BTreeMap<String, u32>) {
    for (value, n) in part {
        if let Some(count) = total.get_mut(value) {
            *count = count.saturating_sub(*n);
        }
    }
    total.retain(|_, n| *n > 0);
}

impl CrashCard {
    /// Joueurs touchés.
    #[must_use]
    pub fn players(&self) -> usize {
        self.players.len()
    }

    /// Retire ce que `player` a ajouté ; renvoie son nombre de plantages.
    fn remove_player(&mut self, player: &str) -> u32 {
        let Some(n) = self.players.remove(player) else {
            return 0;
        };
        self.count = self.count.saturating_sub(n);
        let part = self.parts.remove(player).unwrap_or_default();
        take_away(&mut self.versions, &part.versions);
        take_away(&mut self.systems, &part.systems);
        take_away(&mut self.scenes, &part.scenes);
        take_away(&mut self.gpus, &part.gpus);
        if self.author == player {
            self.author.clear();
            ERASED.clone_into(&mut self.message);
            self.backtrace.clear();
            self.steps.clear();
        }
        n
    }
}

/// Fiches gardées par jeu, et valeurs distinctes gardées par fiche.
const MAX_CARDS: usize = 2000;
const MAX_VALUES: usize = 200;
/// Derniers rapports reçus, pour ignorer un envoi répété.
const MAX_SEEN: usize = 4096;

/// Toutes les fiches d'un jeu.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CrashBook {
    cards: BTreeMap<String, CrashCard>,
    seen: VecDeque<String>,
}

fn count_value(map: &mut BTreeMap<String, u32>, value: &str) -> bool {
    let room = map.len() < MAX_VALUES || map.contains_key(value);
    if room {
        *map.entry(value.to_owned()).or_default() += 1;
    }
    room
}

impl CrashBook {
    /// Range un rapport ; renvoie l'empreinte de sa fiche.
    pub fn add(&mut self, crash: &CrashUpload) -> String {
        let cause = cause(crash);
        if self.seen.contains(&crash.id) {
            return cause.key;
        }
        if self.seen.len() >= MAX_SEEN {
            self.seen.pop_front();
        }
        self.seen.push_back(crash.id.clone());
        if self.cards.len() >= MAX_CARDS && !self.cards.contains_key(&cause.key) {
            // La fiche la moins fréquente, puis la plus ancienne, laisse sa place.
            let rarest = self
                .cards
                .values()
                .min_by_key(|c| (c.count, c.last))
                .map(|c| c.id.clone());
            if let Some(id) = rarest {
                self.cards.remove(&id);
            }
        }
        let card = self
            .cards
            .entry(cause.key.clone())
            .or_insert_with(|| CrashCard {
                id: cause.key.clone(),
                first: crash.time,
                ..CrashCard::default()
            });
        card.count += 1;
        card.first = card.first.min(crash.time);
        if crash.time >= card.last {
            card.last = crash.time;
            card.message.clone_from(&crash.message);
            card.line = cause.line;
            card.function = cause.function;
            card.backtrace.clone_from(&crash.backtrace);
            card.steps.clone_from(&crash.steps);
            card.author.clone_from(&crash.player);
        }
        card.fixed = false;
        let part = card.parts.entry(crash.player.clone()).or_default();
        part.last = part.last.max(crash.time);
        let count = |total: &mut BTreeMap<String, u32>, part: &mut _, value: &str| {
            if count_value(total, value) {
                count_value(part, value);
            }
        };
        count(&mut card.versions, &mut part.versions, &crash.game_version);
        count(&mut card.systems, &mut part.systems, &crash.system);
        if let Some(scene) = &crash.scene {
            count(&mut card.scenes, &mut part.scenes, scene);
        }
        if let Some(gpu) = &crash.gpu {
            count(&mut card.gpus, &mut part.gpus, gpu);
        }
        *card.players.entry(crash.player.clone()).or_default() += 1;
        cause.key
    }

    /// Fiches, des plus fréquentes aux plus rares ; les corrigées à la fin.
    #[must_use]
    pub fn cards(&self) -> Vec<&CrashCard> {
        let mut cards: Vec<&CrashCard> = self.cards.values().collect();
        cards.sort_by_key(|c| {
            (
                c.fixed,
                std::cmp::Reverse(c.count),
                std::cmp::Reverse(c.last),
            )
        });
        cards
    }

    /// Une fiche.
    #[must_use]
    pub fn card(&self, id: &str) -> Option<&CrashCard> {
        self.cards.get(id)
    }

    /// Marque une fiche corrigée ou non. `false` si elle n'existe pas.
    pub fn set_fixed(&mut self, id: &str, fixed: bool) -> bool {
        self.cards.get_mut(id).is_some_and(|c| {
            c.fixed = fixed;
            true
        })
    }

    /// Efface la part d'un joueur ; renvoie le nombre de plantages retirés.
    pub fn erase(&mut self, player: &str) -> u32 {
        let mut erased = 0;
        self.cards.retain(|_, card| {
            erased += card.remove_player(player);
            card.count > 0
        });
        erased
    }

    /// Retire ce qui date d'avant `oldest` : fiches, et part des joueurs plus revenus depuis.
    /// `true` si quelque chose a été retiré.
    pub fn forget_before(&mut self, oldest: u64) -> bool {
        let before = self.cards.len();
        let mut changed = false;
        self.cards.retain(|_, card| {
            if card.last < oldest {
                return false;
            }
            let gone: Vec<String> = card
                .parts
                .iter()
                .filter(|(_, part)| part.last < oldest)
                .map(|(player, _)| player.clone())
                .collect();
            for player in &gone {
                card.remove_player(player);
            }
            changed |= !gone.is_empty();
            card.count > 0
        });
        changed || self.cards.len() != before
    }

    /// Note qu'une tâche GitHub existe pour cette fiche. `false` si elle n'existe pas.
    pub fn set_issue(&mut self, id: &str) -> bool {
        self.cards.get_mut(id).is_some_and(|c| {
            c.issue = true;
            true
        })
    }

    /// Plantages d'un joueur, par fiche.
    #[must_use]
    pub fn of_player(&self, player: &str) -> BTreeMap<String, u32> {
        self.cards
            .values()
            .filter_map(|c| Some((c.id.clone(), *c.players.get(player)?)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACE: &str = "   0: std::panicking::begin_panic_handler\n             at /rustc/abc/library/std/src/panicking.rs:689:5\n   1: core::option::unwrap_failed\n             at /rustc/abc/library/core/src/option.rs:2000:5\n   2: mon_jeu::coffre::ouvrir::h0123456789abcdef\n             at ./crates/jeu/src/coffre.rs:42:18\n   3: mon_jeu::main\n             at ./crates/jeu/src/main.rs:9:1\n";

    fn crash(n: u32, message: &str) -> CrashUpload {
        CrashUpload {
            id: format!("{n:032x}"),
            player: format!("{:032x}", n % 7),
            game_version: "1.0".into(),
            system: "linux x86_64".into(),
            time: u64::from(n),
            message: message.into(),
            location: Some("/rustc/abc/library/core/src/option.rs:2000:5".into()),
            backtrace: TRACE.into(),
            scene: Some("cave.sescene".into()),
            gpu: Some(format!("Carte {}", n % 2)),
            steps: Vec::new(),
        }
    }

    #[test]
    fn a_hundred_identical_crashes_make_one_card_with_the_line() {
        let mut book = CrashBook::default();
        for n in 0..100 {
            book.add(&crash(
                n,
                &format!("coffre « clé {n} » vide au tick {}", n * 31),
            ));
        }
        // Un envoi répété ne compte pas deux fois.
        book.add(&crash(99, "coffre « clé 99 » vide au tick 3069"));
        let cards = book.cards();
        assert_eq!(cards.len(), 1);
        let card = cards[0];
        assert_eq!((card.count, card.players()), (100, 7));
        assert_eq!(card.line, "crates/jeu/src/coffre.rs:42");
        assert_eq!(card.function.as_deref(), Some("mon_jeu::coffre::ouvrir"));
        // Un autre message est un autre bug.
        book.add(&crash(200, "serrure rouillée"));
        assert_eq!(book.cards().len(), 2);
    }

    #[test]
    fn script_errors_point_to_the_script_line() {
        let mut c = crash(1, "erreur dans regles.luau:12: attempt to index nil");
        c.backtrace.clear();
        assert_eq!(cause(&c).line, "regles.luau:12");
        let mut other = c.clone();
        other.message = "erreur dans regles.luau:40: attempt to index nil".into();
        assert_ne!(cause(&c).key, cause(&other).key);
    }

    #[test]
    fn erasing_a_player_removes_their_share_and_a_fixed_card_reopens() {
        let mut book = CrashBook::default();
        let id = book.add(&crash(1, "a"));
        book.add(&crash(2, "a"));
        assert!(book.set_fixed(&id, true));
        book.add(&crash(3, "a"));
        assert!(!book.card(&id).unwrap().fixed);
        assert_eq!(book.erase(&format!("{:032x}", 1)), 1);
        assert_eq!(book.card(&id).unwrap().count, 2);
        book.erase(&format!("{:032x}", 2));
        book.erase(&format!("{:032x}", 3));
        assert!(book.cards().is_empty());
    }

    #[test]
    fn erasing_takes_away_everything_a_person_added() {
        let mut book = CrashBook::default();
        let id = book.add(&crash(1, "a"));
        book.add(&crash(2, "a"));
        assert_eq!(book.card(&id).unwrap().gpus.len(), 2);
        // Le dernier rapport vient du joueur 2 : son texte part avec lui.
        book.erase(&format!("{:032x}", 2));
        let card = book.card(&id).unwrap();
        assert_eq!(
            (card.message.as_str(), card.backtrace.as_str()),
            (ERASED, "")
        );
        assert_eq!(card.gpus, BTreeMap::from([("Carte 1".to_owned(), 1)]));
        assert_eq!(card.versions["1.0"], 1);
        book.add(&crash(500, "a"));
        assert_eq!(book.card(&id).unwrap().message, "a");
        // La conservation retire d'abord la part ancienne, puis la fiche.
        assert!(book.forget_before(100));
        assert_eq!(book.card(&id).unwrap().count, 1);
        assert!(!book.forget_before(100));
        assert!(book.forget_before(1000) && book.cards().is_empty());
    }
}
