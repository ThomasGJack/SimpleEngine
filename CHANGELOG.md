# Journal des versions

Toutes les évolutions notables de SimpleEngine sont listées ici.
Format : [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/), versions [SemVer](https://semver.org/lang/fr/).
Chaque PR complète la section **Non publié** ; à la sortie d'une version, cette section devient `## [X.Y.Z] - AAAA-MM-JJ` et ses notes deviennent celles de la release GitHub.

## [Non publié]

### Ajouté
- **SimpleEngine Setup** (crate `installer`, binaire `simpleengine-setup`) : installeur officiel made by SimpleGames. Écrans Braise (installation en un clic), Atelier (vitrine pendant la copie) et Hub (mises à jour depuis les releases GitHub, réparation SHA-256, versions côte à côte, désinstallation). Installation pour l'utilisateur courant sans droits administrateur, raccourcis bureau et menu Démarrer, entrée dans « Applications et fonctionnalités » de Windows, ouverture des `.seproj` par double-clic. Mode silencieux `--silent` pour les déploiements.
- Workflow de release : un tag `vX.Y.Z` publie l'installeur Windows et Linux, la version portable, le zip des sources et `SHA256SUMS.txt`.
- Workflow CI (format, clippy, tests) sur chaque pull request vers `main`.
- **Wiki** : 18 pages en français (installation, premiers pas, premier jeu avec l'IA, concepts, architecture, technologies, formats, éditeur, Luau, MCP, rendu, ressources, multijoueur, déploiement, publication, FAQ, contribuer) dans `docs/wiki/`, publiées par `scripts/publish-wiki.ps1`.
- **Modèles d'écrans d'UI** : menu d'options complet (graphismes avec préréglages de qualité Bas / Moyen / Élevé / Ultra, audio, contrôles générés depuis `input.toml`, accessibilité) importable par l'IA en un appel (`ui_list_templates`, `ui_import_template`) ; champ `presets` dans les `.seui`.
- Dépôt professionnel : `CODEOWNERS`, modèles d'issues et de pull request, `SECURITY.md`, `CODE_OF_CONDUCT.md`, ce journal, guide du dépôt (`docs/depot.md`).

## [0.1.0] - 2026-12-20

Première version publique : phases 0 à 60 de la [feuille de route](ROADMAP.md) (fondations, multijoueur 1000 joueurs, ressources à chaud, éditeur, pixel art, 3D, rendu HDR, monde ouvert, personnages, IA pilote via MCP, gameplay, éditeur pro).
