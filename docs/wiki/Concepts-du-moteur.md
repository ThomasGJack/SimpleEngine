# Concepts du moteur

Cinq idées suffisent pour comprendre SimpleEngine.

## 1. L'ECS : des entités, des composants, des systèmes

Tout ce qui existe dans un jeu est une **entité** (un simple numéro). On lui attache des **composants** : des données sans comportement (`Transform` = position, `Sprite` = image, `Data` = données libres en JSON…). Des **systèmes** parcourent les entités qui ont certains composants et les font évoluer (la physique déplace les corps, le rendu dessine les sprites).

SimpleEngine utilise `bevy_ecs`, le cœur ECS du moteur Bevy, seul.

> **Règle d'or : l'état vit dans l'ECS, jamais dans les scripts.** Un inventaire, une position, des points de vie sont des composants. Un script Luau peut donc être rechargé à tout moment sans rien perdre.

## 2. Les commandes : tout est annulable

Créer une entité, changer un composant, écrire un fichier : tout passe par une **commande** (`crates/command`). L'éditeur, les scripts et l'IA utilisent exactement les mêmes commandes. On obtient ainsi gratuitement :

- l'**undo / redo** universel (Ctrl+Z annule aussi ce qu'a fait l'IA) ;
- le **journal IA** : qui a fait quoi, avec quels paramètres et quel résultat.

## 3. La boucle à pas fixe

La logique du jeu avance par **ticks** de durée fixe : 20 par seconde côté serveur (configurable). Le rendu, lui, tourne aussi vite que possible et **interpole** entre deux ticks pour rester fluide. Avantage : la logique est **déterministe** (mêmes entrées = même résultat), ce qui rend les tests, les replays et le réseau fiables. `step(n)` avance de n ticks exactement.

## 4. Le serveur décide

En multijoueur, le **serveur est autoritaire** : lui seul décide des dégâts, de l'inventaire, de l'argent. Le client affiche, **prédit** son propre déplacement pour ne pas sentir la latence, et **interpole** les autres joueurs. Un tricheur qui modifie son client ne peut pas se donner d'or. Voir [Multijoueur](Multijoueur).

## 5. Tout en texte

Scènes, prefabs, ressources, configurations, sprites, interfaces : tout est en **JSON ou TOML** lisible, avec un champ `"version"`. Git peut comparer deux versions d'une scène, et une IA peut lire et écrire tes fichiers directement. Voir [Formats de fichiers](Formats-de-fichiers).

## 6. Des mécanismes qui marchent vraiment

Une porte, un treuil ou un pont ne sont pas des animations : ce sont des objets solides reliés entre eux, et la physique fait le reste. Demande « pose une porte », « fais un pont de corde entre ces deux falaises » ou « installe une grue » : l'IA crée le mécanisme, puis le commande (ouvrir à 90°, lever de deux mètres, tourner).

On peut aussi relier soi-même deux objets : charnière, glissière, rotule, ressort, corde ou soudure, avec des butées, un moteur et une force de rupture. Dans un script : `physics.join`, `physics.motor`, `physics.unjoin` (voir [API Luau](API-Luau#physics)).

La logique du jeu se répartit sur les cœurs du processeur sans rien changer à la partie : demande « est-ce que mon jeu donne le même résultat sur un seul cœur ? » (outil `tick_threads`).

**F9**, en jeu ou dans l'éditeur, dessine les formes de collision par-dessus les modèles (outil `physics_show`) : pratique quand un choc semble avoir lieu dans le vide.

Quand beaucoup d'objets bougent, le calcul se répartit sur les cœurs du processeur, avec toujours le même résultat. Demande « combien d'objets ma machine peut-elle simuler ? » (outil `physics_load`), et règle la limite d'une scène avec le composant `PhysicsBudget`.

## Et aussi

- **Headless** : le moteur tourne sans fenêtre (`--headless`) pour le serveur, les tests et l'IA.
- **Erreurs lisibles** : chaque erreur dit ce qui manque et ce qui existe (« entité 42 introuvable, IDs existants : 1, 2, 7 »), pour un humain comme pour une IA.
- **Ressources façon FiveM** : un jeu est un ensemble de ressources indépendantes, mises à jour à chaud. Voir [Ressources et mises à jour à chaud](Ressources-et-mises-a-jour-a-chaud).
