# Tutoriel : arène multijoueur

Plusieurs joueurs se disputent des pièces ; le premier à 10 gagne la manche. Tu vas y jouer à deux sur ton ordinateur, changer les règles, puis inviter quelqu'un.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/multijoueur-deux-fenetres.jpg" alt="Deux fenêtres de jeu côte à côte montrent la même arène et les mêmes scores" width="760"></p>

*Deux fenêtres, une seule partie. Ici, le script a été changé : trois points suffisent.*

## 1. Créer et jouer à deux

1. Sur l'écran d'accueil, clique sur **Nouveau jeu**, choisis **Arène multijoueur**, puis clique sur **Créer le projet**.
2. Clique sur **Jouer à plusieurs**. L'éditeur lance un serveur sur ton ordinateur et ouvre deux fenêtres, une par joueur.
3. Clique dans une fenêtre et déplace ce joueur avec les flèches ou ZQSD. L'autre fenêtre montre le même mouvement.
4. **Arrêter la partie** ferme tout.

**Jouer** ne lance que la scène, sans joueur : pour ce modèle, utilise toujours **Jouer à plusieurs**.

## 2. Qui décide ?

Le **serveur** tient la partie : il connaît la position de chacun, les pièces et les scores. Chaque joueur envoie ses touches et reçoit le résultat. Un joueur qui modifie son jeu ne peut donc pas s'inventer des points.

Les règles sont dans une **ressource**, un dossier du projet : `assets/resources/arene`. Le script `server/main.luau` ne tourne que sur le serveur.

## 3. Changer les règles

1. Dans le dossier du projet, ouvre `assets/resources/arene/server/main.luau` (onglet **Fichiers**, double-clic).
2. Change les nombres du début :

```lua
local POINTS_TO_WIN: number = 10
local REACH: number = 0.9 -- distance de ramassage, en mètres
```

3. Clique sur **Enregistrer le script**, puis relance **Jouer à plusieurs**.

Le fichier `assets/serveur.seserver` contient les réglages du serveur : `player_speed` pour la vitesse, `slots` pour le nombre de places (16 au départ).

## 4. Décorer l'arène

Ajoute, déplace ou duplique des rochers et des pièces comme dans n'importe quelle scène. **Jouer à plusieurs** enregistre la scène avant de lancer le serveur.

## 5. Inviter quelqu'un

1. **Exporter → Jeu pour ordinateur** crée deux dossiers : `game` pour les joueurs, `serveur` pour toi.
2. Dans `serveur`, double-clique sur **Lancer le serveur** (sous Linux et macOS : `lancer-serveur.sh`). Laisse la fenêtre ouverte. Si Windows demande une autorisation pour le réseau, accepte pour les réseaux privés.
3. Dans `game`, ouvre `multijoueur.toml` avec le Bloc-notes et remplace l'adresse de la ligne `connect` par celle de ton ordinateur :

```toml
connect = "192.168.1.20:5000"
```

4. Donne le dossier `game` aux joueurs du même réseau.

Ton adresse est écrite dans la fenêtre du serveur, à la ligne « à donner aux joueurs du même réseau ». Pour jouer par Internet, il faut un serveur en ligne : voir [Déployer un serveur](Deployer-un-serveur).

## 6. Continuer

L'exemple **Le loup** est un autre jeu en ligne, avec un rôle qui passe d'un joueur à l'autre. Son script est court et commenté : voir [Exemples](Exemples).

Tu as déjà un jeu en solo ? Dans le menu **Fichier**, **Rendre jouable à plusieurs** prépare le serveur, ses réglages et un script de règles à compléter. La scène en solo ne change pas.

Suite : [Multijoueur](Multijoueur) ou [Déployer un serveur](Deployer-un-serveur).
