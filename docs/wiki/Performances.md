# Performances

Cette page donne les vitesses mesurées sur SimpleEngine, avec la machine utilisée, et montre comment refaire les mesures chez toi.

Un chiffre ne vaut que pour sa scène et sa machine. Ton jeu aura d'autres objets et d'autres scripts : sers-toi de ces mesures comme d'un repère, puis [mesure le tien](#mesurer-ton-jeu).

## Les machines

| Nom dans cette page | Matériel |
|---|---|
| **Portable** | Ryzen 7 250, puce graphique intégrée Radeon 780M |
| **PC fixe** | Ryzen 7 9800X3D (8 cœurs, 16 fils), carte graphique RTX 5070 Ti |
| **Conteneur** | Machine virtuelle de 4 cœurs, sans carte graphique |

Aucune mesure n'a encore été faite sur une carte graphique dédiée de milieu de gamme.

## Multijoueur

Le serveur calcule 20 *ticks* par seconde : un tick est un pas de la logique du jeu. Chacun doit donc durer moins de 50 ms. Les joueurs de ces essais sont des bots, qui jouent et reçoivent des données comme de vrais clients.

| Situation | Durée moyenne d'un tick | Données par joueur | Test |
|---|---|---|---|
| 200 bots répartis dans un monde 2D | 0,66 ms | | `load.rs` |
| 1 000 bots répartis dans un monde 2D | 3,97 ms (5,76 au pire) | 4,0 Ko/s | `load.rs` |
| 200 bots dans un monde 3D | 5,2 ms (6,8 au pire) | | `load3d.rs` |
| 1 000 bots serrés, chacun voit tous les autres | 29 ms sur le PC fixe | 8,0 Ko/s | `bandwidth.rs` |

Ces tests sont dans [`crates/server/tests`](https://github.com/ThomasGJack/SimpleEngine/tree/main/crates/server/tests).

La répartition des joueurs change tout. Dans la deuxième ligne, chaque bot voit environ 65 entités ; dans la dernière, il en voit mille. Cette foule serrée tient sur le PC fixe, mais pas sur le conteneur de 4 cœurs, où un tick prend plus de 60 ms. Le test `bandwidth.rs` y contrôle aussi une limite de durée relative, dépassée aujourd'hui même sur le PC fixe.

D'autres essais vérifient un résultat plutôt qu'une vitesse :

- **Économie :** 1 000 bots échangent des objets pendant une heure de jeu simulée. Sur environ 146 000 échanges, aucun objet n'est dupliqué (`crates/gameplay/tests/economy_bots.rs`).
- **Triche :** les 12 types de triche essayés sont détectés (`crates/server/tests/anticheat.rs`).
- **Plusieurs serveurs :** 3 000 bots sont répartis sur trois serveurs, et chaque tick doit rester sous 50 ms (`crates/server/tests/shard.rs`).

## Logique, physique et PNJ

| Situation | Durée d'un tick | Machine | Test ou exemple |
|---|---|---|---|
| 1 million d'objets simples | 0,48 ms (1,20 sur un seul fil) | PC fixe | `tick_multicoeur.rs` |
| 20 000 corps physiques, dont 5 000 en mouvement | 9,33 ms en médiane (39,2 sur un seul fil) | PC fixe | `banc_physique` |
| 1 000 PNJ avec une mini IA | 1,85 ms sur un cœur | Conteneur | `crates/brain/tests/validation.rs` |
| 1 000 PNJ qui se croisent dans une rue de 12 m | 2,2 ms | 4 cœurs | `crates/nav/tests/natural.rs` |
| 1 000 habitants avec travail, maison et corps solide | 3,3 ms (plus de 5 ms pour 4 % des ticks) | Conteneur | `crates/gameplay/tests/lives.rs` |

La physique donne le même résultat sur 1 ou 16 fils, ce qui permet de rejouer une partie à l'identique.

Un PNJ qui parle avec le modèle de dialogue du moteur commence sa réponse en 0,15 s et écrit 64 mots par seconde sur 4 cœurs, sans carte graphique (`crates/brain/tests/talk_validation.rs`).

## Image

Le nombre d'images par seconde (FPS) dépend surtout de la carte graphique. Le FSR calcule une image plus petite, puis l'agrandit.

### Sur une puce intégrée Radeon 780M

| Scène | Définition | Résultat | Exemple |
|---|---|---|---|
| 1 million d'arbres simples | 1280 × 720 | 72 FPS | `forest` |
| 1 000 personnages animés | 1280 × 720 | environ 200 FPS | `crowd` |
| 1 000 personnages tous différents | 1920 × 1080 | 116 FPS | `crowd --unique` |
| 524 millions de triangles avec Maille | 1920 × 1080 | 36 FPS, ou 81 avec FSR à 0,5 | `maille` |
| Une pièce éclairée par Lueur | 1920 × 1080 | 61,7 FPS avec FSR à 0,67 | `lueur` |

Cette puce a ses limites : 10 à 18 FPS dans la ville de nuit aux 1 000 lumières, 2 à 6 FPS dans une ville de 200 000 objets.

### Sur une RTX 5070 Ti

| Scène, en 1920 × 1080 | Résultat | Exemple |
|---|---|---|
| Ville de nuit, 1 000 lumières avec ombres | 230 FPS | `myriade` |
| 1 million d'arbres détaillés près de la caméra | 231 FPS, 177 avec Lueur | `sylve` |
| Ville de 50 000 objets | 213 FPS | `tamis` |
| Ville de 200 000 objets détaillés | 83 FPS, 75 en qualité haute avec ray tracing | `tamis` |
| 400 objets, qualité ultra avec ray tracing | 333 FPS | `rayons` |
| 1 000 objets transparents | 167 FPS | `vitrail` |

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/foule-1000.jpg" alt="Une foule de 1 000 personnages en 3D" width="760"></p>

*La scène d'essai des 1 000 personnages.*

## Chargement et déploiement

| Opération | Avant optimisation | Maintenant | Machine |
|---|---|---|---|
| Lire une scène de 254 319 entités | 1,94 s | 0,39 s | Conteneur |
| Charger cette scène avec ses modèles et ses textures | 2,03 s | 0,26 s | PC fixe |
| Préparer les 487 modèles de Dernier Virage, au deuxième lancement | 3,9 s | 0,4 s | PC fixe |
| Ouvrir le lac de montagne dans l'éditeur, jusqu'à l'interface | 31 s | 0,02 s | PC fixe |
| Le même, jusqu'à la scène entière | 31 s | 15 s | PC fixe |
| Ouvrir un jeu 3D pour la première fois, jusqu'à la première image (qualité haute, 1600 × 900) | 42 s | 23 s | PC fixe |

Pendant l'ouverture d'un jeu 3D, la fenêtre ne se fige plus : les shaders se préparent pendant la lecture des modèles, et seuls ceux que la scène montre passent avant la première image.

Mettre un serveur en ligne avec Docker prend 13 s quand l'image est déjà construite, et environ 2 minutes après un changement du code du moteur (`crates/editor/tests/deploy_docker.rs`).

## Systèmes récents

| Situation | Résultat | Test |
|---|---|---|
| 10 000 appareils électriques | 0,09 ms par tick | `crates/electric/tests/criterion.rs` |
| Une ville inondée | 1,3 ms par tick en moyenne | `ville_inondee.rs` |
| Interface en jeu animée | 0,37 ms par image | `interface_vivante.rs` |
| Cinq liquides versés à la fois, qualité haute, 1280 × 720, PC fixe | 60 FPS, à quelques images près (12 à 13 ms par image) | `banc_ecoulement` |
| Miel et eau versés ensemble, qualité ultra, 1280 × 720, PC fixe | environ 13,7 ms par image | `banc_ecoulement` |
| Ville de nuit animée, des milliers de lampes, voitures et passants, 1920 × 1080, PC fixe | 74 FPS en qualité moyenne, 30 en qualité haute | |

## Mesurer ton jeu

**Il n'y a rien à lancer : le moteur note tout seul.** Tant que l'éditeur est ouvert, il relève deux fois par seconde les FPS, la durée des images, le processeur, la RAM, la carte graphique et le nombre d'objets. C'est sa boîte noire. Joue, puis demande à ton IA : « Pourquoi mon jeu a ramé ? » Elle lit la partie, retrouve le moment et te dit ce qui bloquait, par exemple une RAM pleine, et ce qui la remplissait.

**Sans IA,** ouvre le panneau **Profileur** : les courbes en direct et les constats sont en haut. **Dernière partie** montre celle que tu viens de jouer.

Les 20 dernières parties restent dans le dossier `.simpleengine/boite-noire` du projet. Rien n'est envoyé. Une valeur que ton ordinateur ne donne pas est notée « non mesuré ». Un jeu lancé seul n'enregistre que s'il est ouvert avec `--mcp`.

**Pour le détail d'une image,** dans le panneau **Profileur**, clique sur **Démarrer la mesure**, joue, puis sur **Arrêter la mesure**. Tu vois ce qui prend du temps.

**Avec une IA connectée,** demande par exemple : « Mets 200 bots dans mon jeu et dis-moi ce qui ralentit le serveur ». Elle dispose notamment de ces outils :

| Pour savoir | Outil MCP |
|---|---|
| Pourquoi le jeu a ramé | `performance_report` |
| Comment une valeur a évolué, ou ce qui se passait à un instant | `performance_timeline` |
| Ce qui remplit la RAM et la mémoire vidéo | `performance_memory` |
| Si la dernière partie tourne mieux que la précédente | `performance_compare` |
| Le matériel de l'ordinateur | `get_hardware` |
| Ce qui prend du temps dans un tick | `get_tick_profile` |
| Ce qui prend du temps dans une image | `get_render_profile`, `gpu_timings` |
| Quel script est lent | `script_budget` |
| Quelle simulation coûte cher, et ce qui est allégé | `detail_state` |
| La mémoire utilisée | `get_memory_report` |
| Si le serveur tient avec du monde | `spawn_bots`, `server_metrics`, `bandwidth_report` |
| Si une modification a ralenti le jeu | `perf_baseline` avant, `perf_check` après |

**Dans une fenêtre de jeu,** la variable d'environnement `SE_FPS_OVERLAY=1` affiche les images par seconde.

## Voir ce que le moteur ne dessine pas

Le moteur ne dessine pas ce qui est derrière la caméra, caché derrière un mur ou trop petit pour se voir. Pour le voir de tes yeux, clique sur l'œil à droite de la vue 3D, ou choisis **Affichage > Montrer ce que le moteur dessine**. La caméra est figée, son champ apparaît en traits bleus, et tu te promènes autour :

- en **rouge**, ce qui est hors du champ ;
- en **jaune**, ce qui est caché derrière autre chose ;
- en **violet**, ce qui est trop petit ;
- **Retirés** enlève tout cela : il reste ce que le moteur dessine.

La légende donne la part des triangles évités. Pendant une partie, **Suivre la caméra du jeu** montre le tri en direct. Avec une IA : « montre-moi ce que le moteur ne dessine pas » (outil `culling_show`).

Les foules, l'herbe et les essaims ont leur propre tri, que cette vue ne colore pas.

## Régler les graphismes tout seul

Demande à ton IA « fais tourner mon jeu à 60 images par seconde » (`auto_tune`), ou ouvre le menu de la qualité de l'image dans l'éditeur et choisis 30, 60 ou 120 images par seconde. Chez le joueur, le bouton **Régler pour mon PC** est dans les options graphiques, pour la limite d'images choisie.

SimpleEngine essaie chaque réglage sur la scène, mesure son temps et ce qu'il change à l'image, puis garde la plus belle image qui tient la cadence. Il faut une minute et demie par scène. L'explication dit ce qui coûtait cher : « Pousser les ombres du soleil au plus fin coûterait 1,2 ms de plus pour un écart invisible. »

- **Ce que tu as réglé toi-même ne change pas.** Un effet fixé dans le projet reste tel quel.
- **Le projet ne change pas non plus.** Le résultat ne vaut que pour cette machine. Il est dans `reglages_auto.toml`, dans le dossier du joueur.
- **Mesure la vue la plus chargée.** `views` donne des points de vue précis à la place de la caméra de la scène.
- **Si la cadence n'est pas tenue**, l'explication dit si c'est la carte graphique ou le processeur qui manque de temps.

## Donner un temps aux simulations

Le moteur vise la cadence de ton écran et choisit seul la finesse de chaque simulation. Aujourd'hui, les [objets mous](Physique-et-matieres#objets-mous) s'en servent ; la chair, les liquides, les tissus et le feu suivront.

Pour fixer une limite, dis à l'IA « garde la physique sous 3 ms ». Elle appelle `detail_settings` et te répond ce qui est allégé et l'erreur que cela coûte. Si la limite est impossible à tenir, elle te le dit. En script :

```lua
local etat = detail.settings({ system = "physics", ms = 3 })
log.info("allégé :", etat.eased)
```

Dans l'éditeur, les mêmes réglages sont en haut du panneau **Profileur** : une limite pour l'image, une pour les règles du jeu, une par simulation. **Tout calculer** retire toute économie, pour comparer. **Montrer les zones dans la vue** colore chaque objet : bleu, calcul grossier ; vert, calcul le plus fin ; rouge, allégé faute de temps.

La limite des règles du jeu est comptée sur une machine de référence. Un PC lent et un PC rapide donnent donc toujours le même résultat.

## Refaire les mesures de cette page

Il faut [le code source](Compiler-depuis-les-sources). Garde toujours `--release` : sans cette option, le programme n'est pas optimisé et les chiffres ne veulent rien dire.

```
cargo run --release -p se_render --example forest -- --no-vsync
cargo run --release -p se_render --example maille -- --no-vsync
cargo run --release -p client --example crowd -- --count 1000 --bench 600
cargo run --release -p se_physics --example banc_physique -- 20000 5000
cargo test --release -p server --test load -- --nocapture
```

Les autres scènes s'ouvrent de la même façon, avec le nom de la colonne « Exemple ». Ferme les autres programmes, branche un portable sur le secteur et fais plusieurs passes.

Tes résultats sont utiles, surtout avec une carte graphique absente de cette page. [Partage-les dans une issue](https://github.com/ThomasGJack/SimpleEngine/issues) en indiquant ton matériel et la commande lancée.

## Ce qui n'est pas encore mesuré

- 1 000 joueurs pendant 24 heures d'affilée.
- Un jeu dans un vrai casque de réalité virtuelle.
- Un téléphone autre que le Galaxy S22, et une partie de plus de 3 minutes sur téléphone.
- Une partie avec 1 000 vraies personnes, sur de vraies connexions.

Les relevés complets, avec leurs conditions, sont dans les [archives de la feuille de route](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/roadmap-archive.md) et les [décisions techniques](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/decisions.md).

Suite : [les technologies du moteur](Technologies), [préparer son jeu multijoueur](Multijoueur) ou [aider au projet](Contribuer).
