# Constats : construire « Dernier Virage » avec le MCP de SimpleEngine

Moteur : tête du lot 7 (94a1c2fe). Chaque ligne a été vue à l'exécution.

## Ce qui marche

- `race_create` crée une course complète (route, relief, décor, HUD, sons, serveur) en un appel.
- `race_track` accepte le tracé de montagne à 14 points ; l'essai automatique boucle le tour en 81 s sans sortir de la route.
- `race_cars` remplace les voitures fournies par les `.glb` exportés de Blender : couleurs, vitres et feux sont repris.
- Partie en ligne : un serveur et deux joueurs sur le même PC (pilotés par `--bot pilote`), quatre voitures tenues par l'IA. Tick moyen d'environ 0,7 ms, 6 à 7 Ko/s par joueur.

## Ce qui gêne

| Constat | Effet | Contournement |
|---|---|---|
| `client --connect … --project jeu.seproj` ne prend pas le dossier `assets` du projet, mais celui du moteur | Les modèles propres au jeu deviennent des cubes violets sans message d'erreur, et les fichiers de la course sont écrits dans les assets du moteur | Passer aussi `--assets <jeu>/assets` |
| `client --project .` (un dossier) répond « Accès refusé (os error 5) », alors que l'éditeur accepte un dossier | Message trompeur | Donner le fichier `.seproj` |
| Un projet sans scène ne s'ouvre pas dans le client : `start_scene` est obligatoire et le fichier doit exister | On ne peut pas partir d'un projet vide pour le construire par MCP avec `client --mcp` | Lancer avec `--assets`, puis `race_create` écrit le projet |
| La configuration MCP écrite par `--mcp-port 7899` garde le port par défaut | Un client qui lit le fichier se trompe de port | Donner le port à la main |
| `corrections` monte à chaque tick en voiture | Le compteur n'indique rien d'utile au volant, où la position n'est pas prédite par ce chemin | Aucun |

| `new_scene` après une course garde le sol de la course | Les véhicules créés ensuite se posent en l'air sur l'ancien relief | Redémarrer le moteur |
| `screenshot` garde en mémoire un `.glb` recuit par `terrain_bake` sous le même nom | L'image montre l'ancien terrain, alors que `terrain_height_at` donne le nouveau | Redémarrer le moteur |
| La boîte de choc d'une voiture de course vient de son `style` (4,1 à 4,8 m), pas du `.glb` donné par `race_cars` | Le choc ne correspond pas à la carrosserie. Écarts avant correction : Orvane 4,1 × 1,8 m pour un modèle de 4,92 × 1,88 m | Style le plus proche ; il faudrait des dimensions tirées du modèle |
| En course, une voiture est un disque contre les glissières et les obstacles (`push_out`), et une boîte pleine jusqu'au toit contre les autres voitures | Chocs qui ne suivent pas la carrosserie, dont une partie dans le vide | Aucun |
| L'identifiant de joueur affiché par le serveur n'est pas celui des outils MCP | `vehicle_enter` ne trouve pas le joueur | Aucun outil ne fait appuyer un joueur en ligne sur une touche : option `--bot voiture` ajoutée au client |

## Dimensions des voitures

Nos modèles dépassent la longueur déclarée au départ, car leurs pare-chocs débordent : c'est une erreur de notre côté. Les types de la carte libre déclarent maintenant la vraie longueur.

| Voiture | Modèle (sans rétroviseurs) | Déclaré avant | Carte libre | Course |
|---|---|---|---|---|
| Orvane | 4,92 × 1,88 m | 4,40 m | 4,92 m | `police`, 4,7 × 1,9 m |
| Molosse | 5,18 × 1,92 m | 4,85 m | 5,18 m | `muscle`, 4,8 × 1,95 m |
| Lisière | 4,87 × 1,82 m | 4,40 m | 4,87 m | `police`, 4,7 × 1,9 m |

## Mesures (RTX 5070 Ti, 1600 × 900, une seule fenêtre)

Course en ligne : 111 images/s en moyenne, 1 % des images à plus de 12,7 ms, aucune saccade, carte graphique à 99 %. Avec deux jeux ouverts, l'une des fenêtres affichait 23 images/s ; la cause exacte de cette chute n'est pas établie.
Serveur de la carte libre : environ 1,1 ms par tick. Une première mesure à 27-43 ms ne s'est pas reproduite.

## À vérifier

- Rotation des roues d'un modèle importé : rien ne semble les faire tourner.
- Carte complète (22 décembre 2026), partie en ligne à un joueur dans une vraie fenêtre. Vu à l'écran : tir au canon, alerte au chalet, explosion de l'atelier gaz, début de manche au marché et au hameau, rupture du barrage, conduite et choc contre la barrière.
- Le serveur ignore la taille des `.glb` : un terrain centré en (0, 0) n'est pas envoyé à un joueur éloigné. `outils/assembler.py` pose donc `NetReach` sur les grands décors, et monte le débit par joueur à 1 Mo/s.
- Les ombres des lampes coûtent cher sur la carte : l'assembleur les coupe.
- Des carrés noirs apparaissent sur l'herbe du haut des falaises, même en qualité haute. Cause non trouvée.
- Fluidité au parking, à l'arrêt : 41 à 43 images/s (RTX 5070 Ti, 1600x900). Le client suit alors plus de 2 000 objets.
- `zones/chrono` (chrono) : jamais essayé en roulant.

## Zone « eau » : le barrage (`zones/eau`)

Le levier rouge (E) donne l'alarme. En 75 s, les joueurs portent des sacs de sable devant les portes de quatre maisons, quatre par porte. Le barrage cède, 1 140 m³ d'eau descendent la rue, et chaque maison restée sèche compte. Tout revient ensuite en place. Une barque attend sur la retenue.

Essai seul : `server --config zones/eau.seserver --resources zones`, puis un client dont `--assets` réunit les assets du moteur et ceux de la démo. La scène s'écrit avec `python zones/eau/outils/fabriquer.py`, le sac avec `outils/sac.py`.

**Pose.** La dalle a son dessus à y = 0 et 1,6 m d'épaisseur : la poser 10 cm au-dessus du point le plus haut du sol. Elle mesure 54 × 52 m, plus une rampe d'entrée vers +Z. Quarts de tour seulement : une étendue d'eau suit les axes du monde. L'eau est créée par le script depuis `eau/origine`.

**Vu à l'exécution** (conteneur, version de mise au point, quatre joueurs simulés) : 8 sacs posés en 24 à 29 s ; 25 à 31 cm d'eau dans une maison sans sacs, zéro dans une maison protégée ; aucun litre perdu ; barrage, sacs, eau et barque remis en place après la partie ; affichage, sacs portés et crue vus par un vrai client connecté ; même partie à (−60, 30, −230) tournée de 90°.

| Constat | Effet | État |
|---|---|---|
| De l'eau était dessinée devant un barrage mince, de loin puis de près dès que la rue était mouillée | Une nappe traversait le mur | Corrigé (`sheet.rs`, `flow_view.rs`), avec tests |
| En pause, une caméra qui s'approchait gardait l'eau grossière de l'ancien point de vue | Eau à facettes | Corrigé |
| Un modèle placé dans `zones/` n'est pas trouvé par le client, qui cherche dans `--assets` | Objet rose ou cube | Modèle rangé dans `assets/models/eau/` |
| Un jet rapide se dessine en gouttes séparées | Les fuites du barrage ressemblent à un chapelet de billes | À corriger dans le moteur |
| L'écume couvre presque toute la rue après la vague | Trop blanc pour 20 cm d'eau | À régler dans le moteur |
| Un joueur qui arrive voit l'eau de la retenue avant les murs, pendant 2 à 3 s | Eau suspendue un instant | À corriger dans le moteur |
| La pression de l'eau ne casse pas un mur (`Breakable`) | Le script frappe le barrage lui-même | Limite connue |

Non essayé : monter dans la barque et passer la brèche, plus de cinq joueurs, le coût sur une vraie carte graphique.
