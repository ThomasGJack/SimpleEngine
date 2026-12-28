//! Sons de la parole : ce que font la mâchoire, les lèvres et la langue pour chacun, sa durée, et
//! ce qu'on en entend (formants, souffle, voix), dont se servent le calage sur une voix et la voix
//! d'essai.

/// Déclare les sons : nom, écriture X-SAMPA, famille, durée (ms), articulation, formants.
macro_rules! phones {
    ($($(#[$doc:meta])* $name:ident $code:literal $kind:ident $ms:literal
        [$jaw:literal $round:literal $spread:literal $closed:literal $teeth:literal $up:literal $front:literal]
        ($f1:literal $f2:literal $f3:literal);)*) => {
        /// Son de la parole (classes communes aux 13 langues du moteur).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Phone { $($(#[$doc])* $name,)* }

        impl Phone {
            /// Tous les sons.
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            /// Écriture X-SAMPA (« _ » : silence).
            #[must_use]
            pub fn code(self) -> &'static str {
                match self { $(Self::$name => $code,)* }
            }

            /// Famille.
            #[must_use]
            pub fn kind(self) -> Kind {
                match self { $(Self::$name => Kind::$kind,)* }
            }

            /// Durée ordinaire (s) à un débit de conversation.
            #[must_use]
            pub fn duration(self) -> f32 {
                let ms: f32 = match self { $(Self::$name => $ms,)* };
                ms * 1e-3
            }

            /// Forme de la bouche au centre du son.
            #[must_use]
            pub fn mouth(self) -> Mouth {
                match self { $(Self::$name => Mouth([$jaw, $round, $spread, $closed, $teeth, $up, $front]),)* }
            }

            /// Trois premiers formants (Hz), ou bande du souffle pour une consonne soufflée.
            #[must_use]
            pub fn formants(self) -> [f32; 3] {
                match self { $(Self::$name => [$f1, $f2, $f3],)* }
            }
        }
    };
}

/// Famille d'un son.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Rien ne se dit.
    Silence,
    /// Voyelle.
    Vowel,
    /// Lèvres ou langue fermées, puis relâchées, sans voix (« p », « t », « k »).
    Stop,
    /// La même fermeture, avec la voix (« b », « d », « g »).
    VoicedStop,
    /// L'air passe par le nez (« m », « n »).
    Nasal,
    /// Souffle sans voix (« f », « s », « ch »).
    Hiss,
    /// Souffle et voix (« v », « z », « j »).
    Buzz,
    /// Consonne qui coule (« l », « r », « y », « w »).
    Glide,
}

/// Forme de la bouche, chaque valeur entre 0 et 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Mouth(pub [f32; 7]);

impl Mouth {
    /// Mâchoire baissée.
    pub const JAW: usize = 0;
    /// Lèvres arrondies et avancées.
    pub const ROUND: usize = 1;
    /// Lèvres étirées.
    pub const SPREAD: usize = 2;
    /// Lèvres jointes.
    pub const CLOSED: usize = 3;
    /// Lèvre du bas contre les dents.
    pub const TEETH: usize = 4;
    /// Pointe de la langue levée.
    pub const TONGUE_UP: usize = 5;
    /// Pointe de la langue avancée entre les dents.
    pub const TONGUE_FRONT: usize = 6;
}

// Ouvertures et arrondis : ordre des voyelles selon l'aperture (API) ; les formants des voyelles
// orales sont ceux de voix d'hommes, à 50 Hz près (Calliope 1989 pour le français, Hillenbrand et
// coll. 1995 pour l'anglais).
phones! {
    /// Silence.
    Pause "_" Silence 60.0 [0.0 0.0 0.0 0.0 0.0 0.0 0.0] (0.0 0.0 0.0);
    /// « patte ».
    A "a" Vowel 110.0 [0.62 0.0 0.10 0.0 0.0 0.0 0.0] (700.0 1350.0 2500.0);
    /// « father » : a d'arrière.
    Aa "A" Vowel 120.0 [0.62 0.10 0.0 0.0 0.0 0.0 0.0] (720.0 1120.0 2500.0);
    /// « cat » : entre a et è.
    Ae "{" Vowel 115.0 [0.58 0.0 0.35 0.0 0.0 0.0 0.0] (620.0 1750.0 2500.0);
    /// « été ».
    E "e" Vowel 95.0 [0.28 0.0 0.55 0.0 0.0 0.1 0.1] (390.0 2050.0 2650.0);
    /// « père ».
    Eh "E" Vowel 105.0 [0.42 0.0 0.40 0.0 0.0 0.0 0.0] (540.0 1800.0 2550.0);
    /// « petit », « about » : voyelle neutre.
    Schwa "@" Vowel 65.0 [0.26 0.08 0.05 0.0 0.0 0.0 0.0] (480.0 1450.0 2450.0);
    /// « lit ».
    I "i" Vowel 90.0 [0.13 0.0 0.80 0.0 0.0 0.2 0.1] (290.0 2250.0 3000.0);
    /// « ship » : i relâché.
    Ih "I" Vowel 75.0 [0.20 0.0 0.45 0.0 0.0 0.1 0.0] (410.0 1950.0 2600.0);
    /// « eau ».
    O "o" Vowel 100.0 [0.28 0.75 0.0 0.0 0.0 0.0 0.0] (390.0 780.0 2300.0);
    /// « botte ».
    Oh "O" Vowel 105.0 [0.45 0.50 0.0 0.0 0.0 0.0 0.0] (540.0 1000.0 2400.0);
    /// « ou ».
    U "u" Vowel 95.0 [0.12 1.0 0.0 0.0 0.0 0.0 0.0] (310.0 780.0 2250.0);
    /// « book » : ou relâché.
    Uh "U" Vowel 75.0 [0.20 0.55 0.0 0.0 0.0 0.0 0.0] (440.0 1050.0 2250.0);
    /// « rue ».
    Y "y" Vowel 90.0 [0.12 0.95 0.0 0.0 0.0 0.1 0.1] (300.0 1800.0 2150.0);
    /// « feu ».
    Eu "2" Vowel 100.0 [0.25 0.75 0.0 0.0 0.0 0.0 0.0] (390.0 1450.0 2250.0);
    /// « peur ».
    Oe "9" Vowel 105.0 [0.42 0.50 0.0 0.0 0.0 0.0 0.0] (530.0 1400.0 2350.0);
    /// « an ».
    An "a~" Vowel 125.0 [0.52 0.30 0.0 0.0 0.0 0.0 0.0] (620.0 950.0 2600.0);
    /// « on ».
    On "o~" Vowel 125.0 [0.28 0.85 0.0 0.0 0.0 0.0 0.0] (420.0 750.0 2600.0);
    /// « vin ».
    In "e~" Vowel 125.0 [0.48 0.0 0.35 0.0 0.0 0.0 0.0] (600.0 1500.0 2600.0);
    /// « p ».
    P "p" Stop 85.0 [0.06 0.0 0.0 1.0 0.0 0.0 0.0] (400.0 900.0 2300.0);
    /// « b ».
    B "b" VoicedStop 75.0 [0.06 0.0 0.0 1.0 0.0 0.0 0.0] (250.0 900.0 2300.0);
    /// « m ».
    M "m" Nasal 80.0 [0.05 0.0 0.0 1.0 0.0 0.0 0.0] (250.0 1000.0 2200.0);
    /// « f ».
    F "f" Hiss 95.0 [0.08 0.0 0.05 0.0 1.0 0.0 0.0] (1500.0 7500.0 0.0);
    /// « v ».
    V "v" Buzz 70.0 [0.08 0.0 0.05 0.0 0.95 0.0 0.0] (280.0 1200.0 2300.0);
    /// « thin ».
    Th "T" Hiss 85.0 [0.16 0.0 0.10 0.0 0.0 0.5 1.0] (1500.0 7500.0 0.0);
    /// « this ».
    Dh "D" Buzz 55.0 [0.16 0.0 0.05 0.0 0.0 0.5 1.0] (290.0 1400.0 2500.0);
    /// « t ».
    T "t" Stop 75.0 [0.10 0.0 0.10 0.0 0.0 1.0 0.1] (400.0 1700.0 2600.0);
    /// « d ».
    D "d" VoicedStop 60.0 [0.12 0.0 0.10 0.0 0.0 1.0 0.1] (250.0 1700.0 2600.0);
    /// « n ».
    N "n" Nasal 65.0 [0.14 0.0 0.10 0.0 0.0 1.0 0.1] (260.0 1500.0 2500.0);
    /// « l ».
    L "l" Glide 60.0 [0.22 0.0 0.10 0.0 0.0 1.0 0.2] (350.0 1450.0 2700.0);
    /// « r », roulé ou grasseyé.
    R "r" Glide 65.0 [0.22 0.05 0.0 0.0 0.0 0.2 0.0] (480.0 1250.0 2350.0);
    /// « red » : r anglais, lèvres avancées.
    Rh "R" Glide 70.0 [0.18 0.45 0.0 0.0 0.0 0.4 0.0] (350.0 1150.0 1650.0);
    /// « s ».
    S "s" Hiss 95.0 [0.04 0.0 0.35 0.0 0.0 0.6 0.1] (4000.0 7800.0 0.0);
    /// « z ».
    Z "z" Buzz 70.0 [0.04 0.0 0.35 0.0 0.0 0.6 0.1] (280.0 1600.0 2550.0);
    /// « chat ».
    Sh "S" Hiss 100.0 [0.08 0.65 0.0 0.0 0.0 0.4 0.0] (2000.0 5500.0 0.0);
    /// « jour ».
    Zh "Z" Buzz 75.0 [0.08 0.65 0.0 0.0 0.0 0.4 0.0] (280.0 1650.0 2300.0);
    /// « k ».
    K "k" Stop 80.0 [0.20 0.0 0.05 0.0 0.0 0.0 0.0] (400.0 1600.0 2300.0);
    /// « g ».
    G "g" VoicedStop 60.0 [0.20 0.0 0.05 0.0 0.0 0.0 0.0] (250.0 1600.0 2300.0);
    /// « parking ».
    Ng "N" Nasal 70.0 [0.22 0.0 0.05 0.0 0.0 0.0 0.0] (280.0 1100.0 2500.0);
    /// « jota », « Bach ».
    X "x" Hiss 85.0 [0.24 0.0 0.0 0.0 0.0 0.0 0.0] (1200.0 3500.0 0.0);
    /// « house ».
    H "h" Hiss 55.0 [0.26 0.0 0.0 0.0 0.0 0.0 0.0] (700.0 2500.0 0.0);
    /// « oui ».
    W "w" Glide 60.0 [0.12 1.0 0.0 0.0 0.0 0.0 0.0] (310.0 750.0 2250.0);
    /// « nuit ».
    Hy "H" Glide 50.0 [0.12 0.9 0.0 0.0 0.0 0.1 0.0] (300.0 1750.0 2150.0);
    /// « yeux ».
    J "j" Glide 55.0 [0.14 0.0 0.55 0.0 0.0 0.2 0.0] (290.0 2200.0 2900.0);
}

impl Phone {
    /// Son écrit `code` en X-SAMPA.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.code() == code)
    }

    /// Les lèvres se ferment tout à fait (« p », « b », « m »).
    #[must_use]
    pub fn closes_lips(self) -> bool {
        matches!(self, Self::P | Self::B | Self::M)
    }

    /// Voyelle.
    #[must_use]
    pub fn is_vowel(self) -> bool {
        self.kind() == Kind::Vowel
    }

    /// Les cordes vocales vibrent.
    #[must_use]
    pub fn is_voiced(self) -> bool {
        !matches!(self.kind(), Kind::Silence | Kind::Stop | Kind::Hiss)
    }

    /// Sons de `text`, écrits les uns à la suite des autres, séparés ou non par des espaces.
    /// `Err` : ce qui n'est pas un son.
    pub(crate) fn read_all(text: &str) -> Result<Vec<Self>, String> {
        let mut out = Vec::new();
        for word in text.split_whitespace() {
            let mut rest = word;
            while !rest.is_empty() {
                // Les nasales tiennent sur deux signes : la plus longue écriture d'abord.
                let found = [2, 1].into_iter().find_map(|n| {
                    let head = rest.get(..n)?;
                    Some((Self::from_code(head)?, n))
                });
                let Some((phone, n)) = found else {
                    return Err(format!("« {rest} » n'est pas un son connu"));
                };
                out.push(phone);
                rest = &rest[n..];
            }
        }
        Ok(out)
    }
}
