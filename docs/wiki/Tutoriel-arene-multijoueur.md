# Tutoriel : arène multijoueur

Plusieurs joueurs se disputent des pièces ; le premier à 10 gagne la manche. Tu vas y jouer à deux sur ton ordinateur, changer les règles, puis inviter quelqu'un.

## 1. Créer et jouer à deux

1. Écran d'accueil → **Arène multijoueur** → **Créer le projet**.
2. Clique sur **Jouer à plusieurs**. L'éditeur lance un serveur sur ton ordinateur et ouvre deux fenêtres, une par joueur.
3. Clique dans une fenêtre et déplace ce joueur avec les flèches. L'autre fenêtre montre le même mouvement.
4. **Arrêter la partie** ferme tout.

**Jouer** ne lance que la scène, sans joueur : pour ce modèle, utilise toujours **Jouer à plusieurs**.

## 2. Qui décide ?

Le **serveur** tient la partie : il connaît la position de chacun, les pièces et les scores. Chaque joueur envoie ses touches et reçoit le résultat. Un joueur qui modifie son jeu ne peut donc pas s'inventer des points.

Les règles sont dans une **ressource**, un dossier du projet : `assets/resources/arene`. Le script `server/main.luau` ne tourne que sur le serveur.

## 3. Changer les règles

1. Dans le dossier du projet, ouvre `assets/resources/arene/server/main.luau` (onglet **Assets**, double-clic).
2. Change les nombres du début :

```lua
local POINTS_TO_WIN: number = 10
local REACH: number = 0.9 -- distance de ramassage, en mètres
```

3. Enregistre, puis relance **Jouer à plusieurs**.

Le fichier `assets/serveur.seserver` contient les réglages du serveur : `player_speed` pour la vitesse, `slots` pour le nombre de places.

## 4. Décorer l'arène

Ajoute, déplace ou duplique des rochers et des pièces comme dans n'importe quelle scène. **Jouer à plusieurs** enregistre la scène avant de lancer le serveur.

## 5. Inviter quelqu'un

1. **Exporter → Jeu pour ordinateur** crée deux dossiers : `game` pour les joueurs, `serveur` pour toi.
2. Dans `serveur`, lance **Lancer le serveur**. Laisse la fenêtre ouverte. Si Windows demande une autorisation pour le réseau, accepte pour les réseaux privés.
3. Dans `game`, ouvre `multijoueur.toml` avec le Bloc-notes et remplace l'adresse par celle de ton ordinateur :

```toml
version = 1
connect = "192.168.1.20:5000"
```

4. Donne le dossier `game` aux joueurs du même réseau.

Ton adresse est écrite dans la fenêtre du serveur, à la ligne « à donner aux joueurs du même réseau ». Pour jouer par Internet, il faut un serveur en ligne : voir [Déployer un serveur](Deployer-un-serveur).

## 6. Continuer

L'exemple **Le loup** est un autre jeu en ligne, avec un rôle qui passe d'un joueur à l'autre. Son script est commenté ligne par ligne. Le fonctionnement du réseau est décrit dans [Multijoueur](Multijoueur).
