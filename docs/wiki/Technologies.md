# Technologies

SimpleEngine réunit des bibliothèques libres et des systèmes écrits pour lui. Cette page dit ce que fait chacun, pourquoi il est là et où il en est vraiment.

## Écrites pour SimpleEngine

Elles ont un nom parce qu'on les croise dans l'éditeur, l'API et les outils de l'IA. Tout ce tableau existe dans le code et se teste ; la dernière colonne donne les limites connues.

### Image et lumière

| Nom | Ce qu'elle fait | À savoir |
|---|---|---|
| **Lueur** | La lumière rebondit sur les murs en temps réel. Ouvrir un volet éclaire la pièce, sans calcul préalable. | Marche sans carte à ray tracing |
| **Myriade** | Jusqu'à 4 096 lumières dans une image, avec des ombres | Demande une carte graphique dédiée pour 1 000 lumières |
| **Maille** | Affiche des modèles de millions de triangles en ne dessinant que le détail visible | Vise les objets immobiles et très détaillés |
| **Maille Sylve** | La même chose pour des forêts denses, avec du vent | Trop lourd pour une puce graphique intégrée |
| **Alliage** | Empile des couches sur une matière : vernis, rouille, poussière, neige | Quatre couches au plus |
| **Vitrail** | Affiche dans le bon ordre des vitres, de la fumée et de l'eau qui se croisent | Coûteux sur une puce intégrée |
| **Trait** | Dessine un objet à l'encre, à l'aquarelle, en hachures ou en dessin animé | Se mélange au rendu réaliste |
| **Rayons** | Ombres, reflets et lumière par ray tracing | Demande une carte compatible ; sinon le rendu classique prend le relais |
| **Tamis** | Évite de dessiner ce qui est hors champ, caché ou minuscule | Actif par défaut |

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/maille.jpg" alt="Des centaines de rochers sculptés jusqu'à l'horizon" width="760"></p>

*La scène d'essai de Maille : 1 600 rochers, 524 millions de triangles au total. Seule une petite partie est dessinée à chaque image.*

### Personnages et monde

| Nom | Ce qu'elle fait | À savoir |
|---|---|---|
| **Figure** | Crée un personnage réaliste : corps, visage, peau, cheveux, tenue | |
| **Miroir** | Anime un visage d'après une vidéo, une webcam ou une voix, sur ta machine | La voix seule donne un résultat plus simple |
| **Allure** | Choisit la bonne animation selon le déplacement voulu | |
| **Pantin** | Crée des animations dans l'éditeur | |
| **Cohue** | Des foules de personnages tous différents | |
| **Instinct** | Des mini IA pour les PNJ, entraînées et exécutées sur le processeur | Pas d'Internet ; le modèle de dialogue est petit et reste dans son sujet |
| **Semis** | Génère terrains, forêts, donjons et labyrinthes à partir d'un graphe | La même graine redonne le même monde |
| **Relief** | Un terrain avec arches, surplombs et tunnels | |
| **Sillage** | Enregistre un trajet et le rejoue à l'identique | |

### Moteur et plateformes

| Nom | Ce qu'elle fait | À savoir |
|---|---|---|
| **Élan** | Un ensemble d'optimisations du processeur : plusieurs cœurs, objets lointains simulés moins souvent | [Mesures](Performances) |
| **Toile** | Le jeu dans un navigateur, avec les joueurs sur PC | Vérifié avec Chromium ; la 3D demande WebGPU |
| **Immersion** | La [réalité virtuelle](Realite-virtuelle) par OpenXR | Essayée avec un casque simulé, pas encore avec un vrai |
| **Greffe** | Les [mods](Mods) : format, permissions, signature, multijoueur | Fermés par défaut : c'est toi qui les autorises |

## Le langage

Le moteur est écrit en **Rust** 1.100. Ce langage compilé refuse à la compilation la plupart des erreurs de mémoire qui font planter un programme, ce qui compte pour un serveur allumé des jours entiers.

Une brique extérieure est choisie de préférence en Rust. Les exceptions sont comptées et vérifiées par un test : Luau, le chiffrement des connexions, les liens vers le système d'exploitation, et quelques options comme Steam. La liste et les raisons sont dans [`briques-non-rust.toml`](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/briques-non-rust.toml).

## Les bibliothèques

### Image, fenêtre et entrées

| Bibliothèque | Son rôle | Pourquoi elle |
|---|---|---|
| [`wgpu`](https://wgpu.rs) | Parle à la carte graphique | Un seul code pour Vulkan, DirectX 12, Metal et le navigateur |
| [`naga`](https://github.com/gfx-rs/wgpu/tree/trunk/naga) | Vérifie les *shaders*, les programmes de la carte graphique | L'IA sait si son shader est valide sans carte graphique |
| [`winit`](https://github.com/rust-windowing/winit), [`gilrs`](https://gitlab.com/gilrs-project/gilrs) | Fenêtre, clavier et souris ; manettes | Les mêmes sous Windows, Linux et macOS |
| [`glam`](https://github.com/bitshifter/glam-rs) | Vecteurs et rotations | Rapide et simple |
| [`gltf`](https://github.com/gltf-rs/gltf), [`image`](https://github.com/image-rs/image) | Modèles `.glb` ; images | Formats ouverts, exportés par Blender et les logiciels de dessin |

### Cœur du jeu

| Bibliothèque | Son rôle | Pourquoi elle |
|---|---|---|
| `se_ecs` | Range les entités et lance les systèmes | À nous : une copie améliorée de [`bevy_ecs`](https://bevyengine.org) (licence MIT ou Apache 2.0), réglée pour SimpleEngine |
| [`rapier`](https://rapier.rs) | Physique 2D et 3D | Même résultat sur toutes les machines. Le dépôt contient une copie corrigée pour les grands mondes |
| [Luau](https://luau.org) par [`mlua`](https://github.com/mlua-rs/mlua) | Les scripts des jeux | Simple à apprendre, rapide, isolé du système |
| [`notify`](https://github.com/notify-rs/notify) | Repère les fichiers modifiés | Un script enregistré est rechargé tout de suite |
| [`kira`](https://github.com/tesselode/kira), [`cpal`](https://github.com/RustAudio/cpal) | Mixage et sortie du son | Le son en relief au casque est écrit pour le moteur |
| [`taffy`](https://github.com/DioxusLabs/taffy), [`ab_glyph`](https://github.com/alexheretic/ab-glyph) | Mise en page et lettres de l'interface en jeu | L'interface reste légère et lisible par l'IA |
| [`parley`](https://github.com/linebender/parley) | Écritures du monde : arabe, hébreu, hindi, japonais | Lettres liées, sens de lecture et coupure des lignes |
| [`accesskit`](https://accesskit.dev) | Lecteurs d'écran | Un seul code pour Windows, macOS et Linux |

### IA, réseau et données

| Bibliothèque | Son rôle | Pourquoi elle |
|---|---|---|
| [`rmcp`](https://github.com/modelcontextprotocol/rust-sdk) | Le protocole [MCP](https://modelcontextprotocol.io), par lequel une IA utilise plus de 700 outils du moteur | Protocole ouvert, compris par Claude et d'autres assistants |
| [`tokio`](https://tokio.rs), [`axum`](https://github.com/tokio-rs/axum) | Serveurs web du MCP et de l'administration | Gardés hors de la logique du jeu, qui reste à pas fixe |
| [`renet2`](https://github.com/UkoeHB/renet2) | Transport des messages du jeu | Rapide sur PC, avec un transport pour le navigateur |
| [`ruopus`](https://crates.io/crates/ruopus) | Voix entre joueurs, au format Opus | En Rust, moitié moins de données que le premier codec du moteur |
| [`structured-zstd`](https://github.com/structured-world/structured-zstd) | Compression | Même taille que la bibliothèque C d'origine, à 0,3 % près |
| [PostgreSQL](https://www.postgresql.org) par [`sqlx`](https://github.com/launchbadge/sqlx) | Sauvegarde des joueurs et du monde | Base de données solide, facile à héberger |
| [`serde`](https://serde.rs), `serde_json`, `toml` | Lecture et écriture des fichiers | Tout reste lisible |

### Éditeur, installeur et distribution

| Bibliothèque | Son rôle | Pourquoi elle |
|---|---|---|
| [`egui`](https://www.egui.rs), `egui_dock` | L'interface de l'éditeur | Réservée à l'éditeur, jamais dans les jeux |
| [`tiny-skia`](https://github.com/RazrFalcon/tiny-skia), [`softbuffer`](https://github.com/rust-windowing/softbuffer) | L'interface de l'installeur | Fonctionne sans pilote graphique |
| [`zip`](https://github.com/zip-rs/zip2) | Les archives `.sepak` | Format courant |
| [`steamworks`](https://github.com/Noxime/steamworks-rs) | Les fonctions de Steam | Seulement dans un jeu compilé avec l'option Steam |
| [`openxr`](https://crates.io/crates/openxr) | Les casques de réalité virtuelle | Standard commun à plusieurs marques |

[Blender](https://www.blender.org) et Docker ne sont pas inclus. L'IA se sert de Blender pour créer des modèles et l'éditeur de Docker pour déployer un serveur, si tu les as installés.

## Ce qui n'est pas prêt

- iOS n'est pas pris en charge, et Android n'a été mesuré que sur un seul téléphone, un Galaxy S22.
- Les API et les formats peuvent encore changer : le projet est en version 0.2.

La [feuille de route](https://github.com/ThomasGJack/SimpleEngine/blob/main/ROADMAP.md) montre ce qui est terminé et ce qui vient. La feuille de route 3, commencée le 25 décembre 2026, vise un réalisme comparé au réel, presque gratuit en images par seconde ; rien n'en est encore livré.

Suite : [les mesures et comment les refaire](Performances), [l'architecture](Architecture) ou [le rendu 2D et 3D](Rendu-2D-et-3D).
