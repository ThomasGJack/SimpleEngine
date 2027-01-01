//! Phase 23 : matériaux étendus, décals, particules et style de rendu.
//!
//! - [`Material3d`] remplace le matériau d'un `Model3d` (peau, tissu, cheveux, verre,
//!   motifs procéduraux comme la rouille, toon + contour, shader WGSL personnalisé) ;
//! - [`Decal3d`] projette une marque (tache, fissure, brûlure) sur ce qui est dessous ;
//! - [`ParticleEmitter`] décrit un effet de particules simulé sur le GPU (feu, fumée, magie) ;
//! - [`RenderStyle`] change le style de toute l'image (réaliste, toon, PS1, peint).
//!
//! Tout est en données sérialisables : l'IA les écrit comme n'importe quel composant.

use crate::component::Component;
use serde::{Deserialize, Serialize};

/// Déclare une énumération de noms (`snake_case`) avec `ALL`, `name` et `parse` (erreur
/// lisible qui liste les noms possibles).
macro_rules! named_enum {
    ($(#[$meta:meta])* $name:ident, $what:literal, { $($(#[$vmeta:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$vmeta])* $variant),+
        }

        impl $name {
            /// Toutes les valeurs, dans l'ordre de déclaration.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Nom écrit dans les fichiers.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }

            /// Valeur depuis son nom.
            ///
            /// # Errors
            /// Nom inconnu : le message liste les noms possibles.
            pub fn parse(name: &str) -> Result<Self, String> {
                Self::ALL.iter().copied().find(|v| v.name() == name).ok_or_else(|| {
                    format!(
                        concat!($what, " « {} » inconnu(e) ; possibles : {}"),
                        name,
                        Self::ALL.iter().map(|v| v.name()).collect::<Vec<_>>().join(", ")
                    )
                })
            }
        }
    };
}

pub(crate) use named_enum;

named_enum!(
    /// Modèle d'éclairage d'un matériau.
    Shading, "éclairage", {
        /// PBR métal / rugosité.
        #[default]
        Standard = "standard",
        /// Diffusion sous la surface (peau, cire, feuilles, jade).
        Subsurface = "subsurface",
        /// Tissu : reflet velouté sur les bords (sheen).
        Cloth = "cloth",
        /// Cheveux, fourrure : reflet anisotrope en bande.
        Hair = "hair",
        /// Verre : transparent, reflet de Fresnel, réfraction approchée.
        Glass = "glass",
        /// Sans éclairage : couleur pure (panneaux, hologrammes).
        Unlit = "unlit",
    }
);

named_enum!(
    /// Motif procédural mélangé à la couleur (aucune texture nécessaire).
    Pattern, "motif", {
        /// Aucun motif.
        #[default]
        None = "none",
        /// Rouille : taches orangées rugueuses et non métalliques.
        Rust = "rust",
        /// Bruit doux (salissure, variation).
        Noise = "noise",
        /// Rayures fines (métal usé).
        Scratches = "scratches",
        /// Bandes.
        Stripes = "stripes",
        /// Damier.
        Checker = "checker",
        /// Veines de bois.
        Wood = "wood",
        /// Marbre veiné.
        Marble = "marble",
    }
);

named_enum!(
    /// Style d'un matériau.
    MaterialStyle, "style de matériau", {
        /// Éclairage physique.
        #[default]
        Pbr = "pbr",
        /// Éclairage en aplats (dessin animé, cel-shading).
        Toon = "toon",
        /// Phase 76 (Trait) : hachures au crayon, plus serrées dans l'ombre.
        Hatching = "hatching",
        /// Phase 76 : aquarelle (lavis clair, grain du papier, pigment sur les bords).
        Watercolor = "watercolor",
        /// Phase 76 : encre (noir et blanc tranché, traits sur les silhouettes).
        Ink = "ink",
        /// Phase 76 : rétro 32 bits par objet (couleurs réduites, tramage).
        Ps1 = "ps1",
        /// Phase 76 : peinture (touches de pinceau, couleurs regroupées).
        Painted = "painted",
    }
);

named_enum!(
    /// Forme d'un décal.
    DecalShape, "forme de décal", {
        /// Rectangle plein.
        #[default]
        Square = "square",
        /// Disque aux bords doux.
        Circle = "circle",
        /// Éclaboussure irrégulière (tache, peinture, sang).
        Splat = "splat",
        /// Fissures.
        Cracks = "cracks",
        /// Brûlure : centre sombre, bord diffus.
        Scorch = "scorch",
    }
);

named_enum!(
    /// Forme de la zone d'émission des particules.
    EmitterShape, "forme d'émetteur", {
        /// Un point.
        #[default]
        Point = "point",
        /// Boule de rayon `radius`.
        Sphere = "sphere",
        /// Disque horizontal de rayon `radius`.
        Disk = "disk",
    }
);

named_enum!(
    /// Mélange des particules avec l'image.
    ParticleBlend, "mélange", {
        /// Additif : lumineux (feu, magie, étincelles).
        #[default]
        Additive = "additive",
        /// Transparence classique (fumée, poussière).
        Alpha = "alpha",
    }
);

named_enum!(
    /// Style de toute l'image.
    Style, "style", {
        /// Rendu physique.
        #[default]
        Realistic = "realistic",
        /// Dessin animé : couleurs en aplats et contours.
        Toon = "toon",
        /// Rétro 32 bits : basse résolution, couleurs réduites, tramage.
        Ps1 = "ps1",
        /// Peinture : touches de pinceau (filtre de Kuwahara).
        Painted = "painted",
    }
);

fn check_unit(name: &str, v: f32) -> Result<(), String> {
    if (0.0..=1.0).contains(&v) {
        Ok(())
    } else {
        Err(format!("« {name} » doit être entre 0 et 1 (reçu {v})"))
    }
}

fn check_finite(name: &str, values: &[f32]) -> Result<(), String> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(format!(
            "« {name} » contient une valeur non finie : {values:?}"
        ))
    }
}

/// Matériau d'un `Model3d` : remplace les matériaux du modèle (la teinte du `Model3d`
/// s'applique toujours).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material3d {
    /// Modèle d'éclairage.
    #[serde(default)]
    pub shading: Shading,
    /// Couleur de base RGBA linéaire.
    /// S'écrit aussi `color`, comme pour un `Sprite`.
    #[serde(default = "Material3d::default_base_color", alias = "color")]
    pub base_color: [f32; 4],
    /// 0 = diélectrique, 1 = métal.
    #[serde(default)]
    pub metallic: f32,
    /// 0 = miroir, 1 = mat.
    #[serde(default = "Material3d::default_roughness")]
    pub roughness: f32,
    /// Émission RGB linéaire (peut dépasser 1 : lumière).
    #[serde(default)]
    pub emissive: [f32; 3],
    /// Couleur diffusée sous la surface (`subsurface`) ou du reflet (`cloth`, `hair`).
    #[serde(default = "Material3d::default_subsurface_color")]
    pub subsurface_color: [f32; 3],
    /// Force de la diffusion (`subsurface`), du velouté (`cloth`), du reflet (`hair`), 0 à 1.
    #[serde(default = "Material3d::default_subsurface")]
    pub subsurface: f32,
    /// Opacité (`glass`), 0 = invisible, 1 = opaque.
    #[serde(default = "Material3d::default_opacity")]
    pub opacity: f32,
    /// Indice de réfraction (`glass`), 1 à 3.
    #[serde(default = "Material3d::default_ior")]
    pub ior: f32,
    /// Motif procédural.
    #[serde(default)]
    pub pattern: Pattern,
    /// Couleur du motif (RGB linéaire).
    #[serde(default = "Material3d::default_pattern_color")]
    pub pattern_color: [f32; 3],
    /// Taille du motif : répétitions par mètre.
    #[serde(default = "Material3d::default_pattern_scale")]
    pub pattern_scale: f32,
    /// Part du motif (0 à 1).
    #[serde(default = "Material3d::default_pattern_amount")]
    pub pattern_amount: f32,
    /// Style du matériau.
    #[serde(default)]
    pub style: MaterialStyle,
    /// Phase 76 : couleur de l'encre / des hachures (RGB linéaire).
    #[serde(default = "Material3d::default_style_color")]
    pub style_color: [f32; 3],
    /// Phase 76 : finesse du style (densité des traits, grain), 0,1 à 10.
    #[serde(default = "Material3d::default_style_scale")]
    pub style_scale: f32,
    /// Phase 76 : part du style mélangée au rendu PBR (0 = PBR, 1 = style pur).
    #[serde(default = "Material3d::default_style_amount")]
    pub style_amount: f32,
    /// Phase 76 : garde la couleur, le métal et la rugosité du modèle (`.glb`) ; le
    /// matériau n'ajoute alors que son style, ses couches et son contour (`base_color`
    /// multiplie la couleur du modèle).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_model_color: bool,
    /// Épaisseur du contour en mètres (0 = aucun).
    #[serde(default)]
    pub outline: f32,
    /// Couleur du contour (RGB linéaire).
    #[serde(default)]
    pub outline_color: [f32; 3],
    /// Shader WGSL personnalisé (`.wgsl` relatif aux assets) : sa fonction
    /// `surface(s: Surface) -> Surface` modifie la surface avant l'éclairage. Rechargé à chaud.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader: Option<String>,
    /// Phase 74 (Alliage) : couches empilées par-dessus ce matériau (vernis, rouille,
    /// poussière…), de bas en haut, au plus [`crate::MAX_MATERIAL_LAYERS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<crate::MaterialLayer>,
    /// Phase 172 (Patine) : matière à textures (`"matieres/mur.sepatine"`). Elle donne la
    /// couleur, le relief, la rugosité et le métal ; `base_color` la teinte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patine: Option<crate::Patine>,
}

impl Default for Material3d {
    fn default() -> Self {
        Self {
            shading: Shading::Standard,
            base_color: Self::default_base_color(),
            metallic: 0.0,
            roughness: Self::default_roughness(),
            emissive: [0.0; 3],
            subsurface_color: Self::default_subsurface_color(),
            subsurface: Self::default_subsurface(),
            opacity: Self::default_opacity(),
            ior: Self::default_ior(),
            pattern: Pattern::None,
            pattern_color: Self::default_pattern_color(),
            pattern_scale: Self::default_pattern_scale(),
            pattern_amount: Self::default_pattern_amount(),
            style: MaterialStyle::Pbr,
            style_color: Self::default_style_color(),
            style_scale: Self::default_style_scale(),
            style_amount: Self::default_style_amount(),
            keep_model_color: false,
            outline: 0.0,
            outline_color: [0.0; 3],
            shader: None,
            layers: Vec::new(),
            patine: None,
        }
    }
}

impl Material3d {
    /// Matériau qui ne fait que porter une matière Patine : rien à ajouter au modèle habillé.
    #[must_use]
    pub fn only_patine(&self) -> bool {
        self.patine.is_some()
            && Self {
                patine: None,
                ..self.clone()
            } == Self::default()
    }

    fn default_base_color() -> [f32; 4] {
        [0.8, 0.8, 0.8, 1.0]
    }
    fn default_roughness() -> f32 {
        0.5
    }
    fn default_subsurface_color() -> [f32; 3] {
        [1.0, 0.35, 0.25]
    }
    fn default_subsurface() -> f32 {
        0.5
    }
    fn default_opacity() -> f32 {
        1.0
    }
    fn default_ior() -> f32 {
        1.5
    }
    fn default_pattern_color() -> [f32; 3] {
        [0.35, 0.12, 0.04]
    }
    fn default_pattern_scale() -> f32 {
        2.0
    }
    fn default_pattern_amount() -> f32 {
        0.5
    }
    fn default_style_color() -> [f32; 3] {
        [0.03, 0.03, 0.05]
    }
    fn default_style_scale() -> f32 {
        1.0
    }
    fn default_style_amount() -> f32 {
        1.0
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Message qui dit quel champ est hors bornes.
    pub fn validate(&self) -> Result<(), String> {
        check_finite("base_color", &self.base_color)?;
        check_finite("emissive", &self.emissive)?;
        check_unit("metallic", self.metallic)?;
        check_unit("roughness", self.roughness)?;
        check_unit("subsurface", self.subsurface)?;
        check_unit("opacity", self.opacity)?;
        check_unit("pattern_amount", self.pattern_amount)?;
        check_unit("style_amount", self.style_amount)?;
        check_finite("style_color", &self.style_color)?;
        if !(0.1..=10.0).contains(&self.style_scale) {
            return Err(format!(
                "« style_scale » doit être entre 0,1 et 10 (reçu {})",
                self.style_scale
            ));
        }
        if !(1.0..=3.0).contains(&self.ior) {
            return Err(format!(
                "« ior » doit être entre 1 et 3 (reçu {})",
                self.ior
            ));
        }
        if !(self.pattern_scale > 0.0 && self.pattern_scale <= 1000.0) {
            return Err(format!(
                "« pattern_scale » doit être entre 0 (exclu) et 1000 (reçu {})",
                self.pattern_scale
            ));
        }
        if !(0.0..=1.0).contains(&self.outline) {
            return Err(format!(
                "« outline » (mètres) doit être entre 0 et 1 (reçu {})",
                self.outline
            ));
        }
        if let Some(shader) = &self.shader
            && !shader.ends_with(".wgsl")
        {
            return Err(format!(
                "« shader » doit être un fichier .wgsl relatif aux assets (reçu « {shader} »)"
            ));
        }
        if let Some(patine) = &self.patine {
            patine.validate()?;
        }
        crate::layers::validate_layers(&self.layers).map_err(|e| format!("« layers » : {e}"))?;
        Ok(())
    }
}

/// Décal : projette une marque vers le bas (−Y local) dans la boîte de taille `size`
/// centrée sur le `Transform3d` (rotation et échelle comprises).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decal3d {
    /// Taille de la boîte de projection (X, Y = profondeur, Z) en mètres.
    #[serde(default = "Decal3d::default_size")]
    pub size: [f32; 3],
    /// Couleur RGBA linéaire (A = opacité).
    #[serde(default = "Decal3d::default_color")]
    pub color: [f32; 4],
    /// Forme.
    #[serde(default)]
    pub shape: DecalShape,
    /// Graine des formes irrégulières.
    #[serde(default)]
    pub seed: u32,
}

impl Decal3d {
    fn default_size() -> [f32; 3] {
        [1.0, 1.0, 1.0]
    }
    fn default_color() -> [f32; 4] {
        [0.1, 0.08, 0.06, 0.85]
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Taille nulle ou négative, opacité hors bornes.
    pub fn validate(&self) -> Result<(), String> {
        if self.size.iter().any(|s| !(*s > 0.0 && *s < 10_000.0)) {
            return Err(format!(
                "« size » : trois tailles > 0 attendues (reçu {:?})",
                self.size
            ));
        }
        check_finite("color", &self.color)?;
        check_unit("color[3] (opacité)", self.color[3])
    }
}

/// Émetteur de particules simulées sur le GPU, placé par le `Transform3d` de l'entité.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleEmitter {
    /// Émet des particules (les vivantes finissent leur vie si `false`).
    #[serde(default = "ParticleEmitter::default_enabled")]
    pub enabled: bool,
    /// Nombre maximal de particules vivantes.
    #[serde(default = "ParticleEmitter::default_max")]
    pub max_particles: u32,
    /// Particules émises par seconde.
    #[serde(default = "ParticleEmitter::default_rate")]
    pub rate: f32,
    /// Durée de vie (min, max) en secondes.
    #[serde(default = "ParticleEmitter::default_lifetime")]
    pub lifetime: [f32; 2],
    /// Vitesse initiale (min, max) en m/s.
    #[serde(default = "ParticleEmitter::default_speed")]
    pub speed: [f32; 2],
    /// Direction d'émission (repère de l'entité).
    #[serde(default = "ParticleEmitter::default_direction")]
    pub direction: [f32; 3],
    /// Ouverture du cône d'émission en degrés (0 = droit, 180 = toutes directions).
    #[serde(default = "ParticleEmitter::default_spread")]
    pub spread: f32,
    /// Accélération constante (m/s², repère du monde) : gravité ou poussée du feu.
    #[serde(default)]
    pub gravity: [f32; 3],
    /// Freinage par l'air (par seconde).
    #[serde(default)]
    pub drag: f32,
    /// Tourbillons (m/s²).
    #[serde(default)]
    pub turbulence: f32,
    /// Zone d'émission.
    #[serde(default)]
    pub shape: EmitterShape,
    /// Rayon de la zone d'émission en mètres.
    #[serde(default = "ParticleEmitter::default_radius")]
    pub radius: f32,
    /// Taille (début, fin de vie) en mètres.
    #[serde(default = "ParticleEmitter::default_size")]
    pub size: [f32; 2],
    /// Couleur RGBA linéaire au début de la vie.
    #[serde(default = "ParticleEmitter::default_color_start")]
    pub color_start: [f32; 4],
    /// Couleur RGBA linéaire en fin de vie.
    #[serde(default = "ParticleEmitter::default_color_end")]
    pub color_end: [f32; 4],
    /// Intensité lumineuse (multiplie la couleur, peut dépasser 1).
    #[serde(default = "ParticleEmitter::default_intensity")]
    pub intensity: f32,
    /// Mélange avec l'image.
    #[serde(default)]
    pub blend: ParticleBlend,
    /// Graine du hasard.
    #[serde(default)]
    pub seed: u32,
    /// Particules lancées d'un coup quand l'effet commence (gerbe d'étincelles, éclats).
    #[serde(default)]
    pub burst: u32,
    /// La gerbe recommence toutes les `repeat` secondes ; 0 : une seule fois.
    #[serde(default)]
    pub repeat: f32,
    /// Les particules touchent le sol et les objets solides.
    #[serde(default)]
    pub collide: bool,
    /// Part de la vitesse gardée à chaque rebond (0 à 1).
    #[serde(default = "ParticleEmitter::default_bounce")]
    pub bounce: f32,
    /// Frottement contre le décor (0 = glace).
    #[serde(default = "ParticleEmitter::default_friction")]
    pub friction: f32,
    /// Éclairées et ombrées par la scène (fumée, poussière, neige) ; sinon elles ont leur
    /// propre lumière (étincelles, magie).
    #[serde(default)]
    pub lit: bool,
    /// Traînée (s) : la particule s'étire sur le chemin parcouru pendant cette durée.
    #[serde(default)]
    pub streak: f32,
    /// Distance au décor (m) sur laquelle la particule s'efface au lieu d'être coupée net.
    #[serde(default)]
    pub soft: f32,
}

impl Default for ParticleEmitter {
    fn default() -> Self {
        Self {
            enabled: true,
            max_particles: Self::default_max(),
            rate: Self::default_rate(),
            lifetime: Self::default_lifetime(),
            speed: Self::default_speed(),
            direction: Self::default_direction(),
            spread: Self::default_spread(),
            gravity: [0.0; 3],
            drag: 0.0,
            turbulence: 0.0,
            shape: EmitterShape::Point,
            radius: Self::default_radius(),
            size: Self::default_size(),
            color_start: Self::default_color_start(),
            color_end: Self::default_color_end(),
            intensity: Self::default_intensity(),
            blend: ParticleBlend::Additive,
            seed: 0,
            burst: 0,
            repeat: 0.0,
            collide: false,
            bounce: Self::default_bounce(),
            friction: Self::default_friction(),
            lit: false,
            streak: 0.0,
            soft: 0.0,
        }
    }
}

impl ParticleEmitter {
    /// Plafond de `max_particles` par émetteur.
    pub const MAX_PARTICLES: u32 = 262_144;

    fn default_enabled() -> bool {
        true
    }
    fn default_max() -> u32 {
        2000
    }
    fn default_rate() -> f32 {
        200.0
    }
    fn default_lifetime() -> [f32; 2] {
        [0.8, 1.6]
    }
    fn default_speed() -> [f32; 2] {
        [0.5, 1.5]
    }
    fn default_direction() -> [f32; 3] {
        [0.0, 1.0, 0.0]
    }
    fn default_spread() -> f32 {
        25.0
    }
    fn default_radius() -> f32 {
        0.2
    }
    fn default_size() -> [f32; 2] {
        [0.25, 0.05]
    }
    fn default_color_start() -> [f32; 4] {
        [1.0, 0.8, 0.4, 1.0]
    }
    fn default_color_end() -> [f32; 4] {
        [0.8, 0.1, 0.0, 0.0]
    }
    fn default_intensity() -> f32 {
        1.0
    }
    fn default_bounce() -> f32 {
        0.4
    }
    fn default_friction() -> f32 {
        0.3
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Message qui dit quel champ est hors bornes.
    pub fn validate(&self) -> Result<(), String> {
        if self.max_particles == 0 || self.max_particles > Self::MAX_PARTICLES {
            return Err(format!(
                "« max_particles » doit être entre 1 et {} (reçu {})",
                Self::MAX_PARTICLES,
                self.max_particles
            ));
        }
        if !(self.rate >= 0.0 && self.rate <= 1_000_000.0) {
            return Err(format!(
                "« rate » doit être entre 0 et 1 000 000 par seconde (reçu {})",
                self.rate
            ));
        }
        let [l0, l1] = self.lifetime;
        if !(l0 > 0.0 && l1 >= l0 && l1 <= 600.0) {
            return Err(format!(
                "« lifetime » : [min, max] avec 0 < min ≤ max ≤ 600 s (reçu {:?})",
                self.lifetime
            ));
        }
        let [s0, s1] = self.speed;
        if !(s0 >= 0.0 && s1 >= s0) {
            return Err(format!(
                "« speed » : [min, max] avec 0 ≤ min ≤ max (reçu {:?})",
                self.speed
            ));
        }
        if !(0.0..=180.0).contains(&self.spread) {
            return Err(format!(
                "« spread » doit être entre 0 et 180 degrés (reçu {})",
                self.spread
            ));
        }
        check_finite("direction", &self.direction)?;
        check_finite("gravity", &self.gravity)?;
        check_finite("size", &self.size)?;
        check_finite("color_start", &self.color_start)?;
        check_finite("color_end", &self.color_end)?;
        if self.size.iter().any(|s| *s < 0.0) || self.radius < 0.0 || self.drag < 0.0 {
            return Err("« size », « radius » et « drag » doivent être positifs".into());
        }
        if !(self.intensity >= 0.0 && self.intensity <= 1000.0) {
            return Err(format!(
                "« intensity » doit être entre 0 et 1000 (reçu {})",
                self.intensity
            ));
        }
        check_unit("bounce", self.bounce)?;
        for (name, v, max) in [
            ("repeat", self.repeat, 1e6),
            ("friction", self.friction, 10.0),
            ("streak", self.streak, 1.0),
            ("soft", self.soft, 10.0),
        ] {
            if !(0.0..=max).contains(&v) {
                return Err(format!("« {name} » doit être entre 0 et {max} (reçu {v})"));
            }
        }
        if self.burst > self.max_particles {
            return Err(format!(
                "« burst » ({}) dépasse « max_particles » ({})",
                self.burst, self.max_particles
            ));
        }
        Ok(())
    }
}

/// Style de toute l'image (une seule entité en porte un).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderStyle {
    /// Style.
    #[serde(default)]
    pub style: Style,
    /// Épaisseur des contours en pixels (0 = aucun ; détectés sur la profondeur).
    #[serde(default)]
    pub outline: f32,
    /// Couleur des contours (RGB linéaire).
    #[serde(default)]
    pub outline_color: [f32; 3],
    /// Taille d'un « gros pixel » (style `ps1`).
    #[serde(default = "RenderStyle::default_pixel_size")]
    pub pixel_size: u32,
    /// Niveaux par couleur (`ps1`, `toon`).
    #[serde(default = "RenderStyle::default_color_levels")]
    pub color_levels: u32,
    /// Rayon du pinceau en pixels (`painted`).
    #[serde(default = "RenderStyle::default_brush")]
    pub brush: u32,
}

impl Default for RenderStyle {
    fn default() -> Self {
        Self {
            style: Style::Realistic,
            outline: 0.0,
            outline_color: [0.0; 3],
            pixel_size: Self::default_pixel_size(),
            color_levels: Self::default_color_levels(),
            brush: Self::default_brush(),
        }
    }
}

impl RenderStyle {
    fn default_pixel_size() -> u32 {
        3
    }
    fn default_color_levels() -> u32 {
        24
    }
    fn default_brush() -> u32 {
        4
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Message qui dit quel champ est hors bornes.
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0..=8.0).contains(&self.outline) {
            return Err(format!(
                "« outline » doit être entre 0 et 8 pixels (reçu {})",
                self.outline
            ));
        }
        if !(1..=16).contains(&self.pixel_size) {
            return Err(format!(
                "« pixel_size » doit être entre 1 et 16 (reçu {})",
                self.pixel_size
            ));
        }
        if !(2..=256).contains(&self.color_levels) {
            return Err(format!(
                "« color_levels » doit être entre 2 et 256 (reçu {})",
                self.color_levels
            ));
        }
        if !(1..=12).contains(&self.brush) {
            return Err(format!(
                "« brush » doit être entre 1 et 12 pixels (reçu {})",
                self.brush
            ));
        }
        Ok(())
    }
}

named_enum!(
    /// Phase 24 : agrandissement de l'image rendue à résolution réduite.
    Upscaler, "upscaler", {
        /// Rendu à pleine résolution.
        #[default]
        Off = "off",
        /// Agrandissement bilinéaire (comparaison).
        Bilinear = "bilinear",
        /// AMD FidelityFX Super Resolution 1 (EASU + RCAS).
        Fsr = "fsr",
        /// Phase 96 : upscaling temporel maison (TAAU), plus fidèle que FSR 1 ; active la TAA.
        Temporal = "temporal",
    }
);

named_enum!(
    /// Phase 24 : ray tracing matériel (GPU compatibles seulement ; coupé proprement ailleurs).
    RayTracing, "mode de ray tracing", {
        /// Phase 104 : le préréglage décide (haut et ultra : ray tracing complet si le GPU
        /// le permet ; bas et moyen : rendu classique).
        #[default]
        Auto = "auto",
        /// Rendu classique : carte d'ombre, SSAO, SSR.
        Off = "off",
        /// Ombres du soleil ray tracées seulement.
        Shadows = "shadows",
        /// Phase 104 : ombres douces, reflets et occlusion ambiante ray tracés, débruités.
        Full = "full",
        /// Phase 104 : image entière en path tracing (référence, très lourd).
        PathTracing = "path_tracing",
    }
);

named_enum!(
    /// Phase 97 : mode de présentation des images à l'écran.
    PresentMode, "mode de présentation", {
        /// Synchro verticale (pas de déchirure).
        #[default]
        Vsync = "vsync",
        /// Synchro rapide (mailbox) : pas de déchirure, moins de latence ; repli vsync.
        Fast = "fast",
        /// Immédiat : latence minimale, déchirure possible ; repli fast puis vsync.
        Immediate = "immediate",
    }
);

named_enum!(
    /// Phase 124 : sortie HDR de la fenêtre.
    HdrMode, "sortie HDR", {
        /// Image ordinaire (sRGB), sur tous les écrans.
        #[default]
        Off = "off",
        /// HDR si le système dit que l'écran est en mode HDR.
        Auto = "auto",
        /// HDR même si le système ne dit rien de l'écran.
        On = "on",
    }
);

/// Phase 24 : qualité et performance du rendu (une seule entité en porte un).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdvancedRendering {
    /// Agrandissement (`off`, `bilinear`, `fsr`, `temporal`).
    #[serde(default)]
    pub upscaler: Upscaler,
    /// Échelle de rendu par axe (0.25 à 1) ; 0.67 ≈ « qualité », 0.5 ≈ « performance ».
    #[serde(default = "AdvancedRendering::default_scale")]
    pub render_scale: f32,
    /// Netteté de FSR (0 à 1).
    #[serde(default = "AdvancedRendering::default_sharpness")]
    pub sharpness: f32,
    /// Résolution dynamique : FPS visés (0 = échelle fixe). Ajuste `render_scale` entre
    /// `min_scale` et 1 à chaque image.
    #[serde(default)]
    pub target_fps: f32,
    /// Échelle minimale de la résolution dynamique.
    #[serde(default = "AdvancedRendering::default_min_scale")]
    pub min_scale: f32,
    /// Ray tracing matériel demandé.
    #[serde(default)]
    pub raytracing: RayTracing,
    /// Phase 97 : limite d'images par seconde (0 = aucune ; utile avec `present` = fast ou
    /// immediate, ou pour économiser la batterie).
    #[serde(default)]
    pub fps_limit: f32,
    /// Phase 97 : mode de présentation (`vsync`, `fast`, `immediate`). Absent = celui des
    /// réglages du joueur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub present: Option<PresentMode>,
    /// Phase 97 : images en attente d'affichage au plus (1 = latence minimale, 2 = défaut,
    /// 3 = débit maximal).
    #[serde(default = "AdvancedRendering::default_latency")]
    pub frame_latency: u32,
    /// Phase 122 : le rendu continue sur son propre fil pendant un tick long (`true`).
    #[serde(default = "default_true")]
    pub render_thread: bool,
    /// Ajoute une image calculée entre deux vraies (`false` par défaut) : mouvement plus fluide,
    /// mais le jeu répond un peu moins vite. Ne compte pas dans les images par seconde.
    #[serde(default)]
    pub created_frames: bool,
    /// Phase 124 : sortie HDR (`off`, `auto`, `on`).
    #[serde(default)]
    pub hdr: HdrMode,
    /// Phase 124 : luminance du blanc de l'interface en HDR, en cd/m² (0 = réglage du
    /// système, sinon 80 à 1000).
    #[serde(default)]
    pub hdr_paper_white: f32,
    /// Phase 124 : luminance la plus forte en HDR, en cd/m² (0 = celle de l'écran, sinon 100
    /// à 10000).
    #[serde(default)]
    pub hdr_peak: f32,
}

impl Default for AdvancedRendering {
    fn default() -> Self {
        Self {
            upscaler: Upscaler::Off,
            render_scale: Self::default_scale(),
            sharpness: Self::default_sharpness(),
            target_fps: 0.0,
            min_scale: Self::default_min_scale(),
            raytracing: RayTracing::Auto,
            fps_limit: 0.0,
            present: None,
            frame_latency: Self::default_latency(),
            render_thread: true,
            created_frames: false,
            hdr: HdrMode::Off,
            hdr_paper_white: 0.0,
            hdr_peak: 0.0,
        }
    }
}

fn default_true() -> bool {
    true
}

impl AdvancedRendering {
    fn default_scale() -> f32 {
        0.67
    }
    fn default_sharpness() -> f32 {
        0.8
    }
    fn default_min_scale() -> f32 {
        0.5
    }
    fn default_latency() -> u32 {
        2
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Message qui dit quel champ est hors bornes.
    pub fn validate(&self) -> Result<(), String> {
        if !(0.25..=1.0).contains(&self.render_scale) {
            return Err(format!(
                "« render_scale » doit être entre 0.25 et 1 (reçu {})",
                self.render_scale
            ));
        }
        if !(0.25..=1.0).contains(&self.min_scale) {
            return Err(format!(
                "« min_scale » doit être entre 0.25 et 1 (reçu {})",
                self.min_scale
            ));
        }
        if !(0.0..=1.0).contains(&self.sharpness) {
            return Err(format!(
                "« sharpness » doit être entre 0 et 1 (reçu {})",
                self.sharpness
            ));
        }
        if !(0.0..=1000.0).contains(&self.target_fps) {
            return Err(format!(
                "« target_fps » doit être entre 0 (échelle fixe) et 1000 (reçu {})",
                self.target_fps
            ));
        }
        if !(self.fps_limit == 0.0 || (10.0..=1000.0).contains(&self.fps_limit)) {
            return Err(format!(
                "« fps_limit » doit être 0 (aucune limite) ou entre 10 et 1000 (reçu {})",
                self.fps_limit
            ));
        }
        if !(1..=3).contains(&self.frame_latency) {
            return Err(format!(
                "« frame_latency » doit être 1, 2 ou 3 (reçu {})",
                self.frame_latency
            ));
        }
        if !(self.hdr_paper_white == 0.0 || (80.0..=1000.0).contains(&self.hdr_paper_white)) {
            return Err(format!(
                "« hdr_paper_white » doit être 0 (réglage du système) ou entre 80 et 1000 cd/m² (reçu {})",
                self.hdr_paper_white
            ));
        }
        if !(self.hdr_peak == 0.0 || (100.0..=10_000.0).contains(&self.hdr_peak)) {
            return Err(format!(
                "« hdr_peak » doit être 0 (celle de l'écran) ou entre 100 et 10000 cd/m² (reçu {})",
                self.hdr_peak
            ));
        }
        Ok(())
    }
}

/// Phase 24 : ce que le GPU du rendu sait faire (ressource posée par le client au premier
/// rendu ; lue par l'outil MCP `get_render_capabilities`).
#[derive(crate::resource::Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct GpuCapabilities {
    /// Nom et backend de l'adaptateur.
    pub adapter: String,
    /// Ombres ray tracées possibles.
    pub ray_query: bool,
    /// Captures en path tracing possibles.
    pub path_tracing: bool,
    /// Explication lisible (actif, ou pourquoi pas).
    pub reason: String,
}

/// Phase 24 : la prochaine capture doit être path tracée (ressource consommée par la capture).
#[derive(crate::resource::Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathTraceRequest {
    /// Échantillons par pixel.
    pub samples: u32,
    /// Rebonds de lumière.
    pub bounces: u32,
    /// Phase 149 : rendre aussi l'image en temps réel et mesurer l'écart. La capture renvoie
    /// alors l'image temps réel et pose [`ReferenceComparison`].
    pub compare: bool,
}

/// Phase 149 : écart entre le rendu temps réel et l'image de référence, posé par la capture et
/// lu par l'outil MCP `compare_with_reference`.
#[derive(crate::resource::Resource, Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReferenceComparison {
    /// Image de référence (PNG).
    #[serde(skip)]
    pub reference_png: Vec<u8>,
    /// Carte des écarts (PNG) : noir = juste, jaune clair = faux.
    #[serde(skip)]
    pub heatmap_png: Vec<u8>,
    /// Écart perceptuel moyen, de 0 (identique) à 1.
    pub difference: f32,
    /// Écart perceptuel sous lequel se trouvent 95 % des pixels.
    pub difference_p95: f32,
    /// Part des pixels dont l'écart se voit sans chercher.
    pub visible_share: f32,
    /// Luminance moyenne du temps réel divisée par celle de la référence.
    pub luminance_ratio: f32,
    /// Exposition commune aux deux images, en EV.
    pub exposure_ev: f32,
    /// Zones les plus fautives.
    pub regions: Vec<ReferenceRegion>,
    /// Échantillons par pixel de la référence.
    pub samples: u32,
    /// Objets vus par la référence.
    pub instances: u32,
    /// Objets lumineux traités comme des sources.
    pub emitters: u32,
    /// Lampes ponctuelles.
    pub lights: u32,
    /// Objets absents de la référence (animés par un squelette).
    pub skipped: u32,
    /// Objets rendus avec un matériau simplifié dans la référence.
    pub simplified: u32,
}

/// Zone de l'image où le temps réel s'écarte de la référence.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReferenceRegion {
    /// Rectangle en pixels : x, y, largeur, hauteur.
    pub rect: [u32; 4],
    /// Écart perceptuel moyen, de 0 à 1.
    pub difference: f32,
    /// « trop clair », « trop sombre » ou « autre couleur ou forme ».
    pub direction: String,
    /// Luminance affichée de la référence (0 à 1).
    pub reference_luminance: f32,
    /// Luminance affichée du temps réel (0 à 1).
    pub realtime_luminance: f32,
}

/// Phase 120 : perte du GPU demandée pour un essai (outil MCP `test_gpu_loss`), consommée par
/// la fenêtre du jeu, ou par la capture sans fenêtre.
#[derive(crate::resource::Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GpuLossRequest;

/// Phase 124 : état de la sortie HDR de la fenêtre (JSON de `se_render::HdrStatus`), pour
/// l'outil MCP `get_hdr_output` ; absent hors fenêtre.
#[derive(crate::resource::Resource, Debug, Clone, Default, PartialEq)]
pub struct HdrOutput(pub serde_json::Value);

/// Phase 120 : reprises du rendu après une perte du GPU.
#[derive(crate::resource::Resource, Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct GpuRecoveries {
    /// Nombre de reprises réussies depuis le lancement.
    pub count: u32,
    /// Durée de la dernière (secondes), de la perte à la première image affichée.
    pub last_seconds: f32,
    /// Raison de la dernière perte.
    pub last_reason: String,
    /// Étapes de la dernière reprise, dans l'ordre : laquelle a pris du temps.
    pub last_steps: Vec<GpuRecoveryStep>,
}

/// Étape d'une reprise du rendu ([`GpuRecoveries::last_steps`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct GpuRecoveryStep {
    /// Nom lisible.
    pub name: &'static str,
    /// Durée, en secondes.
    pub seconds: f32,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn defaults_are_valid_and_round_trip() {
        let m = Material3d::default();
        m.validate().unwrap();
        let json = serde_json::to_value(&m).unwrap();
        assert_eq!(serde_json::from_value::<Material3d>(json).unwrap(), m);
        ParticleEmitter::default().validate().unwrap();
        RenderStyle::default().validate().unwrap();
        let d: Decal3d = serde_json::from_str("{}").unwrap();
        d.validate().unwrap();
    }

    #[test]
    fn names_parse_with_readable_errors() {
        for s in Shading::ALL {
            assert_eq!(Shading::parse(s.name()), Ok(*s));
        }
        let err = Pattern::parse("rouille").unwrap_err();
        assert!(err.contains("rust") && err.contains("marble"), "{err}");
        let m: Material3d =
            serde_json::from_str(r#"{"shading": "glass", "opacity": 0.3}"#).unwrap();
        assert_eq!(m.shading, Shading::Glass);
    }

    #[test]
    fn validation_names_the_field() {
        let m = Material3d {
            roughness: 2.0,
            ..Material3d::default()
        };
        assert!(m.validate().unwrap_err().contains("roughness"));
        let p = ParticleEmitter {
            lifetime: [2.0, 1.0],
            ..ParticleEmitter::default()
        };
        assert!(p.validate().unwrap_err().contains("lifetime"));
    }
}
