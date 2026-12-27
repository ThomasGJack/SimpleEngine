//! Nettoyage des rapports du moteur : seul reste ce que le moteur a écrit lui-même.
//!
//! Un message d'erreur du moteur cite ce que la personne a créé (« entité « Marie » introuvable »),
//! un chemin de son disque ou un bout de script. Ici le doute efface : mieux vaut un message moins
//! clair qu'un nom envoyé.

use crate::anonymize::anonymize_for;

/// Mots après lesquels la fin de la ligne est effacée.
const SECRETS: [&str; 16] = [
    "mot de passe",
    "motdepasse",
    "password",
    "passwd",
    "passphrase",
    "secret",
    "token",
    "jeton",
    "bearer",
    "authorization",
    "api_key",
    "apikey",
    "api key",
    "private key",
    "clé",
    "cookie",
];

/// Débuts de clés connues, quelle que soit leur longueur.
const KEYS: [&str; 10] = [
    "sk-",
    "sk_",
    "pk_",
    "ghp_",
    "gho_",
    "github_pat_",
    "xox",
    "AKIA",
    "eyJ",
    "ssh-",
];

/// Code Rust cité entre accents graves dans les messages de la bibliothèque standard.
const QUOTED_CODE: [&str; 8] = [
    "Result::unwrap()",
    "Option::unwrap()",
    "Result::unwrap_err()",
    "Option::expect()",
    "None",
    "Err",
    "Ok",
    "Some",
];

/// Texte du moteur sans rien qui vienne de la personne ni de son projet : textes cités, chemins,
/// fichiers, adresses, clés et `names` (session, ordinateur, projets).
#[must_use]
pub fn strict(text: &str, names: &[String]) -> String {
    let text = without_quotes(text);
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&clean_line(line));
    }
    out = strict_names(&out, names);
    anonymize_for(&out, "")
}

/// Efface seulement les `names`.
#[must_use]
pub fn strict_names(text: &str, names: &[String]) -> String {
    names
        .iter()
        .fold(text.to_owned(), |text, name| hide_name(&text, name))
}

/// Vide les textes cités. Une citation jamais fermée s'efface jusqu'au bout.
fn without_quotes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((at, open)) = rest.char_indices().find(|(i, c)| match c {
        '«' | '"' | '`' | '“' => true,
        // Pas une apostrophe : « l'image ».
        '\'' => !rest[..*i].ends_with(char::is_alphanumeric) && rest[i + 1..].contains('\''),
        _ => false,
    }) {
        let close = match open {
            '«' => '»',
            '“' => '”',
            same => same,
        };
        let inside = &rest[at + open.len_utf8()..];
        out.push_str(&rest[..at]);
        let (quoted, after) = inside.split_once(close).unwrap_or((inside, ""));
        out.push(open);
        out.push_str(if open == '`' && QUOTED_CODE.contains(&quoted) {
            quoted
        } else {
            "…"
        });
        out.push(close);
        rest = after;
    }
    out.push_str(rest);
    out
}

fn clean_line(line: &str) -> String {
    let lower = line.to_lowercase();
    // Les minuscules peuvent changer la longueur d'un texte : la coupe se fait en caractères.
    let secret = SECRETS
        .iter()
        .filter_map(|s| lower.find(s).map(|at| at + s.len()))
        .min()
        .map(|end| lower[..end].chars().count());
    let kept: String = match secret {
        Some(end) => line.chars().take(end).collect(),
        None => line.to_owned(),
    };
    let mut out = String::with_capacity(kept.len());
    let mut rest = kept.as_str();
    while !rest.is_empty() {
        let blank = rest.len() - rest.trim_start().len();
        out.push_str(&rest[..blank]);
        rest = &rest[blank..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..end];
        if starts_path(word) {
            // Un chemin peut contenir des espaces : il va jusqu'à une ponctuation franche.
            out.push_str("<chemin>");
            let stop = rest
                .char_indices()
                .find(|(i, c)| {
                    matches!(c, ';' | ')' | ',' | '|')
                        || *c == ':' && rest[i + 1..].starts_with(char::is_whitespace)
                })
                .map_or(rest.len(), |(i, _)| i);
            rest = &rest[rest[..stop].trim_end().len()..];
            continue;
        }
        out.push_str(&clean_word(word));
        rest = &rest[end..];
    }
    if secret.is_some() {
        out.push_str(" <secret>");
    }
    out
}

fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| "()[]{}<>,;:!?'’…=".contains(c))
}

fn starts_path(word: &str) -> bool {
    let word = word
        .rsplit_once(['=', '('])
        .map_or(word, |(_, value)| value)
        .trim_start_matches(|c: char| "([{<'".contains(c));
    let drive = word.as_bytes();
    let drive = drive.len() >= 3
        && drive[0].is_ascii_alphabetic()
        && drive[1] == b':'
        && matches!(drive[2], b'\\' | b'/');
    let absolute = word.len() > 1 && word.starts_with(['/', '~', '\\']) && !word.starts_with("//");
    drive || (absolute || word.starts_with("\\\\")) && !source(word)
}

/// Fichier du code du moteur ou d'une bibliothèque : utile, et le même chez tout le monde.
fn source(word: &str) -> bool {
    let word = bare(word);
    let path = word.split(".rs").next().unwrap_or(word);
    word.contains(".rs")
        && (path.starts_with("crates/")
            || path.starts_with("library/")
            || path.starts_with("/rustc/"))
}

fn clean_word(word: &str) -> String {
    let core = bare(word);
    if core.is_empty() || source(core) {
        return word.to_owned();
    }
    let hidden = if core.contains("://") || core.starts_with("www.") {
        "<adresse>".to_owned()
    } else if core.contains('@') {
        "<e-mail>".to_owned()
    } else if looks_secret(core) {
        "<secret>".to_owned()
    } else if core.contains('\\') || core.contains('/') && core.chars().any(char::is_alphabetic) {
        "<chemin>".to_owned()
    } else if let Some(extension) = file(core) {
        format!("<fichier>.{extension}")
    } else {
        return word.to_owned();
    };
    word.replacen(core, &hidden, 1)
}

fn looks_secret(word: &str) -> bool {
    let known = KEYS.iter().any(|k| word.contains(k)) && word.len() >= 8;
    let letters = word.bytes().any(|b| b.is_ascii_alphabetic());
    let digits = word.bytes().filter(u8::is_ascii_digit).count();
    let plain = word
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_-+=.".contains(&b));
    known || plain && letters && digits >= 3 && word.len() >= 16
}

/// `regles.luau` ou `regles.luau:12` : l'extension avec la ligne.
fn file(word: &str) -> Option<&str> {
    let (stem, extension) = word.rsplit_once('.')?;
    let kind = extension.split(':').next().unwrap_or_default();
    let named = stem.chars().any(char::is_alphabetic) && !stem.contains("::");
    let ok = (2..=11).contains(&kind.len())
        && kind.bytes().all(|b| b.is_ascii_alphanumeric())
        && kind.bytes().any(|b| b.is_ascii_alphabetic());
    (named && ok).then_some(extension)
}

/// Efface `name` partout où il est un mot entier, sans tenir compte des majuscules.
fn hide_name(text: &str, name: &str) -> String {
    let name = name.trim();
    if name.chars().count() < 3 || matches!(name, "root" | "user" | "admin") {
        return text.to_owned();
    }
    let wanted: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
    let letters: Vec<char> = text.chars().collect();
    let same = |at: usize| {
        letters.get(at..at + wanted.len()).is_some_and(|part| {
            part.iter()
                .zip(&wanted)
                .all(|(a, b)| a.to_lowercase().eq(std::iter::once(*b)))
        })
    };
    let inside = |at: Option<&char>| at.is_some_and(|c| c.is_alphanumeric());
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < letters.len() {
        let alone = same(at)
            && !inside(at.checked_sub(1).and_then(|i| letters.get(i)))
            && !inside(letters.get(at + wanted.len()));
        if alone {
            out.push_str("<nom>");
            at += wanted.len();
        } else {
            out.push(letters[at]);
            at += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(text: &str) -> String {
        strict(text, &["marie".to_owned(), "Le Château".to_owned()])
    }

    #[test]
    fn nothing_from_the_person_or_the_project_stays() {
        for (text, kept) in [
            (
                "entité « Reine Marie » introuvable, IDs : 1, 2",
                "entité «…» introuvable, IDs : 1, 2",
            ),
            (
                r"C:\Users\Marie Durand\Mon Jeu\a.png : illisible",
                "<chemin> : illisible",
            ),
            ("lecture /home/marie/Mon Jeu/b.ogg", "lecture <chemin>"),
            ("chemin=/srv/x/y.txt; fin", "<chemin>; fin"),
            (
                "erreur dans assets/scripts/boss.luau:12:",
                "erreur dans <chemin>:",
            ),
            ("erreur dans boss.luau:12", "erreur dans <fichier>.luau:12"),
            ("clé sk-ant-abc123 refusée", "clé <secret>"),
            ("Mot de passe est tournesol", "Mot de passe <secret>"),
            ("reçu ghp_abcd1234", "reçu <secret>"),
            ("reçu 9f86d081884c7d659a2feaa0", "reçu <secret>"),
            ("projet le château de MARIE", "projet <nom> de <nom>"),
            ("vers https://exemple.fr/a?b=c fini", "vers <adresse> fini"),
            ("écrit par marie.d@exemple.fr", "écrit par <e-mail>"),
            ("un texte « jamais fermé avec marie", "un texte «…»"),
            (r"partage \\serveur\marie\jeu", "partage <chemin>"),
            ("clip 'Danse de Zoé' absent", "clip '…' absent"),
        ] {
            assert_eq!(clean(text), kept);
        }
    }

    #[test]
    fn what_the_engine_says_stays_readable() {
        for text in [
            "called `Option::unwrap()` on a `None` value",
            "index out of bounds: the len is 3 but the index is 7",
            "crates/core/src/scene.rs:12:5",
            "wgpu error: Validation Error, 1920 x 1080, 0.29.4",
            "attempt to subtract with overflow",
            "l'image n'est pas prête",
            "se_core::scene::load a rendu 3/4 à 12:30:05",
        ] {
            assert_eq!(clean(text), text);
        }
    }
}
