# Premiers pas

Le tutoriel intégré à l'éditeur te fait jouer, créer un objet, écrire un script et fabriquer un petit jeu à partager. Il ne demande aucune connaissance et dure environ 15 minutes.

> [!NOTE]
> Il te faut la version 0.2.0 ou plus récente : la 0.1.0 n'a pas ce tutoriel. Voir [Installer SimpleEngine](Installer-SimpleEngine).

## 1. Commencer le tutoriel

Lance l'éditeur. Sur l'écran d'accueil, clique sur **Faire mon premier jeu**.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/editeur-accueil.jpg" alt="L'écran d'accueil : quatre modèles de jeu à gauche, le tutoriel et les exemples à droite" width="760"></p>

L'éditeur crée un projet nommé « Mon premier jeu » dans `Documents/SimpleEngine`. C'est un jeu de plateforme déjà jouable. Un panneau s'ouvre à droite et décrit une seule action à la fois. Un cadre orange entoure le bouton à utiliser quand il y en a un, et l'étape suivante apparaît dès que l'action est faite.

| Étape | Ce que tu fais |
|---|---|
| 1. Joue à ton jeu | Clique sur **Jouer**, place la souris sur la vue et joue au moins 8 secondes. Flèches pour marcher, Espace pour sauter |
| 2. Reviens à l'édition | Clique sur **Arrêter**. La scène revient comme avant **Jouer** |
| 3. Crée ton premier objet | Clique sur **Ajouter**, à gauche. Un carré blanc apparaît |
| 4. Place l'objet | Fais glisser le carré dans le niveau |
| 5. Choisis sa couleur | À droite, dans « Image », clique sur le carré de couleur |
| 6. Ajoute ton premier script | En bas de l'inspecteur, clique sur **Ajouter un script** |
| 7. Modifie le script | Dans l'onglet **Code**, trouve `local DISTANCE`, remplace 1 par 3, puis clique sur **Enregistrer le script** (**Jouer** l'enregistre aussi) |
| 8. Regarde le résultat | **Jouer** : ton carré va et vient. Puis **Arrêter** |
| 9. Enregistre | Menu **Fichier**, **Enregistrer**, ou Ctrl+S |
| 10. Exporte ton jeu | Clique sur **Exporter → Jeu pour ordinateur** et attends la fin |

À la dernière étape, le premier **Exporter → Jeu pour ordinateur** est long si tu as compilé l'éditeur toi-même, car il prépare aussi le programme qui fait tourner les jeux.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/tutoriel-jeu-compile.jpg" alt="Le jeu du tutoriel, avec ses plateformes, ses pièces et un carré turquoise ajouté par le joueur" width="760"></p>
<p align="center"><em>Le jeu obtenu à la fin. Le carré turquoise est l'objet créé pendant le tutoriel.</em></p>

**Lancer le jeu compilé** ouvre ton jeu. **Ouvrir le dossier du jeu** montre ses fichiers : copie le dossier entier sur un autre ordinateur du même système, il se lance sans SimpleEngine.

Si l'objet à régler n'est plus sélectionné, le panneau propose un bouton **Choisir** ; si tu l'as supprimé, il t'en fait créer un autre.

**Passer cette étape** avance sans faire l'action. **Quitter le tutoriel** garde ton avancement : pour continuer plus tard, ouvre le menu **Aide** et clique sur **Reprendre le tutoriel**.

## 2. Se repérer dans l'éditeur

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/editeur-projet.jpg" alt="L'éditeur ouvert sur un jeu de plateforme" width="760"></p>

| Zone | Rôle |
|---|---|
| **Objets**, à gauche | La liste des objets de la scène, appelés entités |
| **Scène**, au centre | La scène, et le jeu quand il tourne |
| **Inspecteur**, à droite | Les réglages de l'objet sélectionné |
| **Messages**, en bas | Les messages et les erreurs, avec le fichier et la ligne |
| **Fichiers**, en bas | Les fichiers du projet : scènes, images, sons, scripts |

Trois raccourcis suffisent pour commencer : **Ctrl+Z** annule, **Ctrl+S** enregistre, **F5** lance le jeu. **F1** affiche tous les autres.

## 3. Créer ton propre projet

Dans le menu **Fichier**, clique sur **Nouveau projet ou ouvrir…** pour revenir à l'écran d'accueil. Choisis un modèle, donne un nom, puis clique sur **Créer le projet**.

| Modèle | Pour apprendre |
|---|---|
| [Jeu de plateforme 2D](Tutoriel-jeu-de-plateforme-2D) | Les bases, avec les scripts les plus courts |
| [Aventure 3D](Tutoriel-aventure-3D) | Un personnage animé, une caméra, des objets à pousser |
| [Arène multijoueur](Tutoriel-arene-multijoueur) | Un serveur et plusieurs joueurs |
| [Jeu de voiture](Tutoriel-jeu-de-voiture) | Une course complète, à modifier avec une IA |
| Projet vide | Une caméra et les touches habituelles, pour partir de ta propre idée |

L'écran d'accueil propose aussi des exemples. L'éditeur en ouvre une copie : tu peux tout y changer.

**Suite** : [Créer son jeu de zéro](Creer-son-jeu-de-zero), [Ton premier jeu avec l'IA](Premier-jeu-avec-l-IA), ou [Ça ne marche pas](Ca-ne-marche-pas) si tu es bloqué.
