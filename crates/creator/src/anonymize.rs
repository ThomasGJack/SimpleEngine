//! Retire d'un texte ce qui pourrait désigner le joueur : dossier personnel, nom de session,
//! adresse e-mail, adresse IP.

/// Dossiers qui contiennent un nom d'utilisateur, avec le séparateur qui suit ce nom.
const HOMES: [&str; 4] = ["/home/", "/Users/", ":\\Users\\", ":/Users/"];

/// Texte sans donnée personnelle reconnaissable.
#[must_use]
pub fn anonymize(text: &str) -> String {
    let user = ["USERNAME", "USER", "LOGNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok())
        .unwrap_or_default();
    anonymize_for(text, &user)
}

/// Comme [`anonymize`], avec le nom de session `user`.
#[must_use]
pub fn anonymize_for(text: &str, user: &str) -> String {
    let text = homes(text);
    let text = words(&text);
    // Un nom trop court ou courant (« root ») effacerait des mots utiles.
    if user.chars().count() >= 3 && !matches!(user, "root" | "user" | "admin") {
        whole_word(&text, user, "<joueur>")
    } else {
        text
    }
}

fn homes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let found = HOMES
            .iter()
            .filter_map(|h| rest.find(h).map(|at| (at, *h)))
            .min_by_key(|(at, _)| *at);
        let Some((at, home)) = found else {
            out.push_str(rest);
            return out;
        };
        let name = at + home.len();
        // « C » de « C:\Users\ ».
        let before = &rest[..at];
        out.push_str(if home.starts_with(':') {
            before
                .strip_suffix(|c: char| c.is_ascii_alphabetic())
                .unwrap_or(before)
        } else {
            before
        });
        out.push('~');
        // Fin du nom : le séparateur suivant, sinon la fin du mot.
        let end = rest[name..]
            .find(['/', '\\', '\n', '"', '\'', '»'])
            .map_or(rest.len(), |e| name + e);
        rest = &rest[end..];
    }
}

/// Remplace les mots qui sont une adresse e-mail ou IP.
fn words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let is_word = |c: char| c.is_alphanumeric() || "@._-+:[]".contains(c);
    let flush = |word: &mut String, out: &mut String| {
        out.push_str(&clean_word(word));
        word.clear();
    };
    for c in text.chars() {
        if is_word(c) {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

fn clean_word(word: &str) -> String {
    let core = word.trim_matches(['.', ':', '-']);
    let mail = core
        .split_once('@')
        .is_some_and(|(name, host)| !name.is_empty() && host.contains('.'));
    let (host, _port) = core.rsplit_once(':').unwrap_or((core, ""));
    let v6 = |s: &str| {
        s.trim_matches(['[', ']'])
            .parse::<std::net::Ipv6Addr>()
            .is_ok_and(|_| s.matches(':').count() >= 2 && s.chars().any(|c| c.is_ascii_hexdigit()))
    };
    let ip = host.parse::<std::net::Ipv4Addr>().is_ok()
        || core.parse::<std::net::Ipv4Addr>().is_ok()
        || v6(core)
        || (host.ends_with(']') && v6(host));
    let hidden = if mail {
        "<e-mail>"
    } else if ip {
        "<ip>"
    } else {
        return word.to_owned();
    };
    word.replacen(core, hidden, 1)
}

fn whole_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(word) {
        let end = at + word.len();
        let inside = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let alone = !inside(rest[..at].chars().next_back()) && !inside(rest[end..].chars().next());
        out.push_str(&rest[..at]);
        out.push_str(if alone { with } else { word });
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_data_is_removed_and_useful_text_kept() {
        let clean = |t: &str| anonymize_for(t, "marie");
        assert_eq!(
            clean(r"C:\Users\Marie Durand\Jeux\a.png introuvable"),
            r"~\Jeux\a.png introuvable"
        );
        assert_eq!(
            clean("lecture /home/marie/jeu/b.ogg"),
            "lecture ~/jeu/b.ogg"
        );
        assert_eq!(
            clean("compte marie.d@exemple.fr depuis 82.64.12.7:7777."),
            "compte <e-mail> depuis <ip>."
        );
        assert_eq!(clean("[2001:db8::1]:80 et fe80::1"), "<ip> et <ip>");
        assert_eq!(
            clean("bonjour marie, mariette"),
            "bonjour <joueur>, mariette"
        );
        // Versions, chemins Rust, heures et lignes restent.
        for kept in [
            "se_core::scene::load",
            "crates/core/src/scene.rs:12:5",
            "moteur 0.4.2 à 12:30:05",
            "index 7 hors limites : longueur 3",
            "::",
        ] {
            assert_eq!(clean(kept), kept);
        }
    }
}
