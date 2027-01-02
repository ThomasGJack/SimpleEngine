//! Réglages du pipeline HDR et du post-traitement (phase 19) : valeurs concrètes,
//! préréglages bas → ultra, détection automatique du PC.
//!
//! Tout est sérialisable : l'IA lit les réglages effectifs en JSON (outil MCP
//! `get_render_settings`) et les surcharge champ par champ.

use serde::{Deserialize, Serialize};

use crate::three::PathTraceSettings;

/// Niveau de qualité global.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// PC modeste / iGPU : effets bon marché seulement.
    Low,
    /// GPU moyen.
    #[default]
    Medium,
    /// Bon GPU.
    High,
    /// Tout au maximum.
    Ultra,
}

impl Quality {
    /// Tous les niveaux, du plus léger au plus lourd.
    pub const ALL: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::Ultra];

    /// Nom en minuscules (« low », « medium »…).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Ultra => "ultra",
        }
    }

    /// Lit « low » / « medium » / « high » / « ultra » (aussi « bas », « moyen », « haut »).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_lowercase().as_str() {
            "low" | "bas" => Some(Self::Low),
            "medium" | "moyen" => Some(Self::Medium),
            "high" | "haut" | "élevé" => Some(Self::High),
            "ultra" => Some(Self::Ultra),
            _ => None,
        }
    }

    /// Niveau conseillé pour un adaptateur : iGPU et rendu logiciel → bas, GPU dédié → haut.
    #[must_use]
    pub fn detect(info: &wgpu::AdapterInfo) -> Self {
        match info.device_type {
            wgpu::DeviceType::Cpu | wgpu::DeviceType::IntegratedGpu => Self::Low,
            wgpu::DeviceType::DiscreteGpu => Self::High,
            wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => Self::Medium,
        }
    }
}

/// Anticrénelage en post-traitement (cumulable avec le MSAA).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AntiAliasing {
    /// Aucun.
    None,
    /// FXAA : très bon marché, un peu flou.
    #[default]
    Fxaa,
    /// SMAA (version simplifiée sans tables précalculées) : contours nets.
    Smaa,
    /// TAA : accumulation temporelle avec gigue de la projection.
    Taa,
}

/// Courbe de tone mapping (HDR → écran).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tonemap {
    /// Aucune (valeurs coupées à 1).
    None,
    /// Reinhard étendu.
    Reinhard,
    /// ACES (approximation Narkowicz), contrasté.
    #[default]
    Aces,
    /// AgX (approximation), couleurs plus naturelles dans les hautes lumières.
    Agx,
}

impl Tonemap {
    /// Lumière d'entrée que la courbe rend à 18 % (sRGB 118) : le gris moyen d'une photo bien
    /// exposée (sensibilité de sortie standard, ISO 12232).
    #[must_use]
    pub fn middle_gray(self) -> f32 {
        match self {
            Self::None => 0.18,
            Self::Reinhard => 0.215_957,
            Self::Aces => 0.130_171,
            Self::Agx => 0.147_739,
        }
    }
}

/// Exposition (manuelle ou automatique, façon œil humain).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Exposure {
    /// `true` : s'adapte à la luminosité moyenne de l'image.
    pub auto: bool,
    /// Correction en EV (+1 = deux fois plus clair).
    pub compensation: f32,
    /// EV minimale de l'exposition auto (scènes sombres) ; -1 (×2 au plus) garde les nuits sombres.
    pub min_ev: f32,
    /// EV maximale de l'exposition auto (scènes très claires).
    pub max_ev: f32,
    /// Vitesse d'adaptation (1/s).
    pub speed: f32,
}

impl Default for Exposure {
    fn default() -> Self {
        Self {
            auto: true,
            compensation: 0.0,
            min_ev: -1.0,
            max_ev: 3.0,
            speed: 2.0,
        }
    }
}

/// Halo autour des zones très lumineuses.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Bloom {
    /// Actif.
    pub enabled: bool,
    /// Force du halo.
    pub intensity: f32,
    /// Luminance à partir de laquelle un pixel « bave ».
    pub threshold: f32,
    /// Étendue du halo (1 = normal).
    pub radius: f32,
    /// Nombre de niveaux de flou (2 à 7) : plus = plus large et plus cher.
    pub levels: u32,
}

impl Default for Bloom {
    fn default() -> Self {
        Self {
            enabled: true,
            intensity: 0.08,
            threshold: 1.0,
            radius: 1.0,
            levels: 5,
        }
    }
}

/// Étalonnage des couleurs, avec LUT optionnelle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ColorGrading {
    /// Actif.
    pub enabled: bool,
    /// Contraste (1 = neutre).
    pub contrast: f32,
    /// Saturation (1 = neutre, 0 = noir et blanc).
    pub saturation: f32,
    /// Température (−1 froid … +1 chaud).
    pub temperature: f32,
    /// Teinte (−1 vert … +1 magenta).
    pub tint: f32,
    /// Phase 124 : couleur ajoutée aux ombres, rouge, vert, bleu (−1..1, 0 = neutre).
    pub shadows: [f32; 3],
    /// Phase 124 : couleur ajoutée aux tons moyens (−1..1).
    pub midtones: [f32; 3],
    /// Phase 124 : couleur ajoutée aux hautes lumières (−1..1).
    pub highlights: [f32; 3],
    /// Phase 124 : saturation des couleurs ternes seulement (−1..1).
    pub vibrance: f32,
    /// Phase 124 : rotation des teintes, en degrés (−180..180).
    pub hue: f32,
    /// LUT PNG (bande de N tuiles N×N, ex. 256×16), chemin relatif aux assets.
    pub lut: Option<String>,
    /// Mélange de la LUT (0 = sans, 1 = complète).
    pub lut_strength: f32,
}

impl Default for ColorGrading {
    fn default() -> Self {
        Self {
            enabled: true,
            contrast: 1.0,
            saturation: 1.0,
            temperature: 0.0,
            tint: 0.0,
            shadows: [0.0; 3],
            midtones: [0.0; 3],
            highlights: [0.0; 3],
            vibrance: 0.0,
            hue: 0.0,
            lut: None,
            lut_strength: 1.0,
        }
    }
}

/// Assombrissement des bords.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Vignette {
    /// Actif.
    pub enabled: bool,
    /// Force (0..1).
    pub intensity: f32,
    /// Douceur du dégradé (0..1).
    pub smoothness: f32,
}

impl Default for Vignette {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 0.3,
            smoothness: 0.5,
        }
    }
}

/// Effet simple activable avec une intensité (grain, aberration chromatique).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SimpleEffect {
    /// Actif.
    pub enabled: bool,
    /// Force (0..1).
    pub intensity: f32,
}

impl Default for SimpleEffect {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 0.3,
        }
    }
}

/// Profondeur de champ (flou hors de la zone de netteté).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DepthOfField {
    /// Actif.
    pub enabled: bool,
    /// Distance nette, en mètres depuis la caméra.
    pub focus_distance: f32,
    /// Profondeur de la zone nette, en mètres.
    pub focus_range: f32,
    /// Flou maximal, en pixels.
    pub max_blur: f32,
}

impl Default for DepthOfField {
    fn default() -> Self {
        Self {
            enabled: false,
            focus_distance: 10.0,
            focus_range: 5.0,
            max_blur: 8.0,
        }
    }
}

/// Flou de mouvement (dû au déplacement de la caméra).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MotionBlur {
    /// Actif.
    pub enabled: bool,
    /// Durée d'obturation relative (0..1).
    pub intensity: f32,
    /// Échantillons le long du mouvement (4 à 32).
    pub samples: u32,
}

impl Default for MotionBlur {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 0.5,
            samples: 8,
        }
    }
}

/// Occlusion ambiante en espace écran.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Ssao {
    /// Actif.
    pub enabled: bool,
    /// Rayon de recherche, en mètres.
    pub radius: f32,
    /// Force (0..2).
    pub intensity: f32,
    /// Échantillons par pixel (4 à 32).
    pub samples: u32,
}

impl Default for Ssao {
    fn default() -> Self {
        Self {
            enabled: false,
            radius: 0.6,
            intensity: 1.0,
            samples: 12,
        }
    }
}

/// Reflets en espace écran.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Ssr {
    /// Actif.
    pub enabled: bool,
    /// Force (0..1).
    pub intensity: f32,
    /// Longueur maximale d'un rayon, en mètres.
    pub max_distance: f32,
    /// Pas de marche (8 à 128).
    pub steps: u32,
}

impl Default for Ssr {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 1.0,
            max_distance: 20.0,
            steps: 32,
        }
    }
}

/// Filtrage des ombres du soleil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShadowFilter {
    /// PCF : bords adoucis de largeur fixe.
    #[default]
    Pcf,
    /// PCSS : pénombre qui s'élargit avec la distance à l'objet qui fait de l'ombre.
    Pcss,
}

/// Ombres (phase 20) : soleil en cascades, lumières ponctuelles.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Shadows {
    /// Ombres actives (en plus de `shadows` sur la lumière).
    pub enabled: bool,
    /// Nombre de cascades du soleil (1 à 4).
    pub cascades: u32,
    /// Côté d'une carte de cascade, en pixels (512 à 4096).
    pub resolution: u32,
    /// Distance couverte par les cascades, en mètres.
    pub distance: f32,
    /// Filtrage : `pcf` ou `pcss`.
    pub filter: ShadowFilter,
    /// Taille apparente de la source (PCSS) / rayon du flou (PCF), 0..1.
    pub softness: f32,
    /// Ombres des lumières ponctuelles (4 lumières au plus).
    pub point_shadows: bool,
    /// Côté d'une face de carte d'ombre ponctuelle (128 à 1024).
    pub point_resolution: u32,
    /// Phase 95 — ombres en cache : une carte dont la matrice et le contenu n'ont pas
    /// changé n'est pas redessinée (faux = tout redessiner à chaque image, pour comparer).
    pub cache: bool,
    /// Les cascades lointaines qui changent ne sont redessinées qu'une image sur N
    /// (1 à 8 ; 1 = à chaque image).
    pub far_cascade_interval: u32,
    /// Faces d'ombre de lumières ponctuelles redessinées au plus par image, les plus
    /// proches d'abord (0 = sans limite, 24 au plus).
    pub point_faces_per_frame: u32,
}

impl Default for Shadows {
    fn default() -> Self {
        Self {
            enabled: true,
            cascades: 3,
            resolution: 2048,
            distance: 60.0,
            filter: ShadowFilter::Pcf,
            softness: 0.3,
            point_shadows: true,
            point_resolution: 256,
            cache: true,
            far_cascade_interval: 2,
            point_faces_per_frame: 12,
        }
    }
}

/// Ombres de contact : petite marche en espace écran vers le soleil (détails fins).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ContactShadows {
    /// Actif.
    pub enabled: bool,
    /// Longueur du rayon, en mètres.
    pub length: f32,
    /// Force (0..1).
    pub intensity: f32,
}

impl Default for ContactShadows {
    fn default() -> Self {
        Self {
            enabled: false,
            length: 0.5,
            intensity: 0.6,
        }
    }
}

/// Éclairage global temps réel par sondes (sans précalcul).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Gi {
    /// Actif.
    pub enabled: bool,
    /// Force de la lumière indirecte.
    pub intensity: f32,
    /// Écart entre deux sondes, en mètres.
    pub probe_spacing: f32,
    /// Sondes remises à jour par image (temps réel).
    pub probes_per_frame: u32,
    /// Part de l'ancienne valeur gardée à chaque mise à jour (0..0.99) : stabilité.
    pub hysteresis: f32,
}

impl Default for Gi {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 1.0,
            probe_spacing: 4.0,
            probes_per_frame: 2,
            hysteresis: 0.7,
        }
    }
}

/// Phase 70 : façon de lancer les rayons de Lueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LueurMode {
    /// RT matériel s'il existe, sinon logiciel.
    #[default]
    Auto,
    /// Toujours le champ de distance (logiciel), même avec une carte RT.
    Software,
    /// RT matériel demandé (logiciel si le GPU n'en a pas).
    Hardware,
}

impl LueurMode {
    /// Nom JSON du mode.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Software => "software",
            Self::Hardware => "hardware",
        }
    }
}

/// Phase 75 — Vitrail : façon de mélanger les objets transparents (sans tri).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransparencyMode {
    /// Exacte : chaque pixel garde la liste de ses fragments transparents, triés par
    /// profondeur à l'affichage (les plus proches d'abord, `max_layers` au plus).
    #[default]
    Exact,
    /// Approchée (« weighted blended ») : une seule passe, pondérée par la distance, sans
    /// mémoire par pixel ; repli des petits PC.
    Weighted,
}

impl TransparencyMode {
    /// Nom écrit dans les réglages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Weighted => "weighted",
        }
    }
}

/// Phase 75 — Vitrail : transparence indépendante de l'ordre (verre, eau, fumée, feuillage
/// translucide qui se croisent).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Transparency {
    /// Exacte (listes par pixel) ou approchée (weighted blended).
    pub mode: TransparencyMode,
    /// Couches transparentes gardées par pixel en mode exact (4 à 32) ; au-delà, les plus
    /// lointaines sont ignorées.
    pub max_layers: u32,
    /// Mémoire des fragments en mode exact : fragments moyens par pixel (1 à 16). Ce qui
    /// dépasse est mélangé en mode approché.
    pub fragments_per_pixel: u32,
}

impl Default for Transparency {
    fn default() -> Self {
        Self {
            mode: TransparencyMode::Exact,
            max_layers: 16,
            fragments_per_pixel: 8,
        }
    }
}

/// Phase 70 — Lueur : éclairage global dynamique (champs de distance, cache monde, cache de
/// radiance). Quand il est actif, les sondes de la phase 20 (`gi`) ne sont pas utilisées.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Lueur {
    /// Actif.
    pub enabled: bool,
    /// Rayons : `auto` (RT matériel s'il existe), `software`, `hardware`.
    pub mode: LueurMode,
    /// Force de la lumière indirecte.
    pub intensity: f32,
    /// Volumes emboîtés autour de la caméra (1 à 3 ; chacun 4 fois plus grand).
    pub cascades: u32,
    /// Côté d'un voxel du premier volume, en mètres (le volume fait 64 × 32 × 64 voxels).
    pub voxel_size: f32,
    /// Rayons par sonde et par image (16 à 64).
    pub rays_per_probe: u32,
    /// Temps de réponse de la lumière, en secondes (63 % du chemin parcouru).
    pub response: f32,
    /// Reflets brillants par rayon dans le cache monde (sinon sonde de réflexion + SSR).
    pub reflections: bool,
}

impl Default for Lueur {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: LueurMode::Auto,
            intensity: 1.0,
            cascades: 2,
            voxel_size: 0.25,
            rays_per_probe: 32,
            response: 0.15,
            reflections: false,
        }
    }
}

/// Phase 71 — Myriade : des milliers de lumières ponctuelles (grappes), ombres par lancer de
/// rayons dans le champ de Lueur pour celles qui n'ont pas de cubemap d'ombre.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Myriade {
    /// Actif (sinon les 8 premières lumières seulement, comme la phase 20).
    pub enabled: bool,
    /// Rayons d'ombre par pixel (0 à 4 ; 0 = pas d'ombre par rayon).
    pub shadow_rays: u32,
    /// Pas de marche par rayon (8 à 64).
    pub ray_steps: u32,
    /// Lumières visées tirées au sort (débruitées par le TAA) ; sans TAA, les plus fortes.
    pub stochastic: bool,
    /// Lumières les plus importantes ombrées par cubemap (0 à 16) ; les autres par rayons.
    pub shadow_maps: u32,
    /// Rayons en demi-résolution horizontale (un pixel sur deux trace, son voisin reprend
    /// sa visibilité ; les bords d'objets tracent toujours).
    pub half_res: bool,
}

impl Default for Myriade {
    fn default() -> Self {
        Self {
            enabled: true,
            shadow_rays: 0,
            ray_steps: 16,
            stochastic: false,
            shadow_maps: 4,
            half_res: true,
        }
    }
}

/// Phase 91 — Tamis : objets écartés avant le dessin (hors champ, trop petits).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Culling {
    /// Actif (sinon tout est dessiné dans chaque vue, pour comparer).
    pub enabled: bool,
    /// Diamètre minimal à l'écran, en pixels, pour dessiner un objet (0 = aucun seuil).
    pub min_screen_px: f32,
    /// Diamètre minimal dans une carte d'ombre, en texels, pour projeter une ombre.
    pub shadow_min_texels: f32,
    /// Phase 92 : écart toléré à l'écran, en pixels, avant de passer à un niveau de détail
    /// plus simple (0 = toujours le modèle complet).
    pub lod_error_px: f32,
    /// Phase 92 : tolérance des ombres et des sondes, multipliée par `lod_error_px` (leurs
    /// niveaux sont plus grossiers que ceux de la caméra).
    pub shadow_lod_scale: f32,
    /// Phase 92 : au-delà de cette distance (mètres), les objets immobiles d'un carré de
    /// 64 m sont fusionnés en un seul maillage (HLOD ; 0 = jamais).
    pub hlod_distance: f32,
    /// Phase 93 : occlusion Hi-Z sur le GPU (objets cachés derrière les gros objets non
    /// dessinés par la caméra), si le GPU sait faire le calcul et le dessin indirect.
    pub occlusion: bool,
    /// Profondeur des objets opaques dessinée d'abord : la lumière et les rayons d'ombre ne sont
    /// calculés que pour les pixels qu'on voit. Même image.
    pub depth_first: bool,
}

impl Default for Culling {
    fn default() -> Self {
        Self {
            enabled: true,
            min_screen_px: 1.5,
            shadow_min_texels: 1.5,
            lod_error_px: 1.0,
            shadow_lod_scale: 2.0,
            hlod_distance: 250.0,
            occlusion: true,
            depth_first: true,
        }
    }
}

/// Phase 94 — Tamis 4 : modèles en mémoire vidéo sous un budget. Ceux qui ne sont plus
/// vus depuis un moment sont déchargés quand le budget serait dépassé, puis renvoyés en
/// arrière-plan à l'approche, avec des textures plus ou moins fines selon leur taille à
/// l'écran (niveaux de mip).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Streaming {
    /// Actif (sinon tout reste en mémoire vidéo, comme avant la phase 94).
    pub enabled: bool,
    /// Budget de mémoire vidéo des modèles (maillages et textures), en Mo.
    pub budget_mb: u32,
    /// Données envoyées au GPU par image au plus, en Mo (un envoi plus gros passe seul).
    pub upload_mb: f32,
    /// Un modèle non vu depuis moins longtemps (s) n'est déchargé qu'en dernier recours.
    pub keep_seconds: f32,
    /// Distance (m) en deçà de laquelle un modèle hors champ est gardé ou préchargé.
    pub prefetch_m: f32,
}

impl Default for Streaming {
    fn default() -> Self {
        Self {
            enabled: true,
            budget_mb: 1536,
            upload_mb: 16.0,
            keep_seconds: 5.0,
            prefetch_m: 30.0,
        }
    }
}

/// Phase 94 — Tamis 4 : budget de temps par image. Quand l'image dépasse le temps visé,
/// la qualité baisse d'un palier (reflets, échelle de rendu, ombres, SSAO…) ; elle remonte
/// quand il reste de la marge. Les animations et particules lointaines sont aussi mises à
/// jour moins souvent.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FrameBudget {
    /// Baisse automatique de la qualité (désactivée par défaut).
    pub enabled: bool,
    /// Temps d'image visé, en millisecondes (16,7 = 60 FPS).
    pub target_ms: f32,
    /// Échelle de rendu minimale atteinte par les paliers.
    pub min_render_scale: f32,
    /// Distance (m) au-delà de laquelle animations et particules sont mises à jour moins
    /// souvent (15 Hz, puis 7,5 Hz au double) ; 0 = toujours à chaque image.
    pub far_update_m: f32,
}

impl Default for FrameBudget {
    fn default() -> Self {
        Self {
            enabled: false,
            target_ms: 16.7,
            min_render_scale: 0.5,
            far_update_m: 40.0,
        }
    }
}

/// Phase 106 — Voûte : ciel et nuages moins chers. L'air vient d'une table, et les nuages d'une
/// image plus petite dont une part seulement est refaite à chaque fois ; le reste est repris de
/// l'image précédente. Une image isolée (capture) garde toujours le calcul complet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SkyVault {
    /// Actif (sinon tout le ciel est calculé à chaque pixel et à chaque image, pour comparer).
    pub enabled: bool,
    /// Finesse des nuages : 1 = un point par pixel de l'écran, 2 = un pour quatre (1 à 4).
    pub resolution: u32,
    /// Images pour refaire tous les nuages : 1, 4 ou 16.
    pub refresh: u32,
    /// De vrais rayons suivent la lumière dans les nuages et corrigent peu à peu leur éclairage :
    /// travail de chaque image (0 à 64, 0 : jamais). Deux fois plus de travail, deux fois moins
    /// d'attente avant que la lumière soit juste.
    pub bounces: u32,
}

impl SkyVault {
    /// Plus grande valeur de `bounces`.
    pub const MOST_BOUNCES: u32 = 64;
}

impl Default for SkyVault {
    fn default() -> Self {
        Self {
            enabled: true,
            resolution: 1,
            refresh: 16,
            bounces: 0,
        }
    }
}

/// Relief creusé des matières qui ont une carte de hauteur : le regard entre dans les joints, et
/// le soleil y fait de l'ombre. Le travail suit la taille du creux à l'écran : rien au loin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Relief {
    /// Actif (sinon le relief n'est que dans la lumière, comme avec une carte de normales seule).
    pub enabled: bool,
    /// Au plus tant de pas par pixel pour trouver le fond (4 à 128).
    pub steps: u32,
    /// Ombre du soleil dans le creux.
    pub shadows: bool,
}

impl Relief {
    /// Nombre de pas, négatif sans ombre, 0 coupé.
    pub(crate) fn for_shader(self) -> f32 {
        match (self.enabled, self.shadows) {
            (false, _) => 0.0,
            (true, true) => self.steps as f32,
            (true, false) => -(self.steps as f32),
        }
    }
}

impl Default for Relief {
    fn default() -> Self {
        Self {
            enabled: true,
            steps: 32,
            shadows: true,
        }
    }
}

/// Phase 97 — Tamis : travail du GPU réparti dans le temps.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Cadence {
    /// Soumission anticipée : Lueur (et la TLAS) partent au GPU dans leur propre lot de
    /// commandes avant le tri des vues et l'enregistrement de la scène. wgpu n'expose
    /// qu'une file : c'est la forme portable du calcul asynchrone (le GPU calcule
    /// l'éclairage global pendant que le CPU prépare la scène).
    pub early_submit: bool,
    /// Lueur réparti sur plusieurs images : en régime calme, la cascade 1 n'est mise à
    /// jour qu'une image sur 2 et la cascade 2 une sur 4 (tout est recalculé après un
    /// changement de la scène ou un déplacement des volumes).
    pub spread_lueur: bool,
}

impl Default for Cadence {
    fn default() -> Self {
        Self {
            early_submit: true,
            spread_lueur: true,
        }
    }
}

/// Sonde de réflexion (cubemap de la scène, mise à jour en continu).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Reflections {
    /// Actif (sinon reflet approximatif du ciel).
    pub enabled: bool,
    /// Force des reflets.
    pub intensity: f32,
    /// Côté d'une face de la cubemap (32 à 512).
    pub resolution: u32,
}

impl Default for Reflections {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 1.0,
            resolution: 64,
        }
    }
}

/// Phase 104 — Rayons : ray tracing matériel complet (requêtes de rayons wgpu, tous fabricants).
///
/// Sur un GPU sans ray tracing matériel, ces réglages sont ignorés et le rendu garde ses
/// replis : carte d'ombre, SSAO, SSR et sonde de réflexion (voir `get_ray_tracing`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RayTracingSettings {
    /// Interrupteur général (préréglages haut et ultra).
    pub enabled: bool,
    /// Ombres du soleil ray tracées (remplacent la carte d'ombre).
    pub shadows: bool,
    /// Taille apparente du soleil en degrés : 0 = ombres nettes, 0,5 = soleil réel, 3 = très
    /// douces.
    pub shadow_softness: f32,
    /// Rayons d'ombre par pixel (1 à 8 ; le TAA et le temps lissent le reste).
    pub shadow_samples: u32,
    /// Reprend de l'image d'avant les ombres du décor immobile, et ne relance des rayons qu'au bord
    /// des ombres, sur ce qui vient d'apparaître et vers ce qui bouge : même image, bien moins de
    /// rayons. Coupé par défaut : rentable quand beaucoup de lampes font des ombres, coûte 1 %
    /// ailleurs. Sans effet hors de Vulkan, en écran partagé et en réalité virtuelle.
    pub shadow_memory: bool,
    /// Reflets ray tracés (remplacent le SSR ; les objets hors écran se reflètent aussi).
    pub reflections: bool,
    /// Rugosité au-delà de laquelle on ne lance plus de rayon de reflet (0 à 1).
    pub reflection_roughness: f32,
    /// Occlusion ambiante ray tracée (remplace le SSAO).
    pub ao: bool,
    /// Portée de l'occlusion, en mètres.
    pub ao_radius: f32,
    /// Rayons d'occlusion et de rebonds par pixel (1 à 8).
    pub ao_samples: u32,
    /// Lumière des rebonds calculée pour chaque pixel au lieu d'être lue dans les sondes de
    /// Lueur : dégradés sans taches et ombres douces au pied des petits objets. Demande Lueur.
    pub bounce_light: bool,
    /// Reflets et occlusion tracés à mi-résolution (4 fois moins de rayons).
    pub half_resolution: bool,
    /// Débruitage : accumulation temporelle + filtre spatial à trous guidé par la
    /// profondeur et les normales.
    pub denoise: bool,
    /// Éclairage calculé comme l'image de référence (préréglage ultra) : un chemin de lumière
    /// complet par pixel et par image, débruité en temps réel. Les objets que les rayons ne
    /// connaissent pas (personnages animés, herbe, foules) gardent l'éclairage ordinaire.
    pub path_lighting: bool,
    /// Avec `path_lighting`, ne calcule pas l'éclairage ordinaire (Lueur, cartes d'ombre, sonde
    /// de reflets, reflets et occlusion hybrides) quand toute la scène est connue des rayons :
    /// chacun de ses pixels serait remplacé. Dès qu'un personnage animé, de l'herbe ou une foule
    /// apparaît, l'éclairage ordinaire revient pour eux.
    pub path_skip_covered: bool,
    /// Avec `path_lighting`, répartit les tirages de lumière entre les images successives et les
    /// pixels voisins au lieu de les prendre au hasard : moins de grain pour le même calcul.
    pub path_stratified: bool,
    /// Avec `path_lighting`, ne calcule à chaque image que la lumière des pixels mal connus (ce
    /// qui vient d'apparaître) et la moitié des autres à tour de rôle, un quart quand rien ne
    /// bouge.
    pub path_adaptive: bool,
    /// Avec `path_lighting`, garde dans le monde la lumière qui repart des surfaces rugueuses :
    /// un chemin s'arrête sur une case déjà connue au lieu de poursuivre ses rebonds.
    pub path_cache: bool,
    /// Avec `path_lighting`, un pixel encore bruité profite des points éclairants trouvés par ses
    /// voisins et par les images précédentes, revérifiés depuis sa place.
    pub path_reuse: bool,
    /// Avec `path_lighting`, tire en priorité les lampes et objets lumineux qui éclairent le plus
    /// l'endroit regardé : une ville peut avoir des milliers de lampes.
    pub path_guided: bool,
    /// Avec `path_cache`, tire une partie des rebonds vers la fenêtre ou la tache de soleil déjà
    /// trouvées. Moins de grain dans une pièce éclairée de loin ; ailleurs, les rayons coûtent
    /// jusqu'à 40 % de plus pour la même image : coupé d'office.
    pub path_aimed: bool,
    /// Avec `path_lighting`, compile à côté du jeu un programme qui ne contient que ce que montre la
    /// scène (sans verre s'il n'y en a pas, sans neige l'été…) : même image, rayons bien moins
    /// chers. Le programme général sert en attendant.
    pub path_fitted: bool,
    /// Lumière concentrée par le verre courbe, l'eau et le métal poli (caustiques) : réseau
    /// mouvant au fond d'une piscine, tache claire derrière un verre, arc-en-ciel d'un prisme.
    /// Ne coûte rien tant qu'aucune de ces surfaces n'est visible.
    pub caustics: bool,
    /// Photons lancés à chaque image pour les caustiques (16384 à 4194304).
    pub caustic_photons: u32,
    /// Mode « référence » : l'image entière est path tracée et s'affine tant que la caméra
    /// ne bouge pas (GPU avec lecture des sommets touchés). Très lourd : à garder pour les
    /// vérifications de lumière et les captures.
    pub path_tracing: bool,
    /// Rebonds de lumière du path tracing (0 à 8).
    pub path_bounces: u32,
    /// Échantillons par pixel au-delà desquels l'image path tracée est figée (16 à 16384).
    pub path_max_samples: u32,
}

impl Default for RayTracingSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            shadows: true,
            shadow_softness: 0.5,
            shadow_samples: 2,
            shadow_memory: false,
            reflections: true,
            reflection_roughness: 1.0,
            ao: true,
            // Lueur connaît déjà les ombres plus larges que l'écart entre ses sondes.
            ao_radius: 0.35,
            ao_samples: 2,
            bounce_light: true,
            half_resolution: true,
            denoise: true,
            path_lighting: false,
            path_skip_covered: true,
            path_stratified: true,
            path_adaptive: true,
            path_cache: true,
            path_reuse: false,
            path_guided: true,
            path_aimed: false,
            path_fitted: true,
            caustics: true,
            caustic_photons: 1 << 18,
            path_tracing: false,
            path_bounces: 3,
            path_max_samples: 1024,
        }
    }
}

impl RayTracingSettings {
    /// Ombres RT demandées.
    #[must_use]
    pub fn wants_shadows(&self) -> bool {
        self.enabled && self.shadows
    }

    /// Reflets ou occlusion RT demandés (passe hybride en espace écran).
    #[must_use]
    pub fn wants_hybrid(&self) -> bool {
        self.enabled && !self.path_tracing && (self.reflections || self.ao || self.bounce_light)
    }

    /// Éclairage complet par rayons demandé.
    #[must_use]
    pub fn wants_path_lighting(&self) -> bool {
        self.enabled && self.path_lighting && !self.path_tracing
    }

    /// Path tracing temps réel demandé.
    #[must_use]
    pub fn wants_path_tracing(&self) -> bool {
        self.enabled && self.path_tracing
    }
}

/// Phase 186 : rapport entre la lumière du jour et celle des lampes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LightScale {
    /// Échelle d'origine : une lampe se voit aussi bien en plein soleil que la nuit.
    #[default]
    Classic,
    /// Vraie échelle : une unité vaut [`crate::CANDELA_PER_UNIT`] cd/m² pour toutes les sources.
    Real,
}

/// Tous les réglages effectifs du pipeline HDR.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PostSettings {
    /// Préréglage dont ces valeurs sont issues (information).
    pub quality: Quality,
    /// Échelle de la résolution interne (0.5 = moitié, 1 = native, 2 = suréchantillonnage).
    pub render_scale: f32,
    /// Anticrénelage de post-traitement.
    pub anti_aliasing: AntiAliasing,
    /// Échantillons MSAA (1, 2 ou 4 ; ramené à ce que le GPU accepte).
    pub msaa: u32,
    /// Netteté ajoutée à la mise à l'échelle finale (0..1).
    pub sharpen: f32,
    /// Courbe HDR → écran.
    pub tonemap: Tonemap,
    /// Échelle de la lumière ; `real` donne aussi à l'exposition automatique les habitudes de
    /// l'œil.
    pub light_scale: LightScale,
    /// `false` : aucun effet d'image, voir [`Self::without_display_effects`].
    pub display_effects: bool,
    /// Exposition.
    pub exposure: Exposure,
    /// Halo lumineux.
    pub bloom: Bloom,
    /// Étalonnage et LUT.
    pub color_grading: ColorGrading,
    /// Vignettage.
    pub vignette: Vignette,
    /// Grain de pellicule.
    pub grain: SimpleEffect,
    /// Aberration chromatique.
    pub chromatic_aberration: SimpleEffect,
    /// Profondeur de champ.
    pub depth_of_field: DepthOfField,
    /// Flou de mouvement.
    pub motion_blur: MotionBlur,
    /// Occlusion ambiante.
    pub ssao: Ssao,
    /// Reflets en espace écran.
    pub ssr: Ssr,
    /// Ombres (phase 20).
    pub shadows: Shadows,
    /// Ombres de contact (phase 20).
    pub contact_shadows: ContactShadows,
    /// Éclairage global par sondes (phase 20).
    pub gi: Gi,
    /// Sonde de réflexion (phase 20).
    pub reflections: Reflections,
    /// Éclairage global dynamique Lueur (phase 70).
    pub lueur: Lueur,
    /// Transparence sans tri Vitrail (phase 75).
    #[serde(default)]
    pub transparency: Transparency,
    /// Ray tracing matériel complet (phase 104).
    pub ray_tracing: RayTracingSettings,
    /// Objets écartés avant le dessin (phase 91).
    pub culling: Culling,
    /// Modèles en mémoire vidéo sous un budget (phase 94).
    pub streaming: Streaming,
    /// Budget de temps par image et mises à jour lointaines espacées (phase 94).
    pub budget: FrameBudget,
    /// Travail du GPU réparti dans le temps (phase 97).
    pub cadence: Cadence,
    /// Ciel et nuages repris d'une image à l'autre (phase 106).
    pub sky: SkyVault,
    /// Relief creusé des matières à carte de hauteur.
    pub relief: Relief,
    /// Milliers de lumières ombrées Myriade (phase 71).
    pub myriade: Myriade,
    /// Phase 96 : SSAO et reflets en espace écran calculés en demi-résolution (quatre fois
    /// moins de pixels), puis ramenés à pleine résolution en suivant la profondeur.
    pub half_res_effects: bool,
    /// Lumière précalculée des décors fixes, si la scène en a une : rebonds et ciel justes, lus
    /// presque gratuitement. Coupée en haut et ultra, où les rayons suivent tout en direct.
    #[serde(default)]
    pub baked_light: bool,
    /// Phase 144 : filtre de couleur du joueur (daltonisme), en RGB linéaire, appliqué à
    /// l'image finale. Réglage de la personne qui joue, jamais écrit dans une scène.
    #[serde(skip, default = "no_filter")]
    pub color_matrix: se_color::ColorMatrix,
    /// Phase 210 : appareil photo réel. Vient de la caméra de la scène (composant `PhotoCamera`),
    /// pas des réglages de rendu.
    #[serde(skip)]
    pub camera: Option<super::PhysicalCamera>,
}

fn no_filter() -> se_color::ColorMatrix {
    se_color::IDENTITY
}

impl Default for PostSettings {
    fn default() -> Self {
        Self::preset(Quality::Medium)
    }
}

/// Noms des effets réglables un par un (clés JSON de [`PostSettings`]).
pub const EFFECT_NAMES: [&str; 21] = [
    "exposure",
    "bloom",
    "color_grading",
    "vignette",
    "grain",
    "chromatic_aberration",
    "depth_of_field",
    "motion_blur",
    "ssao",
    "ssr",
    "anti_aliasing",
    "shadows",
    "contact_shadows",
    "gi",
    "reflections",
    "lueur",
    "transparency",
    "ray_tracing",
    "myriade",
    "sky",
    "relief",
];

impl PostSettings {
    /// Réglages d'un préréglage.
    #[must_use]
    pub fn preset(quality: Quality) -> Self {
        let base = Self {
            quality,
            render_scale: 1.0,
            anti_aliasing: AntiAliasing::Fxaa,
            msaa: 1,
            sharpen: 0.0,
            light_scale: LightScale::Classic,
            display_effects: true,
            tonemap: Tonemap::Aces,
            exposure: Exposure::default(),
            bloom: Bloom::default(),
            color_grading: ColorGrading::default(),
            vignette: Vignette::default(),
            grain: SimpleEffect::default(),
            chromatic_aberration: SimpleEffect {
                enabled: false,
                intensity: 0.2,
            },
            depth_of_field: DepthOfField::default(),
            motion_blur: MotionBlur::default(),
            ssao: Ssao::default(),
            ssr: Ssr::default(),
            shadows: Shadows::default(),
            contact_shadows: ContactShadows::default(),
            gi: Gi::default(),
            reflections: Reflections::default(),
            lueur: Lueur::default(),
            transparency: Transparency::default(),
            ray_tracing: RayTracingSettings::default(),
            culling: Culling::default(),
            streaming: Streaming::default(),
            budget: FrameBudget::default(),
            color_matrix: no_filter(),
            camera: None,
            cadence: Cadence::default(),
            sky: SkyVault::default(),
            relief: Relief::default(),
            myriade: Myriade::default(),
            half_res_effects: true,
            baked_light: matches!(quality, Quality::Low | Quality::Medium),
        };
        match quality {
            Quality::Low => Self {
                relief: Relief {
                    enabled: false,
                    ..base.relief
                },
                // La carte la plus modeste : une couche quatre fois plus petite.
                sky: SkyVault {
                    resolution: 2,
                    refresh: 4,
                    ..base.sky
                },
                transparency: Transparency {
                    mode: TransparencyMode::Weighted,
                    ..base.transparency
                },
                streaming: Streaming {
                    budget_mb: 768,
                    ..base.streaming
                },
                culling: Culling {
                    min_screen_px: 3.0,
                    shadow_min_texels: 2.0,
                    lod_error_px: 2.0,
                    shadow_lod_scale: 3.0,
                    hlod_distance: 150.0,
                    ..base.culling
                },
                bloom: Bloom {
                    levels: 4,
                    ..base.bloom
                },
                shadows: Shadows {
                    cascades: 2,
                    resolution: 1024,
                    distance: 40.0,
                    point_shadows: false,
                    ..base.shadows
                },
                ..base
            },
            Quality::Medium => Self {
                relief: Relief {
                    steps: 16,
                    ..base.relief
                },
                myriade: Myriade {
                    shadow_rays: 2,
                    shadow_maps: 8,
                    ..base.myriade
                },
                lueur: Lueur {
                    enabled: true,
                    ..base.lueur
                },
                contact_shadows: ContactShadows {
                    enabled: true,
                    ..base.contact_shadows
                },
                gi: Gi {
                    enabled: true,
                    ..base.gi
                },
                reflections: Reflections {
                    enabled: true,
                    ..base.reflections
                },
                anti_aliasing: AntiAliasing::Smaa,
                ssao: Ssao {
                    enabled: true,
                    samples: 8,
                    ..base.ssao
                },
                vignette: Vignette {
                    enabled: true,
                    ..base.vignette
                },
                ..base
            },
            Quality::High => Self {
                sky: SkyVault {
                    bounces: 16,
                    ..base.sky
                },
                streaming: Streaming {
                    budget_mb: 3072,
                    ..base.streaming
                },
                ray_tracing: RayTracingSettings {
                    enabled: true,
                    ..base.ray_tracing
                },
                myriade: Myriade {
                    shadow_rays: 2,
                    ray_steps: 24,
                    stochastic: true,
                    shadow_maps: 12,
                    ..base.myriade
                },
                lueur: Lueur {
                    enabled: true,
                    cascades: 3,
                    rays_per_probe: 64,
                    reflections: true,
                    ..base.lueur
                },
                shadows: Shadows {
                    cascades: 4,
                    distance: 80.0,
                    filter: ShadowFilter::Pcss,
                    point_resolution: 512,
                    point_faces_per_frame: 6,
                    ..base.shadows
                },
                contact_shadows: ContactShadows {
                    enabled: true,
                    ..base.contact_shadows
                },
                gi: Gi {
                    enabled: true,
                    probes_per_frame: 4,
                    ..base.gi
                },
                reflections: Reflections {
                    enabled: true,
                    resolution: 128,
                    ..base.reflections
                },
                anti_aliasing: AntiAliasing::Taa,
                ssao: Ssao {
                    enabled: true,
                    samples: 12,
                    ..base.ssao
                },
                ssr: Ssr {
                    enabled: true,
                    steps: 24,
                    ..base.ssr
                },
                vignette: Vignette {
                    enabled: true,
                    ..base.vignette
                },
                bloom: Bloom {
                    levels: 6,
                    ..base.bloom
                },
                ..base
            },
            Quality::Ultra => Self {
                relief: Relief {
                    steps: 64,
                    ..base.relief
                },
                sky: SkyVault {
                    refresh: 4,
                    bounces: 32,
                    ..base.sky
                },
                half_res_effects: false,
                streaming: Streaming {
                    budget_mb: 6144,
                    ..base.streaming
                },
                ray_tracing: RayTracingSettings {
                    enabled: true,
                    path_lighting: true,
                    caustic_photons: 1 << 19,
                    // Une pièce claire éclairée par une fenêtre perd 13 % de sa lumière à 8 rebonds.
                    path_bounces: 32,
                    shadow_samples: 2,
                    ao_samples: 4,
                    half_resolution: false,
                    ..base.ray_tracing
                },
                culling: Culling {
                    min_screen_px: 0.75,
                    shadow_min_texels: 1.0,
                    lod_error_px: 0.5,
                    shadow_lod_scale: 1.5,
                    hlod_distance: 400.0,
                    ..base.culling
                },
                myriade: Myriade {
                    // La lampe la plus forte du pixel, et une autre tirée au sort.
                    shadow_rays: 2,
                    ray_steps: 32,
                    stochastic: true,
                    shadow_maps: 16,
                    half_res: false,
                    ..base.myriade
                },
                lueur: Lueur {
                    enabled: true,
                    cascades: 3,
                    voxel_size: 0.2,
                    rays_per_probe: 64,
                    response: 0.12,
                    reflections: true,
                    ..base.lueur
                },
                shadows: Shadows {
                    cascades: 4,
                    resolution: 4096,
                    distance: 120.0,
                    filter: ShadowFilter::Pcss,
                    point_resolution: 1024,
                    far_cascade_interval: 1,
                    point_faces_per_frame: 0,
                    ..base.shadows
                },
                contact_shadows: ContactShadows {
                    enabled: true,
                    ..base.contact_shadows
                },
                gi: Gi {
                    enabled: true,
                    probes_per_frame: 8,
                    probe_spacing: 3.0,
                    ..base.gi
                },
                reflections: Reflections {
                    enabled: true,
                    resolution: 256,
                    ..base.reflections
                },
                anti_aliasing: AntiAliasing::Taa,
                msaa: 4,
                ssao: Ssao {
                    enabled: true,
                    samples: 16,
                    ..base.ssao
                },
                ssr: Ssr {
                    enabled: true,
                    steps: 48,
                    max_distance: 40.0,
                    ..base.ssr
                },
                vignette: Vignette {
                    enabled: true,
                    ..base.vignette
                },
                motion_blur: MotionBlur {
                    enabled: true,
                    intensity: 0.35,
                    samples: 12,
                },
                bloom: Bloom {
                    levels: 7,
                    ..base.bloom
                },
                ..base
            },
        }
    }

    /// Aucun effet : seulement le tone mapping ACES à exposition fixe (rendu de la phase 17).
    /// Sert de référence « avant » pour les captures.
    #[must_use]
    pub fn off() -> Self {
        let mut s = Self::preset(Quality::Low);
        s.shadows.cascades = 1;
        s.anti_aliasing = AntiAliasing::None;
        s.exposure.auto = false;
        s.bloom.enabled = false;
        s.color_grading.enabled = false;
        s.vignette.enabled = false;
        s
    }

    /// Phase 186 : ces réglages à la vraie échelle de lumière. L'exposition automatique suit la
    /// scène du plein soleil à une pièce éclairée par une seule lampe.
    #[must_use]
    pub fn for_real_light(&self) -> Self {
        let mut s = self.clone();
        s.light_scale = LightScale::Real;
        (s.exposure.min_ev, s.exposure.max_ev) = (-4.0, 16.0);
        // Dehors, le jour éclaire cent fois plus qu'une pièce : les sondes de Lueur en laissent
        // passer un peu à travers les murs, et la pièce de référence sortait 33 % trop claire. Les
        // chemins de lumière suivent les murs exacts.
        if s.quality == Quality::High {
            s.ray_tracing.path_lighting = true;
            s.ray_tracing.path_bounces = 32;
        }
        s
    }

    /// Phase 186 : coupe tout ce qui change l'image sans être de la lumière (halo, vignettage,
    /// étalonnage, grain, aberration, flous, netteté). L'exposition et la courbe d'écran restent.
    #[must_use]
    pub fn without_display_effects(&self) -> Self {
        let mut s = self.clone();
        s.display_effects = false;
        s.bloom.enabled = false;
        s.vignette.enabled = false;
        s.color_grading.enabled = false;
        s.grain.enabled = false;
        s.chromatic_aberration.enabled = false;
        s.depth_of_field.enabled = false;
        s.motion_blur.enabled = false;
        s.sharpen = 0.0;
        s.camera = s.camera.map(|c| super::PhysicalCamera {
            shadow_lift: 0.0,
            ..c.clean()
        });
        s
    }

    /// Phase 84 : ces réglages adaptés à un casque VR. Les deux yeux partagent le même
    /// moteur de rendu : tout ce qui s'appuie sur l'image précédente (TAA, flou de
    /// mouvement, occlusion, ray tracing hybride) est coupé, comme les effets d'objectif
    /// (grain, aberration, profondeur de champ, vignettage) et les reflets en espace écran,
    /// qui diffèrent d'un œil à l'autre et fatiguent la vue. L'anticrénelage passe par le
    /// MSAA, plus net de près.
    #[must_use]
    pub fn for_vr(&self) -> Self {
        let mut s = self.clone();
        s.anti_aliasing = AntiAliasing::None;
        s.msaa = if s.quality == Quality::Low { 2 } else { 4 };
        s.motion_blur.enabled = false;
        s.depth_of_field.enabled = false;
        s.grain.enabled = false;
        s.chromatic_aberration.enabled = false;
        s.vignette.enabled = false;
        s.camera = s.camera.map(|c| c.clean());
        s.ssr.enabled = false;
        s.culling.occlusion = false;
        s.ray_tracing.enabled = false;
        s.myriade.stochastic = false;
        s.budget.enabled = false;
        s
    }

    /// Réglages bornés à des valeurs sûres (l'IA peut envoyer n'importe quoi).
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let mut s = if self.display_effects {
            self.clone()
        } else {
            self.without_display_effects()
        };
        s.camera = s.camera.map(|c| c.sanitized());
        s.render_scale = finite_or(s.render_scale, 1.0).clamp(0.25, 2.0);
        s.msaa = match s.msaa {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
        };
        s.sharpen = finite_or(s.sharpen, 0.0).clamp(0.0, 1.0);
        s.bloom.levels = s.bloom.levels.clamp(2, 7);
        s.bloom.intensity = finite_or(s.bloom.intensity, 0.0).clamp(0.0, 4.0);
        s.bloom.threshold = finite_or(s.bloom.threshold, 1.0).max(0.0);
        s.bloom.radius = finite_or(s.bloom.radius, 1.0).clamp(0.1, 4.0);
        s.exposure.speed = finite_or(s.exposure.speed, 2.0).max(0.01);
        if s.exposure.min_ev > s.exposure.max_ev {
            std::mem::swap(&mut s.exposure.min_ev, &mut s.exposure.max_ev);
        }
        let g = &mut s.color_grading;
        for tones in [&mut g.shadows, &mut g.midtones, &mut g.highlights] {
            *tones = tones.map(|v| finite_or(v, 0.0).clamp(-1.0, 1.0));
        }
        g.vibrance = finite_or(g.vibrance, 0.0).clamp(-1.0, 1.0);
        g.hue = finite_or(g.hue, 0.0).clamp(-180.0, 180.0);
        s.color_grading.lut_strength = finite_or(s.color_grading.lut_strength, 1.0).clamp(0.0, 1.0);
        s.depth_of_field.focus_range = finite_or(s.depth_of_field.focus_range, 5.0).max(0.01);
        s.depth_of_field.max_blur = finite_or(s.depth_of_field.max_blur, 8.0).clamp(0.0, 32.0);
        s.motion_blur.samples = s.motion_blur.samples.clamp(4, 32);
        s.motion_blur.intensity = finite_or(s.motion_blur.intensity, 0.5).clamp(0.0, 1.0);
        s.ssao.samples = s.ssao.samples.clamp(4, 32);
        s.ssao.radius = finite_or(s.ssao.radius, 0.6).clamp(0.05, 5.0);
        s.ssr.steps = s.ssr.steps.clamp(8, 128);
        s.ssr.max_distance = finite_or(s.ssr.max_distance, 20.0).clamp(1.0, 500.0);
        s.culling.min_screen_px = finite_or(s.culling.min_screen_px, 1.5).clamp(0.0, 64.0);
        s.culling.shadow_min_texels = finite_or(s.culling.shadow_min_texels, 1.5).clamp(0.0, 64.0);
        s.streaming.budget_mb = s.streaming.budget_mb.clamp(64, 1 << 20);
        s.streaming.upload_mb = finite_or(s.streaming.upload_mb, 16.0).clamp(0.25, 1024.0);
        s.streaming.keep_seconds = finite_or(s.streaming.keep_seconds, 5.0).clamp(0.0, 3600.0);
        s.streaming.prefetch_m = finite_or(s.streaming.prefetch_m, 30.0).clamp(0.0, 10_000.0);
        s.budget.target_ms = finite_or(s.budget.target_ms, 16.7).clamp(0.01, 1000.0);
        s.budget.min_render_scale = finite_or(s.budget.min_render_scale, 0.5).clamp(0.25, 1.0);
        s.budget.far_update_m = finite_or(s.budget.far_update_m, 40.0).clamp(0.0, 100_000.0);
        s.culling.lod_error_px = finite_or(s.culling.lod_error_px, 1.0).clamp(0.0, 64.0);
        s.culling.shadow_lod_scale = finite_or(s.culling.shadow_lod_scale, 2.0).clamp(1.0, 16.0);
        s.culling.hlod_distance = finite_or(s.culling.hlod_distance, 250.0).clamp(0.0, 100_000.0);
        s.shadows.cascades = s.shadows.cascades.clamp(1, 4);
        s.shadows.resolution = s.shadows.resolution.clamp(512, 4096).next_power_of_two();
        s.shadows.distance = finite_or(s.shadows.distance, 60.0).clamp(5.0, 2000.0);
        s.shadows.softness = finite_or(s.shadows.softness, 0.3).clamp(0.0, 1.0);
        s.shadows.point_resolution = s
            .shadows
            .point_resolution
            .clamp(128, 1024)
            .next_power_of_two();
        s.shadows.far_cascade_interval = s.shadows.far_cascade_interval.clamp(1, 8);
        s.shadows.point_faces_per_frame = s.shadows.point_faces_per_frame.min(24);
        s.sky.resolution = s.sky.resolution.clamp(1, 4);
        s.sky.refresh = match s.sky.refresh {
            0 | 1 => 1,
            2..=4 => 4,
            _ => 16,
        };
        s.sky.bounces = s.sky.bounces.min(SkyVault::MOST_BOUNCES);
        s.relief.steps = s.relief.steps.clamp(4, 128);
        s.contact_shadows.length = finite_or(s.contact_shadows.length, 0.5).clamp(0.05, 5.0);
        s.contact_shadows.intensity = finite_or(s.contact_shadows.intensity, 0.6).clamp(0.0, 1.0);
        s.gi.intensity = finite_or(s.gi.intensity, 1.0).clamp(0.0, 8.0);
        s.gi.probe_spacing = finite_or(s.gi.probe_spacing, 4.0).clamp(0.5, 64.0);
        s.gi.probes_per_frame = s.gi.probes_per_frame.clamp(1, 32);
        s.gi.hysteresis = finite_or(s.gi.hysteresis, 0.7).clamp(0.0, 0.99);
        s.reflections.intensity = finite_or(s.reflections.intensity, 1.0).clamp(0.0, 4.0);
        s.reflections.resolution = s.reflections.resolution.clamp(32, 512).next_power_of_two();
        s.lueur.intensity = finite_or(s.lueur.intensity, 1.0).clamp(0.0, 8.0);
        s.lueur.cascades = s.lueur.cascades.clamp(1, 3);
        s.lueur.voxel_size = finite_or(s.lueur.voxel_size, 0.25).clamp(0.05, 2.0);
        s.lueur.rays_per_probe = s.lueur.rays_per_probe.clamp(16, 64);
        s.lueur.response = finite_or(s.lueur.response, 0.15).clamp(0.02, 5.0);
        s.transparency.max_layers = s.transparency.max_layers.clamp(4, 32);
        s.transparency.fragments_per_pixel = s.transparency.fragments_per_pixel.clamp(1, 16);
        let rt = &mut s.ray_tracing;
        rt.shadow_softness = finite_or(rt.shadow_softness, 0.5).clamp(0.0, 10.0);
        rt.shadow_samples = rt.shadow_samples.clamp(1, 8);
        rt.reflection_roughness = finite_or(rt.reflection_roughness, 1.0).clamp(0.0, 1.0);
        rt.ao_radius = finite_or(rt.ao_radius, 0.35).clamp(0.05, 20.0);
        rt.ao_samples = rt.ao_samples.clamp(1, 8);
        rt.path_bounces = rt.path_bounces.min(PathTraceSettings::MAX_BOUNCES);
        rt.caustic_photons = rt.caustic_photons.clamp(1 << 14, 1 << 22);
        rt.path_max_samples = rt.path_max_samples.clamp(1, PathTraceSettings::MAX_SAMPLES);
        s.myriade.shadow_rays = s.myriade.shadow_rays.min(4);
        s.myriade.ray_steps = s.myriade.ray_steps.clamp(8, 64);
        s.myriade.shadow_maps = s.myriade.shadow_maps.min(16);
        s
    }
}

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_grow_in_cost() {
        let low = PostSettings::preset(Quality::Low);
        let ultra = PostSettings::preset(Quality::Ultra);
        assert!(!low.ssao.enabled && !low.ssr.enabled);
        assert!(ultra.ssao.enabled && ultra.ssr.enabled);
        assert_eq!(ultra.anti_aliasing, AntiAliasing::Taa);
        assert_eq!(low.anti_aliasing, AntiAliasing::Fxaa);
    }

    #[test]
    fn json_roundtrip_and_unknown_field_is_rejected() {
        let s = PostSettings::preset(Quality::High);
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["ssr"]["enabled"], true);
        let back: PostSettings = serde_json::from_value(json).unwrap();
        assert_eq!(back, s);
        let err = serde_json::from_str::<Bloom>(r#"{"intensiti": 1.0}"#).unwrap_err();
        assert!(err.to_string().contains("intensity"), "{err}");
    }

    #[test]
    fn sanitize_clamps_values() {
        let mut s = PostSettings::preset(Quality::Low);
        s.render_scale = 10.0;
        s.msaa = 16;
        s.bloom.levels = 99;
        s.ssr.steps = 0;
        let s = s.sanitized();
        assert_eq!(s.render_scale, 2.0);
        assert_eq!(s.msaa, 4);
        assert_eq!(s.bloom.levels, 7);
        assert_eq!(s.ssr.steps, 8);
    }

    #[test]
    fn transparency_is_weighted_on_low_and_exact_from_medium() {
        assert_eq!(
            PostSettings::preset(Quality::Low).transparency.mode,
            TransparencyMode::Weighted
        );
        assert_eq!(
            PostSettings::preset(Quality::Medium).transparency.mode,
            TransparencyMode::Exact
        );
        let mut s = PostSettings::default();
        s.transparency.max_layers = 500;
        assert_eq!(s.sanitized().transparency.max_layers, 32);
    }

    #[test]
    fn myriade_rays_grow_with_quality_and_are_bounded() {
        assert!(PostSettings::preset(Quality::Low).myriade.enabled);
        assert_eq!(PostSettings::preset(Quality::Low).myriade.shadow_rays, 0);
        assert_eq!(PostSettings::preset(Quality::Medium).myriade.shadow_rays, 2);
        assert!(!PostSettings::preset(Quality::Medium).myriade.stochastic);
        assert!(PostSettings::preset(Quality::High).myriade.stochastic);
        let mut s = PostSettings::default();
        s.myriade.shadow_rays = 99;
        s.myriade.ray_steps = 1;
        let s = s.sanitized();
        assert_eq!((s.myriade.shadow_rays, s.myriade.ray_steps), (4, 8));
        assert!(serde_json::from_str::<Myriade>(r#"{"rayons": 2}"#).is_err());
    }

    #[test]
    fn lueur_is_off_on_low_and_on_from_medium() {
        assert!(!PostSettings::preset(Quality::Low).lueur.enabled);
        assert!(PostSettings::preset(Quality::Medium).lueur.enabled);
        assert!(PostSettings::preset(Quality::High).lueur.reflections);
        let mut s = PostSettings::preset(Quality::Medium);
        s.lueur.cascades = 9;
        s.lueur.rays_per_probe = 1000;
        let s = s.sanitized();
        assert_eq!((s.lueur.cascades, s.lueur.rays_per_probe), (3, 64));
        let json: Lueur = serde_json::from_str(r#"{"mode": "software"}"#).unwrap();
        assert_eq!(json.mode, LueurMode::Software);
    }

    #[test]
    fn ray_tracing_is_on_from_high_and_clamped() {
        assert!(!PostSettings::preset(Quality::Low).ray_tracing.enabled);
        assert!(!PostSettings::preset(Quality::Medium).ray_tracing.enabled);
        let high = PostSettings::preset(Quality::High).ray_tracing;
        assert!(high.wants_shadows() && high.wants_hybrid() && high.half_resolution);
        let ultra = PostSettings::preset(Quality::Ultra).ray_tracing;
        assert!(!ultra.half_resolution && !ultra.path_tracing);
        let mut s = PostSettings::preset(Quality::Ultra);
        s.ray_tracing.shadow_samples = 99;
        s.ray_tracing.ao_radius = f32::NAN;
        s.ray_tracing.path_tracing = true;
        let s = s.sanitized();
        assert_eq!(s.ray_tracing.shadow_samples, 8);
        assert_eq!(s.ray_tracing.ao_radius, 0.35);
        assert!(s.ray_tracing.wants_path_tracing() && !s.ray_tracing.wants_hybrid());
        let json: RayTracingSettings = serde_json::from_str(r#"{"enabled": true}"#).unwrap();
        assert!(json.reflections && json.ao);
    }

    #[test]
    fn quality_parse_accepts_french() {
        assert_eq!(Quality::parse("bas"), Some(Quality::Low));
        assert_eq!(Quality::parse("Ultra"), Some(Quality::Ultra));
        assert_eq!(Quality::parse("max"), None);
    }
}
