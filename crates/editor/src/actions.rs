//! Phase 42 : registre des actions de l'éditeur et de l'outil MCP qui fait la même chose.
//!
//! Règle : **chaque action de l'éditeur a son outil MCP**, pour que l'IA puisse tout faire
//! sans l'utilisateur. Le test `tests/mcp_coverage.rs` :
//!
//! 1. trouve tout seul les boutons du code de l'éditeur (`button("…")`, `small_button`,
//!    `Button::new`, `accent_button`, `toggle_value`, boutons à icône de `fx`) et exige une entrée ici pour chacun ;
//! 2. vérifie que chaque outil cité existe vraiment (outils `se_mcp` + outils de l'éditeur) ;
//! 3. exige 100 % de couverture : seules les préférences d'affichage personnelles et les
//!    réglages de sécurité de l'IA elle-même peuvent être [`Mcp::UiOnly`].
//!
//! Ajouter un bouton à l'éditeur = ajouter sa ligne ici (et son outil s'il n'existe pas).

/// Équivalent MCP d'une action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mcp {
    /// Outil(s) MCP qui font la même chose.
    Tools(&'static [&'static str]),
    /// Pas d'outil, volontairement : la raison.
    UiOnly(&'static str),
}

/// Une action de l'éditeur.
#[derive(Debug, Clone, Copy)]
pub struct EditorAction {
    /// Texte du bouton (avant le raccourci), ou description pour une action sans bouton
    /// littéral (glisser, double-clic, libellé calculé).
    pub label: &'static str,
    /// Où elle se trouve.
    pub place: &'static str,
    /// Outil MCP équivalent.
    pub mcp: Mcp,
}

const fn tools(names: &'static [&'static str]) -> Mcp {
    Mcp::Tools(names)
}

/// Toutes les actions de l'éditeur.
pub const EDITOR_ACTIONS: &[EditorAction] = &[
    // Visage (phase 200)
    EditorAction {
        label: "Dire",
        place: "Inspecteur, section Visage",
        mcp: tools(&["lipsync_say"]),
    },
    EditorAction {
        label: "Tout relâcher",
        place: "Inspecteur, section Visage",
        mcp: tools(&["face_feel", "face_muscles"]),
    },
    // Créatures (phase 177)
    EditorAction {
        label: "Effacer le dernier trait",
        place: "Créatures",
        mcp: tools(&["creature_create"]),
    },
    EditorAction {
        label: "Tout effacer",
        place: "Créatures",
        mcp: tools(&["creature_create"]),
    },
    EditorAction {
        label: "Arrêter la leçon",
        place: "Créatures",
        mcp: tools(&["creature_train"]),
    },
    EditorAction {
        label: "Examiner",
        place: "Créatures",
        mcp: tools(&["creature_train"]),
    },
    EditorAction {
        label: "Tout droit",
        place: "Créatures",
        mcp: tools(&["creature_order"]),
    },
    EditorAction {
        label: "Venir ici",
        place: "Créatures",
        mcp: tools(&["creature_order"]),
    },
    EditorAction {
        label: "S'arrêter",
        place: "Créatures",
        mcp: tools(&["creature_order"]),
    },
    EditorAction {
        label: "Bousculer",
        place: "Créatures",
        mcp: tools(&["creature_push"]),
    },
    // Écran d'accueil (phase 108)
    EditorAction {
        label: "Nouveau projet ou ouvrir…",
        place: "Fichier",
        mcp: tools(&["list_project_templates", "list_projects", "list_examples"]),
    },
    EditorAction {
        label: "Créer le projet",
        place: "Écran d'accueil",
        mcp: tools(&["create_project"]),
    },
    EditorAction {
        label: "Parcourir…",
        place: "Écran d'accueil (dossier du nouveau projet)",
        mcp: tools(&["create_project"]),
    },
    EditorAction {
        label: "Ouvrir un projet…",
        place: "Écran d'accueil",
        mcp: tools(&["open_project"]),
    },
    EditorAction {
        label: "(clic) ouvrir un projet récent",
        place: "Écran d'accueil",
        mcp: tools(&["list_projects", "open_project"]),
    },
    EditorAction {
        label: "(clic) ouvrir un exemple",
        place: "Écran d'accueil",
        mcp: tools(&["list_examples", "open_example"]),
    },
    EditorAction {
        label: "Revenir au projet",
        // Sur l'accueil, il ne fait que fermer l'écran.
        place: "Écran d'accueil, Bugs signalés",
        mcp: tools(&["team_bug_open"]),
    },
    // Tutoriel (phase 109)
    EditorAction {
        label: "Commencer le tutoriel",
        place: "Écran d'accueil, Aide",
        mcp: tools(&["tutorial_start"]),
    },
    EditorAction {
        label: "Reprendre le tutoriel",
        place: "Écran d'accueil, Aide",
        mcp: tools(&["tutorial_start"]),
    },
    EditorAction {
        label: "Passer cette étape",
        place: "Tutoriel",
        mcp: tools(&["tutorial_skip"]),
    },
    EditorAction {
        label: "Quitter le tutoriel",
        place: "Tutoriel",
        mcp: tools(&["tutorial_stop"]),
    },
    EditorAction {
        label: "Lancer le jeu compilé",
        place: "Fin du tutoriel",
        mcp: tools(&["run_built_game"]),
    },
    EditorAction {
        label: "Ajouter un script",
        place: "Inspecteur",
        mcp: tools(&["add_script"]),
    },
    EditorAction {
        label: "Ajouter un autre script",
        place: "Inspecteur",
        mcp: tools(&["add_script"]),
    },
    // Guides et aide
    EditorAction {
        label: "Quitter le parcours",
        place: "Parcours guidé",
        mcp: tools(&["tutorial_stop"]),
    },
    EditorAction {
        label: "Terminer",
        place: "Fin d'un parcours guidé",
        mcp: tools(&["tutorial_stop"]),
    },
    EditorAction {
        label: "(clic) commencer un parcours guidé",
        place: "Écran d'accueil, Apprendre",
        mcp: tools(&["tutorial_start"]),
    },
    EditorAction {
        label: "Faire le parcours",
        place: "Apprendre",
        mcp: tools(&["tutorial_start"]),
    },
    EditorAction {
        label: "Ouvrir l'exemple",
        place: "Apprendre",
        mcp: tools(&["open_example"]),
    },
    EditorAction {
        label: "Apprendre et chercher de l'aide",
        place: "Aide",
        mcp: tools(&["search_help"]),
    },
    EditorAction {
        label: "Toute l'aide",
        place: "Apprendre",
        mcp: tools(&["search_help"]),
    },
    EditorAction {
        label: "?",
        place: "Inspecteur (aide sur un composant)",
        mcp: tools(&["search_help"]),
    },
    EditorAction {
        label: "Fermer l'aide",
        place: "Apprendre",
        mcp: Mcp::UiOnly("disposition : ferme le panneau d'aide"),
    },
    EditorAction {
        label: "Brancher une IA…",
        place: "Aide",
        mcp: Mcp::UiOnly("sécurité : seul l'utilisateur donne accès à un logiciel d'IA"),
    },
    EditorAction {
        label: "Ouvrir l'assistant",
        place: "Apprendre",
        mcp: Mcp::UiOnly("sécurité : seul l'utilisateur donne accès à un logiciel d'IA"),
    },
    EditorAction {
        label: "Autoriser les IA",
        place: "Brancher une IA",
        mcp: Mcp::UiOnly("sécurité : seul l'utilisateur ouvre l'accès MCP"),
    },
    EditorAction {
        label: "Changer de logiciel",
        place: "Brancher une IA",
        mcp: Mcp::UiOnly("disposition : revient à la liste des logiciels"),
    },
    EditorAction {
        label: "Brancher",
        place: "Brancher une IA",
        mcp: Mcp::UiOnly(
            "sécurité : écrit les réglages d'un autre logiciel, avec l'accord de l'utilisateur",
        ),
    },
    EditorAction {
        label: "Débrancher",
        place: "Brancher une IA",
        mcp: Mcp::UiOnly("sécurité : seul l'utilisateur retire l'accès d'un logiciel d'IA"),
    },
    EditorAction {
        label: "Copier et autoriser",
        place: "Brancher une IA",
        mcp: Mcp::UiOnly("sécurité : seul l'utilisateur donne accès à un logiciel d'IA"),
    },
    EditorAction {
        label: "Essayer la connexion",
        place: "Brancher une IA",
        mcp: Mcp::UiOnly("sécurité : essai d'un accès réservé à l'utilisateur"),
    },
    EditorAction {
        label: "Copier la phrase",
        place: "Brancher une IA, parcours guidé",
        mcp: Mcp::UiOnly("disposition : copie une phrase d'exemple dans le presse-papiers"),
    },
    EditorAction {
        label: "Réglages avancés",
        place: "Brancher une IA",
        mcp: Mcp::UiOnly("sécurité : ouvre les réglages de l'accès MCP"),
    },
    // Construire vite (phase 145)
    EditorAction {
        label: "Grouper",
        place: "Inspecteur, Objets (Ctrl+G)",
        mcp: tools(&["group_entities"]),
    },
    EditorAction {
        label: "En faire un objet prêt à poser",
        place: "Inspecteur",
        mcp: tools(&["prefab_assemble"]),
    },
    EditorAction {
        label: "Mettre à jour le prefab",
        place: "Inspecteur",
        mcp: tools(&["prefab_apply"]),
    },
    EditorAction {
        label: "Revenir au prefab",
        place: "Inspecteur",
        mcp: tools(&["prefab_revert"]),
    },
    EditorAction {
        label: "Détacher du prefab",
        place: "Inspecteur",
        mcp: tools(&["prefab_detach"]),
    },
    EditorAction {
        label: "Dégrouper",
        place: "Objets (Ctrl+Maj+G)",
        mcp: tools(&["ungroup_entities"]),
    },
    EditorAction {
        label: "Dupliquer",
        place: "Inspecteur, Objets",
        mcp: tools(&["duplicate_entities"]),
    },
    EditorAction {
        label: "Poser dessous",
        place: "Inspecteur, Objets (Fin)",
        mcp: tools(&["drop_entities"]),
    },
    EditorAction {
        label: "(Ctrl ou Maj + clic, cadre, Ctrl+A) sélection multiple",
        place: "Scène, Objets",
        mcp: tools(&["select_entities", "get_selection"]),
    },
    EditorAction {
        label: "(glisser) déplacer, tourner, redimensionner la sélection",
        place: "Scène",
        mcp: tools(&["move_entities"]),
    },
    EditorAction {
        label: "(glisser un asset) poser dans la scène",
        place: "Fichiers, Scène",
        mcp: tools(&["place_assets"]),
    },
    EditorAction {
        label: "(recherche) assets",
        place: "Fichiers",
        mcp: tools(&["search_assets"]),
    },
    EditorAction {
        label: "Montrer ce que le moteur dessine",
        place: "vue 3D, Affichage",
        mcp: tools(&["culling_show"]),
    },
    EditorAction {
        label: "Figer la caméra du jeu",
        place: "vue 3D, légende de « Ce que le moteur dessine »",
        mcp: tools(&["culling_show"]),
    },
    EditorAction {
        label: "Figer la vue d'ici",
        place: "vue 3D, légende de « Ce que le moteur dessine »",
        mcp: tools(&["culling_show"]),
    },
    EditorAction {
        label: "Suivre la caméra du jeu",
        place: "vue 3D, légende de « Ce que le moteur dessine »",
        mcp: tools(&["culling_show"]),
    },
    EditorAction {
        label: "Fermer la légende du tri",
        place: "vue 3D, légende de « Ce que le moteur dessine »",
        mcp: tools(&["culling_show"]),
    },
    EditorAction {
        label: "Capture d'écran",
        place: "vue de la scène et du jeu, Affichage, raccourci (F12)",
        mcp: tools(&["capture_view"]),
    },
    EditorAction {
        label: "Captures d'écran",
        place: "barre d'outils (menu)",
        mcp: tools(&["capture_view"]),
    },
    EditorAction {
        label: "Réglages des captures d'écran",
        place: "Affichage",
        mcp: tools(&["capture_view"]),
    },
    EditorAction {
        label: "Prendre la capture",
        place: "menu Captures d'écran",
        mcp: tools(&["capture_view"]),
    },
    EditorAction {
        label: "Changer le raccourci",
        place: "menu Captures d'écran",
        mcp: Mcp::UiOnly("disposition : raccourci choisi par la personne"),
    },
    EditorAction {
        label: "Garder l'ancien",
        place: "menu Captures d'écran",
        mcp: Mcp::UiOnly("disposition : raccourci choisi par la personne"),
    },
    EditorAction {
        label: "Ouvrir le dossier des captures",
        place: "menu Captures d'écran",
        mcp: tools(&["capture_view"]),
    },
    EditorAction {
        label: "Copier la dernière capture",
        place: "menu Captures d'écran",
        mcp: tools(&["capture_view"]),
    },
    EditorAction {
        label: "Ouvrir le dossier",
        place: "aperçu d'une capture",
        mcp: tools(&["capture_view"]),
    },
    EditorAction {
        label: "Copier l'image",
        place: "aperçu d'une capture",
        mcp: tools(&["capture_view"]),
    },
    EditorAction {
        label: "Fermer l'aperçu",
        place: "aperçu d'une capture",
        mcp: Mcp::UiOnly("disposition : ferme un message"),
    },
    EditorAction {
        label: "Qualité de l'image",
        place: "barre d'outils et Affichage : vue de la scène, essai",
        mcp: tools(&["set_view_quality"]),
    },
    EditorAction {
        label: "(menu Qualité de l'image) régler pour 30, 60 ou 120 images/s",
        place: "barre d'outils, Qualité de l'image",
        mcp: tools(&["auto_tune", "auto_tune_status", "auto_tune_stop"]),
    },
    EditorAction {
        label: "Arrêter le réglage",
        place: "barre d'outils, Qualité de l'image",
        mcp: tools(&["auto_tune_stop"]),
    },
    EditorAction {
        label: "Oublier ces réglages",
        place: "barre d'outils, Qualité de l'image",
        mcp: tools(&["auto_tune_stop"]),
    },
    EditorAction {
        label: "(menu Aimant) grille et pas de rotation",
        place: "barre d'outils",
        mcp: tools(&["set_snap"]),
    },
    // Partie à plusieurs (phase 108)
    EditorAction {
        label: "Rendre jouable à plusieurs",
        place: "Fichier",
        mcp: tools(&["make_multiplayer"]),
    },
    EditorAction {
        label: "Jouer à plusieurs",
        place: "barre d'outils",
        mcp: tools(&["play_multiplayer", "read_console"]),
    },
    EditorAction {
        label: "Arrêter la partie",
        place: "barre d'outils",
        mcp: tools(&["stop_multiplayer"]),
    },
    // Objets > Autres (phase 108)
    EditorAction {
        label: "Carré 2D",
        place: "Objets > Autres",
        mcp: tools(&["create_entity"]),
    },
    EditorAction {
        label: "Cube 3D",
        place: "Objets > Autres",
        mcp: tools(&["create_entity"]),
    },
    EditorAction {
        label: "Texte à l'écran",
        place: "Objets > Autres",
        mcp: tools(&["create_entity"]),
    },
    EditorAction {
        label: "Lumière",
        place: "Objets > Autres",
        mcp: tools(&["create_entity"]),
    },
    // Menu Fichier
    EditorAction {
        label: "Nouvelle scène…",
        place: "Fichier",
        mcp: tools(&["create_scene", "new_scene"]),
    },
    EditorAction {
        label: "Créer la scène",
        place: "Fenêtre Nouvelle scène",
        mcp: tools(&["create_scene"]),
    },
    EditorAction {
        label: "Définir comme scène de départ",
        place: "Fichier",
        mcp: tools(&["set_start_scene"]),
    },
    EditorAction {
        label: "Ouvrir le dossier du jeu",
        place: "Fichier, fin du tutoriel",
        mcp: tools(&["build_status"]),
    },
    EditorAction {
        label: "Enregistrer",
        place: "Fichier",
        mcp: tools(&["save_scene"]),
    },
    // Compatibilité entre versions (phase 157)
    EditorAction {
        label: "Mettre à jour le projet…",
        place: "Fichier",
        mcp: tools(&["project_compat"]),
    },
    EditorAction {
        label: "Actualiser",
        place: "Fenêtre Mettre à jour le projet",
        mcp: tools(&["project_compat"]),
    },
    EditorAction {
        label: "Mettre à jour",
        place: "Fenêtre Mettre à jour le projet",
        mcp: tools(&["upgrade_project"]),
    },
    EditorAction {
        label: "Annuler la mise à jour",
        place: "Fenêtre Mettre à jour le projet",
        mcp: tools(&["rollback_project"]),
    },
    // Fenêtres « Modifications non enregistrées » et « Sauvegarde automatique trouvée »
    EditorAction {
        label: "Ne pas enregistrer",
        place: "Fenêtre Modifications non enregistrées",
        mcp: tools(&["new_scene", "load_scene", "discard_autosave"]),
    },
    EditorAction {
        label: "Restaurer",
        place: "Fenêtre Sauvegarde automatique trouvée",
        mcp: tools(&["restore_autosave"]),
    },
    EditorAction {
        label: "Ignorer et supprimer",
        place: "Fenêtre Sauvegarde automatique trouvée",
        mcp: tools(&["discard_autosave"]),
    },
    // Menu Édition + barre d'outils
    EditorAction {
        label: "Annuler",
        place: "Édition, barre d'outils, inspecteur",
        mcp: tools(&["undo"]),
    },
    EditorAction {
        label: "Rétablir",
        place: "Édition, barre d'outils",
        mcp: tools(&["redo"]),
    },
    EditorAction {
        label: "Supprimer l'objet",
        place: "Édition",
        mcp: tools(&["delete_entity"]),
    },
    EditorAction {
        label: "Supprimer",
        place: "Objets",
        mcp: tools(&["delete_entity"]),
    },
    EditorAction {
        label: "glisser une entité sur une autre : l'attacher",
        place: "Objets",
        mcp: tools(&["attach_entity", "get_hierarchy"]),
    },
    EditorAction {
        label: "Détacher",
        place: "Objets, clic droit",
        mcp: tools(&["detach_entity"]),
    },
    // Menu Affichage
    EditorAction {
        label: "Montrer les collisions",
        place: "Affichage",
        mcp: Mcp::UiOnly("disposition : montre ou cache les formes de collision dans la vue"),
    },
    EditorAction {
        label: "Montrer le détail des simulations",
        place: "Affichage",
        mcp: tools(&["detail_show"]),
    },
    EditorAction {
        label: "Luxmètre",
        place: "Affichage",
        mcp: tools(&["light_measure"]),
    },
    EditorAction {
        label: "Précalculer la lumière du décor",
        place: "Affichage",
        mcp: tools(&["light_bake"]),
    },
    EditorAction {
        label: "Tout calculer",
        place: "Profileur",
        mcp: tools(&["detail_settings", "detail_state"]),
    },
    EditorAction {
        label: "Montrer la charge des roues",
        place: "Affichage",
        mcp: tools(&["vehicle_show"]),
    },
    EditorAction {
        label: "Cadrer la scène",
        place: "Affichage",
        mcp: tools(&["focus_view", "screenshot"]),
    },
    EditorAction {
        label: "Réinitialiser la disposition",
        place: "Affichage",
        mcp: Mcp::UiOnly("disposition des panneaux : préférence d'affichage de l'utilisateur"),
    },
    // Menu Paramètres
    EditorAction {
        label: "IA (MCP)…",
        place: "Paramètres",
        mcp: Mcp::UiOnly(
            "sécurité : l'IA ne modifie ni ses jetons ni ses permissions (CLAUDE.md, section 8)",
        ),
    },
    EditorAction {
        label: "Rapports et statistiques…",
        place: "Paramètres",
        mcp: tools(&["reports_status"]),
    },
    EditorAction {
        label: "Actualiser l'aperçu",
        place: "Rapports et statistiques",
        mcp: tools(&["reports_status"]),
    },
    EditorAction {
        label: "Effacer mes données",
        place: "Rapports et statistiques",
        mcp: Mcp::UiOnly("sécurité : seule la personne décide de ses données"),
    },
    EditorAction {
        label: "Voir et choisir…",
        place: "Écran d'accueil",
        mcp: Mcp::UiOnly("sécurité : une IA ne donne pas l'accord à la place de la personne"),
    },
    EditorAction {
        label: "Non merci",
        place: "Écran d'accueil",
        mcp: Mcp::UiOnly("sécurité : une IA ne répond pas à la place de la personne"),
    },
    EditorAction {
        label: "+ Ajouter un client",
        place: "Paramètres > IA",
        mcp: Mcp::UiOnly("sécurité : seul l'utilisateur crée un jeton d'accès MCP"),
    },
    EditorAction {
        label: "Retirer",
        place: "Paramètres > IA",
        mcp: Mcp::UiOnly("sécurité : seul l'utilisateur retire un jeton d'accès MCP"),
    },
    EditorAction {
        label: "Copier",
        place: "Paramètres > IA",
        mcp: Mcp::UiOnly("sécurité : copie le jeton dans le presse-papiers de l'utilisateur"),
    },
    EditorAction {
        label: "Régénérer",
        place: "Paramètres > IA",
        mcp: Mcp::UiOnly("sécurité : seul l'utilisateur régénère un jeton"),
    },
    EditorAction {
        label: "Enregistrer et appliquer",
        place: "Paramètres > IA",
        mcp: Mcp::UiOnly("sécurité : seul l'utilisateur change la configuration MCP"),
    },
    EditorAction {
        label: "Affichage…",
        place: "Paramètres",
        mcp: Mcp::UiOnly("disposition : thème, taille et animations de l'éditeur de la personne"),
    },
    EditorAction {
        label: "Thème, taille et animations…",
        place: "Affichage",
        mcp: Mcp::UiOnly("disposition : thème, taille et animations de l'éditeur de la personne"),
    },
    EditorAction {
        label: "Accueil",
        place: "Barre de menus",
        mcp: tools(&["list_project_templates", "list_projects", "list_examples"]),
    },
    EditorAction {
        label: "Tous les exemples",
        place: "Écran d'accueil",
        mcp: tools(&["list_examples"]),
    },
    EditorAction {
        label: "(double-clic) ouvrir un dossier",
        place: "Fichiers",
        mcp: tools(&["asset_folders"]),
    },
    EditorAction {
        label: "Nouveau dossier",
        place: "Fichiers",
        mcp: tools(&["asset_folder_create"]),
    },
    EditorAction {
        label: "Créer le dossier",
        place: "Fichiers, fenêtre Créer un dossier",
        mcp: tools(&["asset_folder_create"]),
    },
    EditorAction {
        label: "Ranger",
        place: "Fichiers",
        mcp: tools(&["asset_organize"]),
    },
    EditorAction {
        label: "Tout ranger",
        place: "Fichiers, fenêtre Ranger les fichiers",
        mcp: tools(&["asset_organize"]),
    },
    EditorAction {
        label: "(glisser sur un dossier) Déplacer vers",
        place: "Fichiers, clic droit",
        mcp: tools(&["asset_move"]),
    },
    EditorAction {
        label: "Ouvrir",
        place: "Fichiers, clic droit sur un dossier",
        mcp: tools(&["asset_folders"]),
    },
    EditorAction {
        label: "Renommer",
        place: "Fichiers, fenêtre Changer le nom",
        mcp: tools(&["asset_move"]),
    },
    EditorAction {
        label: "Renommer…",
        place: "Fichiers, clic droit",
        mcp: tools(&["asset_move"]),
    },
    EditorAction {
        label: "Supprimer le dossier",
        place: "Fichiers, clic droit",
        mcp: tools(&["asset_folder_delete"]),
    },
    EditorAction {
        label: "Copier le chemin",
        place: "Fichiers, clic droit",
        mcp: tools(&["search_assets"]),
    },
    EditorAction {
        label: "Retirer le composant",
        place: "Inspecteur",
        mcp: tools(&["remove_component"]),
    },
    // Barre d'outils
    EditorAction {
        label: "(libellé calculé) Jouer / Reprendre",
        place: "barre d'outils",
        mcp: tools(&["run"]),
    },
    EditorAction {
        label: "Où lancer le jeu",
        place: "barre d'outils, à côté de Jouer : dans la scène, à côté, dans sa fenêtre",
        mcp: tools(&["set_game_view"]),
    },
    EditorAction {
        label: "Garder",
        place: "fin de partie, « Garder tes changements ? »",
        mcp: tools(&["keep_play_changes", "list_play_changes"]),
    },
    EditorAction {
        label: "Tout abandonner",
        place: "fin de partie, « Garder tes changements ? »",
        mcp: tools(&["discard_play_changes"]),
    },
    EditorAction {
        label: "Pause",
        place: "barre d'outils",
        mcp: tools(&["pause"]),
    },
    EditorAction {
        label: "Un pas",
        place: "barre d'outils",
        mcp: tools(&["step"]),
    },
    EditorAction {
        label: "Arrêter",
        place: "barre d'outils, Inspecteur (Chaleur et feu), Serveurs de test",
        mcp: tools(&["stop", "heat_object", "team_test_stop"]),
    },
    EditorAction {
        label: "Jeu pour ordinateur",
        place: "barre d'outils",
        mcp: tools(&["build_game", "build_status"]),
    },
    EditorAction {
        label: "Jeu pour navigateur",
        place: "Barre d'outils > Exporter (phase 38, version navigateur)",
        mcp: tools(&["build_game"]),
    },
    EditorAction {
        label: "Jeu pour Android",
        place: "Barre d'outils > Exporter (phase 147, téléphones)",
        mcp: tools(&["build_game"]),
    },
    EditorAction {
        label: "Mettre le serveur en ligne…",
        place: "barre d'outils",
        mcp: tools(&["deploy_server", "deploy_status"]),
    },
    // Fenêtre Déploiement (phase 40)
    EditorAction {
        label: "Déployer",
        place: "Déploiement",
        mcp: tools(&["deploy_server", "deploy_status"]),
    },
    EditorAction {
        label: "Simuler",
        place: "Déploiement",
        mcp: tools(&["deploy_server"]),
    },
    // Fenêtre Publier (phase 214)
    EditorAction {
        label: "Publier…",
        place: "Barre d'outils > Exporter (phase 214)",
        mcp: tools(&["publish_page"]),
    },
    EditorAction {
        label: "Vérifier le jeu",
        place: "Publier",
        mcp: tools(&["publish_prepare"]),
    },
    EditorAction {
        label: "Vérifier de nouveau",
        place: "Publier",
        mcp: tools(&["publish_prepare"]),
    },
    EditorAction {
        label: "Oui, publier",
        place: "Publier",
        mcp: tools(&["publish_game"]),
    },
    EditorAction {
        label: "Pas maintenant",
        place: "Publier",
        mcp: tools(&["publish_prepare"]),
    },
    EditorAction {
        label: "Retour à la page du jeu",
        place: "Publier",
        mcp: tools(&["publish_page"]),
    },
    EditorAction {
        label: "Prendre l'image du jeu",
        place: "Publier",
        mcp: tools(&["publish_page"]),
    },
    EditorAction {
        label: "Exporter la page",
        place: "Publier",
        mcp: tools(&["publish_export"]),
    },
    EditorAction {
        label: "Remettre en ligne",
        place: "Publier",
        mcp: tools(&["publish_version"]),
    },
    EditorAction {
        label: "Retirer le jeu…",
        place: "Publier",
        mcp: tools(&["publish_remove"]),
    },
    EditorAction {
        label: "Oui, retirer",
        place: "Publier",
        mcp: tools(&["publish_remove"]),
    },
    EditorAction {
        label: "Garder le jeu",
        place: "Publier",
        mcp: tools(&["publish_remove"]),
    },
    EditorAction {
        label: "Enlever",
        place: "Publier (commandes de la page)",
        mcp: tools(&["publish_page"]),
    },
    EditorAction {
        label: "Ajouter une commande",
        place: "Publier",
        mcp: tools(&["publish_page"]),
    },
    EditorAction {
        label: "Ouvrir la page",
        place: "Publier",
        mcp: tools(&["publish_status"]),
    },
    // Fenêtre Joueurs et plantages (phase 164)
    EditorAction {
        label: "Joueurs et plantages…",
        place: "Fichier",
        mcp: tools(&["creator_dashboard", "creator_crashes"]),
    },
    EditorAction {
        label: "Relire les chiffres",
        place: "Joueurs et plantages",
        mcp: tools(&["creator_dashboard", "creator_crashes"]),
    },
    EditorAction {
        label: "Démarrer un serveur d'essai",
        place: "Joueurs et plantages",
        mcp: tools(&["creator_setup"]),
    },
    EditorAction {
        label: "Marquer corrigé",
        place: "Joueurs et plantages",
        mcp: tools(&["creator_crash_fixed"]),
    },
    // Objets
    EditorAction {
        label: "Ajouter",
        place: "Objets",
        mcp: tools(&["create_entity"]),
    },
    EditorAction {
        label: "Cuve d'eau",
        place: "Objets",
        mcp: tools(&["liquid_tank"]),
    },
    EditorAction {
        label: "Étendue d'eau",
        place: "Objets",
        mcp: tools(&["liquid_surface"]),
    },
    EditorAction {
        label: "Eau qui coule",
        place: "Objets",
        mcp: tools(&["liquid_flow"]),
    },
    EditorAction {
        label: "Source d'eau",
        place: "Objets",
        mcp: tools(&["liquid_source"]),
    },
    EditorAction {
        label: "Vanne",
        place: "Objets",
        mcp: tools(&["liquid_gate"]),
    },
    EditorAction {
        label: "Air d'une pièce, Réservoir d'air comprimé, Ballon d'hélium",
        place: "Objets",
        mcp: tools(&["gas_volume"]),
    },
    EditorAction {
        label: "Vérin",
        place: "Objets",
        mcp: tools(&["gas_piston"]),
    },
    EditorAction {
        label: "Objet cassable",
        place: "Objets",
        mcp: tools(&["destruction_object"]),
    },
    EditorAction {
        label: "Objet mou",
        place: "Objets",
        mcp: tools(&["soft_body"]),
    },
    EditorAction {
        label: "Ventilateur, Tornade",
        place: "Objets",
        mcp: tools(&["wind_source"]),
    },
    EditorAction {
        label: "Drapeau",
        place: "Objets",
        mcp: tools(&["wind_cloth"]),
    },
    EditorAction {
        label: "(clic) sélectionner une entité",
        place: "Objets, Scène",
        mcp: tools(&["select_entity", "query_entities"]),
    },
    // Inspecteur
    EditorAction {
        label: "Mettre un vêtement, étoffe, ampleur, couleur et Ôter",
        place: "Inspecteur (Vêtements)",
        mcp: tools(&[
            "clothes_dress",
            "clothes_remove",
            "clothes_state",
            "clothes_catalog",
        ]),
    },
    EditorAction {
        label: "Ôter",
        place: "Inspecteur, tenue d'un personnage",
        mcp: tools(&["clothes_remove"]),
    },
    EditorAction {
        label: "(nom d'un matériau réel), finition et Mouillé",
        place: "Inspecteur (Matière réelle)",
        mcp: tools(&["matter_list", "matter_info", "matter_apply"]),
    },
    EditorAction {
        label: "(nom d'un liquide réel), litres à verser et Robinet ouvert",
        place: "Inspecteur (Liquide réel)",
        mcp: tools(&[
            "matter_list",
            "liquid_tank",
            "liquid_surface",
            "liquid_flow",
        ]),
    },
    EditorAction {
        label: "Air, Hélium, Oxygène, Méthane, Propane, pression, température et chauffage",
        place: "Inspecteur (Gaz)",
        mcp: tools(&["gas_volume", "gas_state"]),
    },
    EditorAction {
        label: "Étincelle",
        place: "Inspecteur (Gaz)",
        mcp: tools(&["gas_ignite"]),
    },
    EditorAction {
        label: "Percer un trou",
        place: "Inspecteur (Gaz)",
        mcp: tools(&["gas_link"]),
    },
    EditorAction {
        label: "Vanne ouverte, Clapet anti-retour, Pompe en marche",
        place: "Inspecteur (Gaz, Ouverture)",
        mcp: tools(&["gas_link"]),
    },
    EditorAction {
        label: "Sortir, Arrêter, Rentrer",
        place: "Inspecteur (Vérin)",
        mcp: tools(&["gas_piston"]),
    },
    EditorAction {
        label: "Rendre cassable",
        place: "Inspecteur (Casse et corps mous)",
        mcp: tools(&["destruction_object", "destruction_state"]),
    },
    EditorAction {
        label: "Réparer",
        place: "Inspecteur (Casse et corps mous)",
        mcp: tools(&["destruction_object", "destruction_state"]),
    },
    EditorAction {
        label: "Résistance et nombre de morceaux",
        place: "Inspecteur (Casse et corps mous)",
        mcp: tools(&["destruction_object", "destruction_state"]),
    },
    EditorAction {
        label: "Rendre mou",
        place: "Inspecteur (Casse et corps mous)",
        mcp: tools(&["soft_body"]),
    },
    EditorAction {
        label: "Rigidité et Dessous fixé",
        place: "Inspecteur (Casse et corps mous)",
        mcp: tools(&["soft_body"]),
    },
    EditorAction {
        label: "Frapper",
        place: "Inspecteur (Casse et corps mous)",
        mcp: tools(&["destruction_hit"]),
    },
    EditorAction {
        label: "Relancer l'essai",
        place: "Inspecteur (Machine d'essai)",
        mcp: tools(&["test_bench"]),
    },
    EditorAction {
        label: "Rendre porteur",
        place: "Inspecteur (Structure porteuse)",
        mcp: tools(&["structure_object", "structure_state"]),
    },
    EditorAction {
        label: "Kilos posés dessus, Armatures et Posé sans scellement",
        place: "Inspecteur (Structure porteuse)",
        mcp: tools(&["structure_object", "structure_state"]),
    },
    EditorAction {
        label: "Remettre en place",
        place: "Inspecteur (Structure porteuse)",
        mcp: tools(&["structure_object", "structure_state"]),
    },
    EditorAction {
        label: "Tout remettre en place",
        place: "Objets",
        mcp: tools(&["structure_object"]),
    },
    EditorAction {
        label: "Déblayer les débris",
        place: "Objets",
        mcp: tools(&["debris_clear"]),
    },
    EditorAction {
        label: "Jeu, Portrait, Paysage et Cinéma",
        place: "Inspecteur (Appareil photo)",
        mcp: tools(&["photo_camera"]),
    },
    EditorAction {
        label: "Revenir à la caméra ordinaire",
        place: "Inspecteur (Appareil photo)",
        mcp: tools(&["remove_component"]),
    },
    EditorAction {
        label: "Force, Vient de…, Sol…, Rafales et En marche",
        place: "Inspecteur (Vent)",
        mcp: tools(&["set_wind", "wind_source", "wind_state"]),
    },
    EditorAction {
        label: "Érosion",
        place: "Inspecteur (Liquide réel)",
        mcp: tools(&["liquid_flow"]),
    },
    EditorAction {
        label: "Remettre comme au départ",
        place: "Inspecteur (Liquide réel)",
        mcp: tools(&["liquid_flow"]),
    },
    EditorAction {
        label: "Débit et En marche",
        place: "Inspecteur (Liquide réel)",
        mcp: tools(&["liquid_source"]),
    },
    EditorAction {
        label: "Vanne ouverte",
        place: "Inspecteur (Liquide réel)",
        mcp: tools(&["liquid_gate"]),
    },
    EditorAction {
        label: "Faire pleuvoir",
        place: "Inspecteur (Ciel et météo)",
        mcp: tools(&["make_it_rain"]),
    },
    EditorAction {
        label: "Faire venir un orage",
        place: "Inspecteur (Ciel et météo)",
        mcp: tools(&["make_it_rain"]),
    },
    EditorAction {
        label: "Passer au ciel vivant",
        place: "Inspecteur (Ciel et météo)",
        mcp: tools(&["set_sky"]),
    },
    EditorAction {
        label: "Suivre la météo générale",
        place: "Inspecteur (Ciel et météo)",
        mcp: tools(&["set_sky"]),
    },
    EditorAction {
        label: "Ciel simple",
        place: "Inspecteur (Ciel et météo)",
        mcp: tools(&["set_sky"]),
    },
    EditorAction {
        label: "Astres visibles",
        place: "Inspecteur (Ciel réel)",
        mcp: tools(&["visible_sky"]),
    },
    EditorAction {
        label: "Deux lunes",
        place: "Inspecteur (Ciel réel)",
        mcp: tools(&["set_heavens"]),
    },
    EditorAction {
        label: "Ciel de la Terre",
        place: "Inspecteur (Ciel réel)",
        mcp: tools(&["set_heavens"]),
    },
    EditorAction {
        label: "(réglages) ville, date, heure, lumière des villes",
        place: "Inspecteur (Ciel réel)",
        mcp: tools(&["place_sky"]),
    },
    EditorAction {
        label: "Averse, Orage et Front orageux",
        place: "Inspecteur (Ciel et météo)",
        mcp: tools(&["add_weather", "remove_weather"]),
    },
    EditorAction {
        label: "Vider",
        place: "Inspecteur (Liquide réel)",
        mcp: tools(&["liquid_tank"]),
    },
    EditorAction {
        label: "Allumer",
        place: "Inspecteur (Chaleur et feu)",
        mcp: tools(&["heat_object"]),
    },
    EditorAction {
        label: "Éteindre",
        place: "Inspecteur (Chaleur et feu)",
        mcp: tools(&["heat_spray"]),
    },
    EditorAction {
        label: "Chauffer",
        place: "Inspecteur (Chaleur et feu)",
        mcp: tools(&["heat_object", "heat_state"]),
    },
    EditorAction {
        label: "Aimant",
        place: "Objets",
        mcp: tools(&["electric_magnet"]),
    },
    EditorAction {
        label: "Foudre",
        place: "Objets",
        mcp: tools(&["electric_strike"]),
    },
    EditorAction {
        label: "Remplacer ou réarmer",
        place: "Inspecteur (Électricité)",
        mcp: tools(&["electric_device"]),
    },
    EditorAction {
        label: "Remplacer le cordon",
        place: "Inspecteur (Électricité)",
        mcp: tools(&["electric_cable"]),
    },
    EditorAction {
        label: "Relier à…",
        place: "Inspecteur (Électricité)",
        mcp: tools(&["electric_cable"]),
    },
    EditorAction {
        label: "Brancher ici",
        place: "Inspecteur (Électricité)",
        mcp: tools(&["electric_cable"]),
    },
    EditorAction {
        label: "Abandonner le câble",
        place: "Inspecteur (Électricité)",
        mcp: tools(&["electric_cable"]),
    },
    EditorAction {
        label: "Caler les pièces",
        place: "Inspecteur (Machine)",
        mcp: tools(&["machine_snap"]),
    },
    EditorAction {
        label: "Réparer la pièce",
        place: "Inspecteur (Machine)",
        mcp: tools(&["machine_set"]),
    },
    EditorAction {
        label: "Remettre à 20 °C",
        place: "Inspecteur (Chaleur et feu)",
        mcp: tools(&["heat_object"]),
    },
    EditorAction {
        label: "×",
        place: "Inspecteur (retirer le composant)",
        mcp: tools(&["remove_component"]),
    },
    EditorAction {
        label: "+ Ajouter un composant",
        place: "Inspecteur",
        mcp: tools(&["set_component"]),
    },
    EditorAction {
        label: "Appliquer",
        place: "Inspecteur (JSON d'un composant)",
        mcp: tools(&["set_component"]),
    },
    EditorAction {
        label: "(glisser) position, rotation, taille",
        place: "Inspecteur, Scène",
        mcp: tools(&["set_component"]),
    },
    // Phase 74 : onglet « Alliage » (couches des matériaux)
    EditorAction {
        label: "monter",
        place: "Alliage (monter une couche dans la pile)",
        mcp: tools(&["set_material_layers"]),
    },
    EditorAction {
        label: "retirer",
        place: "Alliage (retirer une couche)",
        mcp: tools(&["set_material_layers"]),
    },
    EditorAction {
        label: "défaut",
        place: "Alliage (couleur par défaut de la couche)",
        mcp: tools(&["set_material_layers"]),
    },
    EditorAction {
        label: "(texte) description d'un matériau en couches",
        place: "Alliage",
        mcp: tools(&["layered_material_from_text"]),
    },
    // Phase 57 : palette, raccourcis, outils du viewport
    EditorAction {
        label: "Dupliquer l'objet",
        place: "Édition, palette (Ctrl+D)",
        mcp: tools(&["get_component", "create_entity"]),
    },
    EditorAction {
        label: "Palette de commandes",
        place: "Aide (Ctrl+K)",
        mcp: tools(&["find_tools"]),
    },
    EditorAction {
        label: "Chercher une commande",
        place: "Barre d'outils (palette de commandes)",
        mcp: tools(&["find_tools"]),
    },
    EditorAction {
        label: "Raccourcis clavier",
        place: "Aide (F1)",
        mcp: tools(&["find_tools"]),
    },
    EditorAction {
        label: "(outils Q / W / E / R, flèches) déplacer, tourner, redimensionner",
        place: "Barre d'outils, Scène",
        mcp: tools(&["set_component"]),
    },
    EditorAction {
        label: "(menu Fenêtre) afficher ou détacher un panneau",
        place: "Fenêtre (Ctrl+1 … Ctrl+7)",
        mcp: Mcp::UiOnly("disposition personnelle des panneaux"),
    },
    EditorAction {
        label: "Ramener dans l'éditeur",
        place: "Fenêtre d'un panneau détaché (Ctrl+Maj+D ; Ctrl+Maj+→ / ← : écran)",
        mcp: Mcp::UiOnly("disposition personnelle des fenêtres sur les écrans"),
    },
    // Éditeur d'UI (phase 56)
    EditorAction {
        label: "+ Écran",
        place: "Éditeur d'UI",
        mcp: tools(&["ui_write_screen"]),
    },
    EditorAction {
        label: "Enregistrer l'écran",
        place: "Éditeur d'UI",
        mcp: tools(&["ui_write_screen"]),
    },
    EditorAction {
        label: "Annuler les modifications",
        place: "Éditeur d'UI",
        mcp: tools(&["ui_get_screen"]),
    },
    EditorAction {
        label: "(aperçu) clic, flèches, Entrée, Échap : sélectionner, essayer à la manette",
        place: "Éditeur d'UI",
        mcp: tools(&["ui_list", "ui_input", "ui_click"]),
    },
    // Console, journal IA
    EditorAction {
        label: "Effacer",
        place: "Console",
        mcp: tools(&["clear_console"]),
    },
    EditorAction {
        label: "(lecture) console et journal IA",
        place: "Console, Journal IA",
        mcp: tools(&["get_logs", "read_console"]),
    },
    // Assets
    EditorAction {
        label: "(double-clic) ouvrir une scène",
        place: "Fichiers",
        mcp: tools(&["load_scene"]),
    },
    EditorAction {
        label: "(double-clic) ouvrir un sprite",
        place: "Fichiers",
        mcp: tools(&["sprite_preview"]),
    },
    // Viewport
    EditorAction {
        label: "(molette, clic droit) zoomer, déplacer la vue",
        place: "Scène",
        mcp: tools(&["screenshot"]),
    },
    EditorAction {
        label: "Aller à l'objet choisi",
        place: "Affichage (F, ou double-clic sur l'objet)",
        mcp: tools(&["focus_view"]),
    },
    EditorAction {
        label: "Glisser la vue",
        place: "Scène, boutons de la vue",
        mcp: tools(&["focus_view", "screenshot"]),
    },
    EditorAction {
        label: "Rapprocher la vue",
        place: "Scène, boutons de la vue",
        mcp: tools(&["focus_view", "screenshot"]),
    },
    EditorAction {
        label: "Éloigner la vue",
        place: "Scène, boutons de la vue",
        mcp: tools(&["focus_view", "screenshot"]),
    },
    EditorAction {
        label: "Tout voir",
        place: "Scène, boutons de la vue",
        mcp: tools(&["focus_view"]),
    },
    EditorAction {
        label: "(axes de la vue) regarder de face, de côté, du dessus",
        place: "Scène, boutons de la vue",
        mcp: tools(&["focus_view"]),
    },
    // Pixel art
    EditorAction {
        label: "Créer",
        place: "Pixel art",
        mcp: tools(&["sprite_create"]),
    },
    EditorAction {
        label: "(outils) crayon, gomme, ligne, rectangle, cercle, pot, pipette",
        place: "Pixel art",
        mcp: tools(&["sprite_draw", "sprite_preview"]),
    },
    EditorAction {
        label: "Symétrie X",
        place: "Pixel art",
        mcp: tools(&["sprite_draw"]),
    },
    EditorAction {
        label: "Symétrie Y",
        place: "Pixel art",
        mcp: tools(&["sprite_draw"]),
    },
    EditorAction {
        label: "Pelure d'oignon",
        place: "Pixel art",
        mcp: tools(&["sprite_preview"]),
    },
    EditorAction {
        label: "(libellé calculé) Lire l'animation / Arrêter l'aperçu",
        place: "Pixel art",
        mcp: tools(&["sprite_preview"]),
    },
    EditorAction {
        label: "+ Calque",
        place: "Pixel art",
        mcp: tools(&["sprite_add_layer"]),
    },
    EditorAction {
        label: "(calques) renommer, masquer, opacité",
        place: "Pixel art",
        mcp: tools(&["sprite_set_layer", "sprite_remove_layer"]),
    },
    EditorAction {
        label: "+ Frame",
        place: "Pixel art",
        mcp: tools(&["anim_add_frame"]),
    },
    EditorAction {
        label: "− Frame",
        place: "Pixel art",
        mcp: tools(&["anim_remove_frame"]),
    },
    EditorAction {
        label: "(glisser) durée d'une frame",
        place: "Pixel art",
        mcp: tools(&["anim_set_timing"]),
    },
    // Panneau Profileur (phase 63)
    EditorAction {
        label: "Démarrer la mesure",
        place: "Profileur",
        mcp: tools(&["profile_start"]),
    },
    EditorAction {
        label: "Arrêter la mesure",
        place: "Profileur",
        mcp: tools(&["profile_stop", "get_profile"]),
    },
    EditorAction {
        label: "Exporter la trace",
        place: "Profileur",
        mcp: tools(&["export_profile"]),
    },
    // Atelier : avions et navires (phase 208)
    EditorAction {
        label: "Face aux essais réels",
        place: "Atelier des véhicules",
        mcp: tools(&["vehicle_compare"]),
    },
    // Panneau Testeur (phase 217)
    EditorAction {
        label: "Tester mon jeu",
        place: "Testeur, barre d'outils (menu Exporter)",
        mcp: tools(&["tester_play", "tester_status", "tester_report"]),
    },
    EditorAction {
        label: "Arrêter le test",
        place: "Testeur",
        mcp: tools(&["tester_stop"]),
    },
    EditorAction {
        label: "Me montrer",
        place: "Testeur",
        mcp: tools(&["tester_show"]),
    },
    EditorAction {
        label: "Corriger",
        place: "Testeur",
        mcp: tools(&["tester_fix"]),
    },
    EditorAction {
        label: "Copier la demande pour l'IA",
        place: "Testeur",
        mcp: tools(&["tester_show"]),
    },
    EditorAction {
        label: "Vérifier",
        place: "Testeur",
        mcp: tools(&["tester_check"]),
    },
    EditorAction {
        label: "Ouvrir le script",
        place: "Testeur",
        mcp: tools(&["read_script"]),
    },
    // Panneau Fidélité (phase 192)
    EditorAction {
        label: "Vérifier le moteur",
        place: "Fidélité",
        mcp: tools(&["fidelity_check", "fidelity_board"]),
    },
    EditorAction {
        label: "Tout vérifier",
        place: "Fidélité",
        mcp: tools(&["fidelity_check"]),
    },
    EditorAction {
        label: "Commencer l'essai",
        place: "Fidélité",
        mcp: tools(&["sound_blind_test", "sound_reference"]),
    },
    // Cinématique (phase 59)
    EditorAction {
        label: "Nouvelle (30 s)",
        place: "Cinématique",
        mcp: tools(&["cine_create"]),
    },
    EditorAction {
        label: "(libellé calculé) Lire / Pause",
        place: "Cinématique",
        mcp: tools(&["cine_preview"]),
    },
    EditorAction {
        label: "Début",
        place: "Cinématique",
        mcp: tools(&["cine_preview"]),
    },
    EditorAction {
        label: "(clic sur la timeline) tête de lecture, clés",
        place: "Cinématique",
        mcp: tools(&["cine_preview", "cine_list", "cine_add_key"]),
    },
    EditorAction {
        label: "Exporter",
        place: "Cinématique",
        mcp: tools(&["cine_export_video"]),
    },
    EditorAction {
        label: "Enregistrer la photo",
        place: "Cinématique",
        mcp: tools(&["photo_save", "photo_capture"]),
    },
    EditorAction {
        label: "Enregistrer le replay",
        place: "Cinématique (replay)",
        mcp: tools(&["replay_record", "replay_stop"]),
    },
    EditorAction {
        label: "Aller à cet instant",
        place: "Cinématique (replay)",
        mcp: tools(&["replay_play"]),
    },
    // Code (phase 58)
    EditorAction {
        label: "Enregistrer le script",
        place: "Code",
        mcp: tools(&["write_script"]),
    },
    EditorAction {
        label: "Lancer les tests",
        place: "Code",
        mcp: tools(&["run_script_tests"]),
    },
    EditorAction {
        label: "Nouveau script",
        place: "Code",
        mcp: tools(&["write_script"]),
    },
    EditorAction {
        label: "(Ctrl+Espace, « . ») auto-complétion",
        place: "Code",
        mcp: tools(&["complete_script", "script_api"]),
    },
    EditorAction {
        label: "(en direct) vérification de syntaxe",
        place: "Code",
        mcp: tools(&["check_script"]),
    },
    // Débogueur Luau (phase 58)
    EditorAction {
        label: "(clic dans la marge du Code) point d'arrêt",
        place: "Code",
        mcp: tools(&[
            "debug_set_breakpoint",
            "debug_clear_breakpoint",
            "debug_lines",
        ]),
    },
    EditorAction {
        label: "Continuer",
        place: "Code (débogueur)",
        mcp: tools(&["debug_continue", "debug_state"]),
    },
    EditorAction {
        label: "Pas à pas",
        place: "Code (débogueur)",
        mcp: tools(&["debug_step", "debug_state"]),
    },
    EditorAction {
        label: "Ouvrir le script arrêté",
        place: "Code (débogueur)",
        mcp: tools(&["debug_state", "debug_eval"]),
    },
    // Collaboration (phase 58)
    EditorAction {
        label: "Collaboration…",
        place: "Fichier",
        mcp: tools(&["collab_status"]),
    },
    EditorAction {
        label: "Héberger",
        place: "Collaboration",
        mcp: tools(&["collab_host"]),
    },
    EditorAction {
        label: "Rejoindre",
        place: "Collaboration, Serveurs de test",
        mcp: tools(&["collab_join", "team_test_join"]),
    },
    EditorAction {
        label: "Quitter la session",
        place: "Collaboration",
        mcp: tools(&["collab_leave"]),
    },
    EditorAction {
        label: "(case) Réseau local",
        place: "Collaboration",
        mcp: tools(&["collab_host"]),
    },
    // Inviter par un code (phase 215)
    EditorAction {
        label: "Inviter à jouer",
        place: "Collaboration",
        mcp: tools(&["invite_open", "invite_status"]),
    },
    EditorAction {
        label: "Inviter à créer",
        place: "Collaboration",
        mcp: tools(&["invite_open", "invite_status"]),
    },
    EditorAction {
        label: "Entrer avec un code",
        place: "Collaboration",
        mcp: tools(&["invite_join"]),
    },
    EditorAction {
        label: "Accepter",
        place: "Collaboration",
        mcp: tools(&["invite_accept"]),
    },
    EditorAction {
        label: "Copier le lien",
        place: "Collaboration, Publier",
        mcp: tools(&["invite_status", "publish_status"]),
    },
    EditorAction {
        label: "Changer le code",
        place: "Collaboration",
        mcp: tools(&["invite_revoke"]),
    },
    EditorAction {
        label: "Fermer l'invitation",
        place: "Collaboration",
        mcp: tools(&["invite_close"]),
    },
    // Serveur d'équipe (phase 221)
    EditorAction {
        label: "Serveur d'équipe…",
        place: "Fichier",
        mcp: tools(&["team_connect", "team_status"]),
    },
    EditorAction {
        label: "Rejoindre l'équipe",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly("sécurité : la personne tape elle-même son mot de passe"),
    },
    EditorAction {
        label: "Se connecter à l'équipe",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly("sécurité : la personne tape elle-même son mot de passe"),
    },
    EditorAction {
        label: "C'est bien mon serveur",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly("sécurité : la personne reconnaît elle-même le serveur"),
    },
    EditorAction {
        label: "Ce n'est pas lui",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly("sécurité : la personne reconnaît elle-même le serveur"),
    },
    EditorAction {
        label: "Quitter ce serveur d'équipe",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly("sécurité : la connexion appartient à la personne"),
    },
    EditorAction {
        label: "Relire les projets",
        place: "Serveur d'équipe",
        mcp: tools(&["team_status"]),
    },
    EditorAction {
        label: "Ouvrir le panneau web",
        place: "Serveur d'équipe",
        mcp: tools(&["team_status"]),
    },
    // Projet partagé (phase 222)
    EditorAction {
        label: "Ouvrir ce projet",
        place: "Serveur d'équipe",
        mcp: tools(&["team_project_open"]),
    },
    EditorAction {
        label: "Envoyer ce projet…",
        place: "Serveur d'équipe",
        mcp: tools(&["team_project_send"]),
    },
    EditorAction {
        label: "Envoyer à l'équipe",
        place: "Serveur d'équipe",
        mcp: tools(&["team_project_send"]),
    },
    EditorAction {
        label: "Ne pas envoyer",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly("disposition : referme la liste, rien n'a été envoyé"),
    },
    EditorAction {
        label: "Envoyer quand même",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly(
            "sécurité : seule la personne décide de partager un fichier qui ressemble à un secret",
        ),
    },
    EditorAction {
        label: "Arrêter l'échange",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly("sécurité : la personne garde la main sur ses envois"),
    },
    EditorAction {
        label: "Échanger maintenant",
        place: "Serveur d'équipe",
        mcp: tools(&["team_sync"]),
    },
    EditorAction {
        label: "Historique du projet",
        place: "Serveur d'équipe",
        mcp: tools(&["team_history"]),
    },
    EditorAction {
        label: "Garder ce nom",
        place: "Serveur d'équipe",
        mcp: tools(&["team_version_name"]),
    },
    EditorAction {
        label: "Revenir à cette version…",
        place: "Serveur d'équipe",
        mcp: tools(&["team_restore"]),
    },
    EditorAction {
        label: "Oui, revenir à cette version",
        place: "Serveur d'équipe",
        mcp: tools(&["team_restore"]),
    },
    EditorAction {
        label: "Revenir aux projets",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly("disposition : referme l'historique"),
    },
    EditorAction {
        label: "Ne plus partager ici",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly("sécurité : seule la personne retire son projet du partage"),
    },
    EditorAction {
        label: "Créer un serveur d'équipe…",
        place: "Serveur d'équipe",
        mcp: tools(&["team_install_command"]),
    },
    EditorAction {
        label: "Copier la commande d'installation",
        place: "Serveur d'équipe",
        mcp: tools(&["team_install_command"]),
    },
    EditorAction {
        label: "Installer par ssh",
        place: "Serveur d'équipe",
        mcp: Mcp::UiOnly("sécurité : seule la personne lance une commande sur son serveur"),
    },
    EditorAction {
        label: "J'ai déjà un accès",
        place: "Serveur d'équipe",
        mcp: tools(&["team_connect"]),
    },
    // Qui fait quoi (phase 223)
    EditorAction {
        label: "Qui fait quoi…",
        place: "Fichier",
        mcp: tools(&["team_work"]),
    },
    EditorAction {
        label: "Qui fait quoi",
        place: "Serveur d'équipe",
        mcp: tools(&["team_work"]),
    },
    EditorAction {
        label: "Modifier la scène en direct avec l'équipe",
        place: "Qui fait quoi",
        mcp: Mcp::UiOnly(
            "sécurité : seule la personne décide de ce qui part tout de suite chez les autres",
        ),
    },
    EditorAction {
        label: "Libérer",
        place: "Qui fait quoi",
        mcp: tools(&["team_release"]),
    },
    EditorAction {
        label: "Libérer quand même",
        place: "Qui fait quoi",
        mcp: tools(&["team_release"]),
    },
    EditorAction {
        label: "Demander la place",
        place: "Qui fait quoi",
        mcp: tools(&["team_ask_place"]),
    },
    EditorAction {
        label: "Répondre",
        place: "Qui fait quoi",
        mcp: tools(&["team_answer"]),
    },
    EditorAction {
        label: "Réserver l'objet choisi",
        place: "Qui fait quoi",
        mcp: tools(&["team_reserve"]),
    },
    EditorAction {
        label: "Réserver la scène",
        place: "Qui fait quoi",
        mcp: tools(&["team_reserve"]),
    },
    EditorAction {
        label: "Réserver ce fichier",
        place: "Qui fait quoi",
        mcp: tools(&["team_reserve"]),
    },
    EditorAction {
        label: "Dire ce que je fais",
        place: "Qui fait quoi",
        mcp: tools(&["team_note"]),
    },
    EditorAction {
        label: "Envoyer le message",
        place: "Qui fait quoi",
        mcp: tools(&["team_ask_place", "team_answer"]),
    },
    EditorAction {
        label: "Ne rien envoyer",
        place: "Qui fait quoi",
        mcp: Mcp::UiOnly("disposition : referme le message"),
    },
    // Serveurs de test (phase 224)
    EditorAction {
        label: "Serveurs de test…",
        place: "Fichier",
        mcp: tools(&["team_test_servers"]),
    },
    EditorAction {
        label: "Serveurs de test",
        place: "Serveur d'équipe",
        mcp: tools(&["team_test_servers"]),
    },
    EditorAction {
        label: "Déployer un serveur de test",
        place: "Serveurs de test",
        mcp: tools(&["team_test_start"]),
    },
    EditorAction {
        label: "Redémarrer",
        place: "Serveurs de test",
        mcp: tools(&["team_test_restart"]),
    },
    EditorAction {
        label: "Journal",
        place: "Serveurs de test",
        mcp: tools(&["team_test_servers"]),
    },
    EditorAction {
        label: "Cacher le journal",
        place: "Serveurs de test",
        mcp: Mcp::UiOnly("disposition : referme le journal"),
    },
    // Démos et bugs (phase 225)
    EditorAction {
        label: "Aperçus et démos",
        place: "Serveur d'équipe",
        mcp: tools(&["team_demos", "team_media_add", "team_demo_prepare"]),
    },
    EditorAction {
        label: "Bugs signalés",
        place: "Serveur d'équipe",
        mcp: tools(&["team_bugs"]),
    },
    EditorAction {
        label: "Bugs signalés…",
        place: "Fichier",
        mcp: tools(&["team_bugs"]),
    },
    EditorAction {
        label: "Tous les bugs",
        place: "Bugs signalés",
        mcp: tools(&["team_bugs"]),
    },
    EditorAction {
        label: "Ouvrir le bug",
        place: "Bugs signalés",
        mcp: tools(&["team_bug_open"]),
    },
    EditorAction {
        label: "Voir dans l'état actuel",
        place: "Bugs signalés",
        mcp: tools(&["team_bug_open"]),
    },
    EditorAction {
        label: "Revenir sans garder les changements",
        place: "Bugs signalés",
        mcp: tools(&["team_bug_open"]),
    },
    EditorAction {
        label: "Je m'en occupe",
        place: "Bugs signalés",
        mcp: tools(&["team_bug_state"]),
    },
    EditorAction {
        label: "Bug corrigé",
        place: "Bugs signalés",
        mcp: tools(&["team_bug_state"]),
    },
    EditorAction {
        label: "Sans suite",
        place: "Bugs signalés",
        mcp: tools(&["team_bug_state"]),
    },
    EditorAction {
        label: "Rouvrir",
        place: "Bugs signalés",
        mcp: tools(&["team_bug_state"]),
    },
    EditorAction {
        label: "Signaler un bug",
        place: "Bugs signalés",
        mcp: tools(&["team_bug_report"]),
    },
    EditorAction {
        label: "Envoyer le bug",
        place: "Bugs signalés",
        mcp: tools(&["team_bug_report"]),
    },
    EditorAction {
        label: "Ne pas l'envoyer",
        place: "Bugs signalés",
        mcp: Mcp::UiOnly("disposition : referme le texte"),
    },
    // Git (phase 58)
    EditorAction {
        label: "Actualiser Git",
        place: "Git",
        mcp: tools(&["git_status", "git_diff", "git_log"]),
    },
    EditorAction {
        label: "Valider le commit",
        place: "Git",
        mcp: tools(&["git_commit"]),
    },
    // Réflexion IA (phase 44)
    EditorAction {
        label: "(liste) choisir le script à expliquer",
        place: "Réflexion IA",
        mcp: tools(&["get_script_flow"]),
    },
    EditorAction {
        label: "Suivre l'exécution",
        place: "Réflexion IA",
        mcp: tools(&["get_script_flow"]),
    },
    // Vies des habitants (phase 163)
    EditorAction {
        label: "(liste) choisir un habitant",
        place: "Vies",
        mcp: tools(&["lives_status", "lives_overview", "lives_facts"]),
    },
    EditorAction {
        label: "Créer une ville",
        place: "Vies",
        mcp: tools(&["lives_town", "nav_build"]),
    },
    EditorAction {
        label: "Terminer l'alerte",
        place: "Vies",
        mcp: tools(&["lives_end_alert"]),
    },
    EditorAction {
        label: "Mettre le feu",
        place: "Vies",
        mcp: tools(&["lives_alert"]),
    },
    EditorAction {
        label: "Couper le courant",
        place: "Vies",
        mcp: tools(&["lives_alert"]),
    },
    EditorAction {
        label: "Réparer le lieu",
        place: "Vies",
        mcp: tools(&["lives_repair"]),
    },
    // Instinct (phase 67)
    EditorAction {
        label: "(liste) choisir un cerveau",
        place: "Instinct",
        mcp: tools(&["brain_get", "brain_train_status"]),
    },
    EditorAction {
        label: "Entraîner",
        place: "Instinct",
        mcp: tools(&["brain_train"]),
    },
    EditorAction {
        label: "Arrêter l'entraînement",
        place: "Instinct",
        mcp: tools(&["brain_stop"]),
    },
    EditorAction {
        label: "Geler",
        place: "Instinct",
        mcp: tools(&["brain_freeze"]),
    },
    EditorAction {
        label: "Comparer avant / après",
        place: "Instinct",
        mcp: tools(&["brain_compare"]),
    },
    EditorAction {
        label: "Voir un essai",
        place: "Instinct",
        mcp: tools(&["brain_eval"]),
    },
    // Arbres (phase 178)
    EditorAction {
        label: "Un autre",
        place: "Arbres",
        mcp: tools(&["trees_grow"]),
    },
    EditorAction {
        label: "Poser cet arbre",
        place: "Arbres",
        mcp: tools(&["trees_grow"]),
    },
    EditorAction {
        label: "Reprendre ses réglages",
        place: "Arbres",
        mcp: tools(&["trees_state"]),
    },
    EditorAction {
        label: "Changer l'arbre sélectionné",
        place: "Arbres",
        mcp: tools(&["trees_change"]),
    },
    EditorAction {
        label: "Enregistrer la recette",
        place: "Arbres",
        mcp: tools(&["tree_export"]),
    },
    EditorAction {
        label: "Exporter l'arbre en .glb",
        place: "Arbres",
        mcp: tools(&["tree_export"]),
    },
    // Patine (phase 172)
    EditorAction {
        label: "Créer la matière",
        place: "Patine",
        mcp: tools(&["patine_from_text"]),
    },
    EditorAction {
        label: "Poser sur la sélection",
        place: "Patine",
        mcp: tools(&["patine_apply"]),
    },
    EditorAction {
        label: "Retirer de la sélection",
        place: "Patine",
        mcp: tools(&["patine_apply"]),
    },
    EditorAction {
        label: "Ajouter ce nœud",
        place: "Patine",
        mcp: tools(&["patine_edit"]),
    },
    EditorAction {
        label: "Retirer ce nœud",
        place: "Patine",
        mcp: tools(&["patine_edit"]),
    },
    EditorAction {
        label: "Relier deux nœuds (glisser d'une sortie à une entrée)",
        place: "Patine",
        mcp: tools(&["patine_edit"]),
    },
    EditorAction {
        label: "Débrancher une entrée (clic droit)",
        place: "Patine",
        mcp: tools(&["patine_edit"]),
    },
    EditorAction {
        label: "Régler un nœud ou un réglage simple",
        place: "Patine",
        mcp: tools(&["patine_edit"]),
    },
    EditorAction {
        label: "Entrer dans le sous-graphe",
        place: "Patine",
        mcp: tools(&["patine_read"]),
    },
    EditorAction {
        label: "Remonter",
        place: "Patine",
        mcp: tools(&["patine_read"]),
    },
    EditorAction {
        label: "Voir ce nœud",
        place: "Patine",
        mcp: tools(&["patine_preview"]),
    },
    EditorAction {
        label: "Exporter en .ptex",
        place: "Patine",
        mcp: tools(&["patine_export"]),
    },
    EditorAction {
        label: "Importer un .ptex",
        place: "Patine",
        mcp: tools(&["patine_import"]),
    },
    // Photo en objet (phase 216)
    EditorAction {
        label: "(glisser une photo sur l'éditeur) faire un objet, Refaire avec ces réglages",
        place: "Photo en objet",
        mcp: tools(&["photo_object"]),
    },
    EditorAction {
        label: "Avancement, Arrêter",
        place: "Photo en objet",
        mcp: tools(&["photo_object_status"]),
    },
    EditorAction {
        label: "Télécharger les modèles",
        place: "Photo en objet",
        mcp: tools(&["photo_models"]),
    },
    // Écran de chargement (phase 180)
    EditorAction {
        label: "Écrire les réglages de l'écran de chargement (style, couleurs, logo, astuces…)",
        place: "Chargement",
        mcp: tools(&["loading_screen_set"]),
    },
    EditorAction {
        label: "Ajouter une étape",
        place: "Chargement",
        mcp: tools(&["loading_screen_set"]),
    },
    EditorAction {
        label: "Retirer l'étape",
        place: "Chargement",
        mcp: tools(&["loading_screen_set"]),
    },
    EditorAction {
        label: "Remettre les réglages du moteur",
        place: "Chargement",
        mcp: tools(&["loading_screen_set"]),
    },
    EditorAction {
        label: "Dessiner mon écran",
        place: "Chargement",
        mcp: tools(&["loading_screen_export"]),
    },
    EditorAction {
        label: "Voir une attente",
        place: "Chargement",
        mcp: tools(&["loading_preview"]),
    },
    EditorAction {
        label: "Arrêter l'attente",
        place: "Chargement",
        mcp: tools(&["loading_preview"]),
    },
    EditorAction {
        label: "Charger",
        place: "Semis",
        mcp: tools(&["proc_graph_run"]),
    },
    EditorAction {
        label: "Depuis le texte",
        place: "Semis",
        mcp: tools(&["proc_graph_run"]),
    },
    EditorAction {
        label: "Ajouter un nœud",
        place: "Semis",
        mcp: tools(&[
            "proc_terrain",
            "proc_forest",
            "proc_maze",
            "proc_dungeon",
            "proc_caves",
            "proc_rivers_roads",
            "proc_village",
            "proc_level_2d",
        ]),
    },
    EditorAction {
        label: "Supprimer le nœud",
        place: "Semis",
        mcp: tools(&["proc_graph_run"]),
    },
    EditorAction {
        label: "Exécuter",
        place: "Semis",
        mcp: tools(&["proc_graph_run"]),
    },
    // Atelier de véhicules (phase 166)
    EditorAction {
        label: "Construire",
        place: "Atelier",
        mcp: tools(&["vehicle_design"]),
    },
    EditorAction {
        label: "(exemple de véhicule)",
        place: "Atelier",
        mcp: tools(&["vehicle_design"]),
    },
    EditorAction {
        label: "Traduire en pièces",
        place: "Atelier",
        mcp: tools(&["vehicle_convert"]),
    },
    EditorAction {
        label: "Conduire",
        place: "Atelier",
        mcp: tools(&["vehicle_drive"]),
    },
    EditorAction {
        label: "Rendre le volant",
        place: "Atelier",
        mcp: tools(&["vehicle_drive"]),
    },
    EditorAction {
        label: "Essayer au banc",
        place: "Atelier",
        mcp: tools(&["vehicle_bench"]),
    },
    EditorAction {
        label: "Comparer à la référence",
        place: "Atelier",
        mcp: tools(&["vehicle_bench"]),
    },
    EditorAction {
        label: "Poser le moteur",
        place: "Atelier",
        mcp: tools(&["vehicle_engine"]),
    },
    EditorAction {
        label: "Poser l'avertisseur",
        place: "Atelier",
        mcp: tools(&["horn_sound"]),
    },
    EditorAction {
        label: "Écouter la phrase",
        place: "Atelier",
        mcp: tools(&["horn_sound"]),
    },
    EditorAction {
        label: "Écouter celui du véhicule",
        place: "Atelier",
        mcp: tools(&["horn_sound"]),
    },
    EditorAction {
        label: "Remettre celui d'usine",
        place: "Atelier",
        mcp: tools(&["horn_sound"]),
    },
    EditorAction {
        label: "Tout remonter et réparer",
        place: "Atelier",
        mcp: tools(&["vehicle_mechanics"]),
    },
    EditorAction {
        label: "Réparer tout",
        place: "Atelier",
        mcp: tools(&["vehicle_repair"]),
    },
    EditorAction {
        label: "Cabosser la voiture",
        place: "Atelier",
        mcp: tools(&["vehicle_crash"]),
    },
    EditorAction {
        label: "Enregistrer le véhicule",
        place: "Atelier",
        mcp: tools(&["vehicle_design"]),
    },
    EditorAction {
        label: "(remorque ou wagon)",
        place: "Atelier",
        mcp: tools(&["vehicle_trailers"]),
    },
    EditorAction {
        label: "Vider l'eau",
        place: "Atelier",
        mcp: tools(&["vehicle_leak"]),
    },
    EditorAction {
        label: "Émettre au sonar",
        place: "Atelier",
        mcp: tools(&["vehicle_sonar"]),
    },
    EditorAction {
        label: "Dételer",
        place: "Atelier",
        mcp: tools(&["vehicle_trailers"]),
    },
    EditorAction {
        label: "(curseurs) tourelle, bras et charge",
        place: "Atelier",
        mcp: tools(&["vehicle_arm"]),
    },
    EditorAction {
        label: "Poser une voie ferrée",
        place: "Atelier",
        mcp: tools(&["vehicle_rails"]),
    },
    EditorAction {
        label: "Poser une voie d'évitement",
        place: "Atelier",
        mcp: tools(&["vehicle_rails"]),
    },
    EditorAction {
        label: "Changer l'aiguillage",
        place: "Atelier",
        mcp: tools(&["vehicle_switch"]),
    },
    EditorAction {
        label: "Retirer la pièce",
        place: "Atelier",
        mcp: tools(&["vehicle_part"]),
    },
    EditorAction {
        label: "Ajouter la pièce",
        place: "Atelier",
        mcp: tools(&["vehicle_part"]),
    },
    EditorAction {
        label: "(curseurs) place, taille et réglages d'une pièce",
        place: "Atelier",
        mcp: tools(&["vehicle_part", "vehicle_catalog"]),
    },
    // Pantin (phase 80)
    EditorAction {
        label: "Poser ici",
        place: "Pantin",
        mcp: tools(&["pantin_event"]),
    },
    EditorAction {
        label: "Sans déplacement",
        place: "Pantin",
        mcp: tools(&["pantin_root_motion"]),
    },
    EditorAction {
        label: "Nouveau clip",
        place: "Pantin",
        mcp: tools(&["pantin_create"]),
    },
    EditorAction {
        label: "Depuis un texte",
        place: "Pantin",
        mcp: tools(&["pantin_from_text"]),
    },
    EditorAction {
        label: "Importer un clip",
        place: "Pantin",
        mcp: tools(&["pantin_import"]),
    },
    EditorAction {
        label: "(libellé calculé) Lire / Pause le clip",
        place: "Pantin",
        mcp: tools(&["pantin_inspect"]),
    },
    EditorAction {
        label: "Revenir au début",
        place: "Pantin",
        mcp: tools(&["pantin_inspect"]),
    },
    EditorAction {
        label: "Poser la clé",
        place: "Pantin",
        mcp: tools(&["pantin_set_key"]),
    },
    EditorAction {
        label: "Supprimer la clé",
        place: "Pantin",
        mcp: tools(&["pantin_remove_key"]),
    },
    EditorAction {
        label: "Cible = position actuelle",
        place: "Pantin",
        mcp: tools(&["pantin_inspect"]),
    },
    EditorAction {
        label: "Clé IK",
        place: "Pantin",
        mcp: tools(&["pantin_set_ik"]),
    },
    EditorAction {
        label: "Appliquer à la couche",
        place: "Pantin",
        mcp: tools(&["pantin_layer"]),
    },
    EditorAction {
        label: "Supprimer la couche",
        place: "Pantin",
        mcp: tools(&["pantin_layer"]),
    },
    EditorAction {
        label: "Miroir",
        place: "Pantin",
        mcp: tools(&["pantin_mirror"]),
    },
    EditorAction {
        label: "Enregistrer la pose",
        place: "Pantin",
        mcp: tools(&["pantin_pose"]),
    },
    EditorAction {
        label: "Appliquer la pose",
        place: "Pantin",
        mcp: tools(&["pantin_pose"]),
    },
    EditorAction {
        label: "Retarget en un clic",
        place: "Pantin",
        mcp: tools(&["pantin_retarget"]),
    },
    EditorAction {
        label: "Jouer en jeu",
        place: "Pantin",
        mcp: tools(&["pantin_play"]),
    },
    EditorAction {
        label: "Placer dans la cinématique",
        place: "Pantin",
        mcp: tools(&["pantin_to_cine"]),
    },
    EditorAction {
        label: "Exporter en .glb",
        place: "Pantin",
        mcp: tools(&["pantin_export"]),
    },
    EditorAction {
        label: "(clic) clé ou tête de lecture de la timeline",
        place: "Pantin",
        mcp: tools(&["pantin_inspect"]),
    },
    // Greffe — ce qui est moddable (phase 86)
    EditorAction {
        label: "Mods activés",
        place: "Mods",
        mcp: tools(&["mod_set_moddable"]),
    },
    EditorAction {
        label: "Rendre moddable",
        place: "Mods",
        mcp: tools(&["mod_set_moddable"]),
    },
    EditorAction {
        label: "Relire le projet",
        place: "Mods",
        mcp: tools(&["mod_moddable_list"]),
    },
    // Instinct — mini vies livrées (phase 69)
    EditorAction {
        label: "Banc d'essai",
        place: "Instinct",
        mcp: tools(&["brain_bench"]),
    },
    EditorAction {
        label: "Revenir au cerveau gelé",
        place: "Instinct",
        mcp: tools(&["brain_learning_reset"]),
    },
    // Instinct — Dialogue (phase 68)
    EditorAction {
        label: "Cerveaux",
        place: "Instinct",
        mcp: tools(&["brain_get"]),
    },
    EditorAction {
        label: "Dialogue",
        place: "Instinct",
        mcp: tools(&["talk_status"]),
    },
    EditorAction {
        label: "(liste) choisir un modèle de dialogue",
        place: "Instinct",
        mcp: tools(&["talk_status"]),
    },
    EditorAction {
        label: "Affiner (3 itérations)",
        place: "Instinct",
        mcp: tools(&["talk_train"]),
    },
    EditorAction {
        label: "Arrêter l'affinage",
        place: "Instinct",
        mcp: tools(&["talk_status"]),
    },
    EditorAction {
        label: "Enregistrer la meilleure version",
        place: "Instinct",
        mcp: tools(&["talk_save"]),
    },
    EditorAction {
        label: "Évaluer",
        place: "Instinct",
        mcp: tools(&["talk_eval"]),
    },
    EditorAction {
        label: "Envoyer",
        place: "Instinct",
        mcp: tools(&["talk_test"]),
    },
    EditorAction {
        label: "(liste) parler à un PNJ",
        place: "Instinct",
        mcp: tools(&["talk_set_persona", "talk_test"]),
    },
    EditorAction {
        label: "Faire brûler et mesurer",
        place: "Particules (feu et fumée)",
        mcp: tools(&["fire_check"]),
    },
    EditorAction {
        label: "Faire vivre les saisons",
        place: "Inspecteur (saisons)",
        mcp: tools(&["season_set"]),
    },
    EditorAction {
        label: "Figer la saison",
        place: "Inspecteur (saisons)",
        mcp: tools(&["season_stop"]),
    },
    EditorAction {
        label: "(choix) saison, durée d'une année, climat",
        place: "Inspecteur (saisons)",
        mcp: tools(&["season_skip", "season_set"]),
    },
];

/// Normalise un libellé de bouton : sans le raccourci (« Enregistrer   Ctrl+S »).
#[must_use]
pub fn normalize_label(label: &str) -> &str {
    label.split("  ").next().unwrap_or(label).trim()
}

/// Action dont le libellé correspond.
#[must_use]
pub fn action_for(label: &str) -> Option<&'static EditorAction> {
    let label = normalize_label(label);
    EDITOR_ACTIONS.iter().find(|a| a.label == label)
}
