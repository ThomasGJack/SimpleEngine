<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/assets/branding/png/reseaux/readme_banniere_1600x400.png" alt="SimpleEngine" width="100%"></p>

SimpleEngine est un moteur de jeu 2D et 3D, libre et gratuit. Ce wiki explique comment l'installer, créer un jeu, le mettre en ligne et le vendre. Choisis le parcours qui te ressemble, ou cherche une page dans le menu de droite.

## Je débute

Aucune connaissance n'est demandée. En suivant ces pages dans l'ordre, tu termines avec un jeu qui tourne.

1. [Installer SimpleEngine](Installer-SimpleEngine)
2. [Premiers pas](Premiers-pas), le tutoriel intégré à l'éditeur
3. [Jeu de plateforme 2D](Tutoriel-jeu-de-plateforme-2D), le modèle le plus simple à modifier

Un mot t'échappe ? Le [glossaire](Glossaire) l'explique. Quelque chose bloque ? Vois [Ça ne marche pas](Ca-ne-marche-pas) ou demande sur [Discord](https://discord.gg/WWAdCtxHwz).

## Je veux créer mon jeu

<table>
  <tr>
    <td width="50%"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/course-desert.jpg" alt="Une course dans le désert"></td>
    <td width="50%"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/studio-meuble.jpg" alt="Un studio meublé, vu de haut"></td>
  </tr>
</table>

| Pour… | Lis |
|---|---|
| partir d'un jeu qui marche | [Modèles et exemples](Exemples) |
| partir d'une page blanche | [Créer son jeu de zéro](Creer-son-jeu-de-zero) |
| construire le décor | [Éditeur](Editeur), [Monde et génération](Monde-et-generation), [Lumière](Lumiere), [Rendu](Rendu-2D-et-3D) |
| faire bouger et casser des choses | [Physique et matières](Physique-et-matieres), [Eau et liquides](Eau-et-liquides), [Sable, neige et boue](Sable-neige-et-boue), [Voitures](Voitures-realistes) |
| construire un véhicule ou partir dans l'espace | [Atelier de véhicules](Atelier-de-vehicules), [Vaisseaux spatiaux](Vaisseaux-spatiaux) |
| suivre le rythme des saisons | [Saisons et nature](Saisons-et-nature) |
| peupler le monde | [Personnages](Personnages-et-animation), [PNJ et foules](PNJ-et-foules), [Mini IA](Creer-sa-premiere-mini-IA) |
| ajouter un inventaire, des quêtes, une économie | [Systèmes de jeu](Systemes-de-jeu) |
| soigner les menus, le son et les commandes | [Interface](Interface-en-jeu), [Son](Son-et-musique), [Commandes et manettes](Commandes-et-manettes) |
| le rendre jouable par tous | [Accessibilité](Accessibilite) |
| raconter ou filmer | [Cinématiques et replays](Cinematiques-et-replays) |
| jouer avec un casque | [Réalité virtuelle](Realite-virtuelle) |

## Je veux travailler avec une IA

Un assistant comme Claude Code peut utiliser le moteur à ta place, par le protocole MCP. Commence par [connecter une IA](Connecter-une-IA), puis fais [ton premier jeu avec elle](Premier-jeu-avec-l-IA). [Ce que l'IA peut faire](IA-et-MCP) montre comment formuler tes demandes, et la [liste des outils](Outils-MCP) donne le détail.

## Je sais programmer

Les [concepts du moteur](Concepts-du-moteur) se lisent en premier, surtout si tu viens de Unity, Godot, Unreal ou Roblox. Viennent ensuite les [scripts Luau](Scripts-Luau), leur [API complète](API-Luau) et les [formats de fichiers](Formats-de-fichiers).

Pour comprendre ou modifier le moteur lui-même, écrit en Rust : [Architecture](Architecture), [Technologies](Technologies), [Performances](Performances) et [Compiler depuis les sources](Compiler-depuis-les-sources).

## Je mets mon jeu en ligne

[Multijoueur](Multijoueur) explique le modèle réseau, [Déployer un serveur](Deployer-un-serveur) et [Administrer un serveur](Administrer-un-serveur) couvrent l'hébergement et la modération. Les joueurs peuvent aussi créer des [mods](Mods).

Avant la sortie, lis [Plateformes](Plateformes), puis [Publier et vendre son jeu](Publier-et-vendre-son-jeu) : le jeu t'appartient, sans redevance. Après, [Suivre son jeu](Suivre-son-jeu) t'aide à corriger ce qui bloque les joueurs.

## Je veux aider

Tu peux [contribuer](Contribuer) sans écrire de code. Des [tâches faciles](https://github.com/ThomasGJack/SimpleEngine/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22) sont réservées aux nouveaux venus.

## Ce qui arrive

La **feuille de route 3** a commencé le 25 décembre 2026. Son but : le réalisme à la portée d'un débutant. Chaque système sera comparé à des mesures et à des vidéos réelles, coûtera le moins possible en images par seconde et sera juste du premier coup, sans réglage. Elle avance par vagues :

1. **A. Mesurer et partager le temps** (en cours) : tableau de fidélité, une seule porte vers l'ECS et sa mesure, simulation à détail variable, dix essais de physique de référence ;
2. **B. Bases du réalisme** : lumière, corps, liquides, voiture, marche et matières ;
3. **C. Ce qui s'appuie dessus**, puis **D. Nature, gestes et machines** ;
4. **E. Petite IA**, qui apprend du calcul exact pour aller plus vite.

À tout moment, des aides pour les débutants avancent à côté, à commencer par les écrans de chargement (en cours). Rien de tout cela n'est encore dans une version : le détail est dans la [feuille de route](https://github.com/ThomasGJack/SimpleEngine/blob/main/ROADMAP.md#feuille-de-route-3).

> [!NOTE]
> Le projet est jeune : la version 0.2.2 date du 25 décembre 2026. Ce wiki suit la branche `main`, qui peut avoir un peu d'avance sur elle. [Installer SimpleEngine](Installer-SimpleEngine) t'aide à choisir entre les deux.
