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
| Un vaisseau | « Fais décoller un vaisseau et mets-le en orbite » | [Vaisseaux spatiaux](Vaisseaux-spatiaux) |

La [liste des outils](Outils-MCP) donne tous les noms, classés par sujet.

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

### Ce qui sort de ton ordinateur

Le serveur MCP n'écoute que sur `127.0.0.1` et n'envoie rien de lui-même. Ton assistant, lui, transmet à son fournisseur ce qu'il lit : textes, scripts et captures. Pour que tout reste chez toi, utilise un modèle local, par exemple avec LM Studio.

## Plusieurs IA à la fois

Ajoute un client par assistant dans les réglages : le journal montre alors qui a fait quoi. Donne à chacun une scène ou un dossier différent, car l'annulation suit l'ordre des actions, tous clients confondus.

Le dépôt contient aussi `se_agents`, une bibliothèque Rust qui fait travailler plusieurs agents sur des copies séparées d'une scène, puis fusionne celles qui passent les vérifications. Elle s'adresse aux développeurs : sa démonstration tourne avec un faux modèle, et il faut écrire soi-même la liaison avec un vrai.

<<<<<<< HEAD
Avec `"rich": true`, une phrase mélange les styles et les icônes : `Appuie sur [icon=ui/e.png] pour [b]ouvrir[/b] [color=#f2782a]la porte[/color]`. Le même réglage existe sur le composant `UiLabel`.

Un nœud `input` est un champ de texte : nom du joueur, recherche, message. Il accepte toutes les écritures, claviers japonais et chinois compris. L'IA y écrit avec `ui_type`.

## Interface reliée au monde

- « Ajoute une minimap » : `ui_add_minimap` la pose et elle suit le joueur, sans autre réglage. Avec `full_map`, le jeu reçoit aussi une grande carte, avec légende et zoom ; un script l'ouvre par `ui.open("carte")`.
- « Montre la boulangerie sur la carte » : `add_map_marker`. Avec `edge`, le repère reste au bord quand le lieu est loin, comme un objectif de quête.
- « Pose un panneau "Ouvert" devant la porte » ou « affiche son nom au-dessus du marchand » : `add_world_panel`. Un écran `.seui` avec des boutons devient un écran cliquable dans la scène.
- « Je veux un style parchemin » : `ui_set_theme` change tous les écrans d'un coup et prévient si un texte devient peu lisible. Thèmes livrés : `forge`, `light`, `midnight`, `parchment`, `arcade`.
- « Fais arriver l'inventaire par le bas » : `ui_set_transition`.

L'accessibilité vient avec le moteur : importe l'écran d'options (`ui_import_template options`), et la taille du texte, le contraste, les sous-titres, le mouvement réduit et le filtre pour daltoniens agissent sur tout le jeu, 3D comprise.

Pour aller plus loin, voir [Un jeu accessible à tous](Accessibilite).

## Génération procédurale (Semis)

Une phrase suffit : « île avec forêt, un labyrinthe et un donjon sous la montagne ». L'outil `proc_graph_run` la transforme en **graphe Semis** (fichier `.seproc` lisible) et génère la zone : terrain, forêt avec clairières et lisières, labyrinthe sur un replat, donjon à clés sous le sommet avec son tunnel d'accès, chemins entre les lieux. Chaque contenu a aussi son outil (`proc_terrain`, `proc_forest`, `proc_maze`, `proc_dungeon`, `proc_caves`, `proc_rivers_roads`, `proc_village`, `proc_level_2d`). La même **graine** redonne exactement le même monde, chaque appel renvoie un aperçu de dessus et des points de vue pour vérifier par capture, et tout s'annule d'un Ctrl+Z. Dans l'éditeur, le panneau **Semis** montre le graphe en nœuds que l'on déplace, règle et relance.

## Matières (Patine)

« Mets un mur de briques mouillé sur la façade », « des pavés moussus par terre » : `patine_from_text` crée la matière, la pose à sa taille réelle et renvoie une image. L'IA peut aussi construire le graphe nœud par nœud (`patine_nodes`, `patine_edit`) et ouvrir un fichier de Material Maker. Voir [Créer des matières](Creer-des-matieres).

## Agents et mini IA (Instinct)

- **Agents autonomes** (`se_agents`) : plusieurs IA travaillent en parallèle sur un projet (par exemple la nuit).
- **Génération de contenu** (`se_gen`, `se_gamegen`) : objets, villages, voire un jeu entier en une conversation.
- **Vies des habitants** (outils `lives_*`) : « crée une ville de 100 habitants où l'on se souvient de tout » suffit. L'IA crée la ville, signale un vol ou déclenche un incendie, puis lit la vie d'un habitant, la chronique et qui est au courant de quoi.
- **Saisons et nature** (outils `season_*`, `plants_*`, `animals_*`) : « fais vivre les saisons », « plante un verger », « ajoute un troupeau de cerfs ». Voir [Saisons et nature](Saisons-et-nature).
- **Foules** (outils `crowd_*`) : « fais la queue devant la boutique », « cette famille marche ensemble », « les gardes se mettent à l'abri du joueur ». `crowd_status` dit si quelqu'un est bloqué ou chevauche son voisin.
- **Son en relief** (outils `audio_*`) : « mets une radio derrière la porte et vérifie qu'on l'entend moins une fois fermée » suffit. L'IA place le son, lit par où il arrive et combien il perd, puis enregistre ce qu'on entend à un endroit dans un fichier à écouter au casque.
- **Sons du monde** (outils `world_sound*`) : rien à demander, tout objet qui tombe, frotte ou marche sonne d'après sa matière. « Baisse les bruits de pas » ou « fais entendre du verre qui tombe sur du granit » suffisent pour régler ou essayer. Une vitre ou un mur qui casse s'entend aussi, et chaque éclat tinte en tombant.
- **Sens des PNJ** (outils `senses_*`) : « ajoute un garde qui fait sa ronde et cherche le joueur » suffit. L'IA crée le garde, règle sa vue et son ouïe, fait un bruit pour l'essayer et peut dire pourquoi il voit ou n'entend pas quelqu'un.
- **Destruction et objets mous** (outils `destruction_*` et `soft_body`) : « construis un mur de brique et casse-le avec une boule de 60 kg » suffit. L'IA choisit la matière, dit à quelle vitesse l'objet cède, le brise, puis le répare. « Pose une balle en mousse sur l'eau » marche aussi.
- **Bâtiments qui s'effondrent** (outils `structure_*` et `debris_clear`) : « construis un immeuble de cinq étages, retire deux poteaux et montre-moi ce qui tombe » suffit. Chaque poteau, poutre, dalle et mur porte vraiment sa charge. `structure_state` dit quelle part de sa résistance chaque élément emploie, donc lequel cédera le premier. « Rends porteuses les maisons des joueurs » vaut pour ce qu'ils ont déjà bâti. Une explosion (`gas_blast`), un feu (`heat_object`) ou une voiture font céder un appui comme dans la réalité.
- **Instinct, les mini IA locales** (`se_brain`, fichiers `.sebrain`) : de tout petits réseaux de neurones pour les PNJ, qui apprennent dans l'éditeur et tournent dans ton jeu sans Internet ni GPU.
=======
**Suite :** [Connecter une IA](Connecter-une-IA) · [Liste des outils](Outils-MCP) · [Concepts du moteur](Concepts-du-moteur)
>>>>>>> origin/chore/integration-lot-8
