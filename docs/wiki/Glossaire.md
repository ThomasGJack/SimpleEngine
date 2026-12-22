# Glossaire

Les mots que tu croiseras dans l'éditeur et dans ce wiki, expliqués en une phrase.

## Construire un jeu

| Mot | Sens |
|---|---|
| **Projet** | Le dossier qui contient tout ton jeu, avec un fichier `.seproj` qui en donne le nom et les réglages. |
| **Scène** | Un lieu ou un écran du jeu, comme un niveau ou un menu, avec tous les objets qui s'y trouvent. |
| **Entité** | Un objet de la scène : le héros, une pièce, un arbre, une lampe. |
| **Composant** | Un ensemble de réglages posé sur une entité, qui lui donne une propriété : une position, une image, un script. |
| **ECS** | La façon dont le moteur range tout cela : des entités, des composants, et des règles qui les font évoluer (*Entity Component System* en anglais). |
| **Prefab** | Un modèle d'objet enregistré, que tu peux placer autant de fois que tu veux. |
| **Asset** | Un fichier utilisé par le jeu : image, son, modèle 3D, script. |
| **Ressource** | Un morceau de jeu indépendant, avec ses scripts et ses fichiers, qu'un serveur peut recharger sans s'arrêter. |
| **Build** | Le résultat de la fabrication du jeu : un dossier que les joueurs lancent sans installer SimpleEngine. |
| **Mod** | Un ajout créé par un joueur pour changer ou compléter un jeu existant. |

## Programmer

| Mot | Sens |
|---|---|
| **Script** | Un texte qui dit à un objet ce qu'il doit faire. |
| **Luau** | Le langage des scripts de SimpleEngine, dérivé de Lua et créé pour Roblox. |
| **Rust** | Le langage dans lequel le moteur est écrit ; tu n'en as pas besoin pour créer un jeu. |
| **Fonction** | Une suite d'instructions qui porte un nom, comme `on_tick`, que le moteur appelle à chaque étape du jeu. |
| **API** | La liste des fonctions qu'un script peut utiliser pour agir sur le jeu. |
| **Tick** | Une étape de calcul du jeu : il y en a 20 par seconde par défaut. |
| **Rechargement à chaud** | Le fait d'appliquer un changement pendant que le jeu tourne, sans le relancer. |

## Image et physique

| Mot | Sens |
|---|---|
| **Sprite** | Une image 2D affichée dans le jeu. |
| **Modèle 3D** | La forme d'un objet en trois dimensions, enregistrée dans un fichier `.glb`. |
| **Viewport** | La vue centrale de l'éditeur, où tu vois la scène et le jeu. |
| **HUD** | Les informations affichées par-dessus le jeu : score, vie, carte. |
| **GPU** | Le processeur de la carte graphique, qui dessine les images. |
| **FPS** | Le nombre d'images affichées par seconde : à 60, un mouvement paraît fluide. |
| **Shader** | Un petit programme exécuté par le GPU, qui décide de l'aspect d'une surface ou d'un effet. |
| **Collision** | Le contact entre deux objets, détecté grâce à une forme simple posée sur chacun, le *collider*. |

## Jouer en ligne

| Mot | Sens |
|---|---|
| **Serveur** | Le programme qui tient la partie et décide de ce qui s'y passe. |
| **Client** | Le jeu lancé chez chaque joueur : il affiche la partie et envoie les touches au serveur. |
| **Serveur autoritaire** | Un serveur qui a toujours le dernier mot, pour empêcher un joueur de s'inventer des points. |
| **Headless** | Se dit d'un programme qui tourne sans fenêtre, comme un serveur. |
| **Bot** | Un joueur simulé, utilisé pour remplir une partie ou tester un serveur. |

## Intelligence artificielle

| Mot | Sens |
|---|---|
| **MCP** | Le protocole qui permet à un assistant IA d'utiliser l'éditeur : créer un objet, écrire un script, prendre une capture (*Model Context Protocol*). |
| **Jeton** | Une clé secrète qui autorise un assistant à se connecter à ton éditeur. |
| **Mini IA** | Un petit réseau de neurones entraîné pour ton jeu, qui dirige un personnage et tourne sans Internet. |
| **PNJ** | Un personnage non joueur, dirigé par le jeu. |

**Suite** : [Concepts du moteur](Concepts-du-moteur) pour comprendre comment ces mots s'assemblent, [Premiers pas](Premiers-pas) pour les voir en pratique.
