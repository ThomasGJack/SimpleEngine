# L'aérodrome : constats

**Ce que la zone demande à la carte :** les dossiers `assets/models/avions` et `assets/audio/avions`, et un sol à y = 0 à ces endroits (coordonnées de la carte, x puis z) :
- la piste, x de −200 à 200 et z de 180 à 220, avec son prolongement libre sur 200 m de chaque côté ;
- l'aire des avions et ses bâtiments, x de −130 à 130 et z de 115 à 185 ;
- quatre disques de 18 m de rayon pour les cibles : (70, 248), (150, 310), (−60, 295) et (−190, 260).

**Sol de la carte :** l'aire et les quatre plateformes d'hélicoptère sont aplanies à y = 0 dans `feat/demo-decors` (cc259443), à fusionner avec cette branche. La piste traverse la route du port entre x = −300 et −404 : l'avion doit avoir décollé avant.

**Rotors et hélices :** ils tournent à l'écran, aussi pour les autres joueurs (deux images prises à 0,15 s d'écart, moteur du lot 8 à 0edbe77f).

Le parcours des anneaux tient dans la carte (bord à 700 m). Il passe entre 24 et 56 m de haut : rien ne doit dépasser 15 m dessous près de la piste, ni 40 m au sud. La zone tourne avec `aoi_cell_size = 120`, comme la carte complète. L'assembleur déplace toutes les entités et retire celles nommées `essai/…`.

## Règle du jeu
Manche de 180 s, puis 15 s de classement, puis remise à zéro. Elle démarre quand un pilote s'installe (F).
- **Avion** (3) : 13 anneaux dans l'ordre, +100, ou +200 en plein centre. Tour complet : bonus de 100 à 500 selon le temps. Se poser sur la piste après un anneau : +100, et jusqu'à +200 de plus en douceur.
- **Hélicoptère** (2) : 4 cibles au sol dans l'ordre, 50 à 300 selon la distance au centre, et jusqu'à +100 en douceur.
- Appareil accidenté, retourné, à sec ou à plus de 1 600 m : retour au parking avec son pilote après 4 s. Appareil vide loin de sa place : retour après 12 s.

## Essayé en ligne, vraies fenêtres, touches envoyées au clavier
Deux joueurs en même temps, manche raccourcie à 88 s pour l'essai :
- avion : décollage, 6 anneaux de suite, 600 points, record affiché ;
- hélicoptère : décollage et 4 cibles posées, 400 points, tour en 75,7 s ;
- classement, puis nouvelle manche automatique ;
- dernier anneau, puis atterrissage et arrêt sur la piste, +100 (avion replacé par MCP avant le dernier anneau) ;
- descente à l'arrêt : personnage et caméra normale revenus ; avion vide revenu en 11,8 s ;
- avion d'un autre joueur vu à 500 m environ, à la bonne place (image sans fenêtre ; avion conduit par MCP).

Parcours complet de 13 anneaux : volé par pilote automatique MCP, avant le dernier réglage (environ 90 s à pleins gaz, deux derniers anneaux manqués). **Pas** fini par un joueur au clavier.

Parcours resserré, moteur du lot 8 : pilote automatique par MCP depuis la piste, **13 anneaux sur 13** en 74 s, à 13 m du centre au plus ; première cible d'hélicoptère atteinte à 4,8 m. Le pilote automatique occupait la place du passager : les points n'ont donc pas été comptés pendant ce vol. Les cibles 2 à 4 n'ont pas été refaites à leur nouvelle place.

## Mesures du serveur, deux joueurs en vol
20 Hz tenus. Tick moyen 5,2 à 6,2 ms, max 21 ms, sur 4 cœurs partagés avec trois autres agents : **au-dessus du budget de 5 ms**. Script de la zone : 0,55 ms en moyenne. Sans joueur : 3,5 ms, dont 1,1 ms de véhicules et 1,8 ms de `run_scripts` alors que le script ne compte que 0,14 ms. Réseau : 5,2 Ko/s par joueur.

## Défauts du moteur
1. **Réseau, instantanés : objets mobiles lointains au mauvais endroit.** `quantize_coord` (`crates/net/src/protocol.rs`) borne les positions à ± 256 m du centre de la cellule du joueur. Avec `aoi_cell_size = 400`, un avion réellement en (765, 90) est dessiné en (56, 56), sans aucun message. Touche aussi les voitures et les joueurs de toute la carte dès que la cellule dépasse environ 100 m. Le lot 8 envoie en plus la pose exacte environ une fois par seconde ; la borne reste. Contournement gardé : le serveur envoie la vraie place, le client dessine un double (`avions/radar`).
2. **Rendu, foule : tout modèle animé est traité comme un piéton.** Un avion avec `Animator` suit `crowd.toml` : simplifié, image plate, effacé à 400 m. Il coûte aussi environ 40 s de calcul par modèle à la première image en rendu logiciel. Contournement : `x_lod0.glb` avec un `x_lod1.glb` sans squelette, que le chemin foule refuse. Scène entière : 148 s avant, 10 à 18 s après.
3. **Corrigé par le lot 8 :** `PointLight` et `AudioEmitter` n'étaient pas envoyés aux clients. Le contournement est retiré.
4. **Scripts client : `world.tick()` reste à 0** chez un joueur en ligne. Contournement : compter avec `dt`.
5. **Scripts : `Data = {}` refusé** : « composant « Data » invalide : invalid type: sequence, expected a map ». Contournement : mettre au moins un champ.
6. **Erreurs des scripts client invisibles** : rien dans le journal du client ni dans `get_logs` du serveur. Contournement : `pcall` et `net.to_server`.
7. **Client à fenêtre : déconnexion pendant la première image** si elle dure trop (« aucune nouvelle du serveur depuis 3 s »). `SE_WARMUP=1` l'atténue.
8. **Véhicules : toits, plateformes et objets ne portent pas un appareil.** Seuls le terrain ou y = 0 comptent : pas d'hélistation sur un toit.
9. **Caméra : pas de vue poursuite en ligne.** La caméra du réseau est fixe et celle des scripts avance à 20 Hz. Contournement : une place « caméra » derrière l'appareil, où est assis le joueur caché.
10. **Aide au pilotage maximale : l'avion peut décrocher** et partir sur le dos en virage serré à gaz réduits (vu deux fois vers 135 km/h, volets à 50 %). Un conseil « Trop lent » a été ajouté au bandeau, pas encore vu à l’écran.
11. **Textures glTF** : seul le PNG est accepté, un JPEG donne un modèle rose.
12. **`spawn` du `.seserver` est en (X, −Z)** : documenté dans `config.rs`, mais facile à inverser.
13. **`screenshot`** : première image à plus de 30 s, « « screenshot » dure plus de 30 s et peut encore aboutir ». Rappeler l'outil.

## Non essayé
Une manche entière de 180 s sans raccourci, 16 joueurs, une vraie carte graphique (essais à 3 ou 4 images par seconde), le son à l'oreille, la zone déplacée ou tournée sur la carte.

## Refaire
Depuis un dossier de travail avec un client ouvert en MCP : `construire.py PORT [DOSSIER_DE_se.py]`. Modèles et sons : `blender/textures.py`, `modeles.py`, `sons.py`. `vehicle_design` écrit dans le dossier `--assets` du client : utiliser un dossier à part.

## Remesure sur machine calme
Deux joueurs automatiques sans fenêtre, qui marchent sans lancer de manche, 20 Hz tenus : tick moyen 4,08 ms, maximum 5,79 ms.
Avec le moteur du lot 8 : 3,91 ms, maximum 6,48 ms. Avec un avion et un hélicoptère en vol : 4,3 à 5,7 ms selon le moment, maximum 12,1 ms, donc parfois au-dessus du budget de 5 ms.
