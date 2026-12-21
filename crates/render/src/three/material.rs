//! Matériaux d'instance (phase 23) : modèles d'éclairage étendus (peau, tissu, cheveux,
//! verre, sans éclairage), motifs procéduraux, toon + contour, shader WGSL personnalisé.

/// Identifiant d'un shader de matériau chargé ([`super::Renderer3d::set_material_shader`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShaderId(pub u32);

/// Modèle d'éclairage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShadingModel {
    /// PBR métal / rugosité.
    #[default]
    Standard,
    /// Diffusion sous la surface (peau, cire).
    Subsurface,
    /// Tissu (sheen).
    Cloth,
    /// Cheveux (Kajiya-Kay).
    Hair,
    /// Verre transparent (dessiné après les objets opaques).
    Glass,
    /// Sans éclairage.
    Unlit,
}

/// Motif procédural.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SurfacePattern {
    /// Aucun.
    #[default]
    None,
    /// Rouille.
    Rust,
    /// Bruit doux.
    Noise,
    /// Rayures fines.
    Scratches,
    /// Bandes.
    Stripes,
    /// Damier.
    Checker,
    /// Bois.
    Wood,
    /// Marbre.
    Marble,
}

/// Matériau qui remplace ceux du modèle pour une instance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialOverride {
    /// Modèle d'éclairage.
    pub shading: ShadingModel,
    /// Couleur de base RGBA linéaire.
    pub base_color: [f32; 4],
    /// 0 = diélectrique, 1 = métal.
    pub metallic: f32,
    /// 0 = miroir, 1 = mat.
    pub roughness: f32,
    /// Émission RGB linéaire.
    pub emissive: [f32; 3],
    /// Couleur diffusée (`Subsurface`) ou du reflet (`Cloth`, `Hair`).
    pub subsurface_color: [f32; 3],
    /// Force de la diffusion / du reflet (0 à 1).
    pub subsurface: f32,
    /// Opacité (`Glass`).
    pub opacity: f32,
    /// Indice de réfraction (`Glass`).
    pub ior: f32,
    /// Motif.
    pub pattern: SurfacePattern,
    /// Couleur du motif.
    pub pattern_color: [f32; 3],
    /// Répétitions du motif par mètre.
    pub pattern_scale: f32,
    /// Part du motif (0 à 1).
    pub pattern_amount: f32,
    /// Éclairage en aplats.
    pub toon: bool,
    /// Épaisseur du contour en mètres (0 = aucun).
    pub outline: f32,
    /// Couleur du contour.
    pub outline_color: [f32; 3],
    /// Shader personnalisé.
    pub shader: Option<ShaderId>,
}

impl Default for MaterialOverride {
    fn default() -> Self {
        Self {
            shading: ShadingModel::Standard,
            base_color: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0; 3],
            subsurface_color: [1.0, 0.35, 0.25],
            subsurface: 0.5,
            opacity: 1.0,
            ior: 1.5,
            pattern: SurfacePattern::None,
            pattern_color: [0.35, 0.12, 0.04],
            pattern_scale: 2.0,
            pattern_amount: 0.5,
            toon: false,
            outline: 0.0,
            outline_color: [0.0; 3],
            shader: None,
        }
    }
}

impl MaterialOverride {
    /// Dessiné dans la passe transparente.
    #[must_use]
    pub fn is_transparent(&self) -> bool {
        self.shading == ShadingModel::Glass || self.base_color[3] < 0.999
    }

    /// L'image de référence (phase 149) rend exactement ce matériau ; sinon elle prend le
    /// matériau standard de même couleur.
    #[must_use]
    pub fn matches_reference(&self) -> bool {
        self.shader.is_none()
            && !self.toon
            && matches!(
                self.shading,
                ShadingModel::Standard | ShadingModel::Glass | ShadingModel::Unlit
            )
    }
}

/// Matériau d'instance tel que lu par `pbr.wgsl` (`Override`).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct OverrideGpu {
    base_color: [f32; 4],
    emissive: [f32; 4],
    params: [f32; 4],
    sss: [f32; 4],
    pattern: [f32; 4],
    info: [f32; 4],
    outline: [f32; 4],
}

impl From<&MaterialOverride> for OverrideGpu {
    fn from(m: &MaterialOverride) -> Self {
        let shading = match m.shading {
            ShadingModel::Standard => 0.0,
            ShadingModel::Subsurface => 1.0,
            ShadingModel::Cloth => 2.0,
            ShadingModel::Hair => 3.0,
            ShadingModel::Glass => 4.0,
            ShadingModel::Unlit => 5.0,
        };
        let pattern = match m.pattern {
            SurfacePattern::None => 0.0,
            SurfacePattern::Rust => 1.0,
            SurfacePattern::Noise => 2.0,
            SurfacePattern::Scratches => 3.0,
            SurfacePattern::Stripes => 4.0,
            SurfacePattern::Checker => 5.0,
            SurfacePattern::Wood => 6.0,
            SurfacePattern::Marble => 7.0,
        };
        let [er, eg, eb] = m.emissive;
        let [sr, sg, sb] = m.subsurface_color;
        let [pr, pg, pb] = m.pattern_color;
        let [or, og, ob] = m.outline_color;
        Self {
            base_color: m.base_color,
            emissive: [er, eg, eb, shading],
            params: [m.metallic, m.roughness, m.opacity, m.ior],
            sss: [sr, sg, sb, m.subsurface],
            pattern: [pr, pg, pb, m.pattern_amount],
            info: [
                pattern,
                m.pattern_scale,
                if m.toon { 1.0 } else { 0.0 },
                m.outline,
            ],
            outline: [or, og, ob, 1.0],
        }
    }
}

impl OverrideGpu {
    /// Entrée 0 : « aucun matériau d'instance ».
    pub(crate) fn none() -> Self {
        bytemuck::Zeroable::zeroed()
    }

    /// Émission RGB.
    pub(crate) fn emission(&self) -> [f32; 3] {
        [self.emissive[0], self.emissive[1], self.emissive[2]]
    }

    /// Couleur de base RGBA.
    pub(crate) fn base_color(&self) -> [f32; 4] {
        self.base_color
    }

    /// Matériau sans éclairage (`ShadingModel::Unlit`).
    pub(crate) fn is_unlit(&self) -> bool {
        self.emissive[3] > 4.5
    }
}
