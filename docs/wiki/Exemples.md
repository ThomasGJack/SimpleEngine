# Exemples

Le moteur est livré avec quatre modèles de projet et huit exemples. Ce sont de petits jeux complets, à lancer, à modifier et à démonter. Cette page dit lequel ouvrir selon ce que tu veux apprendre.

## Les ouvrir

- **Un modèle** : sur l'écran d'accueil, choisis-le sous **Nouveau projet**, puis clique sur **Créer le projet**.
- **Un exemple** : clique sur son nom sous **Ouvrir un exemple**. L'éditeur en fait une copie dans ton dossier de projets : tu peux tout casser, l'original reste intact.
- **Avec l'IA** : « ouvre l'exemple Survie » ou « crée un projet à partir du modèle Aventure 3D ».

Si un projet est déjà ouvert, l'écran d'accueil revient par **Fichier**, **Nouveau projet ou ouvrir…**.

Clique ensuite sur **Jouer** et place la souris sur la vue. Pour un jeu en ligne, clique plutôt sur **Jouer à plusieurs**. Les touches sont données pour un clavier AZERTY ; sur un clavier QWERTY, ZQSD devient WASD.

## Lequel choisir

| Tu veux apprendre à | Ouvre |
|---|---|
| Lire un premier script | Attrape-étoiles, Pong |
| Faire un niveau en 2D | Jeu de plateforme 2D |
| Te déplacer en 3D, avec une caméra qui suit | Aventure 3D, Circuit 3D |
| Gérer des jauges, une récolte, des ennemis | Survie |
| Raconter une histoire en étapes | Quête |
| Viser et tirer, à plusieurs sur un écran | Arène |
| Jouer en ligne | Arène multijoueur, Le loup |
| Faire une course complète | Jeu de voiture |
| Faire vivre des habitants | Mini vie |

## Les modèles de projet

### Jeu de plateforme 2D

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/crates/starter/templates/plateforme-2d/apercu.png" alt="Jeu de plateforme 2D : un héros sur des plateformes, des pièces et un drapeau" width="480"></p>

Un héros court, saute et ramasse huit pièces jusqu'au drapeau. Tu y vois la physique en 2D, le ramassage d'objets, les pièges et les sons.

**Touches** : flèches ou Q et D pour marcher, Espace pour sauter, R pour recommencer. **Tutoriel** : [Jeu de plateforme 2D](Tutoriel-jeu-de-plateforme-2D).

### Aventure 3D

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/crates/starter/templates/collecte-3d/apercu.png" alt="Aventure 3D : un personnage devant des plateformes, des caisses et des cristaux" width="480"></p>

Un personnage animé explore une île, pousse des caisses et ramasse huit cristaux. Tu y vois une caméra qui suit le héros, une animation de marche et des objets que l'on pousse.

**Touches** : flèches ou ZQSD pour marcher, Espace pour sauter, R pour recommencer. **Tutoriel** : [Aventure 3D](Tutoriel-aventure-3D).

### Jeu de voiture

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/crates/starter/templates/jeu-de-voiture/apercu.png" alt="Jeu de voiture : une voiture bleue sur une route bordée de palmiers" width="480"></p>

Huit voitures, une île, trois tours, un menu et une partie en ligne. Tu y vois un jeu fini, que tu transformes en parlant à l'IA ou en déplaçant les points de la route.

**Touches** : flèches ou ZQSD pour conduire, Espace pour le frein à main, R pour revenir sur la route, C pour changer de vue, Échap pour la pause. **Tutoriel** : [Jeu de voiture](Tutoriel-jeu-de-voiture).

### Arène multijoueur

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/crates/starter/templates/arene-multijoueur/apercu.png" alt="Arène multijoueur : deux joueurs vus de dessus, des pièces et des rochers" width="480"></p>

Plusieurs joueurs en ligne se disputent des pièces ; le premier à dix gagne la manche. Tu y vois comment le serveur tient les scores et décide de tout.

**Touches** : flèches ou ZQSD, après un clic sur **Jouer à plusieurs**. **Tutoriel** : [Arène multijoueur](Tutoriel-arene-multijoueur).

## Les exemples

### Attrape-étoiles

Un panier, une étoile qui tombe et un score. C'est le jeu que tu construis pas à pas dans [Créer son jeu de zéro](Creer-son-jeu-de-zero) : quatre objets et deux scripts.

**Touches** : flèches gauche et droite, ou Q et D.

### Pong

Le jeu de raquettes à deux joueurs sur le même clavier, en deux scripts. Tu y vois les rebonds calculés à la main, le score dessiné avec des carrés et un script de test, `ball.test.luau`, qui vérifie la balle.

**Touches** : Z et S pour la raquette de gauche, flèches haut et bas pour celle de droite. Sur un téléphone, chaque pouce tient une raquette.

### Survie

Mange, coupe du bois et allume un feu avant la nuit. Le jour dure trente secondes, puis les loups arrivent, un de plus chaque nuit ; ils n'approchent pas du feu. Tu y vois des jauges de faim et de santé, un cycle du jour et de la nuit, et des ennemis créés pendant la partie.

**Touches** : flèches ou ZQSD pour marcher, E pour couper ou cueillir, F pour allumer un feu (trois bois), R pour recommencer.

### Quête

Une clé, une porte et un gardien à qui parler. Tu y vois une quête en étapes, un objectif affiché et des dialogues. Toute la quête tient dans un script, `quete.luau`.

**Touches** : flèches ou ZQSD pour marcher, E ou Espace pour agir près d'un objet.

### Circuit 3D

Une voiture, huit portes à franchir dans l'ordre et un chronomètre. La conduite est simplifiée et tient dans un script facile à lire, avec la caméra qui suit la voiture. Pour des adversaires et de vrais réglages, prends plutôt le modèle Jeu de voiture.

**Touches** : flèches ou ZQSD pour conduire, R pour repartir.

### Arène

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/ecran-partage.jpg" alt="Quatre joueurs sur le même écran, chacun avec sa vue à la première personne" width="760"></p>

Un jeu de tir à la première personne, d'un à quatre joueurs sur le même écran. Tu y vois l'écran partagé, la visée à la souris et à la manette, les vibrations, et un menu de pause où le joueur change la touche de tir.

**Touches** : ZQSD pour marcher, souris pour viser, clic gauche pour tirer, molette pour zoomer, Échap pour la pause, F2 pour ajouter un joueur, F3 pour en retirer un. Les autres joueurs prennent chacun une manette.

### Le loup

Un jeu du loup en ligne : le loup est rouge, et chaque seconde passée sans l'être rapporte un point. Tu y vois un rôle qui passe d'un joueur à l'autre, décidé par le serveur.

**Touches** : flèches ou ZQSD, après un clic sur **Jouer à plusieurs**.

### Mini vie

Deux cents habitants vont manger, dormir et se retrouver selon leurs besoins. Une mini IA, un très petit cerveau entraîné à l'avance, choisit pour chacun. On ne joue pas : on regarde. À l'image, les habitants sont des points de couleur et les lieux des carrés.

Le village se peuple dans le jeu compilé : clique sur **Exporter → Jeu pour ordinateur**, puis lance le jeu depuis son dossier. **Guide** : [Créer sa première mini IA](Creer-sa-premiere-mini-IA).

## Lire le code sans rien installer

Les exemples sont dans le dossier [`examples`](https://github.com/ThomasGJack/SimpleEngine/tree/main/examples) du dépôt, les modèles dans [`crates/starter/templates`](https://github.com/ThomasGJack/SimpleEngine/tree/main/crates/starter/templates). Les scènes et les scripts sont des fichiers texte.

Suite : [Créer son jeu de zéro](Creer-son-jeu-de-zero) ou [Scripts Luau](Scripts-Luau).
