//! Aide de l'éditeur : articles courts, cherchés sans accents ni majuscules, affichés dans le
//! panneau « Apprendre » et en bulle à côté de ce qu'ils expliquent.

use crate::placing::fold;

/// Adresse du wiki.
pub const WIKI: &str = "https://github.com/ThomasGJack/SimpleEngine/wiki/";

/// Ce qu'un article propose d'ouvrir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Open {
    /// Un parcours guidé, par son nom.
    Guide(&'static str),
    /// Un exemple, par son identifiant.
    Example(&'static str),
    /// L'assistant « Brancher une IA ».
    Ai,
}

/// Article d'aide.
#[derive(Debug, Clone, Copy)]
pub struct Article {
    /// Nom, pour les bulles ([`article`]).
    pub id: &'static str,
    /// Titre.
    pub title: &'static str,
    /// Autres mots pour le trouver.
    pub words: &'static str,
    /// Explication, en quelques phrases.
    pub text: &'static str,
    /// Page du wiki pour aller plus loin.
    pub page: Option<&'static str>,
    /// Quoi essayer.
    pub open: Option<Open>,
}

const fn a(
    id: &'static str,
    title: &'static str,
    words: &'static str,
    text: &'static str,
    page: &'static str,
    open: Option<Open>,
) -> Article {
    Article {
        id,
        title,
        words,
        text,
        page: Some(page),
        open,
    }
}

/// Tous les articles.
pub const ARTICLES: &[Article] = &[
    a(
        "entite",
        "Une entité, c'est quoi ?",
        "objet créer ajouter carré cube hiérarchie",
        "Une entité est un objet de ton jeu : le héros, une pièce, un arbre, une lumière. Le bouton « Ajouter » en crée une. La liste de toutes les entités est dans la Objets.",
        "Concepts-du-moteur",
        Some(Open::Guide("premier-jeu-2d")),
    ),
    a(
        "composant",
        "Un composant, c'est quoi ?",
        "réglage inspecteur propriété ajouter",
        "Un composant donne une capacité à une entité : Sprite l'affiche, Collider la rend solide, Script lui dit quoi faire. L'Inspecteur montre ceux de l'entité choisie ; « + Ajouter un composant » en ajoute.",
        "Concepts-du-moteur",
        None,
    ),
    a(
        "scene",
        "Une scène, c'est quoi ?",
        "niveau carte écran sescene",
        "Une scène est un niveau, une carte ou un menu : tout ce qui est présent à un moment du jeu. Menu Fichier, « Nouvelle scène… » pour en créer une autre. La scène de départ est celle qui s'ouvre quand on lance le jeu.",
        "Concepts-du-moteur",
        None,
    ),
    a(
        "jouer",
        "Jouer et arrêter",
        "play stop pause lancer essayer tester f5",
        "« Jouer » lance le jeu dans l'éditeur. « Arrêter » le termine et remet la scène comme avant : rien n'est perdu ni cassé. Pendant la partie, place la souris sur la vue pour que le clavier aille au jeu.",
        "Premiers-pas",
        Some(Open::Guide("premier-jeu-2d")),
    ),
    a(
        "deplacer",
        "Déplacer, tourner, agrandir",
        "souris outil position taille rotation gizmo aimant",
        "Fais glisser l'objet dans la vue. Les touches Z, E et R (W, E et R sur un clavier QWERTY) choisissent l'outil : déplacer, tourner, changer la taille. Les objets s'alignent sur une grille ; le réglage est dans la barre d'outils.",
        "Editeur",
        None,
    ),
    a(
        "camera-vue",
        "Se déplacer dans la vue",
        "zoom caméra tourner molette souris perdu cadrer marcher avancer zqsd flèches pavé tactile",
        "En 3D, garde le clic droit enfoncé et avance avec Z, Q, S et D, comme dans un jeu. Glisse dans le vide pour tourner autour de ce que tu montres. En 2D, le clic droit fait glisser la vue. La molette zoome vers la souris. Double-clique sur un objet pour y aller. Perdu ? Maj+F montre toute la scène. Les boutons en haut à droite de la vue font la même chose, pratiques au pavé tactile.",
        "Editeur",
        Some(Open::Guide("monde-3d")),
    ),
    a(
        "annuler",
        "Annuler une erreur",
        "ctrl z retour rétablir défaire bêtise",
        "Ctrl+Z annule, Ctrl+Y rétablit. Cela marche aussi pour ce que fait une IA.",
        "Editeur",
        None,
    ),
    a(
        "enregistrer",
        "Enregistrer son travail",
        "sauvegarder sauver ctrl s perdu fichier",
        "Ctrl+S enregistre la scène. L'éditeur garde aussi une copie de secours régulière et la propose après une coupure.",
        "Editeur",
        None,
    ),
    a(
        "script",
        "Écrire un script",
        "code luau programmer comportement on_tick",
        "Un script dit à un objet ce qu'il doit faire. Choisis l'objet, puis clique sur « Ajouter un script » en bas de l'Inspecteur. Le langage est Luau, facile à lire. Enregistre avec Ctrl+S, puis Play.",
        "Scripts-Luau",
        Some(Open::Example("attrape-etoiles")),
    ),
    a(
        "erreur-script",
        "Mon script a une erreur",
        "rouge console bug marche pas ligne",
        "Ouvre le panneau Messages : le message donne le fichier et la ligne. Corrige, enregistre : le script est rechargé tout de suite, même en pleine partie.",
        "Ca-ne-marche-pas",
        None,
    ),
    a(
        "sprite",
        "Afficher une image",
        "dessin png sprite texture 2d personnage",
        "Copie ton image PNG dans le dossier assets du projet, puis fais-la glisser du panneau Fichiers vers la vue. Elle devient une entité avec un Sprite.",
        "Rendu-2D-et-3D",
        None,
    ),
    a(
        "modele",
        "Ajouter un modèle 3D",
        "glb blender importer 3d mesh objet",
        "Copie un fichier .glb dans le dossier assets, puis fais-le glisser dans la vue. Le panneau Fichiers contient aussi des murs, des meubles et des arbres prêts à poser.",
        "Rendu-2D-et-3D",
        Some(Open::Guide("monde-3d")),
    ),
    a(
        "lumiere",
        "Éclairer une scène",
        "lumière lampe soleil sombre noir ombre pointlight",
        "Dans le panneau Objets, menu « Autres », puis « Lumière ». Place-la et règle sa couleur et son intensité dans l'Inspecteur. Une scène toute noire manque souvent d'un soleil (DirectionalLight).",
        "Rendu-2D-et-3D",
        Some(Open::Guide("monde-3d")),
    ),
    a(
        "collision",
        "Rendre un objet solide",
        "traverser mur sol tomber physique collider rigidbody",
        "Ajoute le composant Collider (2D) ou Collider3d (3D) : on ne le traverse plus. Ajoute aussi RigidBody ou RigidBody3d pour qu'il tombe et soit poussé.",
        "Concepts-du-moteur",
        None,
    ),
    a(
        "donnees",
        "Les réglages de mon objet",
        "data vitesse vie score variable",
        "Le composant Data contient les nombres propres à un objet : vitesse, vie, score. Change-les dans l'Inspecteur, sans toucher au script.",
        "Scripts-Luau",
        Some(Open::Guide("premier-jeu-2d")),
    ),
    a(
        "commandes",
        "Changer les touches",
        "clavier manette bouton input toml touche",
        "Les touches et les boutons de manette du jeu sont dans le fichier input.toml du dossier assets. Une action peut avoir plusieurs touches.",
        "Premiers-pas",
        None,
    ),
    a(
        "menu",
        "Faire un menu ou un score à l'écran",
        "interface hud ui bouton texte barre vie seui",
        "Pour un simple texte : Objets, « Autres », « Texte à l'écran ». Pour un vrai menu, le panneau « Éditeur d'UI » crée des écrans avec des boutons.",
        "Creer-son-jeu-de-zero",
        None,
    ),
    a(
        "plusieurs",
        "Jouer à plusieurs",
        "multijoueur en ligne serveur réseau amis online",
        "Pars du modèle « Arène multijoueur », ou ouvre ton jeu solo et choisis Fichier, « Rendre jouable à plusieurs ». Le bouton « Jouer à plusieurs » ouvre deux fenêtres pour essayer seul.",
        "Multijoueur",
        Some(Open::Guide("jeu-en-ligne")),
    ),
    a(
        "voiture",
        "Faire un jeu de voiture",
        "course circuit piste route conduire moto bateau",
        "Le modèle « Jeu de voiture » contient une course complète. Déplace les objets Point 0, Point 1… pour redessiner le circuit.",
        "Tutoriel-jeu-de-voiture",
        Some(Open::Guide("jeu-de-voiture")),
    ),
    a(
        "compiler",
        "Donner mon jeu à quelqu'un",
        "build exporter compiler partager exe distribuer",
        "« Exporter », puis « Jeu pour ordinateur », prépare un dossier avec ton jeu, à lancer sans SimpleEngine. Fichier, « Ouvrir le dossier du jeu » le montre. « Jeu pour navigateur » fait une version pour navigateur.",
        "Publier-et-vendre-son-jeu",
        None,
    ),
    a(
        "vendre",
        "Vendre mon jeu",
        "licence argent commercial droits royalties steam",
        "Ton jeu est à toi : tu peux le vendre, sans rien devoir à SimpleEngine.",
        "Publier-et-vendre-son-jeu",
        None,
    ),
    a(
        "ia",
        "Brancher une IA",
        "claude codex gemini cursor mcp chatgpt assistant robot connecter",
        "Une IA peut créer des objets, écrire des scripts et essayer le jeu pendant que tu regardes. L'assistant la branche en quelques clics. Tout reste sur ton ordinateur.",
        "Connecter-une-IA",
        Some(Open::Ai),
    ),
    a(
        "ia-demander",
        "Bien demander à une IA",
        "phrase prompt parler idée exemple",
        "Demande une chose à la fois, dis ce que tu veux voir, puis essaie avec « Jouer ». Exemple : « Ajoute trois plateformes qui montent et descendent, puis montre-moi une capture. »",
        "Premier-jeu-avec-l-IA",
        Some(Open::Guide("creer-avec-une-ia")),
    ),
    a(
        "ia-marche-pas",
        "Mon IA ne voit pas SimpleEngine",
        "mcp erreur connexion déconnecté refusé outils",
        "Vérifie que SimpleEngine est ouvert, puis ferme complètement le logiciel d'IA et rouvre-le. Si cela ne suffit pas, l'assistant « Brancher une IA » a un essai qui dit où ça coince.",
        "Connecter-une-IA",
        Some(Open::Ai),
    ),
    a(
        "ia-annuler",
        "Une IA a fait une bêtise",
        "annuler journal ctrl z revenir contrôle",
        "Ctrl+Z annule ses actions comme les tiennes. Le Journal IA montre tout ce qu'elle a fait. Pour lui couper l'accès, retire-la dans l'assistant « Brancher une IA ».",
        "IA-et-MCP",
        Some(Open::Ai),
    ),
    a(
        "panneau-perdu",
        "Un panneau a disparu",
        "fenêtre disposition onglet réinitialiser",
        "Menu Fenêtre pour l'afficher. Menu Affichage, « Réinitialiser la disposition », pour tout remettre en place.",
        "Editeur",
        None,
    ),
    a(
        "chercher",
        "Trouver une commande",
        "palette raccourci ctrl k clavier f1",
        "Ctrl+K ouvre une recherche de toutes les commandes. F1 montre les raccourcis du clavier.",
        "Editeur",
        None,
    ),
    a(
        "noir",
        "Je ne vois rien dans la vue",
        "écran noir vide disparu caméra",
        "Appuie sur F pour montrer toute la scène. En 3D, vérifie qu'il y a une lumière. Dans le jeu, il faut une entité avec une caméra.",
        "Ca-ne-marche-pas",
        None,
    ),
    a(
        "rose",
        "Un objet est rose",
        "image manquante introuvable modèle fichier",
        "Son image ou son modèle est introuvable : le fichier a été déplacé, renommé ou supprimé. Le panneau Messages donne son nom.",
        "Ca-ne-marche-pas",
        None,
    ),
];

/// Article de nom `id`.
#[must_use]
pub fn article(id: &str) -> Option<&'static Article> {
    ARTICLES.iter().find(|a| a.id == id)
}

/// Article qui explique un composant, pour la bulle de l'inspecteur.
#[must_use]
pub fn for_component(name: &str) -> Option<&'static Article> {
    article(match name {
        "Transform" | "Transform3d" => "deplacer",
        "Sprite" => "sprite",
        "Model3d" => "modele",
        "Script" => "script",
        "Data" => "donnees",
        "Collider" | "Collider3d" | "RigidBody" | "RigidBody3d" => "collision",
        "PointLight" | "SpotLight" | "DirectionalLight" => "lumiere",
        "UiLabel" => "menu",
        _ => return None,
    })
}

/// Mots trop courants pour départager les articles.
const COMMON: &[&str] = &[
    "a", "au", "avec", "ca", "ce", "comment", "d", "dans", "de", "des", "du", "en", "est", "et",
    "faire", "je", "l", "la", "le", "les", "ma", "mes", "mon", "n", "ne", "on", "pas", "peut",
    "peux", "pour", "que", "qu", "quoi", "se", "un", "une", "veux", "y",
];

/// Articles qui répondent à `query`, les plus proches d'abord. Requête vide : tous.
#[must_use]
pub fn search(query: &str) -> Vec<&'static Article> {
    let query = fold(query);
    let words: Vec<&str> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !COMMON.contains(w))
        .collect();
    if words.is_empty() {
        return ARTICLES.iter().collect();
    }
    let mut found: Vec<(usize, &Article)> = ARTICLES
        .iter()
        .filter_map(|article| {
            let places = [(article.title, 4), (article.words, 3), (article.text, 1)]
                .map(|(text, weight)| (fold(text), weight));
            let score: usize = words
                .iter()
                .map(|word| {
                    // « lumières » trouve « lumière ».
                    let stem = if word.len() > 3 {
                        word.trim_end_matches(['s', 'x'])
                    } else {
                        word
                    };
                    places
                        .iter()
                        .filter(|(text, _)| {
                            text.split(|c: char| !c.is_alphanumeric())
                                .any(|t| t.starts_with(stem))
                        })
                        .map(|(_, weight)| weight)
                        .max()
                        .unwrap_or(&0)
                })
                .sum();
            (score > 0).then_some((score, article))
        })
        .collect();
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    found.into_iter().map(|(_, article)| article).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn plain_questions_find_the_right_article() {
        for (query, id) in [
            ("comment faire un jeu en ligne", "plusieurs"),
            ("LUMIERES", "lumiere"),
            ("brancher claude", "ia"),
            ("exporter mon jeu", "compiler"),
            ("je traverse le mur", "collision"),
            ("ctrl+z", "annuler"),
            ("écran noir", "noir"),
            ("changer les touches", "commandes"),
        ] {
            let found = search(query);
            assert_eq!(found.first().map(|a| a.id), Some(id), "« {query} »");
        }
        assert!(search("zzzz").is_empty());
        assert_eq!(search("").len(), ARTICLES.len());
    }

    /// Chaque lien mène à une page du wiki, chaque parcours et chaque exemple existe.
    #[test]
    fn every_article_leads_somewhere_real() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for article in ARTICLES {
            assert_eq!(ARTICLES.iter().filter(|a| a.id == article.id).count(), 1);
            if let Some(page) = article.page {
                let file = root.join(format!("docs/wiki/{page}.md"));
                assert!(file.is_file(), "{} : {}", article.id, file.display());
            }
            match article.open {
                Some(Open::Guide(id)) => assert!(super::super::paths::guide(id).is_ok(), "{id}"),
                Some(Open::Example(id)) => {
                    assert!(root.join("examples").join(id).is_dir(), "{id}");
                }
                Some(Open::Ai) | None => {}
            }
        }
    }
}
