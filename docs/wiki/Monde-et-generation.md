# Monde et génération

Cette page explique comment obtenir un décor sans tout poser à la main : terrain, forêt, ville, donjon. Elle montre aussi comment ouvrir un très grand monde, laisser les joueurs construire et faire souffler le vent.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/foret-sylve.jpg" alt="Une forêt très dense affichée par le moteur" width="760"></p>

## Quel outil pour quel besoin

| Tu veux | Dis à l'IA | Outil |
|---|---|---|
| Un paysage précis | « Une vallée avec une rivière et des montagnes au nord » | `terrain_create` |
| Une île, un canyon, vite fait | « Génère une île, graine 42 » | `proc_terrain` |
| Une falaise, un canyon, des dunes, des orgues de basalte | « Une falaise de calcaire sur la mer » | `rock_create` |
| Un donjon ou un labyrinthe | « Un donjon avec huit salles » | `proc_dungeon`, `proc_maze` |
| Des arbres autour du village | « Plante une forêt claire ici » | `vegetation_scatter` |
| Une ville | « Une ville de 300 m en briques » | `city_generate` |
| Un village | « Un petit village sur la colline » | `proc_village` |

Une **graine** est un nombre de départ. La même graine redonne toujours le même monde, ce qui permet de le partager ou d'y revenir.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/ile-generee.webp" alt="Une île générée, avec sa montagne, sa forêt, ses chemins et un labyrinthe" width="560"></p>

## Terrain

Décris le paysage à l'IA avec ses dimensions. `terrain_create` écrit un fichier `.seterrain` et rend une vue de dessus ; `terrain_bake` le place ensuite dans la scène.

```json
{
  "path": "terrains/vallee.seterrain",
  "recipe": {
    "size": [2000, 2000],
    "seed": 1,
    "base_height": 20,
    "features": [
      { "type": "mountain", "center": [0, -700], "radius": 400, "height": 350, "snow": true },
      { "type": "lake", "center": [0, 0], "radius": 150, "depth": 10 },
      { "type": "road", "points": [[-990, 300], [990, 300]], "width": 8 }
    ]
  }
}
```

Les éléments possibles sont `mountain`, `hill`, `plateau`, `valley`, `lake`, `island`, `coast`, `plain`, `river`, `road` et `cave`. Retouche ensuite avec ces outils :

| Outil | Ce qu'il fait |
|---|---|
| `terrain_sculpt` | Monte, creuse, lisse ou aplatit une zone |
| `terrain_paint` | Pose de l'herbe, de la roche, du sable, de la terre, de la neige ou une route |
| `terrain_add_spline` | Trace une rivière ou une route |
| `terrain_add_cave` | Ajoute une grotte |
| `terrain_height_at` | Donne l'altitude d'un point, pratique pour y poser un objet |

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/monde_terrain.jpg" alt="Un terrain généré, avec ses montagnes et ses couches de sol" width="760"></p>

### Roches : falaises, canyons, éboulis

Une phrase suffit : « orgues de basalte », « éboulis sous un sommet de granite », « une vallée de montagne avec une falaise en strates ». `rock_create` met la roche dessous, en couches, puis laisse l'eau, le gel, la mer ou le vent lui donner sa forme. On peut y marcher et y rouler aussitôt.

- **Formes** : montagnes, canyon, buttes, falaise, côte à falaises, orgues, dômes, dunes.
- **Roches** : granite, basalte, calcaire, craie, grès, schiste. Ajoute « en strates » pour voir les couches.
- **Blocs** : tombés de la falaise voisine, ils ont sa couleur, tiennent en équilibre et arrêtent joueurs et véhicules.
- **Vérifier** : `rock_check` compare pentes et creux aux relevés réels des Écrins, du Grand Canyon et du Namib, et cherche les blocs qui flottent ou qui bougent.

### Arches et surplombs : Relief

Un terrain ordinaire n'a qu'une altitude par endroit. **Relief** décrit au contraire un volume : on peut y percer un tunnel ou laisser une arche au-dessus du vide. Il s'écrit dans un fichier `.serelief`, cité par le composant `Terrain` à la place du `.seterrain`.

`base` donne le sol de départ et `ops` la liste des formes ajoutées (`add`) ou retirées (`subtract`) : `sphere`, `capsule`, `box`, `arch`. Aucun bouton de l'éditeur ni outil MCP ne sculpte encore ce format ; tu modifies le fichier, ou l'IA le fait si elle a accès au dossier du projet.

## Génération automatique : Semis

L'onglet **Semis** de l'éditeur fabrique un monde à partir d'une phrase, d'une zone et d'une graine. Chaque étape est une case reliée aux autres, que tu peux ajouter ou régler.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/editeur_semis.jpg" alt="L'onglet Semis, avec ses étapes reliées et l'aperçu" width="760"></p>

Par l'IA, `proc_graph_run` prend une phrase (`text`), un graphe ou un fichier `.seproc` :

```json
{
  "graph": {
    "version": 1,
    "seed": 42,
    "nodes": [
      { "id": "ile", "op": "terrain", "params": { "kind": "island" } }
    ]
  }
}
```

Il existe aussi un outil direct par sorte de décor : `proc_terrain`, `proc_forest`, `proc_caves`, `proc_rivers_roads`, `proc_village`, `proc_dungeon`, `proc_maze` et `proc_level_2d` pour un niveau de plateforme.

## Végétation

`vegetation_scatter` répartit arbres, buissons et rochers dans un rectangle, à distance des routes. `vegetation_brush` en ajoute ou en retire autour d'un point.

Pour une forêt immense, utilise plutôt le composant `ScatterField`. Il décrit tous les arbres en une seule entité :

```json
"ScatterField": { "model": "@sapin", "count": 700000, "area": [2000, 2000], "seed": 1, "scale": [0.7, 1.4] }
```

L'herbe se pose avec `GrassField` (`area`, `density`, `height`, `color`). La scène `scenes/foret.sescene` affiche un million d'arbres. Sur une puce graphique intégrée Radeon 780M, elle tourne à 72 images par seconde en 1280 × 720.

Par défaut, la zone d'herbe est plate et pleine. Pour la poser sur une colline ou au bord d'une route, ajoute une carte du sol :

```json
"GrassField": { "area": [500, 1000], "ground": { "map": "models/herbe.png", "low": 0, "high": 40 } }
```

L'image couvre toute la zone. Le rouge et le vert donnent la hauteur du sol, de `low` à `high` mètres, le bleu la quantité d'herbe. Le script `demos/circuit-cevenne/circuit/habiller.py` en fabrique une à partir d'un terrain. Le navigateur ne montre pas encore cette herbe.

Pour des arbres tous différents, à la taille de leur espèce, dis « plante cent mille épicéas et bouleaux » (`trees_forest`) ; la page [Créer des arbres](Creer-des-arbres) montre comment les régler. Dans Semis, `trees` choisit ceux d'une forêt.

Ces arbres sont un décor : ils ne poussent pas et n'arrêtent personne.
Pour une nature qui pousse, sèche et se récolte, vois [Saisons et nature](Saisons-et-nature).

## Villes

`city_generate` crée rues, places, parcs et bâtiments. Dis par exemple « une ville en briques de 400 m avec des immeubles de 3 à 6 étages » :

```json
{ "params": { "seed": 7, "size": [400, 400], "style": "brick", "floors": [3, 6] } }
```

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/monde_ville.jpg" alt="Une ville générée, avec ses rues et ses immeubles" width="760"></p>

Appelle ensuite `nav_build`, qui calcule où les personnages peuvent marcher, puis `crowd_spawn` pour la peupler. La suite est dans [PNJ et foules](PNJ-et-foules).

## Laisser les joueurs construire

Dans un jeu de survie, le joueur pose ses propres murs. Les pièces s'alignent sur une grille de 3 m :

```json
{ "kind": "wall", "cell": [2, 0, 5], "rotation": 1 }
```

`build_place` accepte `foundation`, `floor`, `wall`, `door`, `window`, `roof` et `stairs`. `cell` est la case : est-ouest, étage, nord-sud. `build_remove` retire une pièce.

| Besoin | Outils |
|---|---|
| Meubler | `furniture_place` |
| Creuser, jardiner | `ground_dig`, `plant_seed`, `plant_harvest` |
| Planter et couper un arbre chez un joueur | `tree_spawn`, `tree_chop` |
| Un arbre qui s'entaille, tombe et repousse | `trees_grow`, `trees_strike` |
| Donner une maison à un joueur | `property_create`, `property_set_owner`, `key_give` |

Le serveur décide de tout : un joueur ne peut pas bâtir chez un autre. Les constructions sont enregistrées avec le monde.

## Grands mondes sans écran de chargement

Au-delà de quelques kilomètres carrés, on ne garde en mémoire que ce qui entoure le joueur. C'est le **streaming**.

1. `world_partition` découpe ta scène en tuiles de 128 m et écrit un fichier `.seworld`.
2. `world_set_source` désigne l'entité autour de laquelle charger, souvent le joueur (composant `StreamingSource`).
3. `world_status` dit quelles tuiles sont chargées.

`world_add_interior` prépare l'intérieur d'un bâtiment quand on s'en approche. `world_create_instance` crée une copie privée, par exemple un donjon pour un seul groupe. `world_open_map` rouvre une carte déjà découpée.

Tu n'as rien à activer pour un monde de plus de 100 km : à cette distance, les objets restent placés à moins d'un millimètre près. Dans tes scripts, garde les positions telles quelles, sans les arrondir.

## Vent

« Un vent fort qui vient de l'ouest » appelle `set_wind`. La force se donne sur l'échelle de Beaufort, de 0 (calme) à 12 (ouragan). Herbe, drapeaux, fumée et objets légers réagissent.

```lua
wind.set({ beaufort = 7, from = "ouest", ground = "plaine" })
```

`wind_source` crée un ventilateur, un rotor d'hélicoptère ou une tornade. `wind_cloth` crée un drapeau ou un rideau. Dans l'éditeur, le menu **Autres** propose **Ventilateur**, **Tornade** et **Drapeau**.
Les cheveux et les jupes flottent aussi, et une personne tombe au-delà de 34 m/s.

## Limites

- Regénérer un terrain ou une ville du même nom demande une confirmation, car tes retouches seraient perdues.
- On n'entre pas dans les bâtiments de `city_generate`. `nav_tower_create` crée une tour à étages que des personnages peuvent parcourir.
- Une forêt d'un million d'arbres tourne bien moins vite quand la lumière indirecte est active. Mesure sur ta machine avant de publier.

**Suite :** [Physique et matières](Physique-et-matieres) · [PNJ et foules](PNJ-et-foules) · [Performances](Performances)
