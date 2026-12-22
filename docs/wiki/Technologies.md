# Les technologies du moteur

SimpleEngine assemble des bibliothèques libres reconnues, chacune choisie pour une raison précise. Cette page explique **ce que fait chaque brique et pourquoi elle est là**.

## Le langage : Rust

**Rust** est un langage compilé, aussi rapide que le C++, mais qui empêche à la compilation la plupart des plantages mémoire (pointeurs invalides, accès concurrents). Pour un serveur qui doit tenir 1000 joueurs des jours entiers, c'est la garantie de base. Le moteur est un *workspace* Cargo (le gestionnaire de paquets de Rust) d'une cinquantaine de crates.

## Rendu et fenêtre

| Brique | Ce qu'elle fait | Pourquoi |
|---|---|---|
| [`wgpu`](https://wgpu.rs) | Parle à la carte graphique (Vulkan, DirectX 12, Metal) avec une seule API | Moderne, sûre, multiplateforme, la référence en Rust |
| [`naga`](https://github.com/gfx-rs/wgpu/tree/trunk/naga) | Compile et valide les shaders WGSL | L'IA peut écrire un shader et savoir s'il est valide sans GPU |
| [`winit`](https://github.com/rust-windowing/winit) | Ouvre les fenêtres, lit le clavier et la souris | Standard Rust, Windows / Linux / macOS |
| [`gilrs`](https://gitlab.com/gilrs-project/gilrs) | Lit les manettes | Xbox, PlayStation, génériques |
| [`glam`](https://github.com/bitshifter/glam-rs) | Vecteurs, matrices, quaternions | Rapide (SIMD), simple |
| [`gltf`](https://github.com/gltf-rs/gltf) | Charge les modèles 3D `.glb` | Format ouvert, export natif de Blender |
| [`image`](https://github.com/image-rs/image) | Lit les PNG et JPEG | Standard Rust |

## Le cœur du jeu

| Brique | Ce qu'elle fait | Pourquoi |
|---|---|---|
| [`bevy_ecs`](https://bevyengine.org) | Stocke les entités et composants, exécute les systèmes | L'ECS le plus abouti en Rust, utilisé seul sans le reste de Bevy |
| [`rapier2d` / `rapier3d`](https://rapier.rs) | Physique (collisions, corps rigides, articulations) | Mode « déterminisme renforcé » : mêmes calculs au bit près sur tous les PC |
| [`kira`](https://github.com/tesselode/kira) | Audio : console de mixage à bus libres ; le son en relief au casque est fait maison | Pensé pour les jeux, mixage précis |
| [`ruopus`](https://crates.io/crates/ruopus) | Codec Opus pour la voix entre joueurs | Entièrement en Rust, deux fois moins de débit que l'ancien codec maison |
| [`taffy`](https://github.com/DioxusLabs/taffy) + [`ab_glyph`](https://github.com/alexheretic/ab-glyph) | Mise en page (flexbox) et texte de l'UI en jeu | L'UI en jeu est faite maison : légère et pilotable par l'IA |
| [`parley`](https://github.com/linebender/parley) | Mise en forme des textes : arabe, hébreu, hindi, japonais… | Lettres liées, sens de lecture et coupure des lignes, tout en Rust |

## Scripts

| Brique | Ce qu'elle fait | Pourquoi |
|---|---|---|
| [Luau](https://luau.org) via [`mlua`](https://github.com/mlua-rs/mlua) | Le langage de script des jeux | Le Lua typé de Roblox : simple pour les débutants, rapide, **sandbox** sûre (aucun accès aux fichiers, au réseau ou au système) |
| [`notify`](https://github.com/notify-rs/notify) | Surveille les fichiers modifiés | Recharger un script ou une image dès qu'on l'enregistre |

## L'IA

| Brique | Ce qu'elle fait | Pourquoi |
|---|---|---|
| [MCP](https://modelcontextprotocol.io) via [`rmcp`](https://github.com/modelcontextprotocol/rust-sdk) | Expose plus de 200 outils à un assistant IA | Protocole ouvert, compris par Claude et les autres assistants |
| [`tokio`](https://tokio.rs) + [`axum`](https://github.com/tokio-rs/axum) | Serveur HTTP asynchrone du MCP et de l'administration web | Uniquement dans les fils réseau : la logique du jeu reste à pas fixe |
| **Instinct** (`se_brain`, maison) | Mini réseaux de neurones MLP / GRU pour les PNJ | Tourne sur le CPU, sans service en ligne, déterministe |
| [Blender](https://www.blender.org) (`bpy`) | Génère des modèles 3D par script | L'IA peut créer des maisons, des personnages, des meubles |

## Réseau et serveur

| Brique | Ce qu'elle fait | Pourquoi |
|---|---|---|
| [`renet2`](https://github.com/UkoeHB/renet2) | Transport UDP fiable / non fiable | Faible latence, conçu pour les jeux |
| Réplication maison | Envoie aux joueurs seulement ce qui change près d'eux | Zones d'intérêt par grille, deltas, positions sur 16 bits : moins de 20 Ko/s par joueur |
| [`structured-zstd`](https://github.com/structured-world/structured-zstd) | Compression zstd | Paquets et archives plus petits, sans bibliothèque C |
| [PostgreSQL](https://www.postgresql.org) via [`sqlx`](https://github.com/launchbadge/sqlx) | Sauvegarde des joueurs et du monde | Base solide, sauvegarde par lots |

## Éditeur et outils

| Brique | Ce qu'elle fait | Pourquoi |
|---|---|---|
| [`egui`](https://www.egui.rs) + `egui_dock` | Interface de l'éditeur (panneaux ancrables) | Rapide à développer, réservé à l'éditeur |
| [`serde`](https://serde.rs), `serde_json`, `toml` | Lecture / écriture des fichiers texte | Tous les formats du moteur sont lisibles |
| [`zip`](https://github.com/zip-rs/zip2) | Archives `.sepak` et installeur | Standard |
| [`steamworks`](https://github.com/Noxime/steamworks-rs) | Succès, Steam Cloud, overlay | Derrière une option de compilation |
| [`tiny-skia`](https://github.com/RazrFalcon/tiny-skia) + [`softbuffer`](https://github.com/rust-windowing/softbuffer) | Dessin logiciel de l'installeur | L'installeur fonctionne même sans pilote graphique |
| Docker | Déploiement des serveurs | Un serveur en ligne en 13 secondes depuis l'éditeur |

## Technologies maison

Les systèmes qui n'existaient pas sous une forme adaptée ont été développés pour SimpleEngine. Leur avancement à jour est sur [se.simplegames.fr](https://se.simplegames.fr/#technologies).

| Nom | Ce qu'il fait | État |
|---|---|---|
| **Lueur** | Éclairage global dynamique, sans précalcul | Disponible |
| **Myriade** | Jusqu'à 4096 lumières par image, ombrées par cartes d'ombre ou lancer de rayons | Disponible |
| **Maille** | Géométrie virtualisée : clusters de 128 triangles, niveaux de détail continus, choix fait par le GPU | Disponible |
| **Maille Sylve** | Forêts denses : feuillage et vent, en géométrie virtualisée | Disponible |
| **Alliage** | Matériaux en couches : vernis, rouille, poussière, neige | Disponible |
| **Vitrail** | Transparence exacte, sans tri des objets | Disponible |
| **Trait** | Rendu stylisé par objet : encre, aquarelle, hachures, toon | Disponible |
| **Immersion** | Réalité virtuelle OpenXR ([détails](Realite-virtuelle)), testée sur casque simulé | Disponible |
| **Rayons** | Ray tracing matériel : ombres douces, reflets, occlusion ambiante, path tracing temps réel | Disponible |
| **Tamis** | Optimisation des scènes chargées : tri par vue, rendu piloté par le GPU, occlusion Hi-Z, LOD et HLOD, ombres en cache, upscaling temporel | Disponible |
| **Élan** | Optimisation CPU : profil du tick, parallélisme, LOD de simulation, réseau, chargement, Luau natif, build | Disponible |
| **Figure** et **Miroir** | Créateur de personnage réaliste et capture faciale locale (vidéo, webcam ou voix) | Disponible |
| **Cohue** | Foules de personnages tous différents, en quelques appels de dessin | Disponible |
| **Relief** | Terrain volumique : falaises, arches, surplombs et tunnels | Disponible |
| **Sillage** | Enregistrement et rejeu déterministe de trajets (véhicules, PNJ, caméras) | Disponible |
| **Instinct** | Mini réseaux de neurones pour les PNJ, sur le CPU du serveur | Disponible |
| **Toile** | Jouer dans le navigateur avec les joueurs PC (WebAssembly, WebGPU) | Disponible |
| **Greffe** | Mods : kit, format `.semod`, API Luau isolée, multijoueur, profils, portail ([détails](Mods)) | Disponible |

## Licences

Toutes ces bibliothèques sont libres (MIT, Apache 2.0, zlib, OFL pour les polices…) et compatibles avec la licence de SimpleEngine. Elles gardent chacune leur licence.
