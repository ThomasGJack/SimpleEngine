//! Phase 193 : aspect d'une peau, d'un œil ou d'une chevelure, tel que `living.wgsl` le lit.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use super::material::OverrideGpu;

/// Matière d'un être vivant : `extras.se_nature` de la matière glTF.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Nature {
    /// Matière ordinaire.
    #[default]
    None,
    /// Peau (« peau »).
    Skin,
    /// Globe de l'œil (« oeil »).
    Eye,
    /// Cheveux, cils, sourcils et barbe (« poils »).
    Hair,
    /// Dents (« dents »).
    Teeth,
}

impl Nature {
    /// Nature nommée dans un fichier glTF ; `None` : ordinaire.
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        match name {
            "peau" => Self::Skin,
            "oeil" => Self::Eye,
            "poils" => Self::Hair,
            "dents" => Self::Teeth,
            _ => Self::None,
        }
    }

    /// Numéro lu par les shaders (`LIVING_…`).
    pub(crate) fn code(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Skin => 1.0,
            Self::Eye => 2.0,
            Self::Hair => 3.0,
            Self::Teeth => 4.0,
        }
    }
}

/// Plis d'expression (phase 200), chacun de 0 (peau lisse) à 1 (muscle à fond).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Folds {
    /// Lignes en travers du front : sourcils levés.
    pub forehead: f32,
    /// Lignes droites entre les sourcils froncés.
    pub frown: f32,
    /// Pattes d'oie : joues levées, paupières serrées.
    pub eyes: f32,
    /// Sillons du nez aux coins des lèvres : sourire, dégoût.
    pub cheeks: f32,
    /// Plis du nez.
    pub nose: f32,
    /// Menton grenu.
    pub chin: f32,
}

/// Aspect vivant d'une instance ([`crate::Frame3d::living`]). Les couleurs sont en RVB linéaire.
/// La teinte de la peau est celle de l'instance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LivingLook {
    /// Distance moyenne de diffusion 1/σtr sous la peau (m), rouge, vert, bleu.
    pub spread: [f32; 3],
    /// Film gras (0 à 1).
    pub oil: f32,
    /// Sueur (0 à 1).
    pub sweat: f32,
    /// Pores (0 à 1).
    pub pores: f32,
    /// Rides fines (0 à 1).
    pub wrinkles: f32,
    /// Graine des taches et du grain.
    pub seed: f32,
    /// Ce que devient la teinte sous une tache de rousseur (rapport), et quantité (0 à 1).
    pub freckle: [f32; 3],
    /// Quantité de taches de rousseur (0 à 1).
    pub freckles: f32,
    /// Ce que devient la teinte quand le sang afflue (rapport).
    pub flush: [f32; 3],
    /// Rougeur (0 à 1).
    pub redness: f32,
    /// Rouge à lèvres et quantité.
    pub lips: [f32; 4],
    /// Fard à paupières et quantité.
    pub lids: [f32; 4],
    /// Fard à joues (0 à 1).
    pub blush: f32,
    /// Trait d'eye-liner (0 à 1).
    pub liner: f32,
    /// Couleur d'une chevelure épaisse.
    pub hair: [f32; 3],
    /// Barbe ou crâne rasés de près (0 à 1).
    pub shaved: f32,
    /// Iris de l'œil droit, puis de l'œil gauche.
    pub irises: [[f32; 3]; 2],
    /// Rayon de la pupille (mm).
    pub pupil: f32,
    /// Humidité de l'œil (0 à 1).
    pub wetness: f32,
    /// Blancheur des dents (0 à 1).
    pub whiteness: f32,
    /// Veines de l'œil (0 à 1).
    pub bloodshot: f32,
    /// Absorption d'un cheveu (1 / rayon).
    pub absorption: [f32; 3],
    /// Largeur du premier reflet (écart type du demi-angle, radians).
    pub highlight: f32,
    /// Inclinaison des écailles (radians).
    pub tilt: f32,
    /// Rugosité autour du cheveu (0 à 1).
    pub around: f32,
    /// Mèches traversées par mètre d'épaisseur de chevelure (`se_living::strands::Style::crossings`).
    pub fibers: f32,
    /// Racines des cheveux vues entre les mèches (0 : crâne nu, 1 : chevelure).
    pub rooted: f32,
    /// Ouverture de la bouche (0 à 1) : lumière qui atteint les dents.
    pub mouth: f32,
    /// Plis que creuse l'expression (0 à 1).
    pub folds: Folds,
    /// Sang que l'émotion amène au visage : 1 rouge, -1 pâle.
    pub blood: f32,
}

impl Default for LivingLook {
    fn default() -> Self {
        let hair = [0.10, 0.052, 0.028];
        let fiber = se_living::hair::Fiber::from_color(hair);
        Self {
            spread: se_living::skin::SPREAD_MM.map(|mm| mm * 1e-3),
            oil: 0.4,
            sweat: 0.0,
            pores: 0.5,
            wrinkles: 0.1,
            seed: 0.0,
            freckle: [0.55, 0.42, 0.34],
            freckles: 0.0,
            flush: [0.93, 0.68, 0.70],
            redness: 0.0,
            lips: [0.0; 4],
            lids: [0.0; 4],
            blush: 0.0,
            liner: 0.0,
            hair,
            shaved: 0.0,
            irises: [[0.09, 0.045, 0.02]; 2],
            pupil: 2.0,
            wetness: 0.5,
            whiteness: 0.5,
            bloodshot: 0.0,
            absorption: fiber.absorption,
            highlight: fiber.width,
            tilt: fiber.tilt,
            around: fiber.around,
            fibers: 120.0,
            rooted: 0.0,
            mouth: 0.0,
            folds: Folds::default(),
            blood: 0.0,
        }
    }
}

/// Lignes lues par `living_row`.
pub(crate) const LIVING_ROWS: usize = 14;
/// Entrées du tampon des matériaux d'instance : l'annonce, puis les lignes.
/// Rapports de teinte : tache de rousseur, afflux de sang.
type Pigments = ([f32; 3], [f32; 3]);

const ENTRIES: usize = 3;
const _: () = assert!((ENTRIES - 1) * std::mem::size_of::<OverrideGpu>() >= LIVING_ROWS * 16);

/// Ce que devient la teinte `tint` sous une tache de rousseur, et quand le sang afflue.
///
/// Retrouver la mélanine et le sang d'une teinte essaie des centaines de mélanges (2,6 ms) : le
/// résultat est gardé, sinon chaque personnage le paierait à chaque image.
fn pigments(tint: [f32; 3]) -> Pigments {
    use se_living::skin::{composition, tone};
    static KNOWN: Mutex<BTreeMap<[u32; 3], Pigments>> = Mutex::new(BTreeMap::new());
    let key = tint.map(f32::to_bits);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(found) = known.get(&key) {
        return *found;
    }
    let (melanin, blood) = composition(tint);
    let own = tone(melanin, blood);
    let ratio =
        |other: [f32; 3]| std::array::from_fn(|c| (other[c] / own[c].max(1e-4)).clamp(0.02, 1.0));
    let found = (
        ratio(tone((melanin * 2.2 + 0.05).min(0.5), blood)),
        ratio(tone(melanin, (blood * 2.0 + 0.02).min(0.12))),
    );
    // Une teinte qui change sans cesse (curseur, coup de soleil) ne remplit pas la mémoire.
    if known.len() >= 4096 {
        known.clear();
    }
    known.insert(key, found);
    found
}

impl LivingLook {
    /// Peau de teinte `tint` : les taches de rousseur et la rougeur prennent les couleurs qu'auraient
    /// plus de mélanine et plus de sang dans cette peau.
    #[must_use]
    pub fn with_skin(mut self, tint: [f32; 3]) -> Self {
        (self.freckle, self.flush) = pigments(tint);
        self
    }

    /// Chevelure de couleur `color`.
    #[must_use]
    pub fn with_hair(mut self, color: [f32; 3]) -> Self {
        let fiber = se_living::hair::Fiber::from_color(color);
        self.hair = color;
        self.absorption = fiber.absorption;
        self
    }

    /// Lignes lues par `living_row`.
    pub(crate) fn rows(&self) -> [[f32; 4]; LIVING_ROWS] {
        let with = |[r, g, b]: [f32; 3], w: f32| [r, g, b, w];
        let f = self.folds;
        [
            with(self.spread.map(|s| s.max(1e-6)), self.oil),
            [self.sweat, self.pores, self.wrinkles, self.seed],
            with(self.freckle, self.freckles),
            with(self.flush, self.redness),
            self.lips,
            self.lids,
            with(self.hair, self.shaved),
            with(self.irises[1], self.pupil),
            [self.wetness, self.whiteness, self.bloodshot, self.liner],
            with(self.irises[0], self.blush),
            with(self.absorption, self.highlight.max(0.02)),
            [
                self.tilt,
                self.around.clamp(0.05, 1.0),
                self.fibers,
                self.rooted,
            ],
            [self.mouth, f.forehead, f.frown, f.eyes].map(|v| v.clamp(0.0, 1.0)),
            with(
                [f.cheeks, f.nose, f.chin].map(|v| v.clamp(0.0, 1.0)),
                self.blood.clamp(-1.0, 1.0),
            ),
        ]
    }

    /// Ajoute l'aspect au tampon des matériaux d'instance ; `outline.w` = 32 l'annonce.
    pub(crate) fn push(&self, out: &mut Vec<OverrideGpu>) -> u32 {
        let at = out.len() as u32;
        out.push(OverrideGpu::living());
        let mut rows = [[0.0f32; 4]; (ENTRIES - 1) * std::mem::size_of::<OverrideGpu>() / 16];
        rows[..LIVING_ROWS].copy_from_slice(&self.rows());
        out.extend_from_slice(bytemuck::cast_slice(&rows));
        at
    }
}

/// Lois communes au temps réel et à la référence (WGSL).
pub(crate) const LIVING_WGSL: &str = include_str!("living.wgsl");
/// Dessin des matières vivantes dans la scène (WGSL), après `living.wgsl`.
pub(crate) const LIVING_PBR_WGSL: &str = include_str!("living_pbr.wgsl");
