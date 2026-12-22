<p align="center">
  <img src="docs/images/banniere.jpg" alt="SimpleEngine, le moteur de jeu pour tous" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ThomasGJack/SimpleEngine/releases/latest"><img alt="Dernière version" src="https://img.shields.io/github/v/release/ThomasGJack/SimpleEngine?include_prereleases&style=flat-square&color=f08a3c&label=version"></a>
  <a href="https://github.com/ThomasGJack/SimpleEngine/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/ThomasGJack/SimpleEngine/ci.yml?branch=main&style=flat-square&label=CI"></a>
  <a href="LICENSE"><img alt="Licence : GPL v3 avec exception pour les jeux" src="https://img.shields.io/badge/licence-GPL%20v3%20%2B%20exception%20jeux-orange?style=flat-square"></a>
  <img alt="Rust 1.100" src="https://img.shields.io/badge/Rust-1.100-b7410e?style=flat-square&logo=rust">
  <img alt="Scripts Luau" src="https://img.shields.io/badge/scripts-Luau-00a2ff?style=flat-square">
  <img alt="MCP : plus de 200 outils" src="https://img.shields.io/badge/MCP-200%2B%20outils-8a2be2?style=flat-square">
</p>

<p align="center">
  <a href="https://se.simplegames.fr"><b>Site officiel</b></a> ·
  <a href="https://github.com/ThomasGJack/SimpleEngine/releases/latest">Télécharger</a> ·
  <a href="https://github.com/ThomasGJack/SimpleEngine/wiki">Documentation</a> ·
  <a href="https://discord.gg/WWAdCtxHwz">Discord</a> ·
  <a href="https://youtube.com/@JackLania">YouTube</a>
</p>

---

**SimpleEngine** est un moteur de jeu 2D et 3D, gratuit et open source, dont l'objectif est simple : **permettre à tout le monde de créer un jeu vidéo**.

Une IA intégrée, pilotée via le protocole **MCP**, prend en charge la technique : elle construit les scènes, écrit et explique les scripts, teste le jeu et déploie le serveur. Le moteur, lui, est optimisé pour les projets les plus exigeants (multijoueur massif, 2D et 3D de qualité, mises à jour à chaud), afin qu'un débutant puisse réaliser en quelques heures un jeu ambitieux qui demanderait habituellement des semaines de développement.

<p align="center">
  <a href="docs/videos/intro_simpleengine.mp4"><img src="docs/images/intro.webp" alt="Introduction de SimpleEngine" width="720"></a>
</p>

> [!NOTE]
> SimpleEngine est en développement actif. Les API et les formats de fichiers peuvent encore évoluer.

## Points forts

| | |
|---|---|
| **Accessible à tous** | Décrivez votre jeu, l'IA le construit avec vous grâce à plus de 200 outils MCP couvrant tout le moteur. Chaque action est visible, expliquée et annulable. |
| **Multijoueur massif** | Serveur autoritaire à 20 Hz, zones d'intérêt, deltas compressés, prédiction et interpolation. 1000 joueurs par serveur en moins de 4 ms par tick, sharding multi-serveurs, persistance PostgreSQL. |
| **2D et 3D de qualité** | Pixel art, 2.5D ou 3D réaliste : rendu HDR sur `wgpu`, PBR, éclairage global dynamique, géométrie virtualisée, ciel, météo, eau et styles stylisés. |
| **Mises à jour à chaud** | Scripts Luau rechargés sans déconnexion, ressources diffusées en arrière-plan, moteur mis à jour avec reconnexion automatique des joueurs. |
| **IA embarquée pour les PNJ** | Des réseaux de quelques milliers de paramètres (`.sebrain`), entraînables et déterministes, exécutés sur le CPU du serveur sans service externe. |
| **Plateformes** | Windows, Linux, macOS, Steam Deck et navigateur web, fonctions Steam intégrées. Mobile en préparation. |

## Galerie

Captures réalisées directement dans SimpleEngine, sans retouche.

<table>
  <tr>
    <td colspan="2"><img src="docs/images/rendu_foret.jpg" alt="Forêt d'un million d'arbres"><br><sub><b>Géométrie massive</b> · un million d'arbres instanciés sur GPU, 72 FPS sur Radeon 780M intégrée</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/rendu_couchant.jpg" alt="Coucher de soleil d'automne"><br><sub><b>Ciel et saisons</b> · cycle jour/nuit dynamique</sub></td>
    <td width="50%"><img src="docs/images/rendu_orage.jpg" alt="Orage"><br><sub><b>Météo</b> · pluie, neige, brouillard et orage, transitions en direct</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/monde_ville.jpg" alt="Ville générée"><br><sub><b>Monde ouvert</b> · ville générée avec navigation</sub></td>
    <td width="50%"><img src="docs/images/monde_terrain.jpg" alt="Terrain"><br><sub><b>Terrain</b> · érosion, rivières, lacs et grottes</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/perso_createur.jpg" alt="Créateur de personnage"><br><sub><b>Créateur de personnage</b> · morphologie, vêtements, tissu simulé</sub></td>
    <td width="50%"><img src="docs/images/perso_foule.jpg" alt="Foule"><br><sub><b>Foules</b> · 1000 personnages animés, environ 200 FPS sur iGPU</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/reseau_200_bots.jpg" alt="Multijoueur 3D"><br><sub><b>Multijoueur 3D</b> · 200 clients, 20 Hz, 16 Ko/s par client</sub></td>
    <td width="50%"><img src="docs/images/reseau_shards.jpg" alt="Carte des shards"><br><sub><b>Sharding</b> · 3000 clients répartis sur 3 serveurs, sans coupure</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/2d_donjon.jpg" alt="Donjon 2D éclairé"><br><sub><b>2D</b> · lumières et ombres sur tilemap</sub></td>
    <td width="50%"><img src="docs/images/2d_village.jpg" alt="Village 2.5D"><br><sub><b>2.5D</b> · sprites éclairés par la scène 3D</sub></td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/images/editeur_reflexion_ia.jpg" alt="Raisonnement de l'IA dans l'éditeur"><br><sub><b>Raisonnement de l'IA</b> · chaque script généré est expliqué étape par étape et relié aux lignes de code</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/editeur_deploiement.jpg" alt="Déploiement en un clic"><br><sub><b>Déploiement</b> · un serveur en ligne en 13 s depuis l'éditeur</sub></td>
    <td width="50%"><img src="docs/images/admin_console_web.jpg" alt="Console web d'administration"><br><sub><b>Administration web</b> · joueurs, sanctions, métriques, anti-triche</sub></td>
  </tr>
</table>

## Fonctionnalités

<details open>
<summary><b>IA et MCP</b></summary>

- Serveur **MCP** intégré (`rmcp`), en Streamable HTTP sur `127.0.0.1` ou en stdio, avec jeton obligatoire et permissions par client.
- Plus de **200 outils** : scènes, composants, scripts, captures, rendu, terrain, végétation, animation, interface, audio, pixel art, build, serveur et administration.
- L'IA observe la scène, lit l'interface, joue au jeu et rédige un rapport de test.
- Chaque script généré est accompagné de son raisonnement (`.seflow`), lisible sans lire le code.
- IA embarquée pour les PNJ (`se_brain`) : réseaux MLP et GRU en entiers, 1000 PNJ en moins de 2 ms par tick sur un cœur.
</details>

<details>
<summary><b>Rendu</b></summary>

- `wgpu` (Vulkan, DirectX 12, Metal), pipeline HDR avec bloom, tonemapping et étalonnage.
- 3D : modèles `.glb`, PBR, ombres, animation squelettique, géométrie virtualisée, éclairage global dynamique, milliers de lumières ombrées.
- Ciel physique, cycle jour/nuit, saisons, six météos, eau et végétation.
- Shaders WGSL validés hors GPU (`naga`), particules, styles toon, peinture et rétro.
- 2D : sprites par lots, filtrage par ressource, tilemaps, lumières et ombres 2D, 2.5D.
</details>

<details>
<summary><b>Réseau et serveur</b></summary>

- UDP via `renet2`, serveur autoritaire à pas fixe (20 Hz, 10 Hz pour les entités lointaines).
- Zones d'intérêt par grille, deltas, positions quantifiées sur 16 bits, priorité par distance.
- Prédiction du joueur local et interpolation des autres.
- Sharding, voix et chat de proximité, comptes, liste de serveurs, file d'attente.
- Persistance **PostgreSQL** (`sqlx`), reconnexion par jeton.
- Administration web, anti-triche, modération, outils RGPD, déploiement Docker.
</details>

<details>
<summary><b>Éditeur et outils</b></summary>

- Éditeur `egui` à panneaux ancrables, détachables sur plusieurs écrans.
- Annulation universelle : éditeur, scripts et IA passent par le même système de commandes.
- Éditeur pixel art, cinématiques, mode photo, replays, pipeline d'assets.
- Build en un clic vers une archive `.sepak`, intégration Steam.
- Mode `--headless` pour le serveur, les tests et l'IA.
</details>

<details>
<summary><b>Gameplay</b></summary>

- Scripts **Luau** typés et isolés : l'état réside dans l'ECS, un script se recharge à tout moment sans perte.
- Systèmes prêts à l'emploi : inventaire, artisanat, économie, quêtes, dialogues, compétences, métiers, survie.
- Personnages : animation avancée, créateur, tissu, foules, ragdoll actif.
- Monde ouvert : terrain, streaming par tuiles, navigation, construction par les joueurs, véhicules.
- Physique 2D et 3D déterministe (`rapier`), audio spatial et musique dynamique (`kira`).
- Mods : kit de création, format `.semod`, API Luau isolée avec permissions, compatibles multijoueur ([guide](https://github.com/ThomasGJack/SimpleEngine/wiki/Mods)).
</details>

## Performances

Chaque étape du développement est validée par un critère chiffré, mesuré par un test automatisé.

| Scénario | Résultat | Test |
|---|---|---|
| 1000 joueurs sur un serveur | tick moyen **3,97 ms** à 20 Hz, **4 Ko/s** par client | `crates/server/tests/load.rs` |
| Foule dense de 1000 joueurs | **8 Ko/s** par joueur | `crates/server/tests/bandwidth.rs` |
| Forêt d'un million d'arbres | **72 FPS** sur Radeon 780M intégrée | exemple `forest` de `se_render` |
| 1000 personnages animés | **~200 FPS** sur Radeon 780M intégrée | `crowd_bench.json` |
| Économie avec 1000 joueurs | 146 000 échanges, **aucune duplication** | `crates/gameplay/tests/economy_bots.rs` |
| Déploiement d'un serveur | en ligne en **13 s** | `crates/editor/tests/deploy_docker.rs` |
| Anti-triche | **12 / 12** types de triche détectés | `crates/server/tests/anticheat.rs` |

## Architecture

```mermaid
flowchart LR
    IA["Agent IA"] -- MCP --> CMD
    ED["Éditeur"] --> CMD
    LU["Scripts Luau"] --> CMD
    CMD["Système de commandes<br/>annulation · historique"] --> ECS[("ECS<br/>bevy_ecs")]
    ECS --> RENDER["Rendu wgpu<br/>2D · 3D · HDR"]
    ECS --> NET["Réseau renet2<br/>AOI · deltas · shards"]
    NET <--> SRV["Serveur autoritaire<br/>20 Hz"]
    SRV --> DB[("PostgreSQL")]
```

1. **L'état réside dans l'ECS**, jamais dans les scripts : un script se recharge sans perte de données.
2. **Toute modification passe par le système de commandes** : l'éditeur, l'IA et les scripts partagent les mêmes actions, l'annulation et l'historique.
3. **Le serveur fait autorité** : le client affiche, prédit ses propres déplacements et interpole ceux des autres.

| Domaine | Technologies |
|---|---|
| Langage | **Rust** 1.100, workspace Cargo de plus de 45 crates |
| Rendu | `wgpu`, `naga`, `glam`, `gltf` |
| ECS | `bevy_ecs` |
| Scripts | **Luau** via `mlua` |
| IA | **MCP** via `rmcp`, `tokio`, `axum` |
| Réseau | `renet2` (UDP), WebTransport et WebSocket, `zstd` |
| Persistance | PostgreSQL via `sqlx` |
| Physique | `rapier2d`, `rapier3d` |
| Audio | `kira` |
| Éditeur | `egui`, `egui_dock` |
| Distribution | archives `.sepak`, `steamworks`, Docker |

Les fichiers du moteur (`.seproj`, `.sescene`, `.seprefab`, `.seres`, `.seserver`…) sont en JSON ou TOML, lisibles et versionnables. Détails dans le [wiki](https://github.com/ThomasGJack/SimpleEngine/wiki/Formats-de-fichiers).

## Installation

Téléchargez **`SimpleEngine-Setup-<version>-windows-x64.exe`** depuis la [dernière version](https://github.com/ThomasGJack/SimpleEngine/releases/latest). L'installeur ne demande pas de droits administrateur et permet ensuite de mettre à jour, réparer ou désinstaller le moteur.

> [!IMPORTANT]
> L'installeur n'est pas encore signé numériquement. Si Windows SmartScreen s'affiche, choisissez **Informations complémentaires** puis **Exécuter quand même**. L'intégrité du fichier se vérifie avec `SHA256SUMS.txt` : `Get-FileHash .\SimpleEngine-Setup-*.exe`.

<p align="center"><img src="docs/images/installeur.jpg" alt="SimpleEngine Setup" width="100%"></p>

Chaque version publie aussi une version portable (`.zip`), une version Linux, le code source et les empreintes `SHA256SUMS.txt`. Voir [`docs/installeur.md`](docs/installeur.md).

## Compiler depuis les sources

**Prérequis :** [`rustup`](https://rustup.rs) (Rust 1.100 est installé automatiquement), Visual Studio Build Tools (C++) sous Windows, `libasound2-dev` et `libudev-dev` sous Linux, et un GPU compatible Vulkan ou DirectX 12.

```bash
git clone https://github.com/ThomasGJack/SimpleEngine.git
cd SimpleEngine

cargo run -p editor                                 # éditeur
cargo run -p client                                 # runtime du jeu
cargo run -p server -- --headless                   # serveur sans fenêtre
cargo run --release -p se_render --example forest   # démonstration de rendu
```

### Connecter une IA

L'éditeur et le client exposent un serveur MCP sur `127.0.0.1:7878`. Le jeton est généré dans `<projet>/.simpleengine/mcp.toml` (ignoré par Git). Ajoutez ce serveur à votre client MCP (Claude Code, Claude Desktop…), puis décrivez ce que vous voulez construire.

### Vérifier

```bash
cargo fmt
cargo clippy -- -D warnings
cargo test
```

Ou en une commande : `scripts/ci.sh` (Linux, macOS) et `scripts/ci.ps1` (Windows).

## Feuille de route

Le développement est découpé en phases, chacune validée par un test mesurable. La feuille de route actuelle améliore le moteur système par système : physique, lumière, matériaux, véhicules, animation, son, réseau, éditeur. Les phases terminées sont dans [`docs/roadmap-archive.md`](docs/roadmap-archive.md). L'avancement est publié en direct sur [se.simplegames.fr](https://se.simplegames.fr/#roadmap) et détaillé dans [`ROADMAP.md`](ROADMAP.md).

## Documentation

| Document | Contenu |
|---|---|
| [Wiki](https://github.com/ThomasGJack/SimpleEngine/wiki) | Guides et tutoriels |
| [`INDEX.md`](INDEX.md) | Carte du code : crates, modules, fonctions clés |
| [`ROADMAP.md`](ROADMAP.md) | Ligne directrice : règles, vagues, phases à venir et critères de validation |
| [`docs/roadmap-archive.md`](docs/roadmap-archive.md) | Phases terminées et leurs mesures |
| [`docs/decisions.md`](docs/decisions.md) | Décisions techniques |
| [`CLAUDE.md`](CLAUDE.md) | Règles d'architecture, pour les contributeurs humains et IA |
| [`docs/deploiement.md`](docs/deploiement.md) | Déployer un serveur |
| [`docs/administration.md`](docs/administration.md) | Administrer un serveur |
| [`CHANGELOG.md`](CHANGELOG.md) | Journal des versions |

## Contribuer

Les issues et les pull requests sont les bienvenues. Consultez [`CONTRIBUTING.md`](CONTRIBUTING.md) et le [code de conduite](CODE_OF_CONDUCT.md). Les failles de sécurité se signalent en privé : voir [`SECURITY.md`](SECURITY.md).

## Licence

SimpleEngine est un logiciel libre, sous licence [GNU GPL v3](LICENSE) avec l'[exception « Jeux libres »](EXCEPTION-JEUX.md), sur le modèle de Blender.

- Les jeux créés avec SimpleEngine peuvent être vendus sur toutes les plateformes, Steam et consoles compris, **sans redevance**.
- Le code et les contenus de vos jeux restent votre propriété et n'ont pas à être publiés.
- Le moteur peut être étudié, modifié et redistribué. Une version modifiée du moteur qui est distribuée doit publier ses modifications du moteur sous la même licence.
- Les forks doivent porter un autre nom et la mention « Basé sur SimpleEngine » ; le nom et le logo sont réservés au projet officiel ([`TRADEMARK.md`](TRADEMARK.md)).
- Les jeux mentionnent « Fait avec SimpleEngine » dans leurs crédits, avec la ligne `Required Notice:` d'[`EXCEPTION-JEUX.md`](EXCEPTION-JEUX.md).

Ce résumé n'a pas de valeur juridique : seuls [`LICENSE`](LICENSE) et [`EXCEPTION-JEUX.md`](EXCEPTION-JEUX.md) font foi. Les éléments de tiers gardent leur propre licence (par exemple la police Manrope, sous licence OFL, et les [mesures KEMAR](crates/audio/data/LISEZMOI.md) de Bill Gardner et Keith Martin, MIT Media Lab).

---

<p align="center"><sub>SimpleEngine est un projet <a href="https://simplegames.fr">SimpleGames</a>.</sub></p>
