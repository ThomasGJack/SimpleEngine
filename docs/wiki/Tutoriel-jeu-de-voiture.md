# Tutoriel : jeu de voiture

Une phrase suffit pour avoir un jeu de course complet : menu, circuit, adversaires, compteur, classement et sons. Tu le retouches ensuite en parlant à l'IA, ou à la main dans l'éditeur.

## 1. Créer le jeu

**Avec l'IA** ([la brancher](Premier-jeu-avec-l-IA)) : ouvre un projet vide, puis demande par exemple

- « Fais-moi un jeu de course avec 8 voitures sur une île. »
- « Un jeu où j'échappe à la police en ville, la nuit. »
- « Du drift en montagne avec une muscle car noire. »
- « Une course de 6 motos en montagne. » « Une moto contre 3 voitures. »
- « Une course de bateaux autour d'une île. » « 5 jet-skis à la plage. »

**Sans l'IA** : écran d'accueil → **Jeu de voiture** → **Créer le projet**.

Clique sur **Play**, puis sur **Jouer** dans le menu du jeu.

| Touche | Manette | Effet |
|---|---|---|
| Flèches ou ZQSD | Gâchettes et stick gauche | Conduire |
| Espace | B | Frein à main |
| R | Y | Se replacer sur la route |
| C | RB | Changer de vue |
| L | Croix, haut | Phares : pleins phares, éteints, croisement, automatiques |
| A et E | Sticks enfoncés | Clignotants gauche et droit ; les deux ensemble : détresse |
| Échap | Start | Pause |

À moto, une chute ne finit pas la course : accélère pour te relever. En bateau, garde les gaz pour tourner ; un bateau retourné est remis à flot au bout de deux secondes.

## 2. Le retoucher en parlant

- « Ma voiture : une petite sportive jaune, facile à conduire. »
- « Je veux une conduite réaliste » : pneus, freins et dégâts sont simulés ([Voitures réalistes](Voitures-realistes)).
- « Le circuit est trop court, et je veux plus de virages. »
- « Mets la nuit » : les lampadaires s'allument. « Mets un coucher de soleil. » « Fais pleuvoir. »
- « Finalement, des bateaux » : tout le monde change de véhicule et le circuit passe sur l'eau.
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

## Les outils MCP

| Outil | Rôle |
|---|---|
| `race_create` | Une phrase → un jeu complet |
| `race_track`, `race_track_point` | Tracé, longueur, relief, largeur, virages relevés, barrières |
| `race_rules` | Titre, mode, tours, difficulté, circulation, musique |
| `race_cars` | Nombre, style (voitures, motos, bateaux), couleur, conduite, suspension, vitesse, modèle |
| `race_scenery` | Paysage, décor, heure, météo |
| `race_test_drive` | L'IA conduit et dit où ça coince |
| `race_control`, `race_status` | Lancer, mettre en pause, finir la course ; état et classement |
