//! Phase 127 : le corps humain en chiffres. Masses des membres, amplitudes des articulations
//! et force des muscles, chacune avec sa source.
//!
//! - Masse, centre de masse et inertie de chaque membre : P. de Leva, « Adjustments to
//!   Zatsiorsky-Seluyanov's segment inertia parameters », *Journal of Biomechanics* 29(9),
//!   1996, tableau 4 (homme).
//! - Amplitudes : mesures du CDC, « Normal Joint Range of Motion Study » (hommes de 20 à 44
//!   ans) pour la hanche, le genou, la cheville, l'épaule et le coude en flexion et
//!   extension ; les autres viennent du tableau 3.5.1 « Average ranges of joint movements »
//!   du ministère australien des anciens combattants (clik.dva.gov.au). Colonne : 60° de
//!   flexion au lieu de 90°, car le bassin du squelette fait le reste à la hanche.
//! - Amplitudes revues en phase 190, parce que l'ancienne valeur coupait la marche, la course
//!   ou l'escalier d'une personne : relevé du pied en charge 40° (J. Calatayud et coll.,
//!   *Int J Sports Phys Ther* 10(2), 2015 : 40,6 ± 5,2°, 26 hommes ; un corps qui tombe garde
//!   20°, la valeur pied en l'air) ; hanche en arrière 23° (S. Svenningsen et coll., *Acta Orthop Scand* 60(1),
//!   1989 : 23°, de 16 à 30°) ; pied tourné par rapport à la cuisse, porté ici par la
//!   cheville car le genou est une charnière : 25° vers l'intérieur, 45° vers l'extérieur
//!   (B. Zarins et coll., *Am J Sports Med* 11, 1983, genou plié de 30 à 90°) ; angle de
//!   portage du coude 11° (A. Amis et J. Miller, *Clin Rheum Dis* 8(3), 1982).
//! - Force : couple isométrique maximal moyen chez l'homme, T. Harbo et coll., *European
//!   Journal of Applied Physiology* 112, 2012 (178 sujets sains) : épaule 61 N·m, coude 51,
//!   poignet 25, flexion de hanche 156, extension du genou 247, relevé du pied 44 ;
//!   extension de hanche 141 (PMC7077068). Les autres (tronc, cou, flexion du genou,
//!   extension du pied) ne viennent pas d'une table : ordres de grandeur, marqués « estimé ».

/// Angle de portage du coude (degrés) : l'avant-bras s'écarte un peu de l'axe du bras.
pub(crate) const CARRYING: f32 = 11.0;

/// Pied qui porte le corps (degrés) : relevé, puis rotation vers l'intérieur et l'extérieur.
pub(crate) const LOADED_FOOT: (f32, [f32; 2]) = (40.0, [25.0, 45.0]);

/// Masse du corps de référence (kg).
pub const BODY_MASS: f32 = 75.0;

/// Membre du squelette du moteur (os standards, voir [`crate::MIXAMO_BONES`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BodyPart {
    /// Bassin (tronc inférieur).
    Pelvis,
    /// Torse (tronc moyen et supérieur).
    Torso,
    /// Tête et cou.
    Head,
    /// Bras.
    UpperArm,
    /// Avant-bras.
    Forearm,
    /// Main.
    Hand,
    /// Cuisse.
    Thigh,
    /// Jambe.
    Shank,
    /// Pied.
    Foot,
}

/// Amplitudes d'une articulation (degrés) entre un os et son parent, depuis la station
/// debout, bras le long du corps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointRange {
    /// Flexion.
    pub flexion: f32,
    /// Extension.
    pub extension: f32,
    /// Écartement du corps (inclinaison d'un côté pour le tronc et la tête).
    pub abduction: f32,
    /// Rapprochement (inclinaison de l'autre côté).
    pub adduction: f32,
    /// Rotation vers l'intérieur (à gauche pour le tronc et la tête).
    pub inward: f32,
    /// Rotation vers l'extérieur (à droite).
    pub outward: f32,
}

impl JointRange {
    /// Charnière : seule la flexion est libre.
    #[must_use]
    pub fn is_hinge(&self) -> bool {
        self.abduction == 0.0 && self.adduction == 0.0
    }
}

/// Un membre : part de la masse du corps et répartition de cette masse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Part de la masse du corps (0 à 1).
    pub mass: f32,
    /// Centre de masse, en part de la longueur du membre depuis son articulation.
    pub center: f32,
    /// Rayons de giration, en part de la longueur : autour de l'axe avant-arrière, de l'axe
    /// latéral, puis de l'axe du membre.
    pub gyration: [f32; 3],
}

impl BodyPart {
    /// Tous les membres, chacun une fois (compter deux fois ceux de [`Self::is_paired`]).
    pub const ALL: [Self; 9] = [
        Self::Pelvis,
        Self::Torso,
        Self::Head,
        Self::UpperArm,
        Self::Forearm,
        Self::Hand,
        Self::Thigh,
        Self::Shank,
        Self::Foot,
    ];

    /// Membre d'un os standard du moteur (`cuisse.G`, `tete`…).
    #[must_use]
    pub fn of_bone(name: &str) -> Option<Self> {
        Some(match name.split('.').next().unwrap_or(name) {
            "bassin" => Self::Pelvis,
            "torse" => Self::Torso,
            "tete" => Self::Head,
            "bras" => Self::UpperArm,
            "avant-bras" => Self::Forearm,
            "main" => Self::Hand,
            "cuisse" => Self::Thigh,
            "tibia" => Self::Shank,
            "pied" => Self::Foot,
            _ => return None,
        })
    }

    /// Existe à gauche et à droite.
    #[must_use]
    pub fn is_paired(self) -> bool {
        !matches!(self, Self::Pelvis | Self::Torso | Self::Head)
    }

    /// Masse et répartition (de Leva, homme).
    #[must_use]
    pub fn segment(self) -> Segment {
        let s = |mass: f32, center: f32, gyration: [f32; 3]| Segment {
            mass: mass / 100.0,
            center: center / 100.0,
            gyration: gyration.map(|g| g / 100.0),
        };
        match self {
            Self::Pelvis => s(11.17, 38.85, [61.5, 55.1, 58.7]),
            // Tronc supérieur (15,96) et moyen (16,33) réunis ; répartition du tronc entier.
            Self::Torso => s(32.29, 55.14, [37.2, 34.7, 19.1]),
            Self::Head => s(6.94, 40.24, [36.2, 37.6, 31.2]),
            Self::UpperArm => s(2.71, 57.72, [28.5, 26.9, 15.8]),
            Self::Forearm => s(1.62, 45.74, [27.6, 26.5, 12.1]),
            Self::Hand => s(0.61, 79.00, [62.8, 51.3, 40.1]),
            Self::Thigh => s(14.16, 40.95, [32.9, 32.9, 14.9]),
            Self::Shank => s(4.33, 44.59, [25.5, 24.9, 10.3]),
            Self::Foot => s(1.37, 44.15, [25.7, 24.5, 12.4]),
        }
    }

    /// Amplitudes de l'articulation qui relie ce membre à son parent ; `None` pour le bassin.
    #[must_use]
    pub fn range(self) -> Option<JointRange> {
        let r = |f: [f32; 6]| JointRange {
            flexion: f[0],
            extension: f[1],
            abduction: f[2],
            adduction: f[3],
            inward: f[4],
            outward: f[5],
        };
        Some(match self {
            Self::Pelvis => return None,
            Self::Torso => r([60.0, 30.0, 30.0, 30.0, 30.0, 30.0]),
            Self::Head => r([45.0, 45.0, 45.0, 45.0, 80.0, 80.0]),
            Self::UpperArm => r([169.0, 40.0, 150.0, 30.0, 40.0, 90.0]),
            // La pronation et la supination sont portées par le poignet.
            Self::Forearm => r([145.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            Self::Hand => r([70.0, 60.0, 20.0, 30.0, 77.0, 85.0]),
            Self::Thigh => r([130.0, 23.0, 40.0, 20.0, 40.0, 50.0]),
            Self::Shank => r([138.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            // Flexion = relever le pied ; écartement = éversion.
            Self::Foot => r([20.0, 55.0, 20.0, 30.0, 0.0, 0.0]),
        })
    }

    /// Couple maximal des muscles de cette articulation : `[flexion, extension]` (N·m), pour
    /// un corps de [`BODY_MASS`].
    #[must_use]
    pub fn strength(self) -> [f32; 2] {
        match self {
            Self::Pelvis => [0.0, 0.0],
            Self::Torso => [150.0, 220.0], // estimé
            Self::Head => [20.0, 40.0],    // estimé
            Self::UpperArm => [61.0, 61.0],
            Self::Forearm => [51.0, 51.0],
            Self::Hand => [25.0, 25.0],
            Self::Thigh => [156.0, 141.0],
            Self::Shank => [120.0, 247.0], // flexion estimée
            Self::Foot => [44.0, 150.0],   // extension estimée
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_make_one_whole_body() {
        let total: f32 = BodyPart::ALL
            .iter()
            .map(|p| p.segment().mass * if p.is_paired() { 2.0 } else { 1.0 })
            .sum();
        assert!((total - 1.0).abs() < 1e-3, "{total}");
    }

    #[test]
    fn every_engine_bone_has_a_part() {
        for (_, bone) in crate::MIXAMO_BONES {
            let part = BodyPart::of_bone(bone).unwrap();
            assert_eq!(part.is_paired(), bone.contains('.'), "{bone}");
            assert_eq!(part.range().is_none(), part == BodyPart::Pelvis);
        }
        assert!(BodyPart::Shank.range().unwrap().is_hinge());
    }
}
