//! Noms compréhensibles des composants et de leurs réglages, pour l'inspecteur.
//!
//! Le nom technique (celui des scènes, des scripts et de MCP) reste affiché au survol et marche
//! dans la recherche. Un composant ou un réglage absent d'ici garde son nom, mis en forme.

use crate::icons::Icon;

/// Famille d'un composant, dans l'ordre du menu « Ajouter un composant ».
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Family {
    /// Position, script, données.
    Basics,
    /// Ce qu'on voit.
    Looks,
    /// Lumière et ciel.
    Light,
    /// Chocs et mouvements.
    Physics,
    /// Personnages et animation.
    Characters,
    /// Sons et musique.
    Sound,
    /// Règles du jeu.
    Gameplay,
    /// Véhicules.
    Vehicles,
    /// Nature : eau, feu, vent, plantes.
    Nature,
    /// Jeu en ligne.
    Online,
    /// Le reste.
    Other,
}

impl Family {
    /// Titre de la famille.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Basics => "Bases",
            Self::Looks => "Apparence",
            Self::Light => "Lumière et ciel",
            Self::Physics => "Solidité et chocs",
            Self::Characters => "Personnages",
            Self::Sound => "Son",
            Self::Gameplay => "Règles du jeu",
            Self::Vehicles => "Véhicules",
            Self::Nature => "Nature",
            Self::Online => "Jeu en ligne",
            Self::Other => "Avancé",
        }
    }
}

/// Présentation d'un composant.
#[derive(Debug, Clone, Copy)]
pub struct Named {
    /// Nom du composant dans les scènes.
    pub component: &'static str,
    /// Titre affiché.
    pub title: &'static str,
    /// Icône.
    pub icon: Icon,
    /// Famille.
    pub family: Family,
}

const fn n(component: &'static str, title: &'static str, icon: Icon, family: Family) -> Named {
    Named {
        component,
        title,
        icon,
        family,
    }
}

use Family::{
    Basics, Characters, Gameplay, Light, Looks, Nature, Online, Physics, Sound, Vehicles,
};

/// Composants présentés, les plus utiles d'abord dans chaque famille.
pub const COMPONENTS: &[Named] = &[
    n("Transform", "Position et taille", Icon::Move, Basics),
    n("Transform3d", "Position et taille", Icon::Move, Basics),
    n("Script", "Script", Icon::Code, Basics),
    n("Data", "Réglages du jeu", Icon::Sliders, Basics),
    n("Camera2d", "Caméra", Icon::Camera, Basics),
    n("Camera3d", "Caméra", Icon::Camera, Basics),
    n("PhotoCamera", "Appareil photo", Icon::Camera, Looks),
    n("Sprite", "Image", Icon::Image, Looks),
    n("Model3d", "Modèle 3D", Icon::Cube, Looks),
    n("Material3d", "Matière à l'écran", Icon::Brush, Looks),
    n("RealMaterial", "Matière réelle", Icon::Cube, Looks),
    n("SpriteAnimation", "Animation de l'image", Icon::Film, Looks),
    n("UiLabel", "Texte à l'écran", Icon::Text, Looks),
    n(
        "WorldPanel",
        "Panneau d'interface dans le monde",
        Icon::Window,
        Looks,
    ),
    n("ParticleEmitter", "Particules", Icon::Particles, Looks),
    n("SmokeFire", "Fumée et feu", Icon::Flame, Looks),
    n("Tilemap", "Carte de tuiles", Icon::Square, Looks),
    n("ParallaxLayer", "Décor qui défile", Icon::Image, Looks),
    n("Billboard", "Toujours face à la caméra", Icon::Image, Looks),
    n("Decal3d", "Autocollant", Icon::Image, Looks),
    n("SpriteNormal", "Relief de l'image", Icon::Image, Looks),
    n("SeeThrough", "Visible à travers les murs", Icon::Eye, Looks),
    n("PixelStyle", "Style pixel", Icon::Square, Looks),
    n("RenderStyle", "Style de dessin", Icon::Brush, Looks),
    n("RenderSettings", "Qualité de l'image", Icon::Sliders, Looks),
    n("AdvancedRendering", "Rendu avancé", Icon::Sliders, Looks),
    n("Maille", "Modèle très détaillé", Icon::Cube, Looks),
    n("DirectionalLight", "Soleil", Icon::Sun, Light),
    n("PointLight", "Lampe", Icon::Sun, Light),
    n("Light2d", "Lampe 2D", Icon::Sun, Light),
    n("Lighting2d", "Éclairage 2D", Icon::Sun, Light),
    n("Occluder2d", "Fait de l'ombre", Icon::Square, Light),
    n("Environment", "Ciel et ambiance", Icon::Cloud, Light),
    n("LivingSky", "Ciel vivant et météo", Icon::Cloud, Light),
    n("Weather2d", "Météo 2D", Icon::Cloud, Light),
    n("BakedLighting", "Lumière précalculée", Icon::Sun, Light),
    n("ReflectionProbe", "Reflets de la pièce", Icon::Sun, Light),
    n("Collider", "Solide", Icon::Shield, Physics),
    n("Collider3d", "Solide", Icon::Shield, Physics),
    n("RigidBody", "Poids et chute", Icon::Down, Physics),
    n("RigidBody3d", "Poids et chute", Icon::Down, Physics),
    n(
        "ImposedDrag",
        "Freinage de l'air mesuré",
        Icon::Wind,
        Physics,
    ),
    n("PhysicsTrial", "Essai de physique", Icon::Wrench, Physics),
    n("Joints2d", "Attaches et charnières", Icon::Wrench, Physics),
    n("Joints3d", "Attaches et charnières", Icon::Wrench, Physics),
    n("Breakable", "Peut se casser", Icon::Warning, Physics),
    n("TestBench", "Machine d'essai", Icon::Warning, Physics),
    n("Fissures", "Fissures et usure", Icon::Warning, Physics),
    n("StructurePart", "Porte le bâtiment", Icon::Home, Physics),
    n("SoftBody", "Corps mou", Icon::Drop, Physics),
    n("Cloth", "Tissu", Icon::Wind, Physics),
    n("Clothes", "Vêtements", Icon::Person, Characters),
    n("Ragdoll", "Chute du corps", Icon::Person, Physics),
    n("Magnet", "Aimant", Icon::Magnet, Physics),
    n("Character", "Personnage", Icon::Person, Characters),
    n(
        "CharacterController",
        "Déplacement du personnage",
        Icon::Person,
        Characters,
    ),
    n("Animator", "Animation", Icon::Film, Characters),
    n(
        "AnimGraph",
        "Enchaînement d'animations",
        Icon::Film,
        Characters,
    ),
    n("Allure", "Démarche naturelle", Icon::Person, Characters),
    n("Stride", "Marche réaliste", Icon::Person, Characters),
    n("Hands", "Mains", Icon::Person, Characters),
    n("Burden", "Charge portée", Icon::Down, Characters),
    n(
        "Trek",
        "Trajet (marche, nage, escalade)",
        Icon::Person,
        Characters,
    ),
    n("Gesture", "Geste du corps", Icon::Person, Characters),
    n("Climbable", "On peut y grimper", Icon::Person, Physics),
    n("GaitProbe", "Mesure de la marche", Icon::Person, Characters),
    n("Figure", "Personnage réaliste", Icon::Person, Characters),
    n("ActiveRagdoll", "Équilibre et chute", Icon::Person, Physics),
    n("Flesh", "Chair du corps", Icon::Person, Characters),
    n("BodyStudy", "Vue d'étude du corps", Icon::Eye, Characters),
    n("FootIk", "Pieds posés au sol", Icon::Person, Characters),
    n("BoneSocket", "Accroché à un os", Icon::Plug, Characters),
    n("LipSync", "Lèvres qui parlent", Icon::Person, Characters),
    n("Expression", "Émotions du visage", Icon::Person, Characters),
    n("Npc", "Personnage du jeu", Icon::People, Characters),
    n("Brain", "Mini IA", Icon::Spark, Characters),
    n("TalkNpc", "Dialogue", Icon::Text, Characters),
    n("Senses", "Vue et ouïe", Icon::Eye, Characters),
    n("Perception", "Perception", Icon::Eye, Characters),
    n("NavAgent", "Trouve son chemin", Icon::Route, Characters),
    n("NavWander", "Se promène", Icon::Route, Characters),
    n(
        "NavPress",
        "Personne d'une foule serrée",
        Icon::People,
        Characters,
    ),
    n("NavExit", "Sortie de secours", Icon::Route, Characters),
    n("NavAlarm", "Alarme d'évacuation", Icon::Sound, Characters),
    n("Stroll", "Se promène en rond", Icon::Route, Characters),
    n("AudioEmitter", "Son", Icon::Sound, Sound),
    n("Horn", "Klaxon ou sirène", Icon::Sound, Sound),
    n("AudioListener", "Oreilles du joueur", Icon::Sound, Sound),
    n("MusicTrigger", "Change la musique", Icon::Sound, Sound),
    n("ReverbZone", "Écho", Icon::Sound, Sound),
    n("AudioOccluder", "Étouffe le son", Icon::Sound, Sound),
    n("ContactSound", "Bruit des chocs", Icon::Sound, Sound),
    n("TrackPoint", "Point du circuit", Icon::Move, Gameplay),
    n("Zone", "Zone invisible", Icon::Frame, Gameplay),
    n("Health", "Points de vie", Icon::Shield, Gameplay),
    n("Weapon", "Arme", Icon::Bolt, Gameplay),
    n("Pickup", "À ramasser", Icon::Plus, Gameplay),
    n("Door", "Porte", Icon::Home, Gameplay),
    n("Bag", "Sac", Icon::Folder, Gameplay),
    n("Wallet", "Argent", Icon::Plus, Gameplay),
    n("Shop", "Boutique", Icon::Home, Gameplay),
    n("Creature", "Créature", Icon::Person, Gameplay),
    n(
        "CreatureBody",
        "Créature qui marche",
        Icon::Person,
        Gameplay,
    ),
    n("CreatureWalk", "Où va la créature", Icon::Person, Gameplay),
    n(
        "CreatureLife",
        "État de la créature",
        Icon::Person,
        Gameplay,
    ),
    n(
        "CreaturePose",
        "Pose de la créature",
        Icon::Person,
        Gameplay,
    ),
    n(
        "CreatureSpawner",
        "Fait apparaître des créatures",
        Icon::Plus,
        Gameplay,
    ),
    n("Crop", "Culture", Icon::Tree, Gameplay),
    n("MapMarker", "Repère sur la carte", Icon::Frame, Gameplay),
    n("Grabbable", "Peut être attrapé", Icon::Select, Gameplay),
    n("TyreEffects", "Effets des pneus", Icon::Car, Vehicles),
    n("Vehicle", "Véhicule", Icon::Car, Vehicles),
    n("VehicleAi", "Conduite automatique", Icon::Car, Vehicles),
    n("RaceCar", "Voiture de course", Icon::Car, Vehicles),
    n("RaceGame", "Course", Icon::Car, Vehicles),
    n("Aircraft", "Avion ou hélicoptère", Icon::Wind, Vehicles),
    n("Spaceship", "Vaisseau spatial", Icon::Export, Vehicles),
    n("RailTrack", "Voie ferrée", Icon::Route, Vehicles),
    n("Water", "Étendue d'eau", Icon::Drop, Nature),
    n("Sea", "Mer réelle", Icon::Drop, Nature),
    n("SeaState", "État de la mer", Icon::Drop, Nature),
    n("LiquidTank", "Liquide", Icon::Drop, Nature),
    n("LiquidSource", "Source de liquide", Icon::Drop, Nature),
    n("LiquidSurge", "Crue", Icon::Drop, Nature),
    n("LiquidFlow", "Eau qui coule", Icon::Drop, Nature),
    n("SoilBench", "Banc de sol", Icon::Drop, Nature),
    n("LooseDebris", "Gravats de décor", Icon::Cube, Nature),
    n("LooseGround", "Sable, neige ou boue", Icon::Drop, Nature),
    n("Heat", "Chaleur et feu", Icon::Flame, Nature),
    n("HeatSource", "Source de chaleur", Icon::Flame, Nature),
    n("Electric", "Électricité", Icon::Bolt, Nature),
    n("Wear", "Usure et saleté", Icon::Drop, Nature),
    n("WearSettings", "Réglages de l'usure", Icon::Drop, Nature),
    n("MachinePart", "Pièce de machine", Icon::Rotate, Physics),
    n("Rope", "Corde ou câble", Icon::Route, Physics),
    n("Pulley", "Poulie", Icon::Rotate, Physics),
    n("SuspensionBridge", "Pont suspendu", Icon::Route, Physics),
    n("GasVolume", "Gaz", Icon::Cloud, Nature),
    n("GasBlast", "Explosion", Icon::Flame, Nature),
    n("WindSource", "Souffle de vent", Icon::Wind, Nature),
    n("WindCloth", "Flotte au vent", Icon::Wind, Nature),
    n("GrassField", "Herbe", Icon::Tree, Nature),
    n("Tree", "Arbre", Icon::Tree, Nature),
    n("Vegetation", "Végétation", Icon::Tree, Nature),
    n("Planting", "Plantation", Icon::Tree, Nature),
    n("Flock", "Nuée ou banc", Icon::Spark, Nature),
    n("BeastGait", "Pas d'un animal", Icon::Person, Characters),
    n("ScatterField", "Objets semés", Icon::Particles, Nature),
    n("Player", "Joueur", Icon::Gamepad, Online),
    n("LivingCity", "Ville habitée en ligne", Icon::Home, Online),
    n("NetReach", "Portée en ligne", Icon::People, Online),
    n("NetImportance", "Priorité en ligne", Icon::People, Online),
];

/// Présentation du composant `component`, s'il en a une.
#[must_use]
pub fn component(component: &str) -> Option<&'static Named> {
    COMPONENTS.iter().find(|c| c.component == component)
}

/// Titre d'un composant ; son nom technique découpé en mots s'il n'est pas présenté.
#[must_use]
pub fn title(name: &str) -> String {
    component(name).map_or_else(|| words(name), |c| c.title.to_owned())
}

/// Icône d'un composant.
#[must_use]
pub fn icon(name: &str) -> Icon {
    component(name).map_or(Icon::Sliders, |c| c.icon)
}

/// Famille d'un composant.
#[must_use]
pub fn family(name: &str) -> Family {
    component(name).map_or(Family::Other, |c| c.family)
}

/// Réglages courants : (nom dans la scène, nom affiché).
const FIELDS: &[(&str, &str)] = &[
    ("active", "Actif"),
    ("adaptation", "S'adapte comme"),
    ("ammo", "Munitions"),
    ("angle", "Angle"),
    ("anim", "Animation"),
    ("aperture", "Ouverture (f/)"),
    ("area", "Surface"),
    ("azimuth", "Direction"),
    ("body", "Corps"),
    ("bounce", "Rebond"),
    ("box", "Boîte"),
    ("brightness", "Luminosité"),
    ("cadence", "Pas par minute"),
    ("cast_shadows", "Projette une ombre"),
    ("center", "Centre"),
    ("clip", "Animation"),
    ("color", "Couleur"),
    ("compensation", "Correction (EV)"),
    ("cooldown_ticks", "Attente entre deux coups"),
    ("count", "Nombre"),
    ("current", "Actuel"),
    ("damage", "Dégâts"),
    ("damping", "Freinage"),
    ("defects", "Défauts de l'objectif"),
    ("density", "Densité"),
    ("depth", "Profondeur"),
    ("depth_blur", "Flou du fond"),
    ("direction", "Direction"),
    ("distance", "Distance"),
    ("double_support", "Deux pieds au sol (%)"),
    ("duration", "Durée"),
    ("emissive", "Lumière émise"),
    ("enabled", "Actif"),
    ("exposure", "Exposition"),
    ("far", "Loin"),
    ("fat", "Corpulence"),
    ("fill", "Remplissage"),
    ("filter", "Filtre"),
    ("firm", "Fermeté"),
    ("flight", "Temps en l'air (s)"),
    ("flip_x", "Miroir horizontal"),
    ("flip_y", "Miroir vertical"),
    ("focal", "Focale (mm)"),
    ("focus", "Mise au point (m)"),
    ("focus_at", "Visée dans l'image"),
    ("focus_on", "Objet net"),
    ("force_mean", "Force moyenne (poids)"),
    ("force_peak", "Force la plus forte (poids)"),
    ("fov", "Champ de vision"),
    ("friction", "Frottement"),
    ("good", "Marche bien"),
    ("graph", "Graphe"),
    ("gravity", "Gravité"),
    ("gravity_scale", "Effet de la gravité"),
    ("half_extents", "Demi-taille"),
    ("half_height", "Demi-hauteur"),
    ("health", "Vie"),
    ("height", "Hauteur"),
    ("hidden", "Caché"),
    ("image", "Image"),
    ("intensity", "Intensité"),
    ("iso", "Sensibilité (ISO)"),
    ("jump", "Saut"),
    ("jump_height", "Hauteur de saut (m)"),
    ("kind", "Genre"),
    ("knees", "Genoux en vol (°)"),
    ("layer", "Couche"),
    ("lean", "Se penche"),
    ("length", "Longueur"),
    ("lens", "Objectif"),
    ("life", "Vie"),
    ("lifetime", "Durée de vie"),
    ("linear_velocity", "Vitesse"),
    ("looped", "En boucle"),
    ("looping", "En boucle"),
    ("mass", "Masse"),
    ("material", "Matière"),
    ("max", "Maximum"),
    ("metallic", "Métal"),
    ("min", "Minimum"),
    ("model", "Modèle"),
    ("more", "Autres scripts"),
    ("motion", "Façon de bouger"),
    ("motion_blur", "Flou de mouvement"),
    ("name", "Nom"),
    ("near", "Près"),
    ("noise", "Bruit"),
    ("offset", "Décalage"),
    ("opacity", "Opacité"),
    ("path", "Fichier"),
    ("pitch", "Hauteur du son"),
    ("playing", "En lecture"),
    ("price", "Prix"),
    ("priority", "Priorité"),
    ("problems", "Ce qui cloche"),
    ("radius", "Rayon"),
    ("range", "Portée"),
    ("rate", "Débit"),
    ("receive_shadows", "Reçoit les ombres"),
    ("restitution", "Rebond"),
    ("result", "Mesures"),
    ("role", "Rôle"),
    ("rotation", "Rotation"),
    ("roughness", "Rugosité"),
    ("scale", "Taille"),
    ("sensor", "Détecte sans bloquer"),
    ("shadow_lift", "Éclaircir les zones sombres"),
    ("shadows", "Ombres"),
    ("shape", "Forme"),
    ("shown", "Affiché"),
    ("shutter", "Temps de pose (s)"),
    ("size", "Taille"),
    ("slip_cm", "Glissement (cm)"),
    ("sound", "Son"),
    ("species", "Espèce"),
    ("speed", "Vitesse"),
    ("sprint_speed", "Vitesse de course (× la marche)"),
    ("stance", "Pied au sol (%)"),
    ("strength", "Force"),
    ("stride", "Foulée (m)"),
    ("tag", "Étiquette"),
    ("target", "Cible"),
    ("temperature", "Température"),
    ("text", "Texte"),
    ("texture", "Image"),
    ("time", "Temps"),
    ("tint", "Teinte"),
    ("translation", "Position"),
    ("velocity", "Vitesse"),
    ("view", "Vue"),
    ("view_height", "Hauteur vue"),
    ("visible", "Visible"),
    ("volume", "Volume"),
    ("wall", "Épaisseur des parois"),
    ("weight", "Poids"),
    ("width", "Largeur"),
    ("z", "Devant ou derrière"),
    ("z_index", "Devant ou derrière"),
];

/// Nom affiché du réglage `key`.
#[must_use]
pub fn field(key: &str) -> String {
    FIELDS
        .binary_search_by_key(&key, |(k, _)| k)
        .map_or_else(|_| words(key), |i| FIELDS[i].1.to_owned())
}

/// « max_fall_speed » et « MaxFallSpeed » deviennent « Max fall speed ».
fn words(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    let mut before = ' ';
    for c in name.chars() {
        if c == '_' {
            out.push(' ');
        } else if c.is_uppercase() && before.is_lowercase() {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else if out.is_empty() {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        before = c;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_sorted_and_names_are_unique() {
        assert!(FIELDS.windows(2).all(|w| w[0].0 < w[1].0));
        let mut seen = std::collections::BTreeSet::new();
        for c in COMPONENTS {
            assert!(seen.insert(c.component), "{} en double", c.component);
        }
    }

    #[test]
    fn unknown_names_stay_readable() {
        assert_eq!(field("roughness"), "Rugosité");
        assert_eq!(field("max_fall_speed"), "Max fall speed");
        assert_eq!(title("NavObstacle"), "Nav obstacle");
        assert_eq!(title("Collider3d"), "Solide");
    }
}
