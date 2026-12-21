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

/// Nombre maximal de couches par matériau (phase 74, Alliage).
pub const MAX_SURFACE_LAYERS: usize = 4;

/// Nature d'une couche (phase 74).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SurfaceLayerKind {
    /// Peinture opaque.
    #[default]
    Paint,
    /// Vernis brillant (clear coat).
    Varnish,
    /// Rouille.
    Rust,
    /// Poussière.
    Dust,
    /// Neige.
    Snow,
    /// Peinture écaillée (éclats qui révèlent la base).
    ChippedPaint,
    /// Mouillé.
    Wet,
    /// Boue.
    Dirt,
}

/// Où une couche se pose (phase 74).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SurfaceLayerMask {
    /// Partout.
    #[default]
    Uniform,
    /// Sur la part `scale` (0 à 1) du bas de l'objet.
    Bottom,
    /// Faces tournées vers le ciel.
    Top,
    /// Taches de bruit (`scale` par mètre).
    Noise,
    /// Arêtes et zones courbes.
    Edges,
    /// Au-dessus de la part `scale` (0 à 1) de la hauteur de l'objet.
    Above,
}

/// Une couche d'un matériau en couches (phase 74).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceLayer {
    /// Nature.
    pub kind: SurfaceLayerKind,
    /// Couleur RGB linéaire.
    pub color: [f32; 3],
    /// Quantité (0 à 1).
    pub amount: f32,
    /// Masque.
    pub mask: SurfaceLayerMask,
    /// Part de la hauteur (`Bottom`, `Above`, 0 à 1) ou fréquence (par m) du masque.
    pub scale: f32,
    /// Douceur du bord (0 à 1).
    pub softness: f32,
}

/// Style non photoréaliste d'un objet (phase 76, Trait), mélangeable avec le PBR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NprStyle {
    /// Aucun (PBR ou toon selon `toon`).
    #[default]
    None,
    /// Hachures au crayon.
    Hatching,
    /// Aquarelle.
    Watercolor,
    /// Encre noir et blanc.
    Ink,
    /// Rétro 32 bits (couleurs réduites, tramage).
    Ps1,
    /// Touches de peinture.
    Painted,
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
    /// Style non photoréaliste (phase 76).
    pub npr: NprStyle,
    /// Couleur de l'encre / des hachures (phase 76).
    pub npr_color: [f32; 3],
    /// Finesse des traits et du grain (phase 76).
    pub npr_scale: f32,
    /// Part du style mélangée au PBR (phase 76).
    pub npr_amount: f32,
    /// Garde couleur, métal et rugosité du modèle (phase 76).
    pub keep_model_color: bool,
    /// Couches empilées de bas en haut (phase 74) ; `None` = emplacement vide.
    pub layers: [Option<SurfaceLayer>; MAX_SURFACE_LAYERS],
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
            npr: NprStyle::None,
            npr_color: [0.03, 0.03, 0.05],
            npr_scale: 1.0,
            npr_amount: 1.0,
            keep_model_color: false,
            layers: [None; MAX_SURFACE_LAYERS],
        }
    }
}

impl MaterialOverride {
    /// Dessiné dans la passe transparente.
    #[must_use]
    pub fn is_transparent(&self) -> bool {
        self.shading == ShadingModel::Glass || self.base_color[3] < 0.999
    }

    /// Couches (phase 74) ou style par objet (phase 76) : l'aspect ne tient pas dans une
    /// seule couleur, l'objet n'est donc jamais fusionné dans un HLOD (phase 92).
    #[must_use]
    pub fn has_layers_or_style(&self) -> bool {
        self.keep_model_color
            || self.npr != NprStyle::None
            || self.layers.iter().any(Option::is_some)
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
    // Phase 74 : 2 vec4 par couche — (rgb, quantité), (nature, masque, échelle, douceur).
    layers: [[f32; 4]; 2 * MAX_SURFACE_LAYERS],
    // Phase 74 : x = bas, y = haut du modèle (repère du modèle) pour les masques bas / haut.
    extent: [f32; 4],
    // Phase 76 : rgb = encre, w = finesse ; npr.x = style, npr.y = part du style.
    ink: [f32; 4],
    npr: [f32; 4],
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
        let mut layers = [[0.0; 4]; 2 * MAX_SURFACE_LAYERS];
        let mut count = 0usize;
        for layer in m.layers.iter().flatten() {
            let [r, g, b] = layer.color;
            layers[2 * count] = [r, g, b, layer.amount.clamp(0.0, 1.0)];
            layers[2 * count + 1] = [
                layer_kind_code(layer.kind),
                layer_mask_code(layer.mask),
                layer.scale.max(1e-3),
                layer.softness.clamp(0.0, 1.0),
            ];
            count += 1;
        }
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
            outline: [or, og, ob, count as f32],
            layers,
            extent: [0.0, 1.0, 0.0, 0.0],
            ink: [
                m.npr_color[0],
                m.npr_color[1],
                m.npr_color[2],
                m.npr_scale.clamp(0.1, 10.0),
            ],
            npr: [
                npr_code(m.npr),
                m.npr_amount.clamp(0.0, 1.0),
                if m.keep_model_color { 1.0 } else { 0.0 },
                0.0,
            ],
        }
    }
}

fn npr_code(style: NprStyle) -> f32 {
    match style {
        NprStyle::None => 0.0,
        NprStyle::Hatching => 1.0,
        NprStyle::Watercolor => 2.0,
        NprStyle::Ink => 3.0,
        NprStyle::Ps1 => 4.0,
        NprStyle::Painted => 5.0,
    }
}

fn layer_kind_code(kind: SurfaceLayerKind) -> f32 {
    match kind {
        SurfaceLayerKind::Paint => 0.0,
        SurfaceLayerKind::Varnish => 1.0,
        SurfaceLayerKind::Rust => 2.0,
        SurfaceLayerKind::Dust => 3.0,
        SurfaceLayerKind::Snow => 4.0,
        SurfaceLayerKind::ChippedPaint => 5.0,
        SurfaceLayerKind::Wet => 6.0,
        SurfaceLayerKind::Dirt => 7.0,
    }
}

fn layer_mask_code(mask: SurfaceLayerMask) -> f32 {
    match mask {
        SurfaceLayerMask::Uniform => 0.0,
        SurfaceLayerMask::Bottom => 1.0,
        SurfaceLayerMask::Top => 2.0,
        SurfaceLayerMask::Noise => 3.0,
        SurfaceLayerMask::Edges => 4.0,
        SurfaceLayerMask::Above => 5.0,
    }
}

impl OverrideGpu {
    /// Hauteurs du bas et du haut du modèle (masques « bas » et « haut » des couches).
    pub(crate) fn with_extent(mut self, min_y: f32, max_y: f32) -> Self {
        self.extent = [min_y, max_y.max(min_y + 1e-3), 0.0, 0.0];
        self
    }

    /// Entrée 0 : « aucun matériau d'instance ».
    pub(crate) fn none() -> Self {
        bytemuck::Zeroable::zeroed()
    }
}
