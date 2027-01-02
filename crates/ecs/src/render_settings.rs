//! Réglages de rendu d'une scène (phase 19) : préréglage de qualité + surcharges par effet.
//!
//! Le composant [`RenderSettings`] se pose sur n'importe quelle entité de la scène (une
//! seule compte). Chaque champ absent garde la valeur du préréglage ; l'IA ne change que ce
//! qu'elle veut, ex. `{"quality": "high", "bloom": {"intensity": 0.3}}`.
//!
//! Les valeurs concrètes des préréglages vivent dans `se_render` (`PostSettings::preset`) :
//! ce crate reste sans dépendance graphique pour le serveur.

use crate::prelude::{Component, Resource, World};
use serde::{Deserialize, Serialize};

/// Préréglage de qualité ; `auto` choisit selon le GPU détecté.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RenderQuality {
    /// Selon le GPU (iGPU → bas, GPU dédié → haut).
    #[default]
    Auto,
    /// Bas.
    Low,
    /// Moyen.
    Medium,
    /// Haut.
    High,
    /// Ultra.
    Ultra,
}

impl RenderQuality {
    /// Noms acceptés, pour les messages d'erreur.
    pub const NAMES: &'static str = "auto, low, medium, high, ultra";

    /// Lit un nom (« auto », « low »… ou en français « bas », « moyen », « haut »).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "low" | "bas" => Some(Self::Low),
            "medium" | "moyen" => Some(Self::Medium),
            "high" | "haut" => Some(Self::High),
            "ultra" => Some(Self::Ultra),
            _ => None,
        }
    }
}

/// Anticrénelage de post-traitement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AntiAliasingMode {
    /// Aucun.
    None,
    /// FXAA.
    Fxaa,
    /// SMAA (simplifié).
    Smaa,
    /// TAA.
    Taa,
}

/// Phase 186 : rapport entre la lumière du jour et celle des lampes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LightScaleMode {
    /// Échelle d'origine : une lampe se voit aussi bien en plein soleil que la nuit.
    Classic,
    /// Vraie échelle : lux et candelas justes entre eux, et l'œil s'habitue.
    Real,
}

/// Réglages de rendu de tout un projet, dans ses assets (phase 186).
pub const RENDER_FILE: &str = "render.toml";

/// Contenu de [`RENDER_FILE`]. Une scène garde le dernier mot par ses [`RenderSettings`].
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectRender {
    /// Version du format.
    #[serde(default)]
    pub version: u32,
    /// Échelle de lumière des scènes. Absente : celle d'origine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_scale: Option<LightScaleMode>,
}

impl ProjectRender {
    /// Lit un [`RENDER_FILE`].
    ///
    /// # Errors
    /// TOML invalide, champ ou valeur inconnus, version trop récente.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let read: Self = toml::from_str(text).map_err(|e| {
            format!("{RENDER_FILE} : {e}. Exemple : light_scale = \"real\" (ou \"classic\")")
        })?;
        if read.version > 1 {
            return Err(format!(
                "{RENDER_FILE} : version {} non prise en charge (attendue : 1)",
                read.version
            ));
        }
        Ok(read)
    }

    /// Lit une seule fois le [`RENDER_FILE`] du projet, à `path`, et le garde dans le monde.
    /// Absent ou illisible : l'échelle d'origine (l'erreur va dans la console).
    pub fn load(world: &mut World, path: &std::path::Path) -> Self {
        if let Some(known) = world.get_resource::<Self>() {
            return *known;
        }
        let read = std::fs::read_to_string(path)
            .map_or_else(|_| Ok(Self::default()), |text| Self::from_toml(&text));
        let read = read.unwrap_or_else(|e| {
            eprintln!("[rendu] {e}");
            Self::default()
        });
        world.insert_resource(read);
        read
    }
}

/// La scène ouverte suit-elle la vraie échelle de lumière ? Son réglage passe avant celui du
/// projet. Une lampe neuve se donne alors en lumens.
#[must_use]
pub fn real_light(world: &World) -> bool {
    let scene = world
        .iter_entities()
        .find_map(|e| e.get::<RenderSettings>().map(|s| s.light_scale));
    let project = || {
        world
            .get_resource::<ProjectRender>()
            .and_then(|p| p.light_scale)
    };
    scene.flatten().or_else(project) == Some(LightScaleMode::Real)
}

/// Courbe de tone mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TonemapMode {
    /// Aucune.
    None,
    /// Reinhard.
    Reinhard,
    /// ACES.
    Aces,
    /// AgX.
    Agx,
}

/// Déclare une structure de surcharges : tous les champs optionnels, inconnus refusés.
macro_rules! overrides {
    ($(#[$meta:meta])* $name:ident { $($(#[$fmeta:meta])* $field:ident : $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $(
                $(#[$fmeta])*
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $field: Option<$ty>,
            )*
        }
    };
}

overrides!(
    /// Exposition.
    ExposureOverride {
        /// Exposition automatique.
        auto: bool,
        /// Correction en EV.
        compensation: f32,
        /// EV minimale (auto).
        min_ev: f32,
        /// EV maximale (auto).
        max_ev: f32,
        /// Vitesse d'adaptation (1/s).
        speed: f32,
    }
);

overrides!(
    /// Bloom.
    BloomOverride {
        /// Actif.
        enabled: bool,
        /// Force.
        intensity: f32,
        /// Seuil de luminance.
        threshold: f32,
        /// Étendue.
        radius: f32,
        /// Niveaux de flou (2 à 7).
        levels: u32,
    }
);

overrides!(
    /// Étalonnage et LUT.
    ColorGradingOverride {
        /// Actif.
        enabled: bool,
        /// Contraste (1 = neutre).
        contrast: f32,
        /// Saturation (1 = neutre).
        saturation: f32,
        /// Température (−1..1).
        temperature: f32,
        /// Teinte (−1..1).
        tint: f32,
        /// Couleur ajoutée aux ombres, rouge, vert, bleu (−1..1).
        shadows: [f32; 3],
        /// Couleur ajoutée aux tons moyens (−1..1).
        midtones: [f32; 3],
        /// Couleur ajoutée aux hautes lumières (−1..1).
        highlights: [f32; 3],
        /// Saturation des couleurs ternes seulement (−1..1).
        vibrance: f32,
        /// Rotation des teintes, en degrés (−180..180).
        hue: f32,
        /// LUT PNG (bande N tuiles N×N), relative aux assets.
        lut: String,
        /// Mélange de la LUT.
        lut_strength: f32,
    }
);

overrides!(
    /// Vignettage.
    VignetteOverride {
        /// Actif.
        enabled: bool,
        /// Force.
        intensity: f32,
        /// Douceur.
        smoothness: f32,
    }
);

overrides!(
    /// Effet simple (grain, aberration chromatique).
    SimpleEffectOverride {
        /// Actif.
        enabled: bool,
        /// Force.
        intensity: f32,
    }
);

overrides!(
    /// Profondeur de champ.
    DepthOfFieldOverride {
        /// Actif.
        enabled: bool,
        /// Distance nette (m).
        focus_distance: f32,
        /// Profondeur nette (m).
        focus_range: f32,
        /// Flou max (px).
        max_blur: f32,
    }
);

overrides!(
    /// Flou de mouvement.
    MotionBlurOverride {
        /// Actif.
        enabled: bool,
        /// Durée d'obturation relative.
        intensity: f32,
        /// Échantillons.
        samples: u32,
    }
);

overrides!(
    /// Occlusion ambiante (SSAO).
    SsaoOverride {
        /// Actif.
        enabled: bool,
        /// Rayon (m).
        radius: f32,
        /// Force.
        intensity: f32,
        /// Échantillons.
        samples: u32,
    }
);

overrides!(
    /// Reflets écran (SSR).
    SsrOverride {
        /// Actif.
        enabled: bool,
        /// Force.
        intensity: f32,
        /// Distance max (m).
        max_distance: f32,
        /// Pas de marche.
        steps: u32,
    }
);

/// Filtrage des ombres du soleil (phase 20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShadowFilterMode {
    /// Bords adoucis de largeur constante (rapide).
    Pcf,
    /// Pénombre réaliste : plus floue loin de l'objet qui fait l'ombre (PCSS).
    Pcss,
}

overrides!(
    /// Ombres (phase 20) : soleil en cascades, lumières ponctuelles en cubemaps.
    ShadowsOverride {
        /// Actives.
        enabled: bool,
        /// Nombre de cascades du soleil (1 à 4).
        cascades: u32,
        /// Côté d'une carte de cascade, en pixels.
        resolution: u32,
        /// Distance couverte par les ombres du soleil, en mètres.
        distance: f32,
        /// Filtrage : `pcf` ou `pcss`.
        filter: ShadowFilterMode,
        /// Douceur des bords (0 à 1).
        softness: f32,
        /// Ombres des lumières ponctuelles.
        point_shadows: bool,
        /// Côté d'une face d'ombre ponctuelle, en pixels.
        point_resolution: u32,
        /// Ombres en cache (phase 95) : cartes inchangées non redessinées.
        cache: bool,
        /// Cascades lointaines redessinées une image sur N (1 à 8).
        far_cascade_interval: u32,
        /// Faces d'ombre ponctuelles redessinées au plus par image (0 = sans limite).
        point_faces_per_frame: u32,
    }
);

overrides!(
    /// Ombres de contact (phase 20).
    ContactShadowsOverride {
        /// Actives.
        enabled: bool,
        /// Longueur du rayon, en mètres.
        length: f32,
        /// Force (0 à 1).
        intensity: f32,
    }
);

overrides!(
    /// Éclairage global par sondes (phase 20).
    GiOverride {
        /// Actif.
        enabled: bool,
        /// Force de la lumière indirecte.
        intensity: f32,
        /// Écart visé entre deux sondes, en mètres.
        probe_spacing: f32,
        /// Sondes recapturées par image (fenêtre).
        probes_per_frame: u32,
        /// Inertie temporelle (0 = immédiat, 0,95 = très lent).
        hysteresis: f32,
    }
);

overrides!(
    /// Sonde de réflexion (phase 20).
    ReflectionsOverride {
        /// Active.
        enabled: bool,
        /// Force des reflets.
        intensity: f32,
        /// Côté d'une face de la cubemap, en pixels.
        resolution: u32,
    }
);

/// Rayons de Lueur (phase 70).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LueurModeOption {
    /// RT matériel s'il existe, sinon champ de distance.
    Auto,
    /// Toujours le champ de distance (logiciel).
    Software,
    /// RT matériel (repli logiciel s'il manque).
    Hardware,
}

overrides!(
    /// Éclairage global dynamique Lueur (phase 70) : champ de distance de la scène, cache
    /// monde et cache de radiance ; remplace les sondes de la phase 20 quand il est actif.
    LueurOverride {
        /// Actif (préréglages moyen et plus ; bas = sondes de la phase 20).
        enabled: bool,
        /// Rayons : auto, software, hardware.
        mode: LueurModeOption,
        /// Force de la lumière indirecte.
        intensity: f32,
        /// Volumes emboîtés autour de la caméra (1 à 3).
        cascades: u32,
        /// Côté d'un voxel du premier volume, en mètres.
        voxel_size: f32,
        /// Rayons par sonde et par image (16 à 64).
        rays_per_probe: u32,
        /// Temps de réponse de la lumière, en secondes.
        response: f32,
        /// Reflets brillants par rayon dans le champ.
        reflections: bool,
    }
);

/// Mode de transparence (phase 75, Vitrail).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransparencyModeOption {
    /// Listes de fragments par pixel, triées (exact).
    Exact,
    /// Une passe pondérée (approché, petits PC).
    Weighted,
}

overrides!(
    /// Transparence sans tri Vitrail (phase 75).
    TransparencyOverride {
        /// exact ou weighted (préréglage bas = weighted).
        mode: TransparencyModeOption,
        /// Couches gardées par pixel en mode exact (4 à 32).
        max_layers: u32,
        /// Mémoire des fragments : fragments moyens par pixel (1 à 16).
        fragments_per_pixel: u32,
    }
);

overrides!(
    /// Ray tracing matériel complet (phase 104, « Rayons ») : ignoré sur un GPU sans ray
    /// tracing (repli carte d'ombre, SSAO, SSR).
    RayTracingOverride {
        /// Interrupteur général (préréglages haut et ultra).
        enabled: bool,
        /// Ombres du soleil ray tracées.
        shadows: bool,
        /// Taille apparente du soleil en degrés (0 = ombres nettes).
        shadow_softness: f32,
        /// Rayons d'ombre par pixel (1 à 8).
        shadow_samples: u32,
        /// Ombres du décor immobile reprises de l'image d'avant : même image, moins de rayons.
        shadow_memory: bool,
        /// Reflets ray tracés.
        reflections: bool,
        /// Rugosité max des reflets tracés (0 à 1).
        reflection_roughness: f32,
        /// Occlusion ambiante ray tracée.
        ao: bool,
        /// Portée de l'occlusion, en mètres.
        ao_radius: f32,
        /// Rayons d'occlusion par pixel (1 à 8).
        ao_samples: u32,
        /// Lumière des rebonds calculée pour chaque pixel (avec Lueur).
        bounce_light: bool,
        /// Reflets et occlusion à mi-résolution.
        half_resolution: bool,
        /// Débruitage temporel + spatial.
        denoise: bool,
        /// Éclairage calculé comme la référence, débruité en temps réel (ultra).
        path_lighting: bool,
        /// Éclairage ordinaire coupé quand les rayons couvrent toute la scène.
        path_skip_covered: bool,
        /// Tirages de lumière répartis entre images et pixels voisins.
        path_stratified: bool,
        /// Lumière calculée surtout pour les pixels mal connus.
        path_adaptive: bool,
        /// Lumière des rebonds gardée dans le monde.
        path_cache: bool,
        /// Tirages réemployés entre pixels voisins et entre images.
        path_reuse: bool,
        /// Sources proches et puissantes tirées en priorité.
        path_guided: bool,
        /// Rebonds tirés aussi vers la lumière déjà trouvée.
        path_aimed: bool,
        /// Programme de l'éclairage taillé pour ce que montre la scène.
        path_fitted: bool,
        /// Lumière concentrée par le verre courbe, l'eau et le métal poli.
        caustics: bool,
        /// Photons lancés à chaque image pour les caustiques.
        caustic_photons: u32,
        /// Image entière en path tracing (référence).
        path_tracing: bool,
        /// Rebonds du path tracing (0 à 64).
        path_bounces: u32,
        /// Échantillons max par pixel avant de figer l'image.
        path_max_samples: u32,
    }
);

overrides!(
    /// Milliers de lumières ombrées Myriade (phase 71) : grappes de lumières, ombres par
    /// lancer de rayons dans le champ de Lueur.
    MyriadeOverride {
        /// Actif (sinon 8 lumières comme la phase 20).
        enabled: bool,
        /// Rayons d'ombre par pixel (0 à 4).
        shadow_rays: u32,
        /// Pas de marche par rayon (8 à 64).
        ray_steps: u32,
        /// Lumières visées tirées au sort (avec TAA).
        stochastic: bool,
        /// Lumières les plus importantes ombrées par cubemap (0 à 16).
        shadow_maps: u32,
        /// Rayons en demi-résolution (un pixel sur deux).
        half_res: bool,
    }
);

overrides!(
    /// Tamis (phase 91) : objets écartés avant le dessin (hors champ, trop petits).
    CullingOverride {
        /// Actif (sinon tout est dessiné dans chaque vue, pour comparer).
        enabled: bool,
        /// Diamètre minimal à l'écran, en pixels (0 = aucun seuil).
        min_screen_px: f32,
        /// Diamètre minimal dans une carte d'ombre, en texels.
        shadow_min_texels: f32,
        /// Phase 92 : écart toléré à l'écran avant un niveau de détail plus simple, en pixels
        /// (0 = toujours le modèle complet).
        lod_error_px: f32,
        /// Phase 92 : tolérance des ombres et des sondes (× `lod_error_px`).
        shadow_lod_scale: f32,
        /// Phase 92 : distance (m) au-delà de laquelle les objets immobiles d'un carré de
        /// 64 m sont fusionnés (HLOD ; 0 = jamais).
        hlod_distance: f32,
        /// Occlusion Hi-Z sur le GPU (phase 93) : objets cachés non dessinés.
        occlusion: bool,
        /// Profondeur des objets opaques dessinée d'abord : rien n'est calculé pour les pixels
        /// cachés.
        depth_first: bool,
    }
);

overrides!(
    /// Tamis 4 (phase 94) : modèles en mémoire vidéo sous un budget.
    StreamingOverride {
        /// Actif (sinon tout reste en mémoire vidéo).
        enabled: bool,
        /// Budget de mémoire vidéo des modèles, en Mo.
        budget_mb: u32,
        /// Données envoyées au GPU par image au plus, en Mo.
        upload_mb: f32,
        /// Un modèle non vu depuis moins longtemps (s) n'est déchargé qu'en dernier recours.
        keep_seconds: f32,
        /// Distance (m) en deçà de laquelle un modèle hors champ est gardé ou préchargé.
        prefetch_m: f32,
    }
);

overrides!(
    /// Tamis 4 (phase 94) : budget de temps par image et mises à jour lointaines espacées.
    FrameBudgetOverride {
        /// Baisse automatique de la qualité.
        enabled: bool,
        /// Temps d'image visé, en ms.
        target_ms: f32,
        /// Échelle de rendu minimale atteinte par les paliers.
        min_render_scale: f32,
        /// Distance (m) au-delà de laquelle animations et particules sont mises à jour
        /// moins souvent (0 = jamais).
        far_update_m: f32,
    }
);

overrides!(
    /// Voûte (phase 106) : ciel et nuages repris d'une image à l'autre.
    SkyVaultOverride {
        /// Actif (sinon tout le ciel est calculé à chaque image, pour comparer).
        enabled: bool,
        /// Finesse des nuages : 1 = un point par pixel, 2 = un pour quatre (1 à 4).
        resolution: u32,
        /// Images pour refaire tous les nuages : 1, 4 ou 16.
        refresh: u32,
        /// De vrais rayons suivent la lumière dans les nuages et corrigent peu à peu leur
        /// éclairage : travail de chaque image (0 à 64, 0 : jamais). Deux fois plus de travail,
        /// deux fois moins d'attente avant que la lumière soit juste.
        bounces: u32,
    }
);

overrides!(
    /// Relief creusé des matières à carte de hauteur.
    ReliefOverride {
        /// Actif (sinon le relief n'est que dans la lumière).
        enabled: bool,
        /// Au plus tant de pas par pixel (4 à 128).
        steps: u32,
        /// Ombre du soleil dans le creux.
        shadows: bool,
    }
);

overrides!(
    /// Tamis (phase 97) : travail du GPU réparti dans le temps.
    CadenceOverride {
        /// Lueur et la TLAS soumis au GPU avant le tri des vues (calcul asynchrone portable).
        early_submit: bool,
        /// Cascades lointaines de Lueur mises à jour une image sur 2 ou 4 en régime calme.
        spread_lueur: bool,
    }
);

overrides!(
    /// Composant `RenderSettings` : préréglage + surcharges par effet (voir le module).
    #[derive(Component)]
    RenderSettings {
        /// Préréglage de départ (absent = `auto`).
        quality: RenderQuality,
        /// Échelle de résolution interne.
        render_scale: f32,
        /// Anticrénelage.
        anti_aliasing: AntiAliasingMode,
        /// MSAA (1, 2, 4).
        msaa: u32,
        /// Netteté (0..1).
        sharpen: f32,
        /// Tone mapping.
        tonemap: TonemapMode,
        /// Échelle de la lumière (absent = `classic`, pour ne rien changer aux jeux existants).
        light_scale: LightScaleMode,
        /// `false` coupe d'un coup tous les effets d'image (halo, vignettage, étalonnage, grain,
        /// aberration, flous, netteté) : pour comparer une lumière.
        display_effects: bool,
        /// Exposition.
        exposure: ExposureOverride,
        /// Bloom.
        bloom: BloomOverride,
        /// Étalonnage.
        color_grading: ColorGradingOverride,
        /// Vignette.
        vignette: VignetteOverride,
        /// Grain.
        grain: SimpleEffectOverride,
        /// Aberration chromatique.
        chromatic_aberration: SimpleEffectOverride,
        /// Profondeur de champ.
        depth_of_field: DepthOfFieldOverride,
        /// Flou de mouvement.
        motion_blur: MotionBlurOverride,
        /// SSAO.
        ssao: SsaoOverride,
        /// SSR.
        ssr: SsrOverride,
        /// Ombres (phase 20).
        shadows: ShadowsOverride,
        /// Ombres de contact (phase 20).
        contact_shadows: ContactShadowsOverride,
        /// GI par sondes (phase 20).
        gi: GiOverride,
        /// Sonde de réflexion (phase 20).
        reflections: ReflectionsOverride,
        /// Éclairage global dynamique (phase 70).
        lueur: LueurOverride,
        /// Transparence sans tri (phase 75).
        transparency: TransparencyOverride,
        /// Ray tracing matériel complet (phase 104).
        ray_tracing: RayTracingOverride,
        /// Objets écartés avant le dessin (phase 91).
        culling: CullingOverride,
        /// Modèles en mémoire vidéo sous un budget (phase 94).
        streaming: StreamingOverride,
        /// Budget de temps par image (phase 94).
        budget: FrameBudgetOverride,
        /// Travail du GPU réparti dans le temps (phase 97).
        cadence: CadenceOverride,
        /// Ciel et nuages repris d'une image à l'autre (phase 106).
        sky: SkyVaultOverride,
        /// Relief creusé des matières à carte de hauteur.
        relief: ReliefOverride,
        /// Milliers de lumières ombrées (phase 71).
        myriade: MyriadeOverride,
        /// SSAO et SSR en demi-résolution (phase 96).
        half_res_effects: bool,
        /// Lumière précalculée des décors fixes, si la scène en a une.
        baked_light: bool,
    }
);

/// Ce que le rendu a réellement appliqué à la dernière image (lu par l'outil MCP
/// `get_render_settings`). Écrit par le client ou l'éditeur, absent en mode serveur.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct RenderInfo {
    /// Carte graphique (nom, API, type).
    pub gpu: String,
    /// Préréglage choisi par la détection automatique.
    pub detected_quality: String,
    /// Préréglage imposé par l'éditeur à sa vue (outil MCP `set_view_quality`) : `effective`
    /// décrit alors cette vue, pas le jeu.
    pub editor_quality: Option<String>,
    /// Réglages effectifs complets (JSON de `se_render::PostSettings`).
    pub effective: serde_json::Value,
    /// Erreur de résolution des réglages (LUT introuvable…), s'il y en a une.
    pub error: Option<String>,
    /// État de Lueur après la dernière image (outil MCP `get_lueur`) ; `null` sans 3D.
    pub lueur: serde_json::Value,
    /// Phase 104 : état du ray tracing après la dernière image (outil MCP
    /// `get_ray_tracing`) ; `null` sans 3D.
    pub ray_tracing: serde_json::Value,
    /// Profil de la dernière image (phase 91, outil MCP `get_render_profile`) : temps CPU,
    /// temps GPU par passe, objets dessinés et écartés ; `null` sans 3D.
    pub profile: serde_json::Value,
    /// Rythme des images à l'écran (phase 97) : temps entre deux images (médiane, 95ᵉ et
    /// 99ᵉ centiles, saccades), mode de présentation, limite ; `null` hors fenêtre.
    pub cadence: serde_json::Value,
    /// État de Myriade après la dernière image (outil MCP `get_myriade`) ; `null` sans 3D.
    pub myriade: serde_json::Value,
    /// Lumière précalculée après la dernière image : lue ou non, et pourquoi ; `null` sans 3D.
    pub baked_light: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_json_keeps_only_given_fields() {
        let s: RenderSettings =
            serde_json::from_str(r#"{"quality": "high", "bloom": {"intensity": 0.3}}"#).unwrap();
        assert_eq!(s.quality, Some(RenderQuality::High));
        assert_eq!(s.bloom.as_ref().and_then(|b| b.intensity), Some(0.3));
        assert_eq!(s.bloom.as_ref().and_then(|b| b.enabled), None);
        let back = serde_json::to_value(&s).unwrap();
        assert_eq!(
            back,
            serde_json::json!({"quality": "high", "bloom": {"intensity": 0.3}})
        );
    }

    #[test]
    fn unknown_field_is_rejected_with_its_name() {
        let err = serde_json::from_str::<RenderSettings>(r#"{"bloom": {"intensiti": 1}}"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("intensiti"), "{err}");
        let err = serde_json::from_str::<RenderSettings>(r#"{"blom": {}}"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("blom") && err.contains("bloom"), "{err}");
    }

    #[test]
    fn quality_parse_accepts_french() {
        assert_eq!(RenderQuality::parse("moyen"), Some(RenderQuality::Medium));
        assert_eq!(RenderQuality::parse("nope"), None);
    }
}
