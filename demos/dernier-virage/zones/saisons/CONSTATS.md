# La ferme du col : constats

Zone N1, nature et saisons. Essais du 22 décembre 2026, machine partagée à 4 cœurs, rendu logiciel.

## Ce que la zone demande à la carte

- Climat `mountain`, `year_minutes` autour de 60 (une saison dure environ 15 minutes), jour de 20 minutes.
- La pluie et la neige laissées au climat (`weather` actif). Avec `weather=false`, il ne pleut ni ne neige jamais, et les arbres meurent de soif.
- Les modèles `models/saisons/` et les sons `audio/saisons/` dans les assets donnés aux joueurs.
- La zone posée sans rotation : les plantations du moteur restent alignées sur les axes du monde.
- Un seul `Environment`. La zone lit la date, la neige et l'heure, et ne les change jamais.

## Le jeu

- On sonne la cloche (E), la manche dure deux minutes. Pause de 14 secondes, puis tout se remet en place.
- Belle saison : on remplit l'arrosoir au puits (3 arrosages), on arrose les parcelles à goutte bleue (+3), on récolte les parcelles à fruit doré, on porte le panier à la grange (1 point par kilo). Une parcelle oubliée 32 secondes sèche.
- Les cerfs et les oies viennent manger. Il faut courir vers eux 4 secondes en tout pour les renvoyer : +20 pour l'équipe, et +20 au classement de chacun de ceux qui ont couru. La somme du classement peut donc dépasser le score d'équipe.
- Hiver, ou plus de 2 cm de neige : foin de la grange aux mangeoires (+10), bois de la mare gelée à la grange (+8), loups à chasser de l'enclos (−1 point par seconde, +20).
- Records d'été et d'hiver séparés.

## Ce qui marche

- **En ligne, à deux fenêtres, au clavier** : chaque joueur sur son écran virtuel, touches envoyées par un robot. Cloche, puits, arrosage (+3), récolte, dépôt à la grange, cerfs et oies chassés : 126 points (66 et 60 au classement), record annoncé, pause, puis champ remis en place. Une première manche, à un seul joueur actif, avait donné 80 points.
- **En ligne, à deux clients sans fenêtre**, déplacés par le MCP et agissant par `action_perform` (le même chemin serveur que la touche E) : manche entière à 167 points, cerfs et oies chassés, record, pause, remise en place, aucune erreur de script.
- `plants.water` verse 442 litres sur une parcelle, `plants.harvest` pèse environ 10 kg, `plants.cut` enlève les plants mangés : le changement se voit chez les joueurs.
- `animals.*` : les membres du troupeau broutent autour du centre et fuient seuls les joueurs ; le script ne déplace que le centre.
- Hiver, à deux clients sans fenêtre (avant le passage de E par une poignée) : glace de 27 cm qui porte le joueur, mangeoire remplie +10, bois ramassé, alerte des loups.
- Les quatre saisons et la nuit ont été regardées sur capture : verger en feuilles, jaune en octobre, nu et enneigé en janvier.

## Mesures du serveur (deux joueurs, 20 Hz tenus)

| Situation | Tick moyen |
|---|---|
| Manche, clients sans fenêtre, profil de 100 ticks | 3,0 à 5,1 ms |
| Dont scripts | 1,7 à 3,0 ms |
| Manche avec le robot d'essai qui interroge le MCP sans arrêt | 6,0 ms |
| Deux fenêtres en rendu logiciel sur la même machine | 8 à 14 ms |

Réseau : 2,5 à 3,5 Ko/s par joueur. La machine était partagée et saturée (charge de 13 à 24 pour 4 cœurs) : la limite de 5 ms est tenue sans fenêtres, à peu près à la limite dans le pire relevé, et dépassée quand les fenêtres tournent à côté. À mesurer de nouveau sur une machine libre.

## Non essayé

- À 16 joueurs, zone tournée, sons à l'oreille, manche d'hiver au clavier.

## Ce qui manque ou casse dans le moteur

| Constat | Comment le voir | Contournement | Système |
|---|---|---|---|
| `input.key_down` vaut toujours faux chez un joueur en ligne : `net_game.rs` ne remplit jamais `PressedKeys`, seul le jeu local (`app.rs`) le fait | Dans un script `client/`, `input.key_down("e")` pendant une partie en ligne | Une `NavDoor` invisible suit chaque joueur ; chaque changement de `latched` est un appui sur E | Client et scripts |
| Le `spawn` du `.seserver` a le nord en positif : `[0, 19]` fait apparaître en z = −19 | Se connecter et lire la position | Écrire `spawn = [0.0, -19.0]` pour l'entrée sud | Serveur, documentation |
| Le client se fige pendant sa première image (12 à 17 s en rendu logiciel sur cette machine chargée, même sans aucun modèle et aussi avec la scène « sons »), et ne répond plus au serveur : les deux joueurs sont coupés | `screenshot` juste après le lancement : 12,2 s, puis 0,2 s. Journal du serveur : `Joueur1 (client …) : connection terminated by the transport layer` | Lancer les fenêtres l'une après l'autre | Rendu et client |
| Les plantes ne reçoivent aucune lampe : elles restent noires au pied d'une lanterne | `set_time_of_day` à 23 h, `PointLight` près d'un `Planting`. `massive.wgsl` ne lit pas les lampes | Panneaux lumineux au-dessus des parcelles | Rendu |
| L'échelle d'un `Transform3d` n'est envoyée aux joueurs qu'à la création | Changer `scale` au serveur : le client garde l'ancienne | Ajouter ou retirer `Model3d` pour montrer ou cacher | Réseau |
| `PointLight` et `ParticleEmitter` ne sont pas envoyés aux joueurs | Lampe créée au serveur, absente chez le client | Le script client crée les siens | Réseau |
| `plants.harvest` compte aussi les plants coupés par `plants.cut` (lu dans le code, `yield_of`) | Couper puis récolter | Le script multiplie par la part encore debout | Plantes |
| Les plantations ignorent la rotation de leur entité (lu dans le code) | Tourner une parcelle | Zone posée sans rotation | Plantes |
| Une vraie culture met des mois : rien pour accélérer une seule parcelle | `plants_state` affiche « seed » pour nos parcelles, car le script force la chaleur reçue | Le script écrit l'allure de chaque étape dans `PlantLife` | Plantes |
| La pomme de terre et la tomate ont le même modèle, à fruits rouges | Semer `potato` | Pas de pomme de terre | Plantes |
| `save_scene` refuse d'écraser sans `confirm`, et son chemin part du dossier `--assets` | Sauver deux fois | `confirm=True` et un lien vers `zones` | MCP |
| `season_get` n'existe pas : `outil « season_get » inconnu`, et l'aide ne propose pas `season_state` | Appeler `season_get` | `season_state` | MCP |

Outils d'essai : `Xvfb` lancé par `partie.sh` sous `flock` garde le verrou des fenêtres après la partie et bloque tout le monde. Il faut `flock -o`, ou lancer `Xvfb` avant.

Après la manche au clavier, un seul réglage a changé : le puits répond à 4,2 m au lieu de 3,2 (vérifié à 3,9 m, sans fenêtre).

## Remesure sur machine calme
Deux joueurs automatiques sans fenêtre, qui marchent sans lancer de manche, 20 Hz tenus : tick moyen 4,29 ms, maximum 6,70 ms.
Avec le moteur du lot 8 : 3,71 ms, maximum 5,26 ms.

**Lot 8 :** les lampes, les sons et les particules d'une scène sont maintenant envoyés aux joueurs. Les scripts client ne posent les leurs que s'ils manquent.
