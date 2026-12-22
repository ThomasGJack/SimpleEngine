# Tutoriel : jeu de voiture

Une phrase suffit pour avoir un jeu de course complet : menu, circuit, adversaires, compteur, classement et sons. Tu le retouches ensuite en parlant à l'IA, ou à la main dans l'éditeur.

## 1. Créer le jeu

**Avec l'IA** ([la brancher](Premier-jeu-avec-l-IA)) : ouvre un projet vide, puis demande par exemple

- « Fais-moi un jeu de course avec 8 voitures sur une île. »
- « Un jeu où j'échappe à la police en ville, la nuit. »
- « Du drift en montagne avec une muscle car noire. »

**Sans l'IA** : écran d'accueil → **Jeu de voiture** → **Créer le projet**.

Clique sur **Play**, puis sur **Jouer** dans le menu du jeu.

| Touche | Manette | Effet |
|---|---|---|
| Flèches ou ZQSD | Gâchettes et stick gauche | Conduire |
| Espace | B | Frein à main |
| R | Y | Se replacer sur la route |
| C | RB | Changer de vue |
| Échap | Start | Pause |

## 2. Le retoucher en parlant

- « Ma voiture : une petite sportive jaune, facile à conduire. »
- « Je veux une conduite réaliste » : pneus, freins et dégâts sont simulés ([Voitures réalistes](Voitures-realistes)).
- « Le circuit est trop court, et je veux plus de virages. »
- « Mets la nuit » : les lampadaires s'allument. « Mets un coucher de soleil. » « Fais pleuvoir. »
- « Les autres sont trop forts. »
- « Ajoute de la circulation. » « Fais 5 tours. »

À chaque changement de route, l'IA fait un tour d'essai : un circuit qui ne se termine pas est refusé. **Ctrl+Z** annule la dernière retouche.

## 3. Le retoucher à la main

- Les objets **Point 0**, **Point 1**… dessinent la route. Déplace-en un : la route, le relief et le décor se refont tout seuls.
- L'objet **Course** porte les règles (`RaceGame`) : tours, difficulté, circulation, paysage.
- Les objets que tu ajoutes toi-même restent en place quand la route change.
- Les écrans sont dans `assets/ui`, les commandes dans `assets/input.toml`, les sons dans `assets/audio/race`.

## 4. Jouer à plusieurs

Dans l'éditeur, **Jouer à plusieurs** lance un serveur et deux fenêtres. Les places sans joueur sont tenues par l'IA, et une nouvelle course part après chaque arrivée.

Dans le jeu compilé (**Build**), le menu propose **Jouer en ligne**. L'adresse du serveur se règle dans le `.seproj`, section `[multiplayer]` : voir [Déployer un serveur](Deployer-un-serveur).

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
| `host` | Lance le serveur sur cet ordinateur et rejoint la partie ; il s'arrête quand l'hôte quitte |
| `online` | Rejoint `online.address`, ou le serveur du projet |
| `race.car:Orvane`, `race.color:#1f5fd0` | Choisit directement, pour une photo ou une pastille |
| `race.menu` ou `menu` | Pendant une partie en ligne : revient au menu du jeu |
| `quit` | Ferme le jeu |

Les voitures proposées sont celles de la grille, ou la liste `garage` de l'objet **Course** (`race_cars` par l'IA). Sur un modèle `.glb` à toi, seul le matériau dont le nom contient `paint`, `peinture` ou `carrosserie` change de couleur ; un modèle sans ce matériau garde la sienne. En ligne, le serveur vérifie le choix et change la voiture avant le départ ; une fois parti, le changement attend la course suivante.

Pour des amis hors de chez toi, ouvre le port UDP du `.seserver` sur ta box. Un téléphone peut rejoindre une partie, pas l'héberger.

## Les outils MCP

| Outil | Rôle |
|---|---|
| `race_create` | Une phrase → un jeu complet |
| `race_track`, `race_track_point` | Tracé, longueur, relief, largeur, virages relevés, barrières |
| `race_rules` | Titre, mode, tours, difficulté, circulation, musique |
| `race_cars` | Nombre, style, couleur, conduite, vitesse, modèle, voitures au choix (`garage`) |
| `race_scenery` | Paysage, décor, heure, météo |
| `race_test_drive` | L'IA conduit et dit où ça coince |
| `race_control`, `race_status` | Lancer, mettre en pause, finir la course ; état et classement |
