//! Langues livrées par le moteur et détection de la langue du système.

/// Une langue livrée par SimpleEngine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageInfo {
    /// Code (nom du fichier `<code>.json`).
    pub code: &'static str,
    /// Nom dans la langue elle-même (menus).
    pub native_name: &'static str,
    /// Nom en français (documentation, outils).
    pub french_name: &'static str,
    /// Écriture CJK : nécessite la police de secours (`fonts/NotoSansCJK-subset.ttf`).
    pub cjk: bool,
    /// Se lit de droite à gauche : l'interface est affichée en miroir.
    pub right_to_left: bool,
}

/// Vrai si cette langue s'écrit de droite à gauche (arabe, hébreu, persan, ourdou…), même si
/// elle n'est pas livrée : l'interface est alors affichée en miroir.
#[must_use]
pub fn is_right_to_left(code: &str) -> bool {
    let base = code.split(['-', '_']).next().unwrap_or(code);
    [
        "ar", "he", "iw", "fa", "ur", "ps", "sd", "ug", "yi", "dv", "ckb",
    ]
    .iter()
    .any(|l| base.eq_ignore_ascii_case(l))
}

/// Les 13 langues livrées pour les textes du moteur et des démos.
pub const SUPPORTED_LANGUAGES: [LanguageInfo; 13] = [
    lang("fr", "Français", "français", false),
    lang("en", "English", "anglais", false),
    lang("es", "Español", "espagnol", false),
    lang("de", "Deutsch", "allemand", false),
    lang("it", "Italiano", "italien", false),
    lang("pt-BR", "Português (Brasil)", "portugais (Brésil)", false),
    lang("ru", "Русский", "russe", false),
    lang("pl", "Polski", "polonais", false),
    lang("ja", "日本語", "japonais", true),
    lang("zh-CN", "简体中文", "chinois simplifié", true),
    right_to_left(lang("ar", "العربية", "arabe", false)),
    right_to_left(lang("he", "עברית", "hébreu", false)),
    lang("hi", "हिन्दी", "hindi", false),
];

const fn lang(
    code: &'static str,
    native_name: &'static str,
    french_name: &'static str,
    cjk: bool,
) -> LanguageInfo {
    LanguageInfo {
        code,
        native_name,
        french_name,
        cjk,
        right_to_left: false,
    }
}

const fn right_to_left(mut info: LanguageInfo) -> LanguageInfo {
    info.right_to_left = true;
    info
}

/// Informations d'une langue livrée.
#[must_use]
pub fn language_info(code: &str) -> Option<&'static LanguageInfo> {
    SUPPORTED_LANGUAGES
        .iter()
        .find(|l| l.code.eq_ignore_ascii_case(code))
}

/// Trouve la meilleure langue disponible pour une étiquette système (`fr_FR.UTF-8`,
/// `pt-BR`, `zh-Hans-CN`, `de-AT`…) : correspondance exacte, puis même langue de base.
#[must_use]
pub fn match_language(tag: &str, available: &[String]) -> Option<String> {
    let clean = tag
        .split(['.', '@'])
        .next()
        .unwrap_or(tag)
        .replace('_', "-");
    if clean.is_empty() || clean.eq_ignore_ascii_case("C") || clean.eq_ignore_ascii_case("POSIX") {
        return None;
    }
    let parts: Vec<&str> = clean.split('-').collect();
    let base = parts
        .first()
        .copied()
        .unwrap_or_default()
        .to_ascii_lowercase();
    // `iw` : ancien code de l'hébreu, encore renvoyé par certains systèmes.
    let base = if base == "iw" { "he".to_owned() } else { base };
    // zh-Hans / zh-SG → chinois simplifié ; zh-Hant / TW / HK : pas livré, on ne force pas.
    let wanted = if base == "zh" {
        let traditional = parts
            .iter()
            .any(|p| ["hant", "tw", "hk", "mo"].contains(&p.to_ascii_lowercase().as_str()));
        if traditional {
            "zh-TW".to_owned()
        } else {
            "zh-CN".to_owned()
        }
    } else {
        clean.clone()
    };
    if let Some(exact) = available.iter().find(|a| a.eq_ignore_ascii_case(&wanted)) {
        return Some(exact.clone());
    }
    if wanted == "zh-TW" {
        return None;
    }
    // Même langue de base : `pt` → `pt-BR`, `de-AT` → `de`.
    available
        .iter()
        .find(|a| {
            a.split('-')
                .next()
                .is_some_and(|b| b.eq_ignore_ascii_case(&base))
        })
        .cloned()
}

/// Étiquettes de langue préférées du système, de la plus à la moins prioritaire.
///
/// Variables `LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG` (Linux, macOS, Steam Deck), puis la
/// langue d'interface de l'OS (Windows, macOS) via `sys-locale`.
#[must_use]
pub fn system_language_tags() -> Vec<String> {
    let mut tags = Vec::new();
    for var in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(var) {
            tags.extend(
                value
                    .split(':')
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned),
            );
        }
    }
    tags.extend(sys_locale::get_locales());
    tags
}

/// Langue à utiliser au premier lancement : la première langue du système disponible,
/// sinon `fallback`.
#[must_use]
pub fn detect_language(available: &[String], fallback: &str) -> String {
    detect_from_tags(&system_language_tags(), available, fallback)
}

/// Comme [`detect_language`], avec des étiquettes données (tests, réglage forcé).
#[must_use]
pub fn detect_from_tags(tags: &[String], available: &[String], fallback: &str) -> String {
    tags.iter()
        .find_map(|t| match_language(t, available))
        .unwrap_or_else(|| fallback.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<String> {
        SUPPORTED_LANGUAGES
            .iter()
            .map(|l| l.code.to_owned())
            .collect()
    }

    #[test]
    fn match_system_tags() {
        let a = all();
        assert_eq!(match_language("fr_FR.UTF-8", &a).as_deref(), Some("fr"));
        assert_eq!(match_language("pt_PT", &a).as_deref(), Some("pt-BR"));
        assert_eq!(match_language("pt-br", &a).as_deref(), Some("pt-BR"));
        assert_eq!(match_language("de-AT", &a).as_deref(), Some("de"));
        assert_eq!(match_language("zh-Hans-CN", &a).as_deref(), Some("zh-CN"));
        assert_eq!(match_language("zh_TW", &a), None);
        assert_eq!(match_language("ja-JP", &a).as_deref(), Some("ja"));
        assert_eq!(match_language("C.UTF-8", &a), None);
        assert_eq!(match_language("ko-KR", &a), None);
        let tags = ["C".to_owned(), "nl_NL".to_owned(), "ru_RU.UTF-8".to_owned()];
        assert_eq!(detect_from_tags(&tags, &a, "en"), "ru");
        assert_eq!(detect_from_tags(&[], &a, "en"), "en");
        assert_eq!(language_info("ZH-cn").map(|l| l.cjk), Some(true));
        for l in SUPPORTED_LANGUAGES {
            assert_eq!(l.right_to_left, is_right_to_left(l.code), "{}", l.code);
        }
        assert!(is_right_to_left("fa-IR") && !is_right_to_left("fr"));
        assert_eq!(match_language("iw_IL", &a).as_deref(), Some("he"));
        // La détection réelle ne doit jamais échouer.
        let _ = detect_language(&a, "en");
    }
}
