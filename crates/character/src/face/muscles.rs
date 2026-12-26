//! Muscles du visage : une forme de la tête par groupe de muscles, sur le découpage du Facial
//! Action Coding System (P. Ekman et W. Friesen, 1978). Le nombre « AU » de chacun est son unité
//! d'action.

macro_rules! muscles {
    ($($(#[$doc:meta])* $name:ident $morph:literal;)*) => {
        /// Commande du visage, dans l'ordre de [`FACE_MORPHS`].
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Muscle { $($(#[$doc])* $name,)* }

        impl Muscle {
            /// Toutes les commandes.
            pub const ALL: &[Self] = &[$(Self::$name,)*];
        }

        /// Noms des formes de la tête que le visage commande, dans l'ordre de [`Muscle`].
        pub const FACE_MORPHS: &[&str] = &[$($morph,)*];
    };
}

muscles! {
    /// Mâchoire baissée (AU 26, 27).
    Jaw "bouche_ouverte";
    /// Lèvres arrondies et avancées (AU 18, 22).
    Round "levres_rondes";
    /// Lèvres étirées (AU 20).
    Stretch "levres_etirees";
    /// Lèvres serrées (AU 23, 24).
    Press "levres_fermees";
    /// Lèvre du bas sous les dents (AU 32).
    Teeth "levres_dents";
    /// Intérieur du sourcil gauche levé (AU 1).
    InnerBrowL "sourcil_interieur_g";
    /// Extérieur du sourcil gauche levé (AU 2).
    OuterBrowL "sourcil_exterieur_g";
    /// Sourcil gauche baissé et froncé (AU 4).
    LowBrowL "sourcil_bas_g";
    /// Paupière du haut gauche levée (AU 5).
    WideL "paupiere_haute_g";
    /// Joue gauche levée (AU 6).
    CheekL "joue_g";
    /// Paupières gauches serrées (AU 7).
    SquintL "paupiere_serree_g";
    /// Nez plissé à gauche (AU 9).
    NoseL "nez_plisse_g";
    /// Coin gauche des lèvres tiré vers le haut (AU 12).
    SmileL "sourire_g";
    /// Œil gauche fermé (AU 45).
    BlinkL "clignement_g";
    /// Intérieur du sourcil droit levé (AU 1).
    InnerBrowR "sourcil_interieur_d";
    /// Extérieur du sourcil droit levé (AU 2).
    OuterBrowR "sourcil_exterieur_d";
    /// Sourcil droit baissé et froncé (AU 4).
    LowBrowR "sourcil_bas_d";
    /// Paupière du haut droite levée (AU 5).
    WideR "paupiere_haute_d";
    /// Joue droite levée (AU 6).
    CheekR "joue_d";
    /// Paupières droites serrées (AU 7).
    SquintR "paupiere_serree_d";
    /// Nez plissé à droite (AU 9).
    NoseR "nez_plisse_d";
    /// Coin droit des lèvres tiré vers le haut (AU 12).
    SmileR "sourire_d";
    /// Œil droit fermé (AU 45).
    BlinkR "clignement_d";
    /// Narines ouvertes (AU 38).
    Nostrils "narines";
    /// Lèvre du haut levée (AU 10).
    UpperLip "levre_haute";
    /// Coins des lèvres vers le bas (AU 15).
    CornersDown "coins_bas";
    /// Lèvre du bas baissée (AU 16).
    LowerLip "levre_basse";
    /// Menton remonté (AU 17).
    Chin "menton";
    /// Lèvres entrouvertes, mâchoire fermée (AU 25).
    Part "levres_entrouvertes";
    /// Lèvres qui se rejoignent malgré la mâchoire baissée : fermeture multipliée par l'ouverture.
    Seal "levres_jointes";
    /// Cou tendu (AU 21).
    Neck "cou";
    /// Joues gonflées (AU 34).
    Puff "joues_gonflees";
    /// Pointe de la langue levée.
    TongueUp "langue_haute";
    /// Langue entre les dents.
    TongueFront "langue_avant";
    /// Bombé de la paupière gauche à mi-course.
    BulgeL "clignement_galbe_g";
    /// Bombé de la paupière droite à mi-course.
    BulgeR "clignement_galbe_d";
}

/// Nombre de commandes.
pub const MUSCLES: usize = FACE_MORPHS.len();

impl Muscle {
    /// Nom de la forme de la tête.
    #[must_use]
    pub fn morph(self) -> &'static str {
        FACE_MORPHS[self as usize]
    }

    /// Commandes que `name` désigne : une forme exacte, ou les deux côtés d'un nom sans « _g »
    /// ni « _d » (« sourire », « joue »…).
    #[must_use]
    pub fn named(name: &str) -> Vec<Self> {
        Self::ALL
            .iter()
            .copied()
            .filter(|m| {
                let morph = m.morph();
                morph == name || morph.strip_suffix("_g").or(morph.strip_suffix("_d")) == Some(name)
            })
            .collect()
    }

    /// Commandes calculées d'après les autres : on ne les règle pas à la main.
    #[must_use]
    pub fn derived(self) -> bool {
        matches!(self, Self::Seal | Self::BulgeL | Self::BulgeR)
    }

    /// Noms à donner à [`Self::named`], les deux côtés réunis.
    #[must_use]
    pub fn names() -> Vec<&'static str> {
        let mut out: Vec<&str> = Vec::new();
        for m in Self::ALL.iter().filter(|m| !m.derived()) {
            let morph = m.morph();
            let name = morph
                .strip_suffix("_g")
                .or(morph.strip_suffix("_d"))
                .unwrap_or(morph);
            if !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }
}
