# Concepts du moteur

Cinq idées expliquent presque tout ce que fait SimpleEngine. Après cette page, tu sauras où ranger une information, pourquoi un script peut changer en pleine partie et qui décide quoi dans un jeu en ligne.

## 1. Des entités et des composants

Tout ce qui existe dans un jeu est une **entité** : un personnage, une lampe, un mur, un score. Une entité n'est qu'un numéro. Ce qui la décrit, ce sont ses **composants**, de petites fiches de données qu'on lui attache.

| Composant | Ce qu'il dit |
|---|---|
| `Name` | Son nom dans la hiérarchie |
| `Transform` ou `Transform3d` | Où elle est, comment elle est tournée, sa taille (en 2D ou en 3D) |
| `Sprite` ou `Model3d` | L'image ou le modèle 3D qui la montre |
| `Script` | Le script qui la fait agir |
| `Data` | Tes données à toi : points de vie, vitesse, clé ramassée |

Le moteur contient des **systèmes** : du code qui parcourt les entités ayant certains composants et les fait évoluer. La physique déplace les corps, le rendu dessine les images, la navigation guide les personnages. Cette organisation s'appelle un ECS, pour *Entity Component System*.

> [!IMPORTANT]
> La règle d'or : l'état du jeu vit dans les composants, jamais dans les scripts. Un inventaire ou des points de vie rangés dans un composant survivent au rechargement d'un script et sont enregistrés avec la scène.

## 2. Les commandes

Créer une entité, changer un composant, écrire un fichier : chaque modification est une **commande**. L'éditeur, l'IA et les scripts utilisent les mêmes.

- Dans l'éditeur, **Ctrl+Z** annule aussi ce qu'a fait l'IA.
- Le **Journal IA** garde la liste des appels de l'IA, avec leurs paramètres et leur résultat.
- Pendant une partie, les scripts modifient le jeu des dizaines de fois par seconde. Ces changements ne vont pas dans l'historique : le bouton **Arrêter** remet la scène comme elle était avant **Jouer**.

## 3. Un temps découpé en ticks

La logique avance par pas de durée fixe, les **ticks** : 20 par seconde par défaut, donc un toutes les 50 millisecondes. L'image, elle, est dessinée aussi souvent que la machine le permet. Entre deux ticks, le moteur calcule la position intermédiaire de chaque objet, ce qui rend le mouvement fluide.

Avec des pas fixes, les mêmes entrées donnent le même résultat. C'est ce qui rend possibles les parties rejouables, les tests automatiques et le jeu en réseau. Quand tu écris un script, `dt` contient la durée du tick en secondes : multiplie tes vitesses par `dt`.

## 4. Le serveur décide

Dans un jeu en ligne, le **serveur** est le programme qui fait foi. Lui seul décide des dégâts, de l'inventaire et de l'argent. Le jeu de chaque joueur, le **client**, affiche le monde et envoie des demandes.

Pour que le joueur ne sente pas le délai du réseau, son client devine tout de suite son propre déplacement, et le serveur le corrige s'il le faut. Un tricheur qui modifie son client ne peut donc pas s'offrir de l'or. La page [Multijoueur](Multijoueur) montre comment en profiter.

## 5. Des fichiers lisibles

Les scènes, les réglages et les interfaces sont des fichiers texte (JSON ou TOML). Tu peux les ouvrir dans un éditeur de texte, comparer deux versions avec Git et laisser une IA les lire. Les images, les sons, les modèles 3D et l'archive d'un jeu terminé restent des fichiers ordinaires. Voir [Formats de fichiers](Formats-de-fichiers).

## Les unités

Une unité vaut **un mètre** et l'axe **Y pointe vers le haut**. La masse est en kilogrammes et la gravité de départ est celle de la Terre. Garder des tailles réelles évite beaucoup de réglages : une porte de 2 m et une voiture de 1 500 kg se comportent comme on s'y attend.

## Quelques mots qui reviennent

- **Scène** : un niveau, un menu ou une carte, avec toutes ses entités.
- **Prefab** : un modèle d'entité que tu poses autant de fois que tu veux.
- **Ressource** : un morceau de jeu indépendant (l'inventaire, les quêtes), que l'on recharge sans arrêter la partie. Voir [Ressources et mises à jour à chaud](Ressources-et-mises-a-jour-a-chaud).
- **Headless** : lancer le moteur sans fenêtre, pour un serveur ou des tests.
- **MCP** : le protocole par lequel une IA pilote le moteur. Voir [Connecter une IA](Connecter-une-IA).

**F9**, en jeu ou dans l'éditeur, dessine les formes de collision par-dessus les modèles : pratique quand un choc semble avoir lieu dans le vide.

Les erreurs du moteur disent ce qui manque et ce qui existe, par exemple « entité 42 introuvable ; IDs existants : 1, 2, 7 ». Lis-les en entier : la solution y est souvent.

Suite : [écrire ton premier script](Scripts-Luau), [découvrir l'éditeur](Editeur) ou [voir comment le moteur est construit](Architecture).
