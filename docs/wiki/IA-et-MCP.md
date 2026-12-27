# Travailler avec l'IA

Cette page montre ce qu'une IA sait faire dans SimpleEngine, comment lui demander et comment garder la main sur ton projet. Si ton assistant n'est pas encore branché, commence par [Connecter une IA](Connecter-une-IA).

L'IA utilise plus de 700 outils du moteur, par le protocole MCP. Elle passe par les mêmes commandes que tes clics dans l'éditeur : ce qu'elle crée reste modifiable à la main, et tu peux l'annuler.

## Ce que tu peux demander

Parle normalement. L'assistant cherche lui-même les bons outils avec `find_tools`.

| Tu veux | Exemple de demande | En savoir plus |
|---|---|---|
| Commencer un jeu | « Crée un jeu de plateforme 2D et montre-moi une capture » | [Ton premier jeu avec l'IA](Premier-jeu-avec-l-IA) |
| Un jeu de course | « Fais un circuit sur une île avec 8 voitures » | [Jeu de voiture](Tutoriel-jeu-de-voiture) |
| Un monde | « Une île avec une forêt, un labyrinthe et un donjon sous la montagne » | [Monde et génération](Monde-et-generation) |
| Une matière | « Mets un mur de briques mouillé sur la façade » | [Créer des matières](Creer-des-matieres) |
| Des règles de jeu | « Le joueur perd une vie quand il touche les pics » | [Scripts Luau](Scripts-Luau) |
| Des personnages | « Ajoute un garde qui fait sa ronde et cherche le joueur » | [PNJ et foules](PNJ-et-foules) |
| Une petite IA dans le jeu | « Entraîne un loup à poursuivre le joueur » | [Première mini IA](Creer-sa-premiere-mini-IA) |
| Des images et des animations | « Dessine une pièce en pixel art et fais-la tourner » | [Personnages et animation](Personnages-et-animation) |
| Une meilleure lumière | « Mets un coucher de soleil et une lampe à l'entrée » | [Lumière](Lumiere) |
| De la physique | « Construis un mur de brique et casse-le avec une boule de 60 kg » | [Physique et matières](Physique-et-matieres) |
| Du son | « Pose une radio derrière la porte et vérifie qu'on l'entend moins porte fermée » | [Son et musique](Son-et-musique) |
| Des menus | « Ajoute un menu avec Jouer, Options et Quitter » | [Interface en jeu](Interface-en-jeu) |
| Jouer à plusieurs | « Lance 200 bots sur le serveur et donne-moi le temps par tick » | [Multijoueur](Multijoueur) |
| Publier | « Construis le jeu pour Windows » | [Publier et vendre son jeu](Publier-et-vendre-son-jeu) |
| Des saisons | « Plante un verger et fais passer les saisons » | [Saisons et nature](Saisons-et-nature) |
| Un engin sur mesure | « Assemble une pelleteuse, puis essaie-la » | [Atelier de véhicules](Atelier-de-vehicules) |
| Casser une voiture | « Frappe cette voiture de face à 60 km/h, puis répare-la » | [Voitures qui se déforment](Voitures-deformables) |
| Un vaisseau | « Fais décoller un vaisseau et mets-le en orbite » | [Vaisseaux spatiaux](Vaisseaux-spatiaux) |

La [liste des outils](Outils-MCP) donne tous les noms, classés par sujet.

## Elle connaît les technologies du moteur

Demande « un ciel réaliste » et l'IA n'écrit pas un ciel à elle : sa recherche lui montre d'abord la fiche du sujet, qu'elle ouvre avec `tech_guide`. Une fiche dit :

- quelle technologie du moteur utiliser, et ce qu'il ne faut pas recoder ;
- une suite d'appels prête à jouer ;
- les réglages réalistes, comme les lumens d'une ampoule ou la hauteur des vagues ;
- le coût mesuré et la machine de la mesure, ou ce qui n'a pas encore été mesuré ;
- comment alléger et comment vérifier le résultat.

Il y a vingt-deux fiches : ciel, pluie, eau, lumière, voiture, engins, foule, PNJ, personnage, nature, ville, feu, destruction, matière, machines, tissu, son, caméra, objets prêts à poser, photo en objet, 2D et performance.

C'est un conseil, pas une barrière : une IA peut l'ignorer. Si elle se met à écrire un shader de ciel ou une conduite de voiture, dis-lui « lis d'abord `tech_guide` ».

## Bien travailler avec elle

**Demande une chose à la fois.** « Ajoute un double saut » donne un résultat facile à juger. « Fais un jeu complet comme mon préféré » en donne un que tu ne sauras pas corriger.

**Donne des nombres.** « Un saut de 3 mètres » est plus sûr que « un grand saut ». Dans le moteur, une unité vaut un mètre.

**Fais-lui vérifier.** Termine par « lance le jeu, regarde les erreurs et montre-moi une capture ». Elle dispose de `run`, `get_logs` et `screenshot`, qui lui renvoie une vraie image.

**Enregistre avant un gros changement.** Avec Git, l'IA peut aussi regarder les différences (`git_diff`) et valider une étape (`git_commit`).

**Joue toi-même.** L'IA sait dire si un niveau se termine. Elle ne sait pas s'il est amusant.

## Lui faire tester le jeu

L'IA peut jouer comme un joueur : elle appuie sur les actions du jeu (`press_action`), observe ce qui entoure le personnage (`observe`) et lit les textes affichés par les composants `UiLabel` (`read_ui`).

> Joue la quête jusqu'au bout. Si tu restes bloqué, dis où et pourquoi, puis écris un rapport.

`playtest_report` écrit ce rapport en Markdown dans les assets du projet. `record_video` enregistre une courte séquence en GIF.

Pour chercher les défauts sans la guider, dis-lui « joue à mon jeu et dis-moi ce qui ne va pas » : voir [Tester son jeu](Tester-son-jeu).

Pour un bug difficile à reproduire, `session_record` garde la partie et `session_replay` la rejoue à l'identique, tick par tick. Un tick est un pas de calcul du jeu ; il y en a 20 par seconde.

## Comprendre ce qu'elle a écrit

Un script peut être accompagné d'un fichier `.seflow` : son déroulé en étapes, en langage clair, avec les lignes concernées. L'onglet **Réflexion IA** l'affiche et montre l'étape en cours pendant que le jeu tourne.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/editeur_reflexion_ia.jpg" alt="L'onglet Réflexion IA explique un script de quête étape par étape" width="760"></p>

L'IA écrit ce fichier avec `explain_script`. S'il manque, demande : « explique-moi le script quete.luau ».

## Garder la main

### Le journal et l'annulation

Le panneau **Journal IA** liste chaque appel : client, outil, paramètres, résultat. **Ctrl+Z** annule la dernière modification de la scène ou d'un script, qu'elle vienne de toi ou de l'IA.

Certaines actions ne s'annulent pas ainsi : un commit Git, un déploiement, un message envoyé aux joueurs ou l'effacement des données d'un joueur.

### Les permissions

Chaque assistant a son jeton et ses permissions, à cocher dans **Paramètres > IA (MCP)…** :

| Permission | Autorise |
|---|---|
| `read` | lire la scène et les journaux, prendre des captures |
| `scenes` | modifier les objets, les scènes et les contenus |
| `scripts` | écrire et recharger des scripts |
| `run` | lancer et arrêter le jeu, construire, déployer, gérer un serveur |

Le client `claude-code`, créé au premier lancement, a les quatre. Un client ajouté avec **+ Ajouter un client** n'a que `read` au départ. Pour une IA que tu découvres, commence avec `read` seul et demande-lui un avis sur ta scène.

### Les confirmations

Supprimer un objet ou écraser un fichier échoue tant que l'IA ne renvoie pas la demande avec `confirm: true`. Cette étape évite les suppressions par mégarde, mais c'est l'assistant qui confirme, pas une fenêtre de l'éditeur. Pour valider chaque action toi-même, garde les demandes d'autorisation activées dans ton assistant.

Chaque outil annonce aussi ce qu'il fait : lire seulement, modifier, supprimer ou écraser, agir hors de ton ordinateur. Un assistant qui lit ces indications te demande ton accord avant une action risquée, et pas pour une simple lecture.

### Ce qui sort de ton ordinateur

Le serveur MCP n'écoute que sur `127.0.0.1` et n'envoie rien de lui-même. Ton assistant, lui, transmet à son fournisseur ce qu'il lit : textes, scripts et captures. Pour que tout reste chez toi, utilise un modèle local, par exemple avec LM Studio.

## Plusieurs IA à la fois

Ajoute un client par assistant dans les réglages : le journal montre alors qui a fait quoi. Donne à chacun une scène ou un dossier différent, car l'annulation suit l'ordre des actions, tous clients confondus.

Le dépôt contient aussi `se_agents`, une bibliothèque Rust qui fait travailler plusieurs agents sur des copies séparées d'une scène, puis fusionne celles qui passent les vérifications. Elle s'adresse aux développeurs : sa démonstration tourne avec un faux modèle, et il faut écrire soi-même la liaison avec un vrai.

**Suite :** [Connecter une IA](Connecter-une-IA) · [Liste des outils](Outils-MCP) · [Concepts du moteur](Concepts-du-moteur)
