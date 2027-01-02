//! Matériaux d'instance (phase 23) : modèles d'éclairage étendus (peau, tissu, cheveux,
//! verre, sans éclairage), motifs procéduraux, toon + contour, shader WGSL personnalisé.

use glam::Vec3;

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
    /// Voile presque transparent, pour voir à travers un objet : éclairé d'un coup par le ciel et
    /// le soleil, sans ombre, ni lampe, ni lumière rebondie, qui coûteraient cher à chaque couche
    /// pour une part invisible de l'image. Il ne fait pas d'ombre et n'arrête aucun rayon.
    Veil,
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
    /// Éclaboussures sur les faces du dehors, jusqu'à `scale` mètres au-dessus de l'origine.
    Splash,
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
    /// Part de la hauteur (`Bottom`, `Above`, 0 à 1), hauteur en mètres (`Splash`) ou fréquence
    /// (par m) du masque.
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
    /// Lumière émise par le modèle, multipliée par ce nombre quand `keep_model_color` : 0 éteint
    /// un phare, 1 le montre comme dans le fichier.
    pub glow: f32,
    /// Couches empilées de bas en haut (phase 74) ; `None` = emplacement vide.
    pub layers: [Option<SurfaceLayer>; MAX_SURFACE_LAYERS],
    /// Objet chaud ou brûlé (phase 154).
    pub heat: Option<HeatLook>,
    /// Phase 206 : place de la carte d'usure de l'objet ([`super::Renderer3d::set_wear`]).
    pub wear: Option<u32>,
    /// Phase 121 : surface d'une lampe (panneau, tube) dont une [`crate::PointLight`] calcule déjà
    /// la lumière ; elle n'éclaire que du côté de ses normales.
    pub lamp: bool,
}

/// Points de mesure d'un [`HeatLook`].
pub const HEAT_POINTS: usize = 8;

/// Aspect d'un objet chaud (phase 154) : lumière du corps noir selon sa température, bois
/// noirci.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatLook {
    /// Axe du modèle (0 : X, 1 : Y, 2 : Z) le long duquel la température est donnée.
    pub axis: usize,
    /// Températures (K) à intervalles égaux, du bout négatif au bout positif.
    pub kelvin: [f32; HEAT_POINTS],
    /// Part de la surface noircie (0 à 1).
    pub char: f32,
}

/// Luminance (cd/m²) d'une unité de lumière du moteur : un mur blanc éclairé à 300 lux.
pub const NITS_PER_UNIT: f32 = 100.0;
/// Émissivité d'un métal oxydé ou d'une matière minérale.
const GLOW_EMISSIVITY: f32 = 0.85;
/// Au-delà, l'image est saturée : la limite évite les pixels aberrants du halo.
const BRIGHTEST_GLOW: f32 = 400.0;

/// Lumière (RVB linéaire, unités du moteur) d'une surface à `kelvin`. Même calcul que
/// `heat_glow` dans `pbr.wgsl` : ajustement, à 2 % près, de la loi de Planck vue par l'œil
/// standard.
#[must_use]
pub fn heat_glow(kelvin: f32) -> [f32; 3] {
    if kelvin < 700.0 {
        return [0.0; 3];
    }
    let u = 1000.0 / kelvin.min(3600.0);
    let fit = |c: [f32; 4]| c[0] + u * (c[1] + u * (c[2] + u * c[3]));
    let red = fit([25.390_794, -22.629_852, -0.658_117, 0.356_112]).exp() * GLOW_EMISSIVITY
        / NITS_PER_UNIT;
    let green = fit([1.372_45, -3.784_332, 3.838_051, -1.395_37]).max(0.0);
    let blue = if kelvin > 1900.0 {
        fit([2.279_202, -12.830_973, 24.975_487, -16.806_55]).max(0.0)
    } else {
        0.0
    };
    let red = red.min(BRIGHTEST_GLOW);
    [red, red * green, red * blue]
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
            glow: 1.0,
            layers: [None; MAX_SURFACE_LAYERS],
            heat: None,
            wear: None,
            lamp: false,
        }
    }
}

impl MaterialOverride {
    /// Alpha sous lequel un objet laisse voir à travers.
    pub(crate) const SOLID: f32 = 0.999;

    /// Dessiné dans la passe transparente.
    #[must_use]
    pub fn is_transparent(&self) -> bool {
        matches!(self.shading, ShadingModel::Glass | ShadingModel::Veil)
            || self.base_color[3] < Self::SOLID
    }

    /// Verre qui ne laisse pas passer toutes les couleurs également.
    pub(crate) fn is_tinted_glass(&self, tint: [f32; 4]) -> bool {
        let [r, g, b, _]: [f32; 4] = std::array::from_fn(|k| self.base_color[k] * tint[k]);
        self.shading == ShadingModel::Glass && (r != g || g != b)
    }

    /// Part de chaque couleur laissée par une face de ce matériau, vue droit devant ; `None` :
    /// opaque. Un objet fermé en a deux : le verre y teinte de √couleur à chaque fois.
    pub(crate) fn let_through(&self, tint: [f32; 4]) -> Option<[f32; 3]> {
        if !self.is_transparent() && tint[3] >= Self::SOLID {
            return None;
        }
        let [r, g, b, a] = std::array::from_fn(|k| (self.base_color[k] * tint[k]).clamp(0.0, 1.0));
        if self.shading != ShadingModel::Glass {
            return Some([1.0 - a; 3]);
        }
        let r0 = ((self.ior - 1.0) / (self.ior + 1.0)).powi(2);
        let kept = (1.0 - r0) * (1.0 - self.opacity).clamp(0.0, 1.0);
        Some([r, g, b].map(|c| kept * c.sqrt()))
    }

    /// Voile à dessiner sans rien calculer d'autre que sa couleur.
    pub(crate) fn is_veil(&self) -> bool {
        self.shading == ShadingModel::Veil && self.shader.is_none() && !self.has_layers_or_style()
    }

    /// Lumière émise par toute la surface, aplats compris ; `None` : celle du modèle.
    pub(crate) fn emitted(&self, tint: [f32; 4]) -> Option<[f32; 3]> {
        if self.keep_model_color {
            return (self.glow <= 0.0).then_some([0.0; 3]);
        }
        let unlit = f32::from(u8::from(self.shading == ShadingModel::Unlit));
        Some(std::array::from_fn(|k| {
            (self.emissive[k] + unlit * self.base_color[k] * tint[k]).max(0.0)
        }))
    }

    /// L'image de référence (phase 149) rend exactement ce matériau ; sinon elle prend le
    /// matériau standard de même couleur.
    #[must_use]
    pub fn matches_reference(&self) -> bool {
        self.shader.is_none()
            && self.npr == NprStyle::None
            && self.heat.is_none()
            && self.layers.iter().all(Option::is_none)
            // Garder l'aspect du modèle est exact tant que sa lumière n'est pas changée.
            && (!self.keep_model_color || self.glow == 1.0)
            && !self.toon
            && matches!(
                self.shading,
                ShadingModel::Standard | ShadingModel::Glass | ShadingModel::Unlit
            )
    }

    /// Couches (phase 74), style par objet (phase 76) ou objet chaud (phase 154) : l'aspect ne tient pas dans une
    /// seule couleur, l'objet n'est donc jamais fusionné dans un HLOD (phase 92).
    #[must_use]
    pub fn has_layers_or_style(&self) -> bool {
        self.keep_model_color
            || self.npr != NprStyle::None
            || self.heat.is_some()
            || self.wear.is_some()
            || self.layers.iter().any(Option::is_some)
    }
}

/// Vec4 par entrée du tampon des matériaux d'instance.
const ROWS_PER_ENTRY: usize = std::mem::size_of::<OverrideGpu>() / 16;
// Les compléments (couches, hauteurs, encre, style) tiennent dans deux entrées.
const _: () = assert!(ROWS_PER_ENTRY == 7 && 2 * MAX_SURFACE_LAYERS == 8);

/// Matériau d'instance tel que lu par `pbr.wgsl` (`Override`, 7 vec4). Les couches et le
/// style tiennent dans deux entrées de plus, écrites seulement s'il y en a (voir
/// [`OverrideGpu::push`]) : un matériau ordinaire garde sa petite taille.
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
            ShadingModel::Veil => 6.0,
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
            outline: [or, og, ob, 0.0],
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
        SurfaceLayerMask::Splash => 6.0,
    }
}

impl OverrideGpu {
    /// Pour les rayons : place de la carte d'usure plus un, là où l'image tramée range ses
    /// compléments.
    pub(crate) fn set_wear(&mut self, slot: Option<u32>) {
        self.outline[3] = slot.map_or(0.0, |s| (s + 1) as f32);
    }

    /// Ajoute le matériau `m` à `out`, suivi de ses couches et de son style s'il en a.
    /// `extent` : bas et haut du modèle (masques « bas » et « haut » des couches), demandé
    /// seulement s'il y a des couches ou un style.
    pub(crate) fn push(
        m: &MaterialOverride,
        extent: impl FnOnce() -> (Vec3, Vec3),
        out: &mut Vec<Self>,
    ) {
        let mut base = Self::from(m);
        if !m.has_layers_or_style() {
            out.push(base);
            return;
        }
        let mut rows = [[0.0f32; 4]; 2 * ROWS_PER_ENTRY];
        let mut count = 0usize;
        for layer in m.layers.iter().flatten() {
            let [r, g, b] = layer.color;
            rows[2 * count] = [r, g, b, layer.amount.clamp(0.0, 1.0)];
            rows[2 * count + 1] = [
                layer_kind_code(layer.kind),
                layer_mask_code(layer.mask),
                layer.scale.max(1e-3),
                layer.softness.clamp(0.0, 1.0),
            ];
            count += 1;
        }
        let (min, max) = extent();
        let reach = min.abs().max(max.abs());
        rows[8] = [min.y, max.y.max(min.y + 1e-3), reach.x, reach.z];
        let [r, g, b] = m.npr_color;
        rows[9] = [r, g, b, m.npr_scale.clamp(0.1, 10.0)];
        rows[10] = [
            npr_code(m.npr),
            m.npr_amount.clamp(0.0, 1.0),
            if m.keep_model_color { 1.0 } else { 0.0 },
            m.glow.max(0.0),
        ];
        let styled = m.npr != NprStyle::None || m.keep_model_color;
        if let Some(heat) = &m.heat {
            let axis = heat.axis.min(2);
            let length = (max[axis] - min[axis]).max(1e-4);
            rows[11] = [
                min[axis],
                1.0 / length,
                axis as f32,
                heat.char.clamp(0.0, 1.0),
            ];
            let (low, high) = heat.kelvin.split_at(4);
            rows[12].copy_from_slice(low);
            rows[13].copy_from_slice(high);
        }
        // Un `f32` garde exactement les entiers jusqu'à 2²⁴ : 500 000 objets usés.
        let worn = m.wear.map_or(0, |slot| 32 * (slot as usize + 1));
        base.outline[3] =
            (1 + count + if styled { 8 } else { 0 } + if m.heat.is_some() { 16 } else { 0 } + worn)
                as f32;
        out.push(base);
        out.extend_from_slice(bytemuck::cast_slice(&rows));
    }

    /// Entrée 0 : « aucun matériau d'instance ».
    pub(crate) fn none() -> Self {
        bytemuck::Zeroable::zeroed()
    }

    /// Entrée qui annonce un aspect vivant (`living.rs`) : le matériau du modèle reste.
    pub(crate) fn living() -> Self {
        Self {
            outline: [0.0, 0.0, 0.0, 32.0],
            ..Self::none()
        }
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

    /// Verre (`ShadingModel::Glass`).
    pub(crate) fn is_glass(&self) -> bool {
        (3.5..4.5).contains(&self.emissive[3])
    }

    /// Porte un motif procédural (`pattern.wgsl`).
    pub(crate) fn has_pattern(&self) -> bool {
        self.info[0] >= 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seuls les matériaux à couches ou stylisés prennent deux entrées de plus.
    #[test]
    fn plain_materials_do_not_pay_for_layers_and_styles() {
        let mut out = vec![OverrideGpu::none()];
        let no_extent = || panic!("un matériau ordinaire ne demande pas la hauteur du modèle");
        OverrideGpu::push(&MaterialOverride::default(), no_extent, &mut out);
        assert_eq!((out.len(), out[1].outline[3]), (2, 0.0));

        let mut layered = MaterialOverride::default();
        layered.layers[1] = Some(SurfaceLayer {
            kind: SurfaceLayerKind::Dust,
            color: [0.1, 0.2, 0.3],
            amount: 0.5,
            mask: SurfaceLayerMask::Top,
            scale: 1.0,
            softness: 0.25,
        });
        OverrideGpu::push(&layered, || (Vec3::splat(-1.0), Vec3::splat(2.0)), &mut out);
        assert_eq!((out.len(), out[2].outline[3]), (5, 2.0));
        let rows: &[[f32; 4]] = bytemuck::cast_slice(&out[3..5]);
        assert_eq!(rows[0], [0.1, 0.2, 0.3, 0.5]);
        assert_eq!(rows[1], [3.0, 2.0, 1.0, 0.25]);
        assert_eq!(rows[8][..2], [-1.0, 2.0]);

        let styled = MaterialOverride {
            npr: NprStyle::Ink,
            ..MaterialOverride::default()
        };
        OverrideGpu::push(&styled, || (Vec3::ZERO, Vec3::ONE), &mut out);
        assert_eq!((out.len(), out[5].outline[3]), (8, 9.0));
        let rows: &[[f32; 4]] = bytemuck::cast_slice(&out[6..8]);
        assert_eq!(rows[10], [3.0, 1.0, 0.0, 1.0]);

        let hot = MaterialOverride {
            heat: Some(HeatLook {
                axis: 0,
                kelvin: [300.0, 400.0, 500.0, 600.0, 700.0, 800.0, 900.0, 1000.0],
                char: 0.5,
            }),
            ..MaterialOverride::default()
        };
        OverrideGpu::push(&hot, || (Vec3::splat(-1.0), Vec3::ONE), &mut out);
        assert_eq!((out.len(), out[8].outline[3]), (11, 17.0));
        let rows: &[[f32; 4]] = bytemuck::cast_slice(&out[9..11]);
        assert_eq!(rows[11], [-1.0, 0.5, 0.0, 0.5]);
        assert_eq!(rows[13][3], 1000.0);
    }
}
