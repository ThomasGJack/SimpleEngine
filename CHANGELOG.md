# Journal des versions

Toutes les évolutions notables de SimpleEngine sont listées ici.
Format : [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/), versions [SemVer](https://semver.org/lang/fr/).
Chaque PR complète la section **Non publié** ; à la sortie d'une version, cette section devient `## [X.Y.Z] - AAAA-MM-JJ` et ses notes deviennent celles de la release GitHub.

## [Non publié]

### Ajouté
- **Phase 65 — démo vitrine « ville RP »** (`cargo run --release -p client --example ville_rp`) : plus d'un million d'objets dans une seule scène, construite comme le ferait l'IA par les outils MCP. Ville procédurale d'1 km (1 100+ bâtiments, 46 000 pièces), 5 000 piétons animés qui marchent sur les trottoirs et traversent aux carrefours vers les places et 60 magasins tenus (`Shop`, prix dynamiques), 1 500 voitures qui roulent à droite, s'arrêtent aux feux et laissent passer les piétons, 12 avions en circuit, forêt d'un million d'arbres autour. Quatre caméras (survol, voiture, rue, avion ; touche C), mode banc `--bench` qui écrit FPS et temps de logique dans `ville_rp_bench.json`.
- Circulation dans `se_populate` (module `traffic`) : `TrafficSim`, feux tricolores, distances de sécurité, freinage devant les piétons, avions ; système `traffic_step` à pas fixe (serveur autoritaire, déterministe).
- **Phase 70 — Lueur, éclairage global dynamique.** La lumière rebondit en temps réel sans rien précalculer : une pièce éclairée par une fenêtre suit le cycle jour/nuit, une porte ou un volet qui s'ouvre change la lumière en moins d'une seconde. Marche sans carte RT (champ de distance de la scène, ex. Radeon 780M) et utilise le RT matériel quand il existe ; cache monde, cache de radiance à rebonds multiples, reflets brillants (haut, ultra). Actif dès le préréglage moyen ; le préréglage bas garde les sondes de la phase 20. Réglages par `set_render_effect` (effet `lueur`), état par le nouvel outil MCP `get_lueur`. Exemple `cargo run --release -p se_render --example lueur`.
- **Semis** (phase 82, crate `se_proc`) : génération procédurale par graphes `.seproc`, déterministe (même graine, même monde). Terrains (île, montagnes, canyon, plaines), forêts (essences, densité, clairières, lisières), labyrinthes 2D ou 3D (difficulté, sorties), donjons (salles, couloirs, étages, portes verrouillées et clés, toujours solubles, sous la montagne avec tunnel d'accès), réseaux de grottes, rivières et routes reliant des repères, villages, niveaux 2D en tilemap (plateforme, donjon, labyrinthe, grottes). Une phrase suffit (« île avec forêt, un labyrinthe et un donjon sous la montagne »).
- Outils MCP `proc_terrain`, `proc_forest`, `proc_maze`, `proc_dungeon`, `proc_caves`, `proc_rivers_roads`, `proc_village`, `proc_level_2d` et `proc_graph_run` : graine, aperçu de dessus, points de vue suggérés pour `screenshot`, un seul undo par appel, confirmation avant remplacement.
- Éditeur : panneau « Semis » (graphe en nœuds déplaçables, réglages, exécution, aperçu).
- **Phase 58 — Code Luau et collaboration.** Onglet Code (coloration, auto-complétion Ctrl+Espace, syntaxe vérifiée en direct, tests Luau `*.test.luau`), onglet Git (statut, diff, commit, historique), **débogueur Luau** (point d'arrêt d'un clic dans la marge, Continuer, Pas à pas, pile, évaluation ; le serveur continue de tourner pendant l'arrêt) et **édition à plusieurs** (crate `se_collab`, fenêtre Fichier > Collaboration… : un éditeur héberge, humains et IA rejoignent avec un jeton, chacun voit les modifications et la sélection des autres). Outils MCP : `check_script`, `complete_script`, `run_script_tests`, `git_*`, `debug_*`, `collab_host`, `collab_join`, `collab_status`, `collab_leave`.
- Phase 69 — mini vies livrées dans le jeu : ressource officielle `mini-vie` (PNJ avec besoins, routine apprise, déplacements et dialogues), cerveaux et modèles de dialogue embarqués dans le `.sepak` (`resources` dans le `.seproj`) et remplaçables à chaud (`brain.reload`, `talk.reload`, `restart <ressource>`), apprentissage pendant la partie borné (section `[brain_learning]` du `.seserver`, désactivé par défaut, retour au cerveau gelé en un clic), détection de machine faible (modèle micro, petit ou dialogues écrits), banc d'essai `brain_bench` (outil MCP, éditeur, exemple), jeu de démo `examples/mini-vie` et guide « Créer sa première mini IA en 10 minutes ».

### Modifié
- Rendu 3D : la préparation de chaque image lit les `Model3d` par une requête typée en colonnes compactes au lieu de chercher une vingtaine de composants sur chaque entité (−30 % de temps processeur par image dans la démo ville RP, 46 000 pièces). `ComponentRegistry::has_any` teste la présence d'un composant sans le sérialiser.
- Roadmap : nouveau bloc V **Greffe** (phases 86 à 90) pour les mods : kit de mod et format `.semod`, API Luau et sécurité, mods en multijoueur, navigateur et outils IA, portail et code natif. La phase 61 ne couvre plus les mods.
- Les mini IA locales (bloc Q) prennent le nom de marque **Instinct** : panneau « Instinct » dans l'éditeur, groupe « Instinct » dans le catalogue MCP, docs et wiki. Le code ne change pas (`se_brain`, `brain_*`, `talk_*`).

## [0.1.0] - 2026-12-20

Première version publique : phases 0 à 60 de la [feuille de route](ROADMAP.md) (fondations, multijoueur 1000 joueurs, ressources à chaud, éditeur, pixel art, 3D, rendu HDR, monde ouvert, personnages, IA pilote via MCP, gameplay, éditeur pro).

### Ajouté
- Toolchain Rust épinglée sur **1.100** (`rust-toolchain.toml`), lints clippy de cette version corrigés.
- Logo officiel (monogramme SE, kit complet dans `assets/branding/`) et intro vidéo dans le README.
- **SimpleEngine Setup** (crate `installer`, binaire `simpleengine-setup`) : installeur officiel made by SimpleGames. Écrans Braise (installation en un clic), Atelier (vitrine pendant la copie) et Hub (mises à jour depuis les releases GitHub, réparation SHA-256, versions côte à côte, désinstallation). Installation pour l'utilisateur courant sans droits administrateur, raccourcis bureau et menu Démarrer, entrée dans « Applications et fonctionnalités » de Windows, ouverture des `.seproj` par double-clic. Mode silencieux `--silent` pour les déploiements.
- Workflow de release : un tag `vX.Y.Z` publie l'installeur Windows et Linux, la version portable, le zip des sources et `SHA256SUMS.txt`.
- Workflow CI (format, clippy, tests) sur chaque pull request vers `main`.
- **Wiki** : 18 pages en français (installation, premiers pas, premier jeu avec l'IA, concepts, architecture, technologies, formats, éditeur, Luau, MCP, rendu, ressources, multijoueur, déploiement, publication, FAQ, contribuer) dans `docs/wiki/`, publiées par `scripts/publish-wiki.ps1`.
- **Modèles d'écrans d'UI** : menu d'options complet (graphismes avec préréglages de qualité Bas / Moyen / Élevé / Ultra, audio, contrôles générés depuis `input.toml`, accessibilité) importable par l'IA en un appel (`ui_list_templates`, `ui_import_template`) ; champ `presets` dans les `.seui`.
- Feuille de route : technologies maison (phases 70 à 85 : Lueur, Myriade, Maille, Maille Sylve, Alliage, Vitrail, Trait, Figure, Miroir, Allure, Pantin, Cohue, Semis, Relief, Immersion, Sillage) et phase 38 renommée Toile (builds WebGPU).
- Dépôt professionnel : `CODEOWNERS`, modèles d'issues et de pull request, `SECURITY.md`, `CODE_OF_CONDUCT.md`, ce journal, guide du dépôt (`docs/depot.md`).
