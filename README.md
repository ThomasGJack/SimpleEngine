<p align="center">
  <img src="docs/images/banniere.jpg" alt="SimpleEngine — le moteur de jeu piloté par l'IA" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ThomasGJack/SimpleEngine/releases/latest"><img alt="Dernière version" src="https://img.shields.io/github/v/release/ThomasGJack/SimpleEngine?include_prereleases&style=flat-square&color=f08a3c&label=version"></a>
  <a href="https://github.com/ThomasGJack/SimpleEngine/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/ThomasGJack/SimpleEngine/ci.yml?branch=main&style=flat-square&label=CI"></a>
  <a href="LICENSE"><img alt="Licence : GPL v3 + exception jeux" src="https://img.shields.io/badge/licence-GPL%20v3%20%2B%20exception%20jeux-orange?style=flat-square"></a>
  <img alt="Rust 1.100" src="https://img.shields.io/badge/Rust-1.100-b7410e?style=flat-square&logo=rust">
  <img alt="wgpu 30" src="https://img.shields.io/badge/rendu-wgpu%2030-4b6bfb?style=flat-square">
  <img alt="Vulkan · DirectX 12" src="https://img.shields.io/badge/GPU-Vulkan%20%C2%B7%20DirectX%2012-555?style=flat-square">
  <img alt="Scripts Luau" src="https://img.shields.io/badge/scripts-Luau-00a2ff?style=flat-square">
  <img alt="MCP : plus de 200 outils" src="https://img.shields.io/badge/MCP-200%2B%20outils-8a2be2?style=flat-square">
  <img alt="Statut : en développement actif" src="https://img.shields.io/badge/statut-d%C3%A9veloppement%20actif-yellow?style=flat-square">
</p>

<p align="center">
  <a href="docs/videos/intro_simpleengine.mp4"><img src="docs/images/intro.webp" alt="Intro SimpleEngine : le monogramme SE forgé au marteau" width="720"></a>
  <br><sub>🎬 Intro officielle (10 s). <a href="docs/videos/intro_simpleengine.mp4">Voir la vidéo avec le son</a></sub>
</p>

<p align="center">
  <a href="#-pourquoi-simpleengine">Pourquoi</a> ·
  <a href="#-galerie">Galerie</a> ·
  <a href="#-fonctionnalités">Fonctionnalités</a> ·
  <a href="#-performances-mesurées">Performances</a> ·
  <a href="#-technologies">Technologies</a> ·
  <a href="#-installer">Installer</a> ·
  <a href="#-démarrer">Démarrer</a> ·
  <a href="#-feuille-de-route">Feuille de route</a> ·
  <a href="#-licence">Licence</a>
</p>

---

**SimpleEngine** est un moteur de jeu vidéo 2D et 3D écrit en **Rust**, conçu dès le premier jour pour être **piloté par une IA** via le protocole **MCP**, et pour faire tourner des jeux **multijoueur massifs** : jusqu'à **1000 joueurs par serveur**, et davantage avec le sharding.

L'objectif : que tu n'aies presque plus qu'à **donner des idées et tester**. L'IA crée les scènes, écrit les scripts, génère les assets, joue au jeu, mesure les performances et déploie le serveur, avec exactement les mêmes outils que l'éditeur.

Genres visés : les jeux à rythme lent comme le MMO, la survie, le RP et la simulation de vie.

> [!NOTE]
> SimpleEngine est en développement actif. Les APIs et les formats de fichiers peuvent encore changer.

## ✨ Pourquoi SimpleEngine

<table>
  <tr>
    <td width="33%" valign="top">
      <h3>🤖 L'IA aux commandes</h3>
      Plus de 200 outils <b>MCP</b> couvrent tout le moteur : scènes, scripts, rendu, terrain, animation, UI, audio, build, serveur. Chaque action de l'IA passe par le système de commandes, elle est donc <b>annulable avec Ctrl+Z</b> et notée dans un journal lisible.
    </td>
    <td width="33%" valign="top">
      <h3>🌍 Massivement multijoueur</h3>
      Serveur <b>autoritaire</b> à 20 Hz, zones d'intérêt par grille, deltas quantifiés, prédiction locale et interpolation. <b>1000 bots</b> sur un serveur à moins de 4 ms par tick, sharding multi-serveurs, persistance PostgreSQL.
    </td>
    <td width="33%" valign="top">
      <h3>🔥 Mises à jour à chaud</h3>
      Façon FiveM : un jeu est un ensemble de <b>ressources</b>. Scripts Luau rechargés sans déconnexion, assets diffusés en arrière-plan, et même le cœur du moteur mis à jour avec reconnexion automatique des joueurs.
    </td>
  </tr>
  <tr>
    <td width="33%" valign="top">
      <h3>🎨 Rendu moderne</h3>
      Pipeline <b>HDR</b> sur <code>wgpu</code>, PBR, géométrie massive (un million d'arbres à plus de 60 FPS sur un GPU intégré), ciel dynamique, météo, eau, styles toon, peint ou PS1.
    </td>
    <td width="33%" valign="top">
      <h3>🧠 Instinct : mini IA locales</h3>
      Des cerveaux de quelques milliers de paramètres (<code>.sebrain</code>) pour les PNJ, déterministes au bit près, qui tournent sur le CPU du serveur sans aucun service en ligne.
    </td>
    <td width="33%" valign="top">
      <h3>📄 Tout en texte</h3>
      Scènes, prefabs, ressources, configs, sprites, UI : du JSON ou du TOML lisible et versionné. Parfait pour Git, pour les revues de code et pour une IA qui lit et écrit les fichiers.
    </td>
  </tr>
</table>

## 🖼️ Galerie

> Toutes les images ci-dessous sont des captures réelles du moteur, sauf les deux maquettes d'interface signalées comme telles.

### Rendu et nature

<table>
  <tr>
    <td colspan="2"><img src="docs/images/rendu_foret.jpg" alt="Forêt d'un million d'arbres"><br><sub><b>Géométrie massive</b> : un million d'arbres instanciés sur GPU, plantés par l'IA via MCP (72 FPS sur une Radeon 780M intégrée).</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/rendu_couchant.jpg" alt="Coucher de soleil d'automne"><br><sub><b>Ciel et saisons</b> : cycle jour/nuit sans précalcul, couchant d'automne.</sub></td>
    <td width="50%"><img src="docs/images/rendu_orage.jpg" alt="Orage"><br><sub><b>Météo</b> : pluie, neige, brouillard, orage, transitions en direct.</sub></td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/images/rendu_meteo.jpg" alt="Les six météos"><br><sub>Les six météos, la nuit et l'automne, côte à côte.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/rendu_styles.jpg" alt="Matériaux et effets"><br><sub><b>Matériaux, shaders, particules</b> créés par l'IA et vérifiés par capture.</sub></td>
    <td width="50%"><img src="docs/images/monde_terrain.jpg" alt="Terrain"><br><sub><b>Terrain</b> procédural avec érosion, rivière, lac et grottes.</sub></td>
  </tr>
</table>

### Monde ouvert

<table>
  <tr>
    <td width="50%"><img src="docs/images/monde_ville.jpg" alt="Ville générée"><br><sub><b>Remplir le monde</b> : une ville générée avec ses rues et sa navigation.</sub></td>
    <td width="50%"><img src="docs/images/monde_construction.jpg" alt="200 maisons construites"><br><sub><b>Monde modifiable</b> : 200 maisons bâties par des bots, toujours là après un redémarrage du serveur.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/monde_vehicules.jpg" alt="Véhicules"><br><sub><b>Véhicules et montures</b> : voitures, avion, bateau.</sub></td>
    <td width="50%"><img src="docs/images/reseau_200_bots.jpg" alt="200 bots en 3D"><br><sub><b>Multijoueur 3D</b> : 200 bots animés, 20 Hz, 16 Ko/s par client.</sub></td>
  </tr>
</table>

### Personnages

<table>
  <tr>
    <td width="50%"><img src="docs/images/perso_createur.jpg" alt="Créateur de personnage"><br><sub><b>Créateur de personnage</b> : morphologie, vêtements, couleurs, tissu simulé.</sub></td>
    <td width="50%"><img src="docs/images/perso_variantes.jpg" alt="50 personnages"><br><sub>50 personnages tous différents, générés à partir du même modèle.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/perso_foule.jpg" alt="Foule"><br><sub><b>Foules</b> : 1000 personnages animés à environ 200 FPS sur iGPU, avec LOD.</sub></td>
    <td width="50%"><img src="docs/images/perso_ragdoll.jpg" alt="Ragdoll actif"><br><sub><b>Ragdoll actif</b> : se rattraper, mains en avant, chute puis relevé animé, décidé par le serveur.</sub></td>
  </tr>
</table>

### 2D et 2.5D

<table>
  <tr>
    <td width="50%"><img src="docs/images/2d_donjon.jpg" alt="Donjon 2D éclairé"><br><sub><b>Lumières et ombres 2D</b> sur tilemap.</sub></td>
    <td width="50%"><img src="docs/images/2d_village.jpg" alt="Village 2.5D"><br><sub><b>2.5D</b> : sprites dans une scène éclairée par le soleil 3D.</sub></td>
  </tr>
</table>

### Éditeur

<table>
  <tr>
    <td colspan="2"><img src="docs/images/editeur_reflexion_ia.jpg" alt="Réflexion de l'IA"><br><sub><b>Voir la réflexion de l'IA</b> : chaque script écrit par l'IA est expliqué étape par étape, relié aux lignes de code et au journal.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/editeur_cinematique.jpg" alt="Panneau cinématique"><br><sub><b>Cinématiques</b>, mode photo et replays.</sub></td>
    <td width="50%"><img src="docs/images/editeur_pixel_art.jpg" alt="Éditeur pixel art"><br><sub><b>Éditeur pixel art</b> intégré : calques, palette, animations, import Aseprite.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/editeur_profileur.jpg" alt="Profileur"><br><sub><b>Profileur</b> intégré à l'éditeur (en cours).</sub></td>
    <td width="50%"><img src="docs/images/editeur_deploiement.jpg" alt="Déploiement en un clic"><br><sub><b>Déploiement en un clic</b> : un serveur en ligne en 13 secondes depuis l'éditeur.</sub></td>
  </tr>
</table>

### Exploitation, IA et interface

<table>
  <tr>
    <td width="50%"><img src="docs/images/admin_console_web.jpg" alt="Console web d'administration"><br><sub><b>Console web d'administration</b> : joueurs, sanctions, métriques, anti-triche.</sub></td>
    <td width="50%"><img src="docs/images/reseau_shards.jpg" alt="Carte des shards"><br><sub><b>Sharding</b> : 3000 bots répartis sur 3 serveurs, frontières traversées sans coupure.</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/ia_pietons.jpg" alt="Piétons IA"><br><sub><b>Instinct</b> : des piétons guidés par un seul petit cerveau entraîné, sans comportement scripté.</sub></td>
    <td width="50%"><img src="docs/images/launcher.jpg" alt="Launcher"><br><sub><b>Launcher</b> : actualités, liste de serveurs, mises à jour (en cours).</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/ui_maquette_editeur.jpg" alt="Maquette de l'éditeur"><br><sub><i>Maquette</i> de la future interface de l'éditeur (thème Forge).</sub></td>
    <td width="50%"><img src="docs/images/ui_maquette_hud.jpg" alt="Maquette du HUD"><br><sub><i>Maquette</i> de l'interface en jeu (HUD, mini-carte, barre d'actions).</sub></td>
  </tr>
</table>

## 🧩 Fonctionnalités

<details open>
<summary><b>🤖 IA et MCP</b></summary>

- Serveur **MCP** intégré (`rmcp`), en Streamable HTTP sur `127.0.0.1` uniquement ou en stdio, avec jeton obligatoire et permissions par client (`read`, `scenes`, `scripts`, `run`).
- Plus de **200 outils** : scènes, composants, scripts, captures d'écran, rendu, terrain, végétation, animation, UI, audio, pixel art, build, serveur, administration.
- **L'IA voit et joue** : elle lit l'UI, observe la scène, appuie sur les actions, filme une vidéo et écrit un rapport de playtest.
- **Réflexion IA** (`.seflow`) : le déroulé expliqué de chaque script, lisible sans lire le code.
- **Agents autonomes** qui travaillent en parallèle, génération de contenu et « un jeu en une conversation ».
- **Instinct, les mini IA locales** (`se_brain`) : réseaux MLP / GRU en entiers, 1000 PNJ en moins de 2 ms par tick sur un seul cœur.
</details>

<details>
<summary><b>🎨 Rendu</b></summary>

- `wgpu` (Vulkan et DirectX 12 ; macOS et Steam Deck prévus en phase 61), pipeline **HDR** avec post-traitement (bloom, tonemapping, étalonnage).
- 3D : modèles `.glb`, PBR, ombres, squelettes animés ; géométrie massive instanciée.
- Ciel physique, cycle jour/nuit, saisons, 6 météos, eau, végétation.
- Matériaux et shaders WGSL validés hors GPU (`naga`), particules, styles toon / peint / PS1.
- 2D : sprites par lots, filtrage `nearest` ou `linear` par asset, tilemaps, lumières et ombres 2D, 2.5D.
</details>

<details>
<summary><b>🌐 Réseau et serveur</b></summary>

- UDP via `renet2`, serveur autoritaire à pas fixe (20 Hz, 10 Hz pour les entités lointaines).
- Zones d'intérêt par grille (~50 m), deltas, positions quantifiées sur 16 bits, priorité par distance.
- Prédiction du joueur local, interpolation des autres, sans rollback.
- Sharding et zones multi-serveurs, voix et chat de proximité, comptes, liste de serveurs, file d'attente.
- Persistance **PostgreSQL** (`sqlx`) par lots et à chaque déconnexion, reconnexion par jeton.
- Administration web, anti-triche (12 types de triche détectés), modération, outils RGPD, déploiement Docker.
</details>

<details>
<summary><b>🛠️ Éditeur et outils</b></summary>

- Éditeur `egui` à panneaux ancrables : hiérarchie, inspecteur, viewport, console, journal IA, assets.
- Undo / redo universel : éditeur, scripts et IA passent tous par le même système de commandes.
- Éditeur pixel art, cinématiques, mode photo, replays, pipeline d'assets (KTX2, PSD).
- Build en un clic vers une archive `.sepak`, intégration Steam (derrière une feature Cargo).
- Mode `--headless` pour le serveur, les tests et l'IA.
</details>

<details>
<summary><b>🎮 Gameplay prêt à l'emploi</b></summary>

- Scripts **Luau** typés et sandboxés : l'état vit dans l'ECS, un script se recharge à tout moment sans perte.
- Ressources officielles : inventaire, craft, économie, quêtes à embranchements, dialogues, compétences, métiers, survie.
- Personnages : animation avancée, créateur, tissu (NeDO), foules, ragdoll actif.
- Monde ouvert : terrain, streaming par tuiles, peuplement et navigation, construction par les joueurs, véhicules.
- Physique 2D et 3D déterministe (`rapier2d`, `rapier3d`), audio spatial et musique dynamique (`kira`).
- Input par actions (`input.toml`, clavier, souris, manettes via `gilrs`), localisation par fichiers JSON.
</details>

## 📊 Performances mesurées

Chaque phase du moteur se termine par un critère chiffré, vérifié par un test automatisé ou une mesure réelle.

| Scénario | Résultat | Preuve |
|---|---|---|
| 1000 bots sur un serveur | tick moyen **3,97 ms** à 20 Hz, **4 Ko/s** par client | `crates/server/tests/load.rs` |
| Foule serrée de 1000 bots | **8 Ko/s** par joueur (contre 16 Ko/s avant optimisation) | `crates/server/tests/bandwidth.rs` |
| Forêt d'un million d'arbres | **72 FPS** sur Radeon 780M intégrée, 1280×720 | exemple `forest` de `se_render` |
| 1000 personnages animés | **~200 FPS** sur Radeon 780M intégrée | `crowd_bench.json` |
| 200 bots en 3D | 5,2 ms par tick, **16 Ko/s** par client | `crates/server/tests/load3d.rs` |
| Économie avec 1000 bots | 72 000 ticks, ~146 000 échanges, **zéro duplication** | `crates/gameplay/tests/economy_bots.rs` |
| Déploiement d'un serveur | en ligne en **13 s** depuis l'éditeur | `crates/editor/tests/deploy_docker.rs` |
| Anti-triche | **12 / 12** types de triche détectés | `crates/server/tests/anticheat.rs` |

## 🧱 Technologies

| Domaine | Technologies |
|---|---|
| Langage | **Rust** 1.100 (version épinglée), workspace Cargo de 47 crates |
| Rendu | `wgpu`, `naga` (WGSL), `glam`, `gltf`, `image` |
| ECS | `bevy_ecs` (seul, sans Bevy complet) |
| Scripting | **Luau** via `mlua`, sandbox activée, hot reload avec `notify` |
| IA | **MCP** via `rmcp` (Streamable HTTP + stdio), `tokio`, `axum` |
| Réseau | `renet2` (UDP), réplication par composants maison, `zstd` |
| Persistance | PostgreSQL via `sqlx` |
| Physique | `rapier2d`, `rapier3d` (déterminisme renforcé), AABB maison |
| Audio | `kira` (bus musique, effets, UI) |
| Éditeur | `egui`, `egui-wgpu`, `egui-winit`, `egui_dock` |
| UI en jeu | système maison + `taffy` (layout) + `ab_glyph` |
| Fenêtre et input | `winit`, `gilrs` |
| Données | `serde`, `serde_json`, `toml` |
| Distribution | `zip` (`.sepak`), `steamworks`, Docker |
| 3D externe | Blender (`bpy`) comme générateur de modèles |

### Architecture

```mermaid
flowchart LR
    IA["🤖 IA (Claude, etc.)"] -- MCP --> CMD
    ED["🛠️ Éditeur egui"] --> CMD
    LU["📜 Scripts Luau"] --> CMD
    CMD["Système de commandes<br/>undo · redo · journal IA"] --> ECS[("ECS<br/>bevy_ecs")]
    ECS --> RENDER["Rendu wgpu<br/>2D · 3D · HDR"]
    ECS --> NET["Réseau renet2<br/>AOI · deltas · shards"]
    NET <--> SRV["Serveur autoritaire<br/>20 Hz · headless"]
    SRV --> DB[("PostgreSQL")]
```

Trois règles tiennent l'ensemble :

1. **L'état vit dans l'ECS**, jamais dans les scripts : on recharge un script sans rien perdre.
2. **Tout passe par le système de commandes** : l'éditeur, l'IA et les scripts partagent les mêmes actions, donc l'undo et le journal sont gratuits.
3. **Le serveur décide**, le client affiche, prédit son propre déplacement et interpole les autres.

### Formats de fichiers

Tous lisibles et versionnés, avec un champ `"version"`.

| Extension | Contenu | | Extension | Contenu |
|---|---|---|---|---|
| `.seproj` | Projet de jeu (TOML) | | `.sesprite` | Sprite pixel art (JSON) |
| `.sescene` | Scène ou carte (JSON) | | `.seanim` | Animations (JSON) |
| `.seprefab` | Modèle d'entité (JSON) | | `.sepalette` | Palette (JSON) |
| `.seres` | Manifeste de ressource (TOML) | | `.sebrain` | Mini IA (TOML + `.bin`) |
| `.seserver` | Config serveur (TOML) | | `.seflow` | Réflexion IA d'un script (JSON) |
| `.semanifest` | Assets + hash (JSON) | | `.sepak` | Archive de distribution (Zip) |

## 📦 Installer

Télécharge **`SimpleEngine-Setup-<version>-windows-x64.exe`** depuis la [dernière release](https://github.com/ThomasGJack/SimpleEngine/releases/latest) et lance-le : un clic sur **Installer**, sans droits administrateur. L'installeur **SimpleEngine Setup** (made by SimpleGames) crée les raccourcis, s'ajoute aux applications de Windows et sert ensuite de hub pour **mettre à jour**, **réparer** ou **désinstaller** le moteur.

> [!IMPORTANT]
> **Windows affiche « Windows a protégé votre ordinateur » ?** C'est normal : l'installeur n'est pas signé numériquement (un certificat coûte 100 à 300 € par an, et SimpleEngine est gratuit). Clique sur **Informations complémentaires**, puis sur **Exécuter quand même**. Pour vérifier que le fichier est bien l'officiel, compare son empreinte avec `SHA256SUMS.txt` de la release : `Get-FileHash .\SimpleEngine-Setup-*.exe` dans PowerShell.

<p align="center"><img src="docs/images/installeur.jpg" alt="SimpleEngine Setup : installation en un clic, vitrine pendant la copie, hub des versions" width="100%"></p>

Chaque release contient aussi la version portable (`.zip`), une version Linux, le **code source de la version** (`SimpleEngine-<version>-sources.zip`) et les empreintes `SHA256SUMS.txt`. Détails : [`docs/installeur.md`](docs/installeur.md).

## 🚀 Démarrer

Pour compiler le moteur depuis les sources.

### Pré-requis

- [`rustup`](https://rustup.rs) avec Rust 1.100 (installé automatiquement grâce à `rust-toolchain.toml`).
- **Windows** : Visual Studio Build Tools (C++), nécessaires pour compiler Luau via `mlua`.
- **Linux** : `libasound2-dev`, `libudev-dev` et `libxkbcommon-x11-0`.
- Un GPU compatible Vulkan ou DirectX 12.

### Compiler et lancer

```bash
git clone https://github.com/ThomasGJack/SimpleEngine.git
cd SimpleEngine

cargo run -p editor                                   # l'éditeur
cargo run -p client                                   # le runtime du jeu
cargo run -p server -- --headless                     # un serveur sans fenêtre
cargo run --release -p se_render --example forest     # la forêt d'un million d'arbres
```

Pour ouvrir le projet d'exemple Pong dans l'éditeur :

```bash
cargo run -p editor -- --project examples/pong --scene examples/pong/assets/scenes/pong.sescene
```

### Brancher une IA

L'éditeur et le client démarrent un serveur MCP sur `127.0.0.1:7878`. Le jeton est généré dans `<projet>/.simpleengine/mcp.toml` (ignoré par Git). Ajoute ce serveur à ton client MCP (Claude Code, Claude Desktop…) et demande-lui par exemple : *« crée une forêt autour du village et montre-moi une capture »*.

```bash
cargo run -p client -- examples/quete/assets/scenes/quete.sescene --mcp --paused
```

### Vérifier

```bash
cargo fmt
cargo clippy -- -D warnings
cargo test
```

Ou en une commande : `scripts/ci.sh` (Linux, macOS) et `scripts/ci.ps1` (Windows).

## 🗺️ Feuille de route

Le moteur avance par **phases**, chacune validée par un critère mesurable. **53 phases sur 71** sont terminées.

| Bloc | Contenu | État |
|---|---|---|
| A à E | Fondations, multijoueur, ressources à chaud, outils créatifs, 3D | ✅ terminé |
| F | Rendu haut de gamme (HDR, géométrie massive, nature, matériaux) | 🟡 ombres GI et ray tracing en cours |
| G à I | 2D avancée, monde ouvert, personnages | ✅ terminé |
| J et K | Réseau au-delà de 1000 joueurs, exploitation et sécurité | 🟡 client navigateur à venir |
| L | L'IA pilote tout | 🟡 couverture MCP à 100 % en cours |
| M | Gameplay prêt à l'emploi (inventaire, quêtes, survie, RP ; life sim, MMO, PNJ à venir) | 🟡 en cours |
| N et O | Éditeur pro, plateformes, langues, accessibilité | 🟡 en cours |
| P | Premier jeu de démo public | ⏳ à venir |
| Q | Instinct : mini IA locales entraînables | ✅ terminé |

Le détail de chaque phase et de son critère de validation est dans [`ROADMAP.md`](ROADMAP.md).

## 📚 Documentation

| Document | Contenu |
|---|---|
| [`INDEX.md`](INDEX.md) | Où se trouve chaque crate, module et fonction importante |
| [`ROADMAP.md`](ROADMAP.md) | Les phases du projet et leur critère de validation |
| [`docs/decisions.md`](docs/decisions.md) | Les décisions techniques validées |
| [`CLAUDE.md`](CLAUDE.md) | Les règles d'architecture, pour les humains comme pour l'IA |
| [`docs/administration.md`](docs/administration.md) | Administrer un serveur |
| [`docs/deploiement.md`](docs/deploiement.md) | Déployer un serveur |
| [`docs/blender.md`](docs/blender.md) | Générer des modèles 3D avec Blender |
| [`docs/ui-design.md`](docs/ui-design.md) | Le design de l'interface |
| [`docs/installeur.md`](docs/installeur.md) | L'installeur SimpleEngine Setup |
| [Wiki](https://github.com/ThomasGJack/SimpleEngine/wiki) ([`docs/wiki/`](docs/wiki/Home.md)) | Guides, tutoriels, technologies du moteur |
| [`docs/depot.md`](docs/depot.md) | Branches, protection de `main`, sortir une version |
| [`CHANGELOG.md`](CHANGELOG.md) | Le journal des versions |

## 🤝 Contribuer

Les issues (bugs, idées, questions) et les pull requests sont les bienvenues. Lis [`CONTRIBUTING.md`](CONTRIBUTING.md) avant de proposer une PR et respecte le [code de conduite](CODE_OF_CONDUCT.md). Une faille de sécurité se signale en privé : voir [`SECURITY.md`](SECURITY.md).

## 📜 Licence

SimpleEngine est un **logiciel libre et gratuit**, sur le modèle de Blender : licence [GNU GPL v3](LICENSE) avec l'[exception « Jeux libres »](EXCEPTION-JEUX.md). En une phrase : **le moteur appartient à la communauté, tes jeux t'appartiennent.**

En clair (ce résumé n'a pas de valeur juridique, seuls [`LICENSE`](LICENSE) et [`EXCEPTION-JEUX.md`](EXCEPTION-JEUX.md) font foi) :

- ✅ Tu peux créer des jeux et des mini-jeux avec SimpleEngine et **les vendre**, sur toutes les plateformes (Steam et consoles compris), de toutes les façons (achat, abonnement, achats en jeu, pub…), **sans redevance, sans royalties, sans rien à payer**. Que tu sois pro, amateur ou débutant.
- ✅ Le code de ton jeu et tes contenus (scènes, scripts, assets, histoire…) t'appartiennent : tu n'as pas à les publier.
- ✅ Tu peux lire, modifier et améliorer le moteur, le partager, en faire un fork, proposer des issues et des pull requests.
- 🔁 Le moteur reste libre pour toujours : si tu distribues une version modifiée du moteur (seule ou dans ton jeu), tu publies le code source de **tes modifications du moteur** sous la même licence. Ton jeu, lui, reste fermé si tu veux.
- 🔀 Les forks du moteur sont permis, mais ils gardent la mention « Basé sur SimpleEngine » et prennent un autre nom : le nom et le logo SimpleEngine sont réservés au projet officiel ([`TRADEMARK.md`](TRADEMARK.md), kit logo dans [`assets/branding/`](assets/branding/)).
- 📝 Dans un jeu : mettre dans les crédits ou un fichier de licences « Fait avec SimpleEngine », la ligne `Required Notice:` d'[`EXCEPTION-JEUX.md`](EXCEPTION-JEUX.md) et le lien vers le code source du moteur.

Les éléments de tiers inclus dans le dépôt gardent leur propre licence (par exemple la police Manrope, sous licence OFL : [`assets/fonts/OFL.txt`](assets/fonts/OFL.txt)), tout comme les dépendances Rust.

---

<p align="center"><sub>Fait avec 🦀 Rust et beaucoup d'IA, par <b>SimpleGames</b>.</sub></p>
