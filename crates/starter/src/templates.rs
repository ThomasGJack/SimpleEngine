//! Modèles de projet embarqués dans l'exécutable.
//!
//! Chaque modèle est un vrai projet, rangé dans `templates/<id>/`. Les images, sons et modèles
//! 3D déjà présents dans `assets/` ne sont pas recopiés dans le dépôt : la liste ci-dessous
//! les prend à leur place. Un test vérifie que tous les fichiers de `templates/` y figurent.

use crate::StarterError;

/// Un fichier d'un modèle.
#[derive(Debug, Clone, Copy)]
pub struct TemplateFile {
    /// Chemin relatif au dossier du projet.
    pub path: &'static str,
    /// Contenu.
    pub content: &'static [u8],
}

/// Modèle de projet.
#[derive(Debug, Clone, Copy)]
pub struct Template {
    /// Identifiant (`plateforme-2d`), utilisé par l'outil MCP `create_project`.
    pub id: &'static str,
    /// Titre affiché.
    pub title: &'static str,
    /// Description en une ou deux phrases.
    pub summary: &'static str,
    /// Scène ouverte au démarrage, relative aux assets.
    pub start_scene: &'static str,
    /// Filtrage 2D du projet.
    pub filter: &'static str,
    /// Sections ajoutées au `.seproj`.
    pub(crate) extra: &'static str,
    /// Image du jeu (PNG 480 × 270), pour les écrans qui présentent les modèles.
    pub preview: &'static [u8],
    /// Fichiers copiés dans le projet.
    pub files: &'static [TemplateFile],
    /// Fichiers calculés à la création, d'après le nom du projet : chemins relatifs aux
    /// assets, contenus. Pour un modèle trop lourd à embarquer.
    pub generate: Option<Generate>,
}

/// Calcule les fichiers d'un modèle pour le projet nommé.
pub type Generate = fn(&str) -> Result<Vec<(String, Vec<u8>)>, String>;

/// Fichier propre au modèle.
macro_rules! own {
    ($template:literal, $path:literal) => {
        TemplateFile {
            path: $path,
            content: include_bytes!(concat!("../templates/", $template, "/", $path)),
        }
    };
}

/// Fichier pris dans les assets du moteur.
macro_rules! shared {
    ($path:literal, $asset:literal) => {
        TemplateFile {
            path: $path,
            content: include_bytes!(concat!("../../../assets/", $asset)),
        }
    };
}

const PLATEFORME_2D: Template = Template {
    id: "plateforme-2d",
    title: "Jeu de plateforme 2D",
    summary: "Un héros court, saute et ramasse des pièces jusqu'au drapeau. Le plus simple pour commencer.",
    start_scene: "scenes/niveau1.sescene",
    filter: "nearest",
    extra: "",
    preview: include_bytes!("../templates/plateforme-2d/apercu.png"),
    files: &[
        own!("plateforme-2d", "assets/images/drapeau.png"),
        own!("plateforme-2d", "assets/images/drapeau.sesprite"),
        own!("plateforme-2d", "assets/images/pics.png"),
        own!("plateforme-2d", "assets/images/pics.sesprite"),
        own!("plateforme-2d", "assets/images/piece.png"),
        own!("plateforme-2d", "assets/images/piece.sesprite"),
        own!("plateforme-2d", "assets/images/plateforme.png"),
        own!("plateforme-2d", "assets/images/plateforme.sesprite"),
        own!("plateforme-2d", "assets/images/sol.png"),
        own!("plateforme-2d", "assets/images/sol.sesprite"),
        own!("plateforme-2d", "assets/input.toml"),
        own!("plateforme-2d", "assets/scenes/niveau1.sescene"),
        own!("plateforme-2d", "assets/scripts/drapeau.luau"),
        own!("plateforme-2d", "assets/scripts/heros.luau"),
        own!("plateforme-2d", "assets/scripts/partie.luau"),
        own!("plateforme-2d", "assets/scripts/pics.luau"),
        own!("plateforme-2d", "assets/scripts/piece.luau"),
        shared!("assets/audio/choc.ogg", "audio/wall.ogg"),
        shared!("assets/audio/piece.ogg", "audio/score.ogg"),
        shared!("assets/audio/saut.ogg", "audio/bounce.ogg"),
        shared!("assets/audio/victoire.ogg", "audio/ui_accept.ogg"),
        shared!("assets/images/arbre.png", "2d/arbre.png"),
        shared!("assets/images/caisse.png", "2d/caisse.png"),
        shared!("assets/images/ciel.png", "2d/ciel.png"),
        shared!("assets/images/collines.png", "2d/collines.png"),
        shared!("assets/images/heros.png", "2d/heros.png"),
        shared!("assets/images/montagnes.png", "2d/montagnes.png"),
    ],
    generate: None,
};

const VIDE: Template = Template {
    id: "vide",
    title: "Projet vide",
    summary: "Une caméra et les touches habituelles, rien d'autre : pour partir de sa propre idée.",
    start_scene: "scenes/jeu.sescene",
    filter: "nearest",
    extra: "",
    preview: include_bytes!("../templates/vide/apercu.png"),
    files: &[
        own!("vide", "assets/input.toml"),
        own!("vide", "assets/scenes/jeu.sescene"),
    ],
    generate: None,
};

const COLLECTE_3D: Template = Template {
    id: "collecte-3d",
    title: "Aventure 3D",
    summary: "Un personnage animé explore une île, pousse des caisses et ramasse des cristaux.",
    start_scene: "scenes/ile.sescene",
    filter: "linear",
    extra: "",
    preview: include_bytes!("../templates/collecte-3d/apercu.png"),
    files: &[
        own!("collecte-3d", "assets/input.toml"),
        own!("collecte-3d", "assets/scenes/ile.sescene"),
        own!("collecte-3d", "assets/scripts/cristal.luau"),
        own!("collecte-3d", "assets/scripts/heros.luau"),
        own!("collecte-3d", "assets/scripts/partie.luau"),
        shared!("assets/audio/cristal.ogg", "audio/score.ogg"),
        shared!("assets/audio/saut.ogg", "audio/bounce.ogg"),
        shared!("assets/audio/victoire.ogg", "audio/ui_accept.ogg"),
        shared!("assets/models/personnage.glb", "models/personnage.glb"),
    ],
    generate: None,
};

const ARENE_MULTIJOUEUR: Template = Template {
    id: "arene-multijoueur",
    title: "Arène multijoueur",
    summary: "Plusieurs joueurs en ligne se disputent des pièces. Le serveur tient les scores.",
    start_scene: "scenes/arene.sescene",
    filter: "nearest",
    extra: r#"# Images utilisées par le serveur seulement : gardées dans le jeu compilé.
[pipeline]
keep = ["images/joueur.png"]

# Partie en ligne : réglages du serveur (dans assets/) et adresse d'un serveur à vous.
# friends : le jeu compilé s'ouvre sur « Inviter des amis » ou « Rejoindre avec un code ».
[multiplayer]
server = "serveur.seserver"
address = "127.0.0.1:5000"
friends = true
"#,
    preview: include_bytes!("../templates/arene-multijoueur/apercu.png"),
    files: &[
        own!("arene-multijoueur", "assets/images/piece.png"),
        own!("arene-multijoueur", "assets/images/piece.sesprite"),
        own!("arene-multijoueur", "assets/images/terrain.png"),
        own!("arene-multijoueur", "assets/resources/arene/arene.seres"),
        own!(
            "arene-multijoueur",
            "assets/resources/arene/server/main.luau"
        ),
        own!("arene-multijoueur", "assets/scenes/arene.sescene"),
        own!("arene-multijoueur", "assets/serveur.seserver"),
        shared!("assets/images/joueur.png", "net/player_16.png"),
        shared!("assets/images/rocher.png", "net/rock_16.png"),
    ],
    generate: None,
};

/// Phase 171 : circuit, décor, voitures, sons et écrans sont produits par `se_race`, comme
/// avec l'outil MCP `race_create`.
#[cfg(feature = "course")]
const JEU_DE_VOITURE: Template = Template {
    id: "jeu-de-voiture",
    title: "Jeu de voiture",
    summary: "Huit voitures, une île, trois tours : menu, adversaires, classement et partie en ligne. Tout se change en le demandant à l'IA.",
    start_scene: se_race::project::SCENE_FILE,
    filter: "linear",
    extra: se_race::project::SECTIONS,
    preview: include_bytes!("../templates/jeu-de-voiture/apercu.png"),
    files: &[],
    generate: Some(|name| {
        let mut brief = se_race::brief::Brief::from_text("course de 8 voitures sur une île");
        name.clone_into(&mut brief.game.title);
        let project = se_race::project::build_project(&brief).map_err(|e| e.to_string())?;
        Ok([project.files, project.scene.files].concat())
    }),
};

/// Tous les modèles : les jeux, du plus simple au plus avancé, puis le projet vide.
#[cfg(not(feature = "course"))]
pub const TEMPLATES: [Template; 4] = [PLATEFORME_2D, COLLECTE_3D, ARENE_MULTIJOUEUR, VIDE];
/// Tous les modèles : les jeux, du plus simple au plus avancé, puis le projet vide.
#[cfg(feature = "course")]
pub const TEMPLATES: [Template; 5] = [
    PLATEFORME_2D,
    COLLECTE_3D,
    JEU_DE_VOITURE,
    ARENE_MULTIJOUEUR,
    VIDE,
];

/// Modèle d'identifiant `id`.
///
/// # Errors
/// [`StarterError::UnknownTemplate`], avec la liste des modèles.
pub fn template(id: &str) -> Result<&'static Template, StarterError> {
    TEMPLATES
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| StarterError::UnknownTemplate {
            name: id.to_owned(),
            known: TEMPLATES.map(|t| t.id).join(", "),
        })
}
