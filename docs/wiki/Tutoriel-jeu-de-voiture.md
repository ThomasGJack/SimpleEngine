# Tutoriel : jeu de voiture

Une phrase suffit pour avoir un jeu de course complet : menu, circuit, adversaires, compteur, classement et sons. Tu le retouches ensuite en parlant à l'IA, ou à la main dans l'éditeur.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/course-depart.jpg" alt="Départ d'une course en montagne : arche, tribunes, classement et compteur" width="760"></p>

## 1. Créer le jeu

**Avec l'IA** ([la brancher](Premier-jeu-avec-l-IA)) : crée ou ouvre un projet, puis demande par exemple ce qui suit. Si la scène ouverte contient déjà quelque chose, l'IA doit confirmer avant de la remplacer : enregistre d'abord ce que tu veux garder.

- « Fais-moi un jeu de course avec 8 voitures sur une île. »
- « Un jeu où j'échappe à la police en ville, la nuit. »
- « Du drift en montagne avec une muscle car noire. »
- « Une course de 6 motos en montagne. » « Une moto contre 3 voitures. »
- « Une course de bateaux autour d'une île. » « 5 jet-skis à la plage. »

**Sans l'IA** : sur l'écran d'accueil, clique sur **Nouveau jeu**, choisis **Jeu de voiture**, puis clique sur **Créer le projet**. Tu obtiens huit voitures, une île et trois tours.

Clique sur **Jouer**, puis sur **Jouer** dans le menu du jeu.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/course-menu.jpg" alt="Menu d'une course dans le désert : nombre de tours, force des adversaires, Jouer, Jouer en ligne, Quitter" width="760"></p>

| Touche | Manette | Effet |
|---|---|---|
| Flèches ou ZQSD | Gâchettes (ou A et X) et stick gauche | Conduire |
| Espace | B | Frein à main |
| R | Y | Se replacer sur la route |
| C | RB | Changer de vue : derrière, capot, intérieur, de haut |
| | Stick droit | Regarder autour |
| L | Croix, haut | Phares : pleins phares, éteints, croisement, automatiques |
| H | Gâchette haute gauche | Klaxon |
| A et E | Sticks enfoncés | Clignotants gauche et droit ; les deux ensemble : détresse |
| Échap | Start | Pause |

À moto, une chute ne finit pas la course : accélère pour te relever. En bateau, garde les gaz pour tourner ; un bateau retourné est remis à flot au bout de deux secondes.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/course-motos.jpg" alt="Course de motos sur une route de montagne" width="760"></p>

## 2. Le retoucher en parlant

- « Ma voiture : une petite sportive jaune, facile à conduire. »
- « Je veux une conduite réaliste » : pneus, freins et dégâts sont simulés ([Voitures réalistes](Voitures-realistes)).
- « Le circuit est trop court, et je veux plus de virages. »
- « Mets la nuit » : les lampadaires s'allument. « Mets un coucher de soleil. » « Fais pleuvoir. »
- « Finalement, des bateaux » : tout le monde change de véhicule et le circuit passe sur l'eau.
- « Les autres sont trop forts. »
- « Ajoute de la circulation. » « Fais 5 tours. »

Les paysages possibles sont l'île, la forêt, le désert, la montagne et la ville. Une grille compte 24 véhicules au plus. En plus de la course, il y a le contre-la-montre, le dérapage, la poursuite et la conduite libre. Quand ta phrase demande une chose que le jeu ne sait pas faire (un kart, un volcan, l'écran partagé), l'IA te le dit.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/course-ville.jpg" alt="Poursuite de nuit en ville, fenêtres et lampadaires allumés" width="760"></p>

Quand l'IA change la route, un pilote automatique fait un tour d'essai : un circuit qu'il ne termine pas est refusé. **Ctrl+Z** annule la dernière retouche.

## 3. Le retoucher à la main

- Les objets **Point 0**, **Point 1**… dessinent la route. Déplace-en un : la route, le relief et le décor se refont tout seuls.
- L'objet **Course** porte les règles (`RaceGame`) : tours, difficulté, circulation, paysage.
- Les objets que tu ajoutes toi-même restent en place quand la route change.
- Les écrans sont dans `assets/ui`, les commandes dans `assets/input.toml`, les sons dans `assets/audio/race`.

## 4. Jouer à plusieurs

Dans l'éditeur, **Jouer à plusieurs** lance un serveur et deux fenêtres. Les places sans joueur sont tenues par l'IA, et une nouvelle course part après chaque arrivée.

Dans le jeu compilé (**Exporter → Jeu pour ordinateur**), le menu propose **Jouer entre amis** : un joueur invite, les autres tapent son [code](Jouer-entre-amis). Pour un serveur permanent, l'adresse du serveur se règle avant la compilation dans le fichier `.seproj` du projet, section `[multiplayer]`, ou après dans `multijoueur.toml`, à côté du jeu. Voir [Déployer un serveur](Deployer-un-serveur).

### Un menu à toi : pseudo, voiture, héberger

Dans un écran `.seui`, donne ces identifiants (`id`) à tes widgets ; le moteur fait le reste et garde les choix du joueur d'une fois sur l'autre.

| Identifiant | Widget | Rôle |
|---|---|---|
| `player.name` | champ de saisie | Pseudo, en solo et en ligne |
| `online.address` | champ de saisie | Adresse d'un ami, ex. `192.168.1.20` ; vide : le serveur du projet |
| `race.car` | choix | Nom d'une voiture du jeu |
| `race.color` | choix ou saisie | `rouge`, `bleu`… ou `#rrggbb` ; `origine` rend la couleur du modèle |
| `online.status` | texte | Ce qui se passe, ou pourquoi la partie n'a pas démarré |
| `online.lan` | texte | Adresse à donner aux amis du même réseau (aussi dans la partie, pour l'hôte) |
| `race.garage.status` | texte | Pourquoi une voiture ou une couleur est refusée |

| Action d'un bouton | Effet |
|---|---|
| `open:entre_amis` | Ouvre l'écran « Jouer entre amis » : inviter, ou taper un code |
| `host` | Lance le serveur sur cet ordinateur et rejoint la partie ; il s'arrête quand l'hôte quitte |
| `online` | Rejoint `online.address`, ou le serveur du projet |
| `server` | Rejoint le serveur du projet |
| `race.car:Orvane`, `race.color:#1f5fd0` | Choisit directement, pour une photo ou une pastille |
| `race.menu` ou `menu` | Pendant une partie en ligne : revient au menu du jeu |
| `quit` | Ferme le jeu |

Les voitures proposées sont celles de la grille, ou la liste `garage` de l'objet **Course** (`race_cars` par l'IA). Sur un modèle `.glb` à toi, seul le matériau dont le nom contient `paint`, `peinture` ou `carrosserie` change de couleur ; un modèle sans ce matériau garde la sienne. En ligne, le serveur vérifie le choix et change la voiture avant le départ ; une fois parti, le changement attend la course suivante.

Pour des amis hors de chez toi, ouvre le port UDP du `.seserver` sur ta box. Un téléphone peut rejoindre une partie, pas l'héberger.

## 5. Les outils de l'IA

Tu n'as pas besoin de les connaître : l'IA les choisit d'après ta phrase. Le MCP est la liaison entre l'IA et le moteur.

| Outil | Rôle |
|---|---|
| `race_create` | Crée un jeu complet à partir d'une phrase |
| `race_track`, `race_track_point` | Tracé, longueur, relief, largeur, virages relevés, barrières |
| `race_rules` | Titre, mode, tours, difficulté, circulation, musique |
| `race_cars` | Nombre, style (voitures, motos, bateaux), couleur, conduite, suspension, vitesse, réglages fins (`tuning`, `vehicle`), modèle, bruit du moteur (`engine`), voitures au choix (`garage`) |
| `race_scenery` | Paysage, décor, heure, météo |
| `race_test_drive` | L'IA conduit et dit où ça coince |
| `race_control`, `race_status` | Lancer, mettre en pause, finir la course ; état et classement |

Suite : [Voitures réalistes](Voitures-realistes) ou [Arène multijoueur](Tutoriel-arene-multijoueur).
