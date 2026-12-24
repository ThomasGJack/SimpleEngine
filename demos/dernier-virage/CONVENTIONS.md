# Dernier Virage : carte et conventions

À suivre par tous ceux qui ajoutent un modèle, une scène ou un script.

## Repère et échelle

- 1 unité = 1 m, taille réelle partout. Moteur : Y en haut, **l'avant regarde −Z**. Dans Blender : Z en haut, l'avant regarde **+Y** (l'export « +Y Up » fait la conversion).
- Origine d'un personnage : au sol, entre les pieds. Décor : au sol, au centre de la base. Pièce mobile (portière, porte) : sur son axe. Voiture : centre de caisse, à `ride_height` du sol.
- Modèles en `.glb`, textures PNG incluses. Le moteur lit couleur, texture de couleur, métal, rugosité, émission et transparence ; le vernis et les cartes de normales ne semblent pas lus.

## Fichiers et noms

Minuscules, sans accent, mots séparés par `_`. Chemins à partir de `demos/dernier-virage/`.

| Contenu | Dossier |
|---|---|
| Jeu, voitures, course, assemblage | `assets/`, `blender/` |
| Personnages : sources, puis modèles et clips | `personnages/`, puis `assets/models/personnages/` |
| Décors : sources, puis modèles | `decors/`, puis `assets/models/decors/` |
| Une zone par techno | `zones/<zone>/`, scène `<zone>.sescene`, scripts dans `assets/scripts/<zone>/` |

Chaque entité d'une zone porte un nom préfixé : `feu/baril_1`. Le jeu s'assemble par MCP ; les scènes livrées doivent se charger seules.

## Carte (x, z en mètres ; le nord est vers −Z)

- **Parking** : centre (0, 0), 90 × 60 m, plat, y = 0. Les joueurs apparaissent autour de (0, 15). Voitures garées sur la ligne z = −15, l'avant vers −Z, une tous les 6 m à partir de x = −30.
- **Route du col** : boucle de 10 m de large, environ 1,5 km, dans le sens des points. Départ sur la ligne droite devant le parking.

| Point | x | y | z | | Point | x | y | z |
|---|---|---|---|---|---|---|---|---|
| 0 | −40 | 0 | −60 | | 7 | 30 | 34 | −290 |
| 1 | 60 | 0 | −60 | | 8 | −50 | 38 | −370 |
| 2 | 170 | 3 | −70 | | 9 | −160 | 34 | −380 |
| 3 | 260 | 10 | −130 | | 10 | −250 | 26 | −310 |
| 4 | 280 | 18 | −230 | | 11 | −230 | 16 | −210 |
| 5 | 200 | 26 | −300 | | 12 | −150 | 7 | −170 |
| 6 | 110 | 30 | −260 | | 13 | −130 | 2 | −100 |

- **Zones** : disque de 40 m de rayon, sol plat. Chaque scène est construite autour de (0, 0, 0) avec le sol à y = 0, entrée côté parking ; l'assemblage la déplace au centre indiqué.

| Emplacement | Centre (x, z) | Zone prévue |
|---|---|---|
| E1 | (130, 50) | destruction |
| E2 | (230, 50) | feu, fumée et gaz |
| E3 | (330, 50) | électricité et nuit |
| O1 | (−110, 50) | PNJ et foule |
| O2 | (−210, 50) | vêtements et vent |
| O3 | (−310, 50) | sons du monde |
| N1 | (60, −170) | saisons et nature |
| N2 | (−60, −230) | eau |
| P1 | (−380, 260), 166 × 116 m, bassin creusé à −13 | port |
| S1 | (0, 200), piste de 400 × 40 m d'est en ouest | avions et hélicoptères |

La carte commence à 14 h et une journée y dure 20 minutes réelles. La météo et l'heure sont communes à toute la carte : une zone ne les change pas, elle le demande dans sa fiche. Le tracé et les hauteurs peuvent bouger au premier essai ; les centres des zones, non.

## Joueurs et voitures

- Personnage de 1,80 m environ ; clips `repos`, `marche`, `course`, comme `models/personnage.glb`, qui sert de personnage provisoire.
- Monter et descendre : touche **F**, gérée par le moteur. Pieds du conducteur à x = −0,4 m et z = +0,1 m du centre de la voiture, 0,15 m au-dessus du sol ; passager à x = +0,4 m ; rang suivant 0,9 m plus en arrière.
- Voitures : `orvane` et `molosse` (deux portes), `lisiere` (quatre portes).
- Pièces de chaque voiture, aux noms attendus par la déformation du moteur : `body`, `hood`, `trunk`, `door_fl`, `door_fr` (et `door_rl`, `door_rr`), `bumper_front`, `bumper_rear`, `fender_fl/fr/rl/rr`, `windshield`, `rear_window`, `window_*`, `headlight_l/r`, `taillight_l/r`, `mirror_l/r`, `wheel_fl/fr/rl/rr`. Gauche = −X. Pivot sur la charnière ou au point de fixation.
- Détails animés des voitures : `interior.steering_wheel`, `interior.needle_speed_<max>`, `interior.needle_rpm_<max>` (0 à 240°, sens horaire vu du conducteur), `interior.needle_fuel`, `interior.needle_temp` (0 à 90°) ; `interior.dial` (tout ce qui s'éclaire à bord) ; `headlight_*.low/high/drl/indicator`, `taillight_*.tail/brake/indicator/reverse`, `trunk.brake` ; étriers `hub_*`. `blender/controle.py` les vérifie.

## Fiche de chaque ajout

Dans son dossier, un `CONSTATS.md` : ce qui marche, ce qui manque, ce qui casse, avec l'outil MCP et le message exact. « Non essayé » est une réponse valable.

## Carte libre

- Scène `assets/scenes/rassemblement.sescene`, serveur `assets/rassemblement.seserver`. Écrite par `outils/monde.py` : tout changement du monde (terrain, voitures garées, portes) se fait dans ce script, sinon il est perdu à la prochaine génération. Les zones et décors se livrent dans leurs propres scènes ; `outils/assembler.py` les réunit dans `assets/scenes/demo.sescene`.
- Un script serveur ne tourne que dans une ressource : `zones/<nom>/<nom>.seres` et `zones/<nom>/server/`, avec le serveur lancé par `--resources zones`. Un script posé dans `assets/scripts/` est refusé.
- N1 et N2 ne sont plats qu'à 1 m près sur 40 m de rayon.
- `spawn` du serveur est `[x, −z]` : `[0, -15]` place les joueurs en (0, 15).
- Sol plat vérifié : parking, E1 à E3, O1 à O3 et S1 à y = 0 ; **N1 à y = 28**, **N2 à y = 30** (sur le plateau).

## Chrono et tours

Deux sources selon le mode.

**Course** (`course.sescene`) : composants du moteur. `RaceState` et `RaceGame` sur l'entité « Course » ; `RaceProgress` sur chaque voiture (`rank`, `laps`, `lap_start`, `last_lap`, `best_lap`, `finish`, en secondes). L'écran `ui/course_hud.seui` les affiche déjà.

**Carte libre** : `zones/chrono/server/porte.luau`, côté serveur. L'état est dans le composant `Data` du personnage du joueur, champ `course` :

| Champ | Sens |
|---|---|
| `start` | Tick serveur (20 par seconde) du début du tour en cours |
| `next` | Index de la prochaine porte (0 = ligne d'arrivée) |
| `vehicle` | Voiture avec laquelle le tour a commencé |
| `best` | Meilleur tour du joueur en secondes, absent avant le premier tour |

Chaque porte a `Data = { index, count }`, un `Zone` et le nom `chrono/porte_<index>`. Pour l'interface, écouter les messages réseau :

| Message | Destinataire | Contenu |
|---|---|---|
| `depart` | le pilote | `{ gates }`, à chaque passage de la ligne |
| `porte` | le pilote | `{ index, time }`, temps depuis le départ en secondes |
| `tour` | tous | `{ name, time, record }` |

Ces portes ne sont pas encore dans la scène livrée et le script n'a pas encore été exécuté ; les noms ci-dessus sont fixés.
