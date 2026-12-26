//! Langues que les visages savent lire, et reconnaissance de la langue d'un texte.

use std::sync::LazyLock;

use super::phone::Phone;
use super::rules::Rules;

macro_rules! languages {
    ($($(#[$doc:meta])* $name:ident $code:literal $label:literal $file:literal $common:literal $digits:literal;)*) => {
        /// Langue lue par les lèvres : les treize langues du moteur.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Language { $($(#[$doc])* $name,)* }

        impl Language {
            /// Toutes les langues.
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            /// Code (« fr », « pt », « zh »…).
            #[must_use]
            pub fn code(self) -> &'static str {
                match self { $(Self::$name => $code,)* }
            }

            /// Nom affiché.
            #[must_use]
            pub fn label(self) -> &'static str {
                match self { $(Self::$name => $label,)* }
            }

            /// Mots très courants, pour reconnaître la langue.
            fn common(self) -> &'static str {
                match self { $(Self::$name => $common,)* }
            }

            /// Chiffres de 0 à 9 en toutes lettres.
            fn digits(self) -> &'static str {
                match self { $(Self::$name => $digits,)* }
            }

            fn source(self) -> &'static str {
                match self { $(Self::$name => include_str!($file),)* }
            }
        }
    };
}

languages! {
    /// Français.
    French "fr" "Français" "rules/fr.txt"
        "le la les un une des et est je tu il elle nous vous ils que qui pas ne ce cette dans pour avec sur mais mon ma mes ton ta c'est j'ai suis bonjour merci oui non quoi où du au"
        "zéro un deux trois quatre cinq six sept huit neuf";
    /// Anglais.
    English "en" "English" "rules/en.txt"
        "the a an and is are i you he she we they it of to in that this not my your for with on but was have has do don't what where hello yes no will can me be at"
        "zero one two three four five six seven eight nine";
    /// Espagnol.
    Spanish "es" "Español" "rules/es.txt"
        "el la los las un una y es yo tú él ella que no de en por para con pero mi tu su qué dónde hola sí gracias está estoy muy más lo se me"
        "cero uno dos tres cuatro cinco seis siete ocho nueve";
    /// Italien.
    Italian "it" "Italiano" "rules/it.txt"
        "il lo la i gli le un una e è io tu lui lei che non di in per con ma mio tuo cosa dove ciao sì grazie sono sei molto più della nel mi ti si"
        "zero uno due tre quattro cinque sei sette otto nove";
    /// Portugais.
    Portuguese "pt" "Português" "rules/pt.txt"
        "o a os as um uma e é eu você ele ela que não de em por para com mas meu seu onde olá sim obrigado está estou muito mais do da no na se me"
        "zero um dois três quatro cinco seis sete oito nove";
    /// Allemand.
    German "de" "Deutsch" "rules/de.txt"
        "der die das ein eine und ist ich du er sie wir ihr nicht zu in den dem mit für auf aber mein dein was wo hallo ja nein danke bin bist es von sind"
        "null eins zwei drei vier fünf sechs sieben acht neun";
    /// Polonais.
    Polish "pl" "Polski" "rules/pl.txt"
        "i w z na to jest nie ja ty on ona my wy że się do co gdzie cześć tak dziękuję jestem jak ale mój twój bardzo dla po czy"
        "zero jeden dwa trzy cztery pięć sześć siedem osiem dziewięć";
    /// Russe.
    Russian "ru" "Русский" "rules/ru.txt" "и в не на я что он она"
        "ноль один два три четыре пять шесть семь восемь девять";
    /// Arabe.
    Arabic "ar" "العربية" "rules/ar.txt" "في من على"
        "صفر واحد اثنان ثلاثة أربعة خمسة ستة سبعة ثمانية تسعة";
    /// Hébreu.
    Hebrew "he" "עברית" "rules/he.txt" "של לא אני"
        "אפס אחת שתיים שלוש ארבע חמש שש שבע שמונה תשע";
    /// Hindi.
    Hindi "hi" "हिन्दी" "rules/hi.txt" "है में का"
        "शून्य एक दो तीन चार पाँच छह सात आठ नौ";
    /// Japonais.
    Japanese "ja" "日本語" "rules/ja.txt" "です ます"
        "ぜろ いち に さん よん ご ろく なな はち きゅう";
    /// Chinois.
    Chinese "zh" "中文" "rules/zh.txt" "的 是 不"
        "零 一 二 三 四 五 六 七 八 九";
}

static RULES: LazyLock<Vec<Result<Rules, String>>> = LazyLock::new(|| {
    Language::ALL
        .iter()
        .map(|l| Rules::parse(l.source()))
        .collect()
});

impl Language {
    /// Langue d'un code, région comprise (« pt-BR », « zh-CN »).
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        let short = code.split(['-', '_']).next()?.to_lowercase();
        Self::ALL.iter().copied().find(|l| l.code() == short)
    }

    /// Codes de toutes les langues, pour les messages d'erreur.
    #[must_use]
    pub fn codes() -> String {
        let all: Vec<&str> = Self::ALL.iter().map(|l| l.code()).collect();
        all.join(", ")
    }

    /// Règles de lecture. `Err` : ligne fautive du fichier (les tests les lisent toutes).
    pub(super) fn rules(self) -> &'static Result<Rules, String> {
        &RULES[self as usize]
    }

    /// Chiffre en toutes lettres.
    pub(super) fn digit(self, value: usize) -> &'static str {
        self.digits().split(' ').nth(value).unwrap_or("")
    }

    /// Langue probable d'un texte : son alphabet, puis ses mots les plus courants et ses lettres
    /// propres. Sans indice, le français.
    #[must_use]
    pub fn detect(text: &str) -> Self {
        let has = |low: char, high: char| text.chars().any(|c| (low..=high).contains(&c));
        if has('\u{3040}', '\u{30ff}') {
            return Self::Japanese;
        }
        if has('\u{4e00}', '\u{9fff}') {
            return Self::Chinese;
        }
        for (low, high, language) in [
            ('\u{400}', '\u{4ff}', Self::Russian),
            ('\u{590}', '\u{5ff}', Self::Hebrew),
            ('\u{600}', '\u{6ff}', Self::Arabic),
            ('\u{900}', '\u{97f}', Self::Hindi),
        ] {
            if has(low, high) {
                return language;
            }
        }
        let text = text.to_lowercase().replace('’', "'");
        let words: Vec<&str> = text
            .split(|c: char| !c.is_alphabetic() && c != '\'')
            .filter(|w| !w.is_empty())
            .collect();
        let own = |l: Self| match l {
            Self::French => "çœêùàè",
            Self::Spanish => "ñ¿¡",
            Self::Portuguese => "ãõ",
            Self::German => "ßäöü",
            Self::Polish => "łąęśżźńć",
            _ => "",
        };
        let score = |l: Self| {
            let known = words
                .iter()
                .filter(|w| l.common().split(' ').any(|c| c == **w))
                .count();
            known * 2 + text.chars().filter(|c| own(l).contains(*c)).count() * 2
        };
        // `max_by_key` garde le dernier des ex aequo : l'ordre inverse donne le premier.
        Self::ALL[..7]
            .iter()
            .copied()
            .rev()
            .max_by_key(|l| score(*l))
            .unwrap_or(Self::French)
    }

    /// Place de l'accent dans un mot dont les voyelles sont `vowels` (place dans les sons, place de
    /// la lettre). `None` : la langue n'accentue pas de syllabe.
    pub(super) fn accent(self, word: &[char], said: &[(Phone, usize)]) -> Option<usize> {
        let vowels: Vec<usize> = (0..said.len()).filter(|&i| said[i].0.is_vowel()).collect();
        let last = *vowels.last()?;
        let from_end = |n: usize| vowels.len().checked_sub(n).map_or(vowels[0], |i| vowels[i]);
        // Accent écrit.
        let marked = |signs: &str| {
            let at = word.iter().position(|c| signs.contains(*c))?;
            vowels.iter().copied().find(|&v| said[v].1 >= at)
        };
        Some(match self {
            Self::French => {
                // Le « e » final ne porte jamais l'accent.
                vowels
                    .iter()
                    .rev()
                    .copied()
                    .find(|&v| said[v].0 != Phone::Schwa)
                    .unwrap_or(last)
            }
            Self::Spanish | Self::Portuguese => marked("áéíóúâêô").unwrap_or_else(|| {
                let open = word.last().is_some_and(|c| "aeons".contains(*c));
                from_end(if open { 2 } else { 1 })
            }),
            Self::Italian => marked("àèéìòù").unwrap_or_else(|| from_end(2)),
            Self::Polish | Self::Hindi => from_end(2),
            Self::Russian => marked("ё").unwrap_or_else(|| {
                let open = word.last().is_some_and(|c| "аеоуыияюэ".contains(*c));
                from_end(if open { 2 } else { 1 })
            }),
            Self::German | Self::English => vowels
                .iter()
                .copied()
                .find(|&v| said[v].0 != Phone::Schwa)
                .unwrap_or(last),
            Self::Arabic | Self::Hebrew => last,
            Self::Japanese | Self::Chinese => return None,
        })
    }
}
