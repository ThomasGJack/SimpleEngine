//! Ce que l'appelant demande d'afficher : instances, poses et description de l'image.

use super::*;
use crate::{LightScale, REAL_DAYLIGHT};

/// Identifiant d'un modèle chargé dans un [`Renderer3d`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModelId(pub u32);

/// Une occurrence d'un modèle dans le monde.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelInstance {
    /// Modèle à dessiner.
    pub model: ModelId,
    /// Placement (modèle → monde).
    pub transform: Mat4,
    /// Teinte RGBA multipliée à la couleur des matériaux.
    pub tint: [f32; 4],
    /// Pose d'animation (modèles à squelette) ; `None` = pose de repos.
    pub pose: Option<AnimationPose>,
    /// Matrices d'os déjà calculées (mélanges, IK, ragdoll… phase 31) : `[début, nombre]`
    /// dans [`Frame3d::joint_palette`]. Prioritaires sur [`Self::pose`] quand le nombre égale
    /// [`Skeleton::joint_count`].
    pub joints: Option<[u32; 2]>,
    /// Matériau qui remplace ceux du modèle (phase 23) ; `None` = matériaux du modèle.
    pub material: Option<MaterialOverride>,
    /// Poids des blend shapes (phase 32) : `[début, nombre]` dans [`Frame3d::morph_weights`],
    /// dans l'ordre de [`Renderer3d::morph_names`] ; ignoré si le nombre diffère. `None` = 0.
    pub morph_weights: Option<[u32; 2]>,
    /// Phase 181 : chair déformée. Demande [`Self::joints`] ; `None` = peau au repos.
    pub flesh: Option<FleshCells>,
    /// Phase 193 : place de l'aspect de la peau, des yeux et des cheveux dans
    /// [`Frame3d::living`] ; `None` = aspect par défaut. Sans effet sous [`Self::material`].
    pub living: Option<u32>,
}

/// Phase 181 : chair d'un personnage, rangée dans [`Frame3d::flesh`] par
/// `se_anim::flesh::FleshBody::pack`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FleshCells {
    /// Première matrice.
    pub start: u32,
    /// Nombre de matrices.
    pub count: u32,
    /// Ce que montre la peau.
    pub look: FleshLook,
    /// Change dès que la chair ou les os changent, et n'est jamais le même pour deux corps : une
    /// peau déjà calculée est reprise telle quelle. 0 : inconnue, calculée dans chaque passe.
    /// Sans matrice (`count` à 0), elle suit les os seuls et garde l'ombre d'un corps immobile.
    pub key: u64,
}

/// Aspect de la peau d'un [`FleshCells`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FleshLook {
    /// La peau et ses matériaux.
    #[default]
    Skin,
    /// Carte de déformation : teintée du bleu (0) au rouge (35 mm et plus).
    Strain,
    /// Rien : une vue d'étude dessine le corps à sa place.
    Hidden,
}

impl FleshCells {
    /// Peau ordinaire, `count` matrices à partir de `start`.
    #[must_use]
    pub fn new(start: u32, count: u32) -> Self {
        Self {
            start,
            count,
            look: FleshLook::Skin,
            key: 0,
        }
    }
}

impl FleshLook {
    /// Bits de poids fort ajoutés à la place des cellules (`flesh.wgsl`).
    pub(super) fn bits(self) -> u32 {
        match self {
            Self::Skin => 0,
            Self::Strain => 1 << 31,
            Self::Hidden => 1 << 30,
        }
    }
}

impl ModelInstance {
    /// Clé d'une peau que toutes les passes peuvent partager, 0 sinon.
    pub(super) fn skin_key(&self) -> u64 {
        match self.flesh {
            Some(f) if f.count > 0 => self.still_key(),
            _ => 0,
        }
    }

    /// Clé qui ne change pas tant que la peau reste la même, chair visible ou non ; 0 si rien ne
    /// le dit.
    pub(super) fn still_key(&self) -> u64 {
        match self.flesh.filter(|f| f.look == FleshLook::Skin) {
            Some(f) if self.joints.is_some() && self.morph_weights.is_none() => f.key,
            _ => 0,
        }
    }

    /// Place vide d'une liste : rien n'est dessiné, et les objets suivants gardent leur place.
    pub const ABSENT: Self = Self {
        model: ModelId(u32::MAX),
        transform: Mat4::IDENTITY,
        tint: [1.0; 4],
        pose: None,
        joints: None,
        material: None,
        morph_weights: None,
        flesh: None,
        living: None,
    };

    /// Dessinée avec les objets transparents : par son matériau, ou par l'alpha de sa teinte. Parmi
    /// les opaques, elle montrerait le fond de l'image au lieu de ce qui est derrière elle.
    #[must_use]
    pub fn is_transparent(&self) -> bool {
        self.tint[3] < MaterialOverride::SOLID
            || (self.material.as_ref()).is_some_and(MaterialOverride::is_transparent)
    }

    /// Part de chaque couleur laissée par une face ; `None` : opaque.
    pub(super) fn let_through(&self) -> Option<[f32; 3]> {
        let plain = MaterialOverride::default();
        self.material
            .as_ref()
            .unwrap_or(&plain)
            .let_through(self.tint)
    }

    /// Place vide ([`Self::ABSENT`]).
    #[must_use]
    pub fn is_absent(&self) -> bool {
        self.model == Self::ABSENT.model
    }

    /// Instance sans teinte, en pose de repos.
    #[must_use]
    pub fn new(model: ModelId, transform: Mat4) -> Self {
        Self {
            model,
            transform,
            tint: [1.0; 4],
            pose: None,
            joints: None,
            material: None,
            morph_weights: None,
            flesh: None,
            living: None,
        }
    }
}

/// Instant d'un clip d'animation à afficher.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationPose {
    /// Indice du clip (voir [`Renderer3d::clip_index`]) ; `None` = pose de repos.
    pub clip: Option<usize>,
    /// Temps dans le clip, en secondes.
    pub time: f32,
    /// Rejoue en boucle (sinon reste sur la dernière image).
    pub looping: bool,
}

/// Phase 84 : image d'un œil d'un rendu stéréo (casque VR). Les deux yeux sont dessinés
/// l'un après l'autre par le même [`Renderer3d`], chacun dans son propre lot de commandes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StereoEye {
    /// Caméra commune aux deux yeux (milieu des yeux, champ englobant) : les ombres et
    /// Lueur la suivent, donc elles sont identiques dans les deux yeux.
    pub center: Camera3d,
    /// Second œil : garde l'éclairage global calculé pour le premier.
    pub second: bool,
}

/// Tout ce qu'il faut pour dessiner une image 3D.
#[derive(Debug, Clone)]
pub struct Frame3d<'a> {
    /// Point de vue.
    pub camera: Camera3d,
    /// Phase 113 : point du monde d'où sont mesurées toutes les positions de l'image, en
    /// multiples de [`crate::ORIGIN_STEP`] sur X et Z (et sur Y au-dessus de 8 km). Il suit la caméra loin du centre du
    /// monde, où un nombre à 32 bits n'est plus assez fin. Voir [`crate::render_origin`].
    pub origin: DVec3,
    /// Soleil + ambiante.
    pub light: DirectionalLight,
    /// Objets à dessiner.
    pub instances: &'a [ModelInstance],
    /// Ce qui n'a pas bougé dans `instances` : `Some((&liste).into())` si elles viennent d'une
    /// [`InstanceList`](super::InstanceList), et seuls les objets changés sont relus. `None` : tous
    /// le sont. L'image est la même.
    pub unchanged: Option<super::Unchanged<'a>>,
    /// Couleur du fond (ciel), RGBA linéaire. Ignorée si `sky` est donné.
    pub clear_color: [f64; 4],
    /// Phase 186 : lumière d'un blanc dessiné sans éclairage (aplats, étiquettes,
    /// particules) : il reste lisible à toute heure. 1 à l'échelle d'origine.
    pub drawn_light: f32,
    /// Réglages HDR et post-traitement (phase 19).
    pub post: PostSettings,
    /// Temps écoulé depuis l'image précédente, en secondes (exposition auto, flou).
    pub dt: f32,
    /// `true` si cette image suit la précédente (fenêtre) : TAA, flou de mouvement et
    /// adaptation de l'exposition utilisent l'historique. `false` pour une capture isolée.
    pub continuous: bool,
    /// Matrices d'os calculées hors du moteur de rendu, désignées par
    /// [`ModelInstance::joints`].
    pub joint_palette: &'a [Mat4],
    /// Chair des personnages (phase 181), désignée par [`ModelInstance::flesh`].
    pub flesh: &'a [Mat4],
    /// Personnages de foule (phase 33) : animation sur GPU, LOD, imposteurs ; voir
    /// [`Renderer3d::load_crowd_model`].
    pub crowd: &'a [CrowdAgent],
    /// Oiseaux et poissons des nuées et des bancs (phase 199), espèce par espèce. Dessinés en un
    /// lot : ni ombre portée, ni reflet par rayons.
    pub swarms: &'a [crate::three::swarm::SwarmBody],
    /// Poids de blend shapes désignés par [`ModelInstance::morph_weights`].
    pub morph_weights: &'a [f32],
    /// Peaux, yeux et cheveux désignés par [`ModelInstance::living`] (phase 193).
    pub living: &'a [LivingLook],
    /// Ciel physique, nuages, brouillard, pluie / neige, vent et saison (phase 22).
    pub sky: Option<Sky>,
    /// Nuages du ciel vivant (phase 159), avec un `sky` dont `living` est vrai.
    pub clouds: Option<&'a CloudScene>,
    /// Vent local autour de la caméra (phase 158) ; `None` : celui du ciel, partout le même.
    pub wind_map: Option<&'a WindMap>,
    /// Étendues d'eau ou d'un autre liquide.
    pub water: &'a [WaterSurface],
    /// Cuves, verres et aquariums (phase 153).
    pub tanks: &'a [TankSurface],
    /// Zones d'herbe dense (dessinées seulement avec un `sky`).
    pub grass: &'a [GrassPatch],
    /// Temps en secondes (particules, shaders animés, grain).
    pub time: f32,
    /// Émetteurs de particules (phase 23).
    pub particles: &'a [ParticleSystem],
    /// Fumée et feu volumétriques (phase 123) : les [`MAX_VOLUMES`] plus proches.
    ///
    /// [`MAX_VOLUMES`]: crate::three::MAX_VOLUMES
    pub volumes: &'a [VolumeSystem],
    /// Décor que la fumée contourne et sur lequel les particules rebondissent (phase 123).
    pub obstacles: &'a [Obstacle],
    /// Relief du sol autour de chaque effet (phase 123).
    pub grounds: &'a [GroundPatch],
    /// Décals projetés (phase 23).
    pub decals: &'a [DecalInstance],
    /// Style de l'image (phase 23).
    pub style: StyleSettings,
    /// Phase 24 : rendu à résolution réduite puis agrandi (FSR 1). Désactivé par défaut.
    pub upscaling: Upscaling,
    /// Phase 24 : ombres du soleil ray tracées (ignoré sur un GPU sans ray tracing).
    pub ray_traced_shadows: bool,
    /// Lumières ponctuelles (phase 20) : les [`MAX_POINT_LIGHTS`] plus importantes sont utilisées,
    /// les [`MAX_SHADOWED_POINT_LIGHTS`] premières avec `shadows` projettent des ombres.
    pub point_lights: &'a [PointLight],
    /// Lumière précalculée du décor immobile. Lue si [`PostSettings::baked_light`] le veut et si
    /// la lumière de l'image est celle du calcul.
    pub baked: Option<&'a crate::three::BakedLight>,
    /// Position de la sonde de réflexion (phase 20) ; `None` : au centre de la scène.
    pub reflection_probe: Option<ReflectionProbe>,
    /// Phase 124 : objets de `instances` qui bougent ou s'animent, avec une identité stable.
    /// L'anticrénelage temporel et le flou de mouvement les suivent ; sans eux, ils
    /// laisseraient une traînée. Utile seulement en images continues.
    pub movers: &'a [Mover],
    /// Phase 144 : écrans d'interface placés dans la scène.
    pub panels: &'a [crate::three::Panel3d],
    /// Phase 84 : œil d'un rendu stéréo (`None` : image ordinaire).
    pub stereo: Option<StereoEye>,
}

impl<'a> Frame3d<'a> {
    /// Chair de `instance`, si elle en a une.
    pub(super) fn flesh(&self, instance: &ModelInstance) -> Option<(&'a [Mat4], FleshLook)> {
        let f = instance.flesh.filter(|f| f.count > 0)?;
        let cells = (self.flesh).get(f.start as usize..f.start as usize + f.count as usize)?;
        Some((cells, f.look))
    }

    /// Aspect vivant demandé par l'instance.
    pub(super) fn living_look(&self, instance: &ModelInstance) -> Option<&'a LivingLook> {
        self.living.get(instance.living? as usize)
    }

    /// Caméra que suivent les effets communs à toute l'image (ombres du soleil, Lueur) :
    /// celle du milieu des yeux en stéréo, sinon la caméra.
    pub(in crate::three) fn shared_camera(&self) -> &Camera3d {
        self.stereo.as_ref().map_or(&self.camera, |s| &s.center)
    }

    /// Phase 186 : la même image à l'échelle de lumière de ses réglages. À la vraie échelle, le
    /// soleil, le ciel et le fond sont ramenés à l'unité des lampes ; le reste ne change pas.
    #[must_use]
    pub fn in_light_scale(mut self) -> Self {
        if self.post.light_scale == LightScale::Classic {
            return self;
        }
        if let Some(sky) = &mut self.sky {
            sky.daylight = REAL_DAYLIGHT;
            self.light = sky.light();
            self.drawn_light = sky.scale();
        } else if self.light.intensity > 0.0 {
            self.light.intensity *= REAL_DAYLIGHT;
            self.light.ambient *= REAL_DAYLIGHT;
            let [r, g, b, a] = self.clear_color;
            let day = f64::from(REAL_DAYLIGHT);
            self.clear_color = [r * day, g * day, b * day, a];
            self.drawn_light = REAL_DAYLIGHT;
        }
        self
    }

    /// Image avec la lumière et le fond par défaut.
    #[must_use]
    pub fn new(camera: Camera3d, instances: &'a [ModelInstance]) -> Self {
        Self {
            camera,
            origin: DVec3::ZERO,
            light: DirectionalLight::default(),
            instances,
            unchanged: None,
            clear_color: [0.32, 0.45, 0.62, 1.0],
            drawn_light: 1.0,
            post: PostSettings::default(),
            dt: 1.0 / 60.0,
            continuous: false,
            joint_palette: &[],
            flesh: &[],
            living: &[],
            crowd: &[],
            swarms: &[],
            morph_weights: &[],
            sky: None,
            clouds: None,
            wind_map: None,
            water: &[],
            tanks: &[],
            grass: &[],
            time: 0.0,
            particles: &[],
            volumes: &[],
            obstacles: &[],
            grounds: &[],
            decals: &[],
            style: StyleSettings::default(),
            upscaling: Upscaling::default(),
            ray_traced_shadows: false,
            point_lights: &[],
            baked: None,
            reflection_probe: None,
            panels: &[],
            stereo: None,
            movers: &[],
        }
    }
}
