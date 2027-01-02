# Liste des outils MCP

Voici les outils qu'un assistant IA peut utiliser dans SimpleEngine. Tu n'as pas à les apprendre : décris ce que tu veux, il les trouve avec `find_tools`. Cette liste sert à vérifier qu'une action existe, ou à la demander par son nom.

Elle est produite à partir du moteur de la branche `main` : 949 outils, en 87 groupes. La version 0.2.3 à télécharger en a 755, en 66 groupes : certains outils de cette page n'arriveront qu'avec la prochaine version. Pour savoir ce que ton éditeur connaît, demande à ton assistant d'appeler `find_tools`. La colonne « Permission » indique ce que l'assistant doit avoir le droit de faire, à régler dans **Paramètres > IA (MCP)…** ([explications](IA-et-MCP#les-permissions)).

## Sommaire

[2D](#2d) · [Accessibilité](#accessibilité) · [Animation](#animation) · [Animation (chair et chutes)](#animation-chair-et-chutes) · [Animation (corps)](#animation-corps) · [Animation (marche)](#animation-marche) · [Animation (Pantin)](#animation-pantin) · [Arbres](#arbres) · [Assets](#assets) · [Audio](#audio) · [Banc de pneu](#banc-de-pneu) · [Boutique](#boutique) · [Build](#build) · [Capture faciale](#capture-faciale) · [Catalogue](#catalogue) · [Chaleur et feu](#chaleur-et-feu) · [Ciel exact](#ciel-exact) · [Ciel vivant](#ciel-vivant) · [Cinématique](#cinématique) · [Collaboration](#collaboration) · [Communauté](#communauté) · [Compatibilité](#compatibilité) · [Cordes et ponts suspendus](#cordes-et-ponts-suspendus) · [Créateur et parties](#créateur-et-parties) · [Créatures qui marchent](#créatures-qui-marchent) · [Débogueur](#débogueur) · [Debug et performance](#debug-et-performance) · [Déploiement](#déploiement) · [Destruction et corps mous](#destruction-et-corps-mous) · [Détail variable et budget de temps](#détail-variable-et-budget-de-temps) · [Données de jeu](#données-de-jeu) · [Écran de chargement](#écran-de-chargement) · [Éditeur](#éditeur) · [Électricité](#électricité) · [Environnement](#environnement) · [Espace](#espace) · [Exécution](#exécution) · [Feu, fumée et explosions](#feu-fumée-et-explosions) · [Fiabilité](#fiabilité) · [Gameplay](#gameplay) · [Gaz, pression et vérins](#gaz-pression-et-vérins) · [Génération](#génération) · [Génération procédurale](#génération-procédurale) · [Greffe (mods)](#greffe-mods) · [Greffe : création de mods](#greffe--création-de-mods) · [Grimper, nager, sauter, porter](#grimper-nager-sauter-porter) · [Instinct](#instinct) · [Interface](#interface) · [Jeu complet](#jeu-complet) · [Jeu de voiture](#jeu-de-voiture) · [Jouer](#jouer) · [Laboratoire d'essais](#laboratoire-dessais) · [Langues et accessibilité](#langues-et-accessibilité) · [Liquides réels](#liquides-réels) · [Lumières](#lumières) · [Machines, engrenages, treuils et vérins](#machines-engrenages-treuils-et-vérins) · [Mains et objets tenus](#mains-et-objets-tenus) · [Matériaux et effets](#matériaux-et-effets) · [Matériaux réels](#matériaux-réels) · [Matières (Patine)](#matières-patine) · [Mobile](#mobile) · [Monde](#monde) · [Monde modifiable](#monde-modifiable) · [Personnages](#personnages) · [Personnages réalistes](#personnages-réalistes) · [Physique](#physique) · [Pixel art](#pixel-art) · [Plateformes et Steam](#plateformes-et-steam) · [Pluie et orages](#pluie-et-orages) · [Prefabs](#prefabs) · [Projets et exemples](#projets-et-exemples) · [Publier](#publier) · [Qualité du rendu](#qualité-du-rendu) · [Rendu](#rendu) · [Ressources](#ressources) · [Sable, neige et boue](#sable-neige-et-boue) · [Scène](#scène) · [Scripts](#scripts) · [Serveur](#serveur) · [Structures et effondrement](#structures-et-effondrement) · [Testeur de jeu](#testeur-de-jeu) · [Usure et saleté](#usure-et-saleté) · [Véhicules](#véhicules) · [Vent](#vent) · [Versions (git)](#versions-git) · [Vêtements et tissus](#vêtements-et-tissus) · [Visage et parole](#visage-et-parole)

## 2D

| Outil | Permission | Rôle |
|---|---|---|
| `tilemap_create` | scenes | Crée une entité tilemap (composant Tilemap + Transform au coin bas gauche) |
| `tilemap_import_tmx` | scenes | Importe une carte Tiled `.tmx` (relative aux assets) : une entité Tilemap par calque de tuiles (orthogonal, isométrique, hexagonal ; CSV ou base64 non compressé ; tileset intégré ou .tsx) |
| `tilemap_info` | read | Lit une tilemap (`id`) : forme, taille, bornes en mètres, tuiles utilisées, terrains et règles |
| `tilemap_paint` | scenes | Peint des cellules d'une tilemap (`id` de l'entité) |

## Accessibilité

| Outil | Permission | Rôle |
|---|---|---|
| `check_accessibility` | read | Vérifie l'accessibilité de tout le projet et liste ses défauts, du plus grave au plus léger, avec leur correction : textes trop peu contrastés ou trop petits, écrans impossibles à parcourir ou illisibles au lecteur d'écran, texte agrandi qui déborde, actions sans touche ou sans bouton de manette, sons sans légende, options d'accessibilité absentes |
| `check_flashes` | run | Cherche les flashs dangereux pour l'épilepsie (plus de trois par seconde sur une grande zone, ou rouges) : fait avancer le jeu de `seconds` secondes et regarde chaque image, interface comprise |
| `get_input_assist` | read | Commandes adaptées par défaut du projet ([assist] d'input.toml), et ce que devient la carte des touches pour une seule main : premier et second jeu de commandes, touche qui passe de l'un à l'autre, actions sans place |
| `get_visible_sounds` | read | Sons montrés en ce moment à un joueur sourd (option « Sons montrés à l'écran ») : texte, direction en degrés (0 devant, 90 à droite, -90 à gauche, 180 derrière), distance et volume |
| `read_screen_aloud` | read | Ce qu'un lecteur d'écran (Narrateur, NVDA, VoiceOver, Orca) dit de l'écran ouvert : titre, élément qui a le focus, puis tout dans l'ordre de lecture, et les contrôles que rien ne nomme |
| `set_input_assist` | scenes | Change les commandes adaptées par défaut du projet ([assist] d'input.toml) ; chaque joueur les règle ensuite dans l'écran options.assist |

## Animation

| Outil | Permission | Rôle |
|---|---|---|
| `allure_database` | read | Base de mouvements d'Allure pour un modèle .glb : clips retenus (durée, vitesse propre déduite du pied d'appui), nombre de poses (30 par seconde), caractéristiques comparées (trajectoire à 0,2/0,4/0,6 s, pieds, vitesses des pieds et du bassin) |
| `allure_move` | scenes | Allure (motion matching) : donne à un personnage la vitesse voulue « velocity » [x, y, z] (m/s, monde ; [0,0,0] = s'arrêter) et, en option, l'orientation « facing » (lacet en degrés), « strafe » (se déplacer sans tourner), « drive_root » (true : Allure déplace le personnage par son pied d'appui, PNJ ; false : le jeu le déplace, joueurs) |
| `allure_state` | read | État d'Allure d'un personnage : vitesse voulue, clip courant et temps, clip quitté et poids du fondu, nombre de transitions, coût de la dernière recherche, pieds épinglés au sol, position et lacet |
| `anim_events` | read | Derniers événements d'animation arrivés en jeu : numéro `seq`, tick, entité, nom, clip, instant exact dans le clip, position et lacet du personnage à cet instant, données ; et les blessures (`wounds`) des événements `hit` : attaquant, cible, dégâts, vie restante |
| `anim_foot_ik` | scenes | Active ou coupe l'IK des pieds d'une entité (pieds posés sur le sol réel, bassin abaissé, pieds plantés sans glissement) |
| `anim_graph_create` | scenes | Crée un graphe d'animation .seanimgraph (machine à états) depuis le modèle « locomotion » : paramètre float « vitesse » (blend 1D repos → marche → course), float « dir_x »/« dir_y » (blend 2D), trigger « saluer » |
| `anim_graph_set` | scenes | Écrit un graphe .seanimgraph complet après validation : {version: 1, parameters: {nom: {kind: float\|bool\|trigger, default}}, entry, states: {nom: {motion: {clip: {name, looping}} \| {blend1d: {parameter, children: [{clip, at}]}} \| {blend2d: {parameters: [x, y], children: [{clip, at: [x, y]}]}}, speed}}, transitions: [{from (ou "*"), to, conditions: [{parameter, op: true\|false\|>\|<\|>=\|<=, value}], duration, exit_time}]} |
| `anim_inspect` | read | État d'animation d'une entité : graphe (état, paramètres, fondu), émote, interaction, IK des pieds (appuis, bassin), ragdoll, et position monde de chaque os (vérification après step) |
| `anim_memory` | scenes | Mémoire des clips d'animation : clips connus et en mémoire, taille compressée et taille sans compression, plus grand écart de pose mesuré (mm), budget |
| `anim_play_emote` | scenes | Joue une émote (clip ponctuel par-dessus l'animation, fondu d'entrée/sortie, retirée à la fin) |
| `anim_ragdoll` | scenes | Active (ou coupe) le ragdoll d'une entité : chute physique déterministe des os depuis la pose actuelle, « impulse » = vitesse initiale [x, y, z] en m/s |
| `anim_retarget` | read | Correspondance d'os entre un modèle source (ex. export Mixamo « mixamorig:* ») et un modèle cible : paires, os non reliés, inversion gauche/droite, échelle |
| `anim_set_param` | scenes | Règle un paramètre du graphe d'animation d'une entité (float, bool 0/1, trigger 1 = déclencher) |
| `anim_start_interaction` | scenes | Démarre une interaction à deux décidée par le serveur (défaut : poignée de main) : les deux personnages sont placés face à face, jouent le même clip au même tick (répliqué), mains amenées au point de prise par IK, puis libérés |
| `ragdoll_push` | scenes | Pousse un personnage (ragdoll actif, façon GTA 4) : « velocity » = vitesse donnée [x, y, z] en m/s, « bone » = os touché (vide = tout le corps) |
| `ragdoll_settings` | scenes | Règle le ragdoll actif d'un personnage (l'ajoute s'il manque) : « strength » tonus (0 pantin, 1 normal, 2 solide), « fall_lean » penché max avant chute (m), « protect » réflexe des mains, « down_time » temps au sol avant relevé (s), « mass » masse du corps (kg, 75 par défaut ; chaque membre en prend sa part anatomique, une armure ou un enfant se règlent ici) |
| `ragdoll_state` | read | État du ragdoll actif d'un personnage : standing / stumbling / falling / down / getting_up, temps dans l'état, nombre de chutes, poids de la physique, réglages |
| `ragdoll_trip` | scenes | Fait trébucher un personnage (croc-en-jambe) : pieds balayés dans le sens « direction » [x, y, z] (m/s), haut du corps vers l'arrière |

## Animation (chair et chutes)

| Outil | Permission | Rôle |
|---|---|---|
| `body_fall` | scenes | Fait tomber un personnage dans une des sept chutes de référence : trip (trébuche sur une poutre), push (poussée dans le dos), faint (malaise), stairs (escalier), flat (à plat, de 1,9 m), jump_roll (saut et roulade), slope (pente) |
| `body_film` | run | Filme un personnage au ralenti sous une à quatre vues côte à côte (défaut : strain et inside), dans un GIF animé, et renvoie l'image du milieu |
| `body_flesh` | scenes | Règle le corps d'un personnage : `corpulence` (épaisseur de la chair, 1 = moyenne, 0,3 à 2,5), `firmness` (fermeté, 1 = moyenne, 0,3 à 4 : plus haut, la chair s'écrase et ballotte moins), `tone` (tonus des muscles pendant une chute : 0 pantin, 1 normal, 2 très solide), `mass` (kg), `visible: false` (la peau ne se déforme plus) |
| `body_measure` | read | Mesures d'un personnage étudié (après body_fall ou body_study, et au moins un tick) : force reçue du sol et vitesse du bassin, maintenant et au plus fort de la chute ; déformation de la chair de chaque membre (mm) ; tension de chaque muscle (0 à 1, à droite et à gauche) ; articulations (0 libre, 1 en butée) |
| `body_study` | scenes | Choisit ce qu'un personnage montre : sa peau, ses muscles, son squelette, la carte de déformation de sa chair, ou l'intérieur sous une peau transparente |
| `body_views` | read | Photographie un personnage sous plusieurs vues au même instant, dans une seule image : la première en grand, les autres empilées à droite ; deux vues sont mises côte à côte |

## Animation (corps)

| Outil | Permission | Rôle |
|---|---|---|
| `anim_hold_item` | scenes | Met un objet dans la main d'un personnage : il suit la main dans toutes les animations, chez tous les joueurs |
| `anim_look_at` | scenes | Fait regarder une entité (`target`, suivie quand elle bouge ; les yeux d'un personnage) ou un point du monde (`point`) |
| `anim_reach` | scenes | Pose la main d'un personnage sur un objet ou un point : `target` (entité ; le point le plus proche de sa surface, ou la poignée d'une porte, est choisi tout seul) ou `point` [x, y, z] du monde |
| `body_state` | read | Mesure la pose d'un personnage : chaque main (poids, distance entre la paume et son but, contact), regard (angles, hors de portée), objets tenus, et anatomie : centre de masse, articulations au-delà de la limite humaine, membres dans le décor |

## Animation (marche)

| Outil | Permission | Rôle |
|---|---|---|
| `anim_stride` | scenes | Fait marcher, courir, tourner, s'arrêter et monter les marches à un personnage comme une vraie personne, à toutes les vitesses et à toutes les tailles, sans pied qui glisse |
| `gait_check` | read | Ce personnage marche-t-il bien ? Le fait marcher, courir, s'arrêter, tourner et monter un escalier dans un lieu d'essai vide, sans toucher à la scène, et compare chaque mesure (vitesse, cadence, foulée, appuis, genoux, forces, glissement) à celles d'une vraie personne de sa taille |
| `gait_watch` | scenes | Mesure la marche d'un personnage pendant que le jeu tourne, avec le vrai sol : vitesse, cadence, foulée, appuis, genoux, force du sol, glissement, et ce qui cloche |

## Animation (Pantin)

| Outil | Permission | Rôle |
|---|---|---|
| `pantin_create` | scenes | Crée un clip d'animation vide .seclip (Pantin) pour le modèle `model` (.glb riggé) : durée `duration` s, `looping`, une couche « base » |
| `pantin_event` | scenes | Événements posés sur la timeline d'un clip : `action` « add » (événement `name` à `t` s avec des données libres `data` ; remplace celui de même nom au même instant), « remove » (à `t`, ou tous ceux de ce nom sans `t`), « list » |
| `pantin_export` | scenes | Exporte le clip dans un .glb : copie du modèle du clip avec l'animation ajoutée (pré-calculée à 30 i/s, nommée `clip_name`, défaut le nom du clip), lisible par le jeu (Animator classique, GPU), Blender et tout outil glTF |
| `pantin_from_text` | scenes | Crée un clip .seclip depuis un texte (ex. « salue de la main, fait une révérence puis applaudit ») : gestes reconnus enchaînés dans l'ordre du texte sur `duration` s (défaut 10, ou 1 par coup d'épée), calculés depuis la géométrie du squelette (IK pour mains et pieds) |
| `pantin_import` | scenes | Importe le clip `clip` d'un modèle .glb (`model`, ou `source` pour un autre fichier reciblé) en .seclip modifiable (`out`) : une clé par os tous les 1/`key_fps` s (défaut 10) |
| `pantin_inspect` | read | Lit un clip .seclip : durée, couches (mode, poids, masque, nombre de clés), pistes d'os et IK avec leurs clés, événements et déplacement (events, root), poses enregistrées, instants des clés, os du squelette, et position (repère du modèle) de chaque os à l'instant `t` (défaut 0) pour vérifier la pose |
| `pantin_layer` | scenes | Crée ou règle la couche `name` : `mode` override (remplace) ou additive (s'ajoute), `weight` 0..1, `mask` (os racines touchés, [] = tout le corps), `muted` |
| `pantin_mirror` | scenes | Miroir : échange gauche et droite de tout le clip (.G ↔ .D, Left ↔ Right…), rotations et cibles IK symétrisées |
| `pantin_play` | scenes | Joue le clip .seclip en jeu sur l'entité `id` (Model3d riggé) : écrit son Animator (clip = chemin du .seclip, temps 0, `looping`, `speed`) |
| `pantin_pose` | scenes | Poses enregistrées : `action` « save » (la pose affichée à `t`, IK compris, sous `name`), « apply » (clés à `t` dans `layer` pour chaque os de la pose `name`), « list » |
| `pantin_remove_key` | scenes | Retire la clé de l'os (ou de la chaîne IK) `bone` à l'instant `t` dans la couche `layer` (défaut « base ») |
| `pantin_retarget` | scenes | Retarget en un clic : le clip rejoué sur le squelette d'un autre modèle `model` (noms Mixamo reconnus, directions d'os et proportions corrigées), écrit dans `out` (.seclip) |
| `pantin_root_motion` | scenes | Déplacement porté par le clip (root motion) : le personnage avance, monte ou tourne vraiment en jouant l'animation, arrêté par les murs |
| `pantin_set_ik` | scenes | Clé IK sur la chaîne qui finit par `end` (ex. main.D, pied.G ; l'os et ses deux parents) : l'extrémité atteint `target` [x, y, z] (repère du modèle, m) ; `pole` = point vers lequel plier le coude / genou (défaut : pli actuel) ; `weight` 0 = FK, 1 = IK (défaut 1), animé entre les clés pour passer de l'un à l'autre |
| `pantin_set_key` | scenes | Pose une clé sur l'os `bone` à l'instant `t` : `rotation` [x, y, z] en degrés (Euler XYZ, relative au repos, repère local de l'os) ou, avec `model_space: true`, rotation autour des axes du modèle (X = droite, Y = haut, −Z = avant) ; `translation` [x, y, z] m (décalage, ex. bassin) ; `curve` |
| `pantin_to_cine` | scenes | Timeline unifiée : place le clip `path` (.seclip, ou nom d'un clip du .glb) dans la cinématique `cine` (.secine) sur l'entité `target` (ID ou nom) à partir de `start` s, vitesse `speed` (défaut 1) |

## Arbres

| Outil | Permission | Rôle |
|---|---|---|
| `tree_export` | scenes | Écrit un arbre dans les assets, à partir d'une phrase ou d'un arbre de la scène (`entity`) : `.setree` (recette lisible de quelques lignes, à donner à Model3d ou ScatterField ; bouge au vent et se simplifie au loin) ou `.glb` (triangles et images, pour Blender ou un autre logiciel) |

## Assets

| Outil | Permission | Rôle |
|---|---|---|
| `asset_folder_create` | scenes | Crée un ou plusieurs dossiers dans les assets, parents compris : images, sons, scripts, scènes, modèles… `paths: ["images/ennemis", "scripts/pnj"]` |
| `asset_folder_delete` | scenes | Supprime un dossier d'assets vide (`path`), avec ses sous-dossiers vides |
| `asset_folders` | read | Dossiers du projet (images, sons, scripts, scènes, modèles…) avec leur nombre de fichiers, vides compris |
| `asset_import_settings` | scenes | Règle l'import d'un asset, dans sa fiche : `compress` (auto, compressed, png ; le format suit la machine visée ; aussi pour les textures d'un .glb) et `max_size` (plus grand côté en pixels) appliqués au build, `filter` (nearest pour le pixel art, linear) appliqué tout de suite aux sprites, `layers` (un PNG par calque d'un .psd) |
| `asset_info` | read | Fiche d'un asset (`path`) : identifiant stable, anciens chemins, réglages d'import, dernier import |
| `asset_move` | scenes | Déplace ou renomme un fichier ou un dossier d'assets sans casser de lien : `from` → `to` (finir `to` par « / » pour garder le nom ; « / » seul : la racine), ou plusieurs d'un coup avec `moves: [{"from", "to"}]`, pour ranger par dossiers |
| `asset_organize` | scenes | Range le projet tout seul, sans casser de lien : les fichiers laissés à la racine des assets vont dans le dossier de leur genre (images, audio, models, scripts, scenes, prefabs), et un dossier de plus de 12 fichiers reçoit un sous-dossier par famille de noms (joueur_bleu, joueur_rouge → joueur/) |
| `asset_reimport` | scenes | Réimporte les sources (.psd, .ase, .aseprite, .fbx) modifiées depuis leur dernier import, et elles seules ; `path` : cette source précise |
| `asset_report` | read | Simule le pipeline de build sur une copie temporaire (assets inutilisés exclus, atlas, textures KTX2, JSON compactés) et renvoie les tailles avant/après, étape par étape |
| `asset_sync` | scenes | À appeler après avoir déplacé, renommé ou ajouté des fichiers à la main : crée les fiches .semeta manquantes, retrouve les fichiers déplacés et réécrit tous les liens (scènes, prefabs, scripts, .seproj, scène ouverte) |
| `build_atlas` | scenes | Regroupe des PNG (`images`, relatifs aux assets ; défaut : toutes les petites images utilisées seulement par des Sprite) dans un atlas `output` (ex. atlas/decor.png) + table `<output>.atlas.json`, puis réécrit Sprite.image/Sprite.region des scènes et prefabs (`scenes`, défaut : tous) |
| `compress_textures` | scenes | Convertit des images PNG ou .hdr (`images`) en KTX2 + zstd à côté (même nom, .ktx2) : 4× moins de mémoire vidéo, lu directement par le GPU (repli CPU sinon) |
| `find_unused_assets` | read | Liste les assets jamais référencés depuis les racines (scène de départ et `keep` du .seproj par défaut, ou `roots`) en suivant scènes, prefabs, animations, scripts Luau et ressources ; signale aussi les sources d'édition (.sesprite, .psd, .fbx…) et les références cassées |
| `import_asset` | scenes | Importe un fichier source placé dans les assets : .psd → PNG aplati (`layers: true` : un PNG par calque visible), .fbx → .glb (via Blender), .ase/.aseprite → .sesprite + spritesheet .png + .seanim |

## Audio

| Outil | Permission | Rôle |
|---|---|---|
| `audio_blind_test` | run | Prépare un essai d'écoute à l'aveugle pour une personne au casque : `count` fichiers WAV (10 par défaut) dans captures/ecoute, chacun venu de devant, de derrière ou de dessus |
| `audio_console` | read | Console de mixage du jeu : bus (music, effects, ui, voice, ambience, radio + ceux du projet), atténuations (« la musique baisse sous la voix »), mixages par état du jeu (game, menu, pause, cinematic…), limiteur |
| `audio_map` | read | Image PNG vue de dessus de la propagation du son : en chaque point, ce qu'entendrait l'auditeur |
| `audio_mix_check` | read | Vérifie le mixage audio par la mesure, sans écouter et sans toucher au jeu : lance `sounds` sons en même temps (200 par défaut) avec la console du projet et dit si la sortie sature ; mesure chaque atténuation (« la musique baisse de 10 dB sous la voix ») |
| `audio_probe` | read | Ce que l'auditeur entend de chaque source sonore (AudioEmitter), sans carte son : distance, volume (gain 0-1), panoramique, nombre d'obstacles traversés, coupure des aigus (cutoff_hz, 20000 = clair, < 2000 = étouffé par un mur), envoi en réverbération, pièce de la source, et `arrivals`, les trajets du son (direct, à travers le mur, par une ouverture) avec leur longueur, leur retard et leurs gains par bande (`bands_hz`) ; plus la pièce de l'auditeur (`room` : durée de réverbération par bande, volume, surface) et l'état de la musique |
| `audio_record` | run | Enregistre dans un fichier WAV ce qu'on entend dans la scène pendant `secs` secondes (3 par défaut, 30 au plus), à l'endroit `listener` [x, y, z] en regardant vers `look_at` (défaut : l'auditeur de la scène) |
| `audio_space_check` | read | Vérifie le son en relief par la mesure, sans écouter et sans toucher au jeu : écart de temps et de niveau entre les oreilles comparés aux formules publiées, devant/derrière/dessus reconnus par un modèle d'auditeur, réverbération d'une pièce rectangulaire comparée à Sabine (`size` [largeur, hauteur, profondeur] en mètres, `material` d'AudioOccluder), porte en bois qu'on ferme, retard et effet Doppler |
| `audio_status` | read | Son du jeu en cours : carte son en service (ou aucune : le son arrive dès qu'un casque est branché), nombre de reprises après coupure, mixage appliqué, niveau de chaque bus sur la dernière demi-seconde (peak_db, −120 = silence ; ducking_db = baisse en cours), limiteur, voix spatiales |
| `horn_sound` | scenes | Fabrique un avertisseur sonore (klaxon, trompe à air, sirène de navire, corne de brume) calculé pièce par pièce pendant le jeu, sans aucun fichier, et le pose sur l'entité `id` : un véhicule (il remplace celui d'usine, que chaque véhicule a déjà) ou n'importe quel objet (port, chantier, porte) |
| `list_audio_options` | read | Liste les préréglages de réverbération (ReverbZone.preset ; « auto » ou pas de zone = calculée depuis les murs), les matériaux d'obstacles (AudioOccluder.material) et les états de musique dynamique (audio/music.toml), avec des exemples de composants à poser via create_entity |
| `set_audio_bus` | scripts | Crée ou règle un bus audio (« un volume à part pour les pas » → name: footsteps, parent: effects) |
| `set_audio_ducking` | scripts | Fait baisser des bus audio pendant qu'un autre s'entend (« la musique baisse quand quelqu'un parle » : déjà actif par défaut pour voice → music, ambience) |
| `set_audio_limiter` | scripts | Règle le limiteur de sortie audio, qui empêche le son de saturer quel que soit le nombre de sons (actif par défaut, plafond −1 dBFS) |
| `set_audio_listening` | run | Façon d'écouter du joueur : « headphones » (son en relief tout autour de la tête), « speakers » (gauche et droite seulement) ou « auto » (défaut : d'après le nom du périphérique branché) |
| `set_audio_mix` | scripts | Crée ou règle un mixage audio, les volumes d'un état du jeu (« en combat, baisse l'ambiance » → name: combat, volumes: {"ambience": 0.3}) |
| `set_music_state` | scripts | Crée ou remplace un état de musique dynamique dans audio/music.toml (créé s'il manque) : `name` (ex. « combat »), `track` (.ogg relatif aux assets, "" = silence), `priority` (le plus haut gagne), `hold_secs` (durée après le dernier déclencheur), `fade_secs` (fondu enchaîné) |
| `sound_blind_test` | run | Prépare l'essai « lequel est le vrai ? » pour une personne : `count` paires (10 par défaut) tirées des enregistrements de references/sons, écrites en WAV A et B dans captures/reference, au même niveau et de même durée |
| `sound_reference` | run | Compare le bruit d'un objet à la réalité, sans toucher au jeu |

## Banc de pneu

| Outil | Permission | Rôle |
|---|---|---|
| `tyre_bench` | read | Essaie un pneu mesuré seul sur un banc, sans rien changer à la scène, et rend le tableau et la courbe en image (orange : moteur, gris : mesure publiée quand il y en a une) |

## Boutique

| Outil | Permission | Rôle |
|---|---|---|
| `store_add_item` | scripts | Ajoute ou remplace un objet de la boutique (fichier .sestore créé s'il manque, annulable) |
| `store_list_items` | read | Liste la boutique en jeu : monnaie virtuelle, catégories, objets (prix, offres limitées, produits en argent réel) |
| `store_purchase` | scenes | Achat en monnaie virtuelle par une entité, décidé par le serveur : vérifie le solde (« solde 30, prix 50 »), les offres limitées et la limite par joueur, puis débite le porte-monnaie du gameplay (Wallet.coins) et ajoute l'objet du gameplay de même id à Inventory, en une commande annulable notée au grand livre (audit exact) |

## Build

| Outil | Permission | Rôle |
|---|---|---|
| `build_game` | run | Lance le build de distribution du jeu (runtime release sans éditeur ni MCP + data.sepak + scripts steamcmd) en arrière-plan ; rend la main tout de suite, suivre avec build_status |
| `build_status` | read | État du build lancé par build_game : idle, running (secondes écoulées), done (dossier du jeu, exécutable, taille et empreinte du .sepak, fichiers Steam) ou failed (erreur détaillée) |

## Capture faciale

| Outil | Permission | Rôle |
|---|---|---|
| `mirror_apply` | scenes | Fait jouer un clip .seface (`clip`) au visage d'un personnage ou d'une Figure (`id`) ; `loop` pour le répéter |
| `mirror_from_video` | scenes | Capture faciale locale depuis une vidéo : `frames` = dossier d'images PNG numérotées (relatif aux assets), `fps` (25 par défaut), `sound` optionnel (.wav/.ogg de la même prise : bouche renforcée par la voix) |
| `mirror_from_voice` | scenes | Anime un visage depuis la voix seule (mode dégradé, local) : `sound` (.wav/.ogg) |

## Catalogue

| Outil | Permission | Rôle |
|---|---|---|
| `find_tools` | read | Trouve les outils utiles : renvoie nom, groupe, permission, résumé et arguments (`?` : facultatif) de chaque outil, filtrés par `query` (ce que tu veux faire, en français ou en anglais) et/ou `group` ; sans argument, liste les groupes et leur nombre d'outils |
| `tech_guide` | read | La technologie du moteur à utiliser pour un grand sujet, à lire avant de coder un effet ou un système soi-même |
| `tool_coverage` | read | Couverture du MCP : pour chaque domaine du moteur (rendu, matériaux, lumières, terrain, végétation, animations, UI, audio, build), les outils qui le couvrent et ceux qui manquent |

## Chaleur et feu

| Outil | Permission | Rôle |
|---|---|---|
| `heat_at` | read | Ce que subit quelqu'un en `position` : température de l'air, oxygène, fumée, rayonnement des feux (kW/m²) et danger (`aucun`, `douloureux`, `mortel`) |
| `heat_glow` | read | Couleur (RGB linéaire) et luminance (cd/m²) d'un objet porté à `celsius`, d'après la loi de Planck : rouge sombre vers 600 °C, orange vers 1000 °C, blanc au-delà de 1300 °C |
| `heat_object` | scenes | Chauffe, allume ou refroidit un objet en vraie matière (`matter_apply` d'abord) ou une cuve |
| `heat_room` | scenes | Crée l'air d'une pièce fermée (sans `id`) ou la modifie (`id`) : un feu y consomme l'oxygène, chauffe l'air et l'enfume ; il s'étouffe porte fermée |
| `heat_spray` | scenes | Verse de l'eau ou de la mousse (sans `id`), ou règle un jet (`id`) : lance de pompier, extincteur, tête d'arrosage |
| `heat_state` | read | Thermomètre : pour chaque objet chaud, brûlé ou en flammes (ou le seul `id`), température moyenne et de surface en °C, températures le long de son plus grand axe (`along`), puissance des flammes (kW), combustible restant, résistance restante (`strength`, 0 à 1), part fondue ; pour chaque pièce, température, oxygène et fumée |

## Ciel exact

| Outil | Permission | Rôle |
|---|---|---|
| `place_sky` | scenes | Met la scène sous le vrai ciel d'un lieu, d'une date et d'une heure : soleil, lune et sa phase, planètes, étoiles, éclipses et étoiles filantes sont à leur place exacte (1950 à 2100), et la saison suit |
| `set_heavens` | scenes | Règle le ciel d'un monde inventé, ou la lumière des villes |
| `visible_sky` | read | Dit ce qu'on voit à l'œil nu dans le ciel : soleil, lune (phase, part éclairée), planètes, étoiles nommées, constellations, étoiles filantes, avec hauteur et azimut (degrés, 0 au nord, 90 à l'est) et `direction` ; levers et couchers du soleil et de la lune, éclipse en cours |

## Ciel vivant

| Outil | Permission | Rôle |
|---|---|---|
| `add_weather` | scenes | Fait naître une averse (`shower`), un orage (`storm`) ou un front orageux (`front`, une ligne d'orages) en `x`, `z` (m) |
| `get_sky` | read | Lit le ciel vivant : nuages, température, humidité, averses et orages en cours (position, vitesse), base et sommet des nuages |
| `remove_weather` | scenes | Retire une averse, un orage ou un front par son numéro (`id`, voir get_sky), ou tous sans `id` |
| `set_sky` | scenes | Règle le ciel vivant (créé s'il manque) |
| `sky_forecast` | read | Prévoit le ciel sans lancer le jeu : pour chaque lieu de `places` ([[x, z], …]), début et fin de la pluie (s), cumul (mm), pluie la plus forte, et les prochains éclairs avec leur distance et le retard du tonnerre |

## Cinématique

| Outil | Permission | Rôle |
|---|---|---|
| `cine_add_key` | scenes | Ajoute des clés à une cinématique (même instant = remplacée) |
| `cine_create` | scenes | Crée une cinématique .secine vide : `duration` en secondes (≤ 3600), `fps` de l'export vidéo (défaut 24), `name` |
| `cine_export_video` | scenes | Exporte la cinématique en vidéo AVI MJPEG (`output`, ex. videos/survol.avi), rendue image par image hors écran : `width`×`height` (défaut 640×360), `fps` (défaut celle de la cinématique), `quality` JPEG 1-100 (défaut 85), filtres photo |
| `cine_list` | read | Sans `path` : liste les cinématiques (.secine) et replays (.sereplay) du dossier assets |
| `cine_preview` | read | Image PNG de la cinématique à l'instant `t` (secondes), vue par sa caméra de capture, avec les filtres photo éventuels |
| `photo_camera` | scenes | Règle la caméra de la scène comme un vrai appareil photo (composant PhotoCamera) : ouverture, pose, sensibilité, focale, capteur, mise au point, flous, objectif, bruit |
| `photo_capture` | read | Mode photo : capture PNG avec caméra libre (3D `eye`/`look_at`, 2D `center`/`view_height`), résolution au choix (`width`×`height`, défaut 1920×1080) et filtres (exposition, contraste, saturation, vignette, grain, noir et blanc) |
| `photo_save` | scenes | Comme photo_capture, puis enregistre le PNG dans `output` (ex. photos/village.png) |
| `replay_play` | scenes | Place le monde dans l'état d'un replay à un instant : `tick` (absolu) ou `seconds` depuis le début (défaut : début) |
| `replay_record` | run | Enregistre un replay .sereplay (état du monde à chaque tick) |
| `replay_stop` | run | Termine l'enregistrement continu lancé par replay_record et écrit le fichier .sereplay |

## Collaboration

| Outil | Permission | Rôle |
|---|---|---|
| `collab_host` | scenes | Héberge une session d'édition à plusieurs : d'autres éditeurs (humains ou IA) rejoignent cette scène et toutes les modifications sont partagées en direct |
| `collab_join` | scenes | Rejoint la session d'édition à plusieurs de `address` (ex. 192.168.1.20:7979) avec son `token` |
| `collab_leave` | scenes | Quitte la session d'édition à plusieurs (l'hôte la ferme pour tous) |
| `collab_status` | read | État de la session d'édition à plusieurs : hôte ou invité, adresse, jeton (hôte), éditeurs présents (nom, humain/IA, entité sélectionnée, nombre de modifications) |
| `invite_accept` | run | Répond à un ami de invite_status : `accept` true le laisse entrer s'il attend, false le refuse ou le retire |
| `invite_close` | run | Retire tous les amis et ferme l'invitation |
| `invite_join` | scenes | Entre avec le `code` ou le lien d'un ami : dans sa partie, dans une fenêtre du jeu ouvert (`what` : game, défaut), ou dans sa scène pour la modifier ensemble (editor : elle remplace la scène ouverte, gardée en sauvegarde automatique) |
| `invite_open` | run | Inviter un ami avec un code de six caractères, dans la partie du jeu ouvert (`what` : game, défaut ; lancée au besoin) ou dans la scène, pour la modifier ensemble (editor) |
| `invite_revoke` | run | Le code ne laisse plus entrer personne ; les amis présents restent |
| `invite_status` | read | Code, lien et amis de ce qui est ouvert avec invite_open : nom, connexion directe ou par le relais, aller-retour (ms), et ceux qui attendent un accord (`waits`) |
| `team_answer` | scenes | Répond `text` à qui demande la place de ta réservation `id` : elle reste à toi |
| `team_ask_place` | scenes | Demande la place à qui tient la réservation `id`, avec un message `text` |
| `team_bug_open` | scenes | Ouvre le bug `id` dans l'éditeur : sa scène, son endroit, son point de vue, l'objet le plus proche sélectionné, dans la version exacte où il a été vu |
| `team_bug_report` | scenes | Signale à l'équipe un bug vu dans l'éditeur : `text` dit ce qui ne va pas, `spot` l'endroit avec des mots |
| `team_bug_state` | scenes | Change l'état du bug `id` (`state` : open à faire, taken je m'en occupe, fixed corrigé, dropped sans suite) ou y laisse une `note` pour l'équipe (500 caractères au plus) |
| `team_bugs` | read | Bugs signalés par les testeurs et l'équipe, à faire et en cours (`all` : réglés compris) : version, scène, endroit (`place`, m), point de vue (`view`), état |
| `team_connect` | read | Ouvre la fenêtre « Serveur d'équipe » de l'éditeur, remplie avec `link` : le lien d'invitation reçu, ou l'adresse du serveur (ex. 51.15.1.2:8443) |
| `team_demo_prepare` | scenes | Prépare une démo du projet partagé pour des testeurs sans SimpleEngine, que personne ne voit encore : une personne la publie elle-même dans le panneau, une IA ne le peut pas |
| `team_demos` | read | Images, vidéos et démos du projet partagé : numéro, titre, version du jeu, état (`draft` à relire, `open` publiée, `closed`), joueurs présents, nombre de bugs signalés, lien des démos publiées |
| `team_history` | read | Versions du projet partagé, la plus récente d'abord : numéro, date (secondes Unix), auteur, IA ou non, message, nom, fichiers changés |
| `team_install_command` | read | Commande qui installe un serveur d'équipe sur un serveur Linux |
| `team_media_add` | scenes | Montre l'avancement du jeu à l'équipe : ajoute une image (PNG, JPEG, WebP, GIF) ou une vidéo (MP4, WebM) à la page « Aperçus et démos » du panneau |
| `team_note` | scenes | Écrit dans « Qui fait quoi » ce que tu es en train de faire (`text`, 200 caractères au plus), pour les collègues et leurs IA |
| `team_project_create` | scenes | Crée un projet partagé sur le serveur d'équipe : `name`, `description` |
| `team_project_open` | scenes | Ouvre dans l'éditeur le projet `project` (identifiant ou nom, voir team_status) du serveur d'équipe |
| `team_project_send` | scenes | Partage le projet ouvert avec l'équipe, en deux temps |
| `team_release` | scenes | Libère la réservation `id`, ou toutes celles de cette IA sans `id` |
| `team_reserve` | scenes | Réserve une partie du projet partagé avant d'y travailler : les autres personnes et leurs IA n'y touchent plus |
| `team_restore` | scenes | Remet le projet partagé, ou seulement les fichiers `paths`, comme à la version `version`, pour toute l'équipe |
| `team_status` | read | Serveur d'équipe auquel cet éditeur est relié : adresse et panneau web, compte, droits laissés à l'IA, et projets visibles avec le rôle, les permissions et les fichiers permis dans chacun |
| `team_sync` | scenes | Échange tout de suite les changements enregistrés du projet ouvert avec l'équipe (sinon : toutes les 15 s) |
| `team_test_join` | run | Ouvre le jeu sur ce PC et entre sur le serveur de test `id`, dans la version exacte qui y tourne |
| `team_test_restart` | run | Redémarre le serveur de test `id`, avec la même version du jeu et le même monde ; les joueurs reviennent seuls |
| `team_test_servers` | read | Serveurs de test du projet partagé, qui tournent sur le serveur d'équipe : numéro, version du jeu, état (`starting`, `open`, `stopping`, `over`), `why` (pourquoi il s'est arrêté), joueurs, mémoire, adresse et mot de passe, limites du projet |
| `team_test_start` | run | Déploie un serveur de test : le jeu du projet partagé tourne sur le serveur d'équipe, sur une copie, et les collègues peuvent y jouer ensemble |
| `team_test_stop` | run | Arrête le serveur de test `id` : les joueurs sont déconnectés et le monde de cette partie est effacé |
| `team_version_name` | scenes | Donne le nom `name` à la version `version` du projet partagé, pour la retrouver (ex. « Démo du lundi ») |
| `team_work` | read | « Qui fait quoi » dans le projet partagé : `people` (personnes et IA, scène ouverte, note), `holds` (réservations : quoi, par qui, note, jusqu'à quand sans activité, demandes de place, réponse) et `this_editor` (scène modifiée en direct, derniers changements refusés) |

## Communauté

| Outil | Permission | Rôle |
|---|---|---|
| `post_news` | scripts | Publie une actualité en tête du fil (news.json) affiché par le launcher |

## Compatibilité

| Outil | Permission | Rôle |
|---|---|---|
| `project_compat` | read | Compatibilité du projet avec ce moteur : version du moteur inscrite dans le .seproj, fichiers d'un ancien format, fonctions Luau dépassées avec leur nouvelle écriture, corrections à faire à la main, sauvegardes disponibles, et liste des écritures remplacées |
| `rollback_project` | scenes | Rend le projet tel qu'il était avant sa dernière mise à jour |
| `upgrade_project` | scenes | Met le projet à jour vers cette version du moteur : scènes et prefabs convertis, scripts réécrits avec les nouvelles fonctions, version inscrite dans le .seproj |

## Cordes et ponts suspendus

| Outil | Permission | Rôle |
|---|---|---|
| `bridge_create` | scenes | Crée un vrai pont suspendu entre `from` et `to` (dessus du tablier au pied des deux pylônes, de part et d'autre du vide) : câbles porteurs, suspentes, tablier et pylônes calculés pour la charge |
| `bridge_load` | read | Répond à « combien de voitures avant qu'il casse ? » : calcule le pont suspendu `id` (le seul de la scène sans `id`) chargé de voitures de `mass` kg (1500), serrées à partir du milieu |
| `rope_create` | scenes | Attache deux choses avec une vraie corde : `kind` = twine (ficelle), rope (chanvre), polyester, steel_cable, chain, bungee (élastique) ou hose (tuyau) |
| `rope_set` | scenes | Règle la corde `id` : genre, diamètre, longueur, frottement, treuil (`winch` en m/s : négatif lève la charge, 0 arrête ; `winch_min`, `winch_max`), `unbreakable` |
| `rope_state` | read | Mesure une corde ou un pont suspendu (`id`), ou les liste tous : tension aux deux bouts et le long (N), charge en kg, part de la rupture, usure, contacts, immobile ou non, et ce qui empêche de marcher |

## Créateur et parties

| Outil | Permission | Rôle |
|---|---|---|
| `creator_crash` | read | Une fiche de plantage complète, avec sa pile d'appels |
| `creator_crash_fixed` | scenes | Marque une fiche de plantage corrigée (`fixed`: false pour revenir en arrière) |
| `creator_crashes` | read | Fiches de plantage reçues des joueurs, la plus fréquente d'abord : les rapports identiques sont réunis, avec le fichier et la ligne en cause, le nombre de plantages et de joueurs, les versions et les systèmes |
| `creator_dashboard` | read | Tableau de bord des joueurs qui ont accepté : joueurs, parties, durée médiane, niveaux du plus abandonné au moins abandonné (`worst_level` : celui où le plus de joueurs arrêtent), images par seconde par machine, activité par jour, versions |
| `creator_setup` | scenes | Relie le jeu à son créateur (section [creator] du .seproj) : plantages réunis en fiches, tableau de bord, sauvegardes en ligne sans Steam |
| `save_delete` | run | Efface une partie de ce PC |
| `save_list` | read | Parties enregistrées sur ce PC pour le jeu ouvert : emplacement, titre, date, temps de jeu |
| `save_load` | run | Reprend une partie enregistrée : toute la scène est remplacée (annulable par undo) et les scripts abonnés reçoivent le message « save_loaded » |
| `save_write` | run | Enregistre la partie en cours (scène, état des scripts, `data`) dans `slot`, comme save.write en Luau |

## Créatures qui marchent

| Outil | Permission | Rôle |
|---|---|---|
| `creature_create` | scenes | Crée une créature qui marche toute seule, par la physique, sans animation enregistrée |
| `creature_order` | scenes | Dit à la créature `id` où aller : `goal` [x, y, z], `follow` (id d'une entité à suivre) ou `speed` (m/s, vers l'avant ; négatif : reculer) avec `turn` (rad/s, positif vers la gauche) et `aside` (m/s, vers la droite) |
| `creature_push` | run | Bouscule la créature `id` pour voir si elle tient : `velocity` [x, y, z] (m/s) s'ajoute d'un coup à la vitesse de tout son corps (défaut : une bourrade de côté à sa taille) |
| `creature_state` | read | État d'une créature (`id`) ou de toutes : debout, tombée ou en train de se relever, vitesse, chemin, chutes, corps (pattes, masse, allure de voyage), leçon en cours et résultat de l'examen (`crossed` : parcours finis sur `tries`, `recovered` : debout après un choc, `strolls` : attentes et virages sans tomber, `rises` : relevés réussis), et ce qui l'empêche de vivre |
| `creature_train` | scenes | Entraîne la créature `id` en arrière-plan sur des terrains bosselés avec des chocs, puis lui fait passer un examen (20 m de bosses, choc de côté, promenade avec arrêts et virages, relevé, dix essais chacun) |

## Débogueur

| Outil | Permission | Rôle |
|---|---|---|
| `debug_clear_breakpoint` | scripts | Retire le point d'arrêt `path`:`line`, tous ceux de `path` (sans `line`), ou tous (sans argument) |
| `debug_continue` | run | Reprend le script arrêté au prochain tick, jusqu'au prochain point d'arrêt |
| `debug_eval` | scripts | Évalue une expression Luau dans l'environnement du script arrêté (ou de `path`) avec l'API du moteur ; `self` = entité arrêtée |
| `debug_lines` | read | Lignes d'un script Luau où un point d'arrêt est possible (instructions) |
| `debug_set_breakpoint` | scripts | Pose un point d'arrêt à `line` du script `path` (le script passe en mode débogage, sans perte d'état) |
| `debug_state` | read | État du débogueur : points d'arrêt, et si un script est arrêté : fichier, ligne, raison (breakpoint/step), entité, pile d'appels |
| `debug_step` | run | Pas à pas : exécute jusqu'à la prochaine ligne d'un script en mode débogage (entre dans les fonctions) |

## Debug et performance

| Outil | Permission | Rôle |
|---|---|---|
| `export_profile` | run | Écrit l'enregistrement du profileur en trace Chrome JSON dans `profiles/<name>.json` (ouvrable dans https://ui.perfetto.dev ou chrome://tracing) |
| `fidelity_accept` | run | Accepte exprès l'écart d'aujourd'hui de la ligne `line` (identifiant donné par fidelity_board) : ses mesures passées sont oubliées, et une ligne rouge parce que son écart avait grandi redevient juste |
| `fidelity_board` | read | Dernier tableau de fidélité : un verdict par sujet (fidèle, proche, à revoir) en une phrase, puis chaque ligne rouge avec sa valeur attendue, sa source, sa mesure, son écart, son coût et les commits qui l'ont probablement causée |
| `fidelity_check` | run | Le moteur est-il toujours fidèle à la réalité ? Compare le moteur à toutes ses références (lois de la physique, voiture, sons, liquides, lumière, images, vitesse) en arrière-plan et rend la main tout de suite ; lire le résultat avec fidelity_board |
| `get_gpu_recovery` | read | Reprises du rendu après une perte du GPU : nombre depuis le lancement, durée de la dernière de la perte à la première image revenue, raison, et essai encore en attente |
| `get_hardware` | read | Matériel de l'ordinateur qui fait tourner le moteur : système, processeur et ses cœurs, RAM (Mo), carte graphique et sa mémoire (Mo), avec leur occupation du moment |
| `get_profile` | read | Statistiques du profileur (en cours ou dernier enregistrement) |
| `golden_capture` | run | Capture la scène et l'enregistre comme image de référence `golden/<name>.png` (avec ses paramètres de capture et une copie de la scène, que `fidelity_check` redessine) |
| `golden_check` | read | Recapture la scène avec les paramètres de la référence `golden/<name>.png` et compare pixel à pixel |
| `gpu_timings` | read | Temps GPU des dernières images (horodatages wgpu) : dernier, moyenne, max, et si l'adaptateur les gère |
| `list_crashes` | read | Liste les rapports de crash .secrash (application, date, message, emplacement), du plus récent au plus ancien |
| `perf_baseline` | run | Enregistre une référence de performance `perf/<name>.seperf` |
| `perf_check` | read | Mesure à nouveau (mêmes règles que perf_baseline) et compare à `perf/<name>.seperf` : une métrique régresse si sa moyenne monte de plus de `threshold_pct` % (défaut 15) et d'au moins 0,05 ms |
| `performance_compare` | read | Compare deux parties enregistrées, pour savoir si un changement a accéléré ou ralenti le jeu : chaque valeur qui a bougé d'au moins 5 %, avant et après |
| `performance_memory` | read | Ce qui remplit la RAM et la mémoire vidéo du jeu, du plus gros au plus petit, avec les plus gros éléments de chaque famille (modèles et textures par fichier, sons, objets du monde par composant, scripts, animations) |
| `performance_record` | run | Pose un repère dans l'enregistrement des performances, ou l'éteint et le rallume |
| `performance_recordings` | read | Liste les parties enregistrées du projet, de la plus récente à la plus ancienne : nom, scène, début, machine |
| `performance_report` | read | À appeler en premier quand le jeu rame : dit pourquoi, d'après ce que le moteur a enregistré tout seul pendant qu'on jouait ou qu'on testait |
| `performance_timeline` | read | Valeurs du moteur et de la machine au fil du temps : FPS, ms, processeur, RAM, mémoire vidéo, carte graphique, objets, physique |
| `profile_start` | run | Lance le profileur CPU/GPU : chaque image de l'éditeur ou du jeu est enregistrée avec ses portées (logique, rendu, interface…) et son temps GPU |
| `profile_stop` | run | Arrête le profileur et renvoie les statistiques par portée (moyenne, 95e centile, max en ms ; « frame » = image entière, « gpu » = temps GPU) |
| `read_crash` | read | Lit un rapport de crash : message, fichier:ligne, pile d'appels, derniers logs, scène ouverte, OS et version |
| `test_gpu_loss` | run | Essai de solidité : provoque une vraie perte du GPU, comme un pilote qui redémarre, à la prochaine image du jeu (ou à la prochaine capture sans fenêtre) |

## Déploiement

| Outil | Permission | Rôle |
|---|---|---|
| `backup_now` | run | Sauvegarde tout de suite : archive zip du dossier `save_dir` (défaut .simpleengine/save du projet ; + dump PostgreSQL si SE_DATABASE_URL et pg_dump), gardée en local (<save_dir>/../backups) et envoyée vers le stockage S3 décrit par les variables SE_S3_ENDPOINT, SE_S3_BUCKET, SE_S3_ACCESS_KEY, SE_S3_SECRET_KEY (SE_S3_REGION, SE_S3_PREFIX facultatives) |
| `deploy_server` | run | Déploie le serveur de jeu en arrière-plan et rend la main tout de suite (suivre avec deploy_status) |
| `deploy_status` | read | État du déploiement : idle, running (étape en cours), online (adresse UDP du serveur), planned (simulation) ou failed (étape et erreur) |
| `list_backups` | read | Liste les archives de sauvegarde (locales et S3 si SE_S3_* est défini), de la plus ancienne à la plus récente : nom, taille, emplacement, chemin ou clé |
| `set_deploy_target` | run | Écrit une cible de déploiement `<file>` (.sedeploy, TOML versionné, dossier projet) depuis `target` (JSON) : {"version": 1, "name": "prod", "kind": "docker" \| "ssh", "game_dir": "assets", "docker": {"port": 5000, "host": "ssh://user@vps" (vide = Docker local), "image", "container", "admin_port": 7900 (console d'administration, sur 127.0.0.1 de la machine ; 0 = non), "volume", "build": true, "server_args": ["--backup-every", "60"], "pass_env": [noms de variables transmises, ex. SE_S3_BUCKET]}, "ssh": {"host": "user@vps", "port": 22, "prefix": "/opt/simpleengine", "game_port": 5000}} |

## Destruction et corps mous

| Outil | Permission | Rôle |
|---|---|---|
| `destruction_hit` | run | Frappe un objet cassable et dit tout de suite s'il cède : force du choc, force et vitesse qu'il faut pour le casser |
| `destruction_object` | scenes | Crée un objet cassable (sans `id`), ou rend cassable, règle ou répare un objet existant (`id`, qui doit avoir un Collider3d) : seuls les champs donnés changent |
| `destruction_settings` | scenes | Limites de la destruction dans la scène : `max_debris` morceaux détachés gardés en même temps (défaut 800, les plus anciens au repos partent d'abord), `max_pieces` par objet (défaut 200), `network_kb` : débit par joueur en Ko/s pour les morceaux et les corps mous (défaut 8) |
| `destruction_state` | read | Mesure la destruction au dernier tick : pour chaque objet cassable, la charge qu'il porte, la vitesse qui le casse, son usure et ses fissures ; pour chaque objet brisé, ses morceaux en place, détachés, en mouvement et retirés ; pour chaque corps mou, sa taille, son volume et son repos ; pour chaque machine d'essai, son avancement, sa force et son résultat ; les dernières cassures (cause, force, énergie) et les problèmes avec leur remède |
| `soft_body` | scenes | Crée un objet mou (sans `id`), ou rend mou ou règle un objet existant (`id`) |

## Détail variable et budget de temps

| Outil | Permission | Rôle |
|---|---|---|
| `detail_settings` | scenes | Budget de temps de la scène, partagé entre toutes les simulations ; la réponse dit ce qui est allégé pour le tenir et l'erreur que cela coûte |
| `detail_show` | read | Dessine la boîte de chaque zone à détail variable par-dessus l'image, ou les cache : bleu au plus grossier, vert au plus fin, rouge ce qui est allégé faute de temps |
| `detail_state` | read | Où passe le temps des simulations à détail variable, et ce qui a été allégé faute de temps |

## Données de jeu

| Outil | Permission | Rôle |
|---|---|---|
| `apply_input_preset` | scripts | Ajoute d'un coup les actions d'un type de jeu, jouables au clavier, à la souris et à la manette : `preset` = shooter (déplacement, visée, tir, saut, armes à la molette), platformer, driving ou menu |
| `check_sound` | read | Décode un son (.ogg ou .wav, relatif aux assets) et renvoie sa durée, sa fréquence, sa crête et son niveau moyen (0 à 1) : permet de vérifier un son sans l'écouter (crête ~0 = silencieux, 1 = saturé) |
| `list_input_actions` | read | Liste les actions d'un fichier d'entrées (défaut : input.toml du projet, sinon pong/input.toml) et leurs liaisons, les contextes, les réglages, les joueurs présents en jeu, plus les noms de touches, boutons et axes acceptés |
| `list_translations` | read | Liste les langues d'un dossier de traductions (un <langue>.json par langue), leurs textes et les clés manquantes par rapport à la langue de secours (défaut « en ») |
| `set_input_action` | scripts | Crée ou remplace une action dans un fichier d'entrées (créé s'il manque) |
| `set_input_context` | scripts | Crée, règle ou supprime (`remove` + `confirm`) un contexte d'entrées : ses actions ne répondent que quand il est actif, en plus des actions valables partout |
| `set_input_settings` | scripts | Règle les entrées du jeu (seuls les champs donnés changent) : mouse_sensitivity (degrés par unité de souris, défaut 0.1), stick_speed (degrés par seconde à fond, défaut 180), invert_mouse_y, deadzone (0 à 0.9), players (joueurs sur le même écran ; setup_local_players ajoute aussi leurs caméras) |
| `set_translation` | scripts | Écrit le texte d'une clé dans une langue (fichier <dir>/<language>.json, créé s'il manque : donner alors `name`, ex. « Français ») |
| `setup_local_players` | scenes | Prépare 1 à 8 joueurs sur un même écran, une manette chacun (le premier joue au clavier et à la souris s'il manque une manette) : règle `players` dans input.toml et donne à chacun sa caméra (composant PlayerView ; les caméras 3D existantes servent d'abord, les autres sont créées) |

## Écran de chargement

| Outil | Permission | Rôle |
|---|---|---|
| `loading_answer` | run | Répond à l'écran de chargement à la place du joueur : retry (réessayer), continue (jouer sans les fichiers absents), menu (revenir à la première scène), play (« Appuyer pour jouer ») |
| `loading_preview` | run | Image PNG de l'écran de chargement à un moment de l'attente, sans relancer le jeu : `progress` de 0 à 1 (défaut 0.5), `failure` pour voir un échec (missing : modèle absent, unreachable : serveur injoignable, cut : téléchargement coupé, stuck : étape d'un script bloquée) |
| `loading_screen_export` | scenes | Écrit l'écran de chargement actuel dans ui/loading.seui, pour le redessiner librement avec les outils d'interface : il remplace alors celui du moteur, tant qu'il garde une liaison @loading.progress |
| `loading_screen_get` | read | Réglages de l'écran de chargement (loading.toml complété par ceux du moteur) et écran utilisé : celui du moteur, ou ui/loading.seui du projet |
| `loading_screen_set` | scenes | Crée ou règle l'écran de chargement du jeu (fichier loading.toml) |
| `loading_status` | read | Chargement en cours, ou le dernier : avancement (0 à 1), secondes écoulées et attendues, chaque étape avec ce qui est fait, le total et sa durée, et l'échec montré au joueur (fichiers absents, serveur…) |

## Éditeur

| Outil | Permission | Rôle |
|---|---|---|
| `clear_console` | read | Vide la console de l'éditeur (les logs restent lisibles par get_logs) |
| `culling_show` | read | Montre dans la vue 3D de l'éditeur ce que le moteur dessine vraiment pour une caméra, et ce qu'il laisse de côté : hors du champ ou derrière elle (rouge), caché derrière un mur (jaune), trop petit (violet) |
| `discard_autosave` | scenes | Supprime la sauvegarde automatique de la scène ouverte (`<scène>.autosave`) |
| `discard_play_changes` | scenes | Abandonne des changements faits pendant la partie et en attente (list_play_changes) |
| `drop_entities` | scenes | Fait descendre des objets 3D jusqu'à ce qui se trouve dessous (sol, table), comme la touche Fin |
| `duplicate_entities` | scenes | Duplique des objets avec tout ce qui y est attaché : `copies` fois (défaut 1), chaque copie décalée de `offset` mètres ([x, y, z] ou [x, y], défaut [1, 0, 0]) par rapport à la précédente |
| `focus_view` | read | Cadre la vue de l'éditeur sur une entité (`id`, qui est aussi sélectionnée) ou sur toute la scène (sans `id`), comme Affichage > Cadrer la scène |
| `get_selection` | read | Objets sélectionnés par l'utilisateur dans l'éditeur (ID et nom), l'objet principal en premier : pour agir sur « ceux-là » |
| `group_entities` | scenes | Réunit des objets sous un nouvel objet vide (`name`, défaut « groupe ») placé en leur centre : le déplacer les déplace tous |
| `keep_play_changes` | scenes | Garde dans la scène des changements faits pendant la partie, une fois celle-ci arrêtée (stop) : en une seule annulation (undo) |
| `list_journeys` | read | Liste les parcours d'éditeur fournis (créer, annuler, jouer, sauver, builder…) : `id`, `description`, nombre d'étapes |
| `list_play_changes` | read | Changements faits à la scène pendant que le jeu tournait (objets déplacés, réglés, ajoutés, supprimés), par la personne ou par toi |
| `move_entities` | scenes | Déplace, tourne ou redimensionne plusieurs objets ensemble, en une seule annulation : `by` [x, y, z] ou [x, y] en mètres, `turn` en degrés autour de leur centre commun (axe vertical en 3D), `scale` depuis ce centre |
| `place_assets` | scenes | Pose des assets dans la scène, comme en les glissant à la souris, en une seule annulation |
| `restore_autosave` | scenes | Recharge la sauvegarde automatique de la scène ouverte (`<scène>.autosave`, écrite toutes les 2 min ou laissée par un plantage) à la place de la scène |
| `run_journey` | run | Rejoue un parcours dans un éditeur invisible, avec une souris et un clavier simulés, sur un projet temporaire : le projet ouvert n'est pas touché |
| `search_assets` | read | Cherche de quoi poser dans la scène : modèles intégrés (murs, portes, fenêtres, meubles, lampes, arbres…) et fichiers du projet (.glb, .png, .seprefab, .ogg, .luau) |
| `select_entities` | read | Sélectionne plusieurs objets dans l'éditeur (`ids`, le premier est l'objet principal de l'inspecteur ; liste vide : rien) |
| `select_entity` | read | Sélectionne une entité dans l'éditeur (hiérarchie + inspecteur), pour montrer à l'utilisateur de quoi on parle |
| `set_game_view` | read | Où le jeu s'affiche quand on le lance dans l'éditeur : here, à la place de la scène (défaut) ; beside, dans un panneau à côté ; window, dans sa propre fenêtre, sur le deuxième écran s'il y en a un |
| `set_snap` | read | Aimant des déplacements à la souris de l'utilisateur : `on`, pas de la `grid` en mètres (défaut 0,25), pas de rotation `angle` en degrés (défaut 15), `surfaces` : un objet déplacé se pose sur ce qui est sous la souris |
| `ungroup_entities` | scenes | Détache tout ce que contiennent ces groupes et supprime les groupes vides ; les objets restent en place |

## Électricité

| Outil | Permission | Rôle |
|---|---|---|
| `electric_cable` | scenes | Relie deux appareils, ou un appareil et un objet en métal (clôture, rail) |
| `electric_device` | scenes | Crée un appareil électrique visible et prêt à brancher (sans `id`), le règle, ou transforme l'objet `id` en appareil |
| `electric_magnet` | scenes | Crée un aimant permanent (sans `id`) ou aimante l'objet `id` |
| `electric_state` | read | Multimètre : pour chaque appareil et chaque câble (ou `id` et ce qui y est relié), tension (V), courant (A), puissance (W, négative : fournie), niveau (`level` : lumière, vitesse ou charge, 0 à 1), température (°C) et panne avec sa raison (`why`) ; totaux fournis, reçus et perdus dans les câbles ; personnes électrisées ; dernier coup de foudre ; branchements impossibles (`problems`) |
| `electric_strike` | scenes | Fait tomber la foudre autour de `position` : elle frappe ce qui dépasse le plus, allume ce qui brûle, blesse les personnes proches et grille les appareils branchés sur ce qu'elle touche |

## Environnement

| Outil | Permission | Rôle |
|---|---|---|
| `get_environment` | read | Lit l'environnement : heure (0-24), durée d'une journée, météo, saison, vent, neige accumulée, hauteur du soleil |
| `set_season` | scenes | Change la saison : teinte du feuillage et de l'herbe, hauteur du soleil |
| `set_time_of_day` | scenes | Règle l'heure (0 à 24, ex. 6.5 = 6 h 30) |
| `set_weather` | scenes | Change la météo (nuages, pluie, orage, brouillard, neige) |

## Espace

| Outil | Permission | Rôle |
|---|---|---|
| `space_board` | scenes | Fait monter l'entité `id` (joueur, PNJ, caisse) à bord du vaisseau `ship`, à la porte ou à l'endroit `at` (m, dans les axes du vaisseau) |
| `space_fly` | scenes | Pilote le vaisseau `id` |
| `space_ship` | scenes | Crée un vaisseau complet (sans `id`), avec ses pièces, son moteur et un intérieur où l'on marche, ou modifie celui de l'entité `id` |
| `space_state` | read | Mesure le ciel et les vaisseaux (un seul avec `id`) : altitude, vitesse, orbite (point bas, point haut, durée d'un tour en minutes, inclinaison), carburant, réserve de vitesse delta_v, étages, température de la coque, g ressentis, étape de l'ordinateur de bord et sa difficulté éventuelle, amarrage, pilote et touches qu'il tient (helm), passagers avec leur place à bord |
| `space_system` | scenes | Crée ou règle le ciel : planètes, lunes et lieu où se trouve le centre du monde |

## Exécution

| Outil | Permission | Rôle |
|---|---|---|
| `capture_view` | scenes | Capture d'écran, comme le bouton de l'éditeur : l'image du jeu avec son interface pendant une partie (sans la mettre en pause), la vue sans grille ni poignées sinon |
| `get_logs` | read | Messages des scripts (erreurs avec fichier + ligne) et journal des commandes |
| `get_memory_report` | read | Mémoire de l'ECS : octets occupés par chaque type de composant (entités × taille), du plus gros au plus petit, nombre d'entités, d'archétypes et de ressources ; plus les allocations du dernier tick quand un allocateur compteur est branché |
| `get_tick_profile` | read | Profil CPU du tick logique : durée du tick (dernier, moyenne, p95, max sur les 100 derniers ticks) face au budget du pas fixe, puis chaque étape dans l'ordre d'exécution (systèmes : navigation, physique, scripts, animation…) avec sa part du tick |
| `pause` | run | Met la simulation en pause |
| `run` | run | Lance la simulation (logique à pas fixe, scripts) |
| `screenshot` | read | Capture d'écran PNG de la scène |
| `set_view_quality` | read | Qualité de l'image dans l'éditeur, sur cet ordinateur seulement : `scene` pour la vue où l'on se promène et construit, `play` pour l'essai (Jouer, Jouer à plusieurs) |
| `sim_lod_config` | run | LOD de simulation : lit ou change les réglages (sans argument : lecture) |
| `step` | run | En pause : exécute exactement `n` ticks logiques (défaut 1, max 10000) puis rend la main |
| `stop` | run | Arrête la simulation et restaure la scène d'avant Play/run (IDs compris), comme le bouton Arrêter de l'éditeur |
| `tick_threads` | run | Répartition du tick sur les cœurs du processeur : fils utilisés, systèmes qui peuvent tourner en même temps (`waves`, une ligne par vague) et durée du tick |

## Feu, fumée et explosions

| Outil | Permission | Rôle |
|---|---|---|
| `fire_check` | read | Vérifie qu'un feu (`id`) brûle comme un vrai : il brûle à part, seul et dans l'air calme, pendant `seconds` secondes simulées, puis se compare aux lois mesurées en laboratoire |
| `fire_create` | scenes | Crée un feu, une fumée ou une explosion simulés (gaz chaud, combustion, suie) à partir d'une phrase : « feu de camp », « torche », « incendie, fumée noire », « voiture en feu », « fumigène rouge », « vapeur », « grosse explosion avec des étincelles » |
| `fire_measure` | read | Montre et mesure un feu, une fumée ou une explosion (`id`) à l'âge `age` (s), sans lancer le jeu ni rien modifier |
| `fire_set` | scenes | Règle un feu, une fumée ou une explosion (`id`) : seuls les champs donnés dans `settings` changent (null revient à la valeur automatique) |

## Fiabilité

| Outil | Permission | Rôle |
|---|---|---|
| `session_record` | run | Enregistre une partie rejouable à l'identique (.sesession) : état de départ, entrées et modifications de chaque tick, empreinte de l'état |
| `session_replay` | run | Rejoue une partie .sesession et compare l'empreinte de l'état à chaque tick : `identical`, sinon le premier tick différent et les composants en cause, plus les paniques rencontrées |
| `session_stop` | run | Termine l'enregistrement lancé par session_record et écrit le fichier .sesession (annulable) |
| `system_enable` | run | Relance (`enabled: true`, défaut) ou arrête (`enabled: false`) un système de la logique par son nom (voir system_list) |
| `system_list` | read | Liste les systèmes de la logique dans l'ordre d'exécution, avec leur état, et les dernières paniques attrapées (système, tick, message) |
| `test_panic` | run | Vérifie que le jeu survit à une panique : ajoute un système d'essai qui panique au prochain tick, exécute 2 ticks, puis rend le rapport (le système « provoked_panic » doit être désactivé et les ticks doivent continuer) |
| `upgrade_files` | scenes | Convertit les anciens fichiers du projet (.sescene, .seprefab) vers la version courante, en un seul lot annulable |

## Gameplay

| Outil | Permission | Rôle |
|---|---|---|
| `auction_buy` | scenes | Achète une offre : pièces au vendeur, objets à l'acheteur, tout ou rien |
| `auction_cancel` | scenes | Retire son offre (ou récupère une offre expirée) : les objets reviennent, le dépôt est perdu |
| `auction_list` | scenes | Met en vente un lot à l'hôtel des ventes (objets gardés, dépôt de 5 % détruit, durée `hours`, 24 par défaut) |
| `auction_search` | read | Offres en cours, les moins chères à l'unité d'abord |
| `craft_cancel` | scenes | Annule toutes les fabrications en cours et rend les ingrédients |
| `craft_queue` | read | Fabrications en cours d'une entité |
| `craft_recipes` | read | Recettes connues (ingrédients, produits, durée, poste) ; avec `entity`, ajoute `craftable` = combien de fois son inventaire permet de la fabriquer |
| `craft_start` | scenes | Fabrique une recette `times` fois : ingrédients consommés tout de suite, produits livrés tout de suite (durée 0) ou au fil du temps (file d'attente) |
| `data_define_dialogue` | scripts | Crée ou remplace un dialogue : {id, start, nodes: [{id, speaker, text, actions, choices: [{text, next, conditions, actions}]}]} |
| `data_define_item` | scripts | Crée ou remplace un objet dans un fichier de définitions (créé s'il manque) ; actif tout de suite |
| `data_define_job` | scripts | Crée ou remplace un métier {id, name, skill, min_level, salary, pay_every (s), xp_per_pay} |
| `data_define_quest` | scripts | Crée ou remplace une quête |
| `data_define_recipe` | scripts | Crée ou remplace une recette |
| `data_define_skill` | scripts | Crée ou remplace une compétence {id, name, max_level, xp_base} |
| `data_items` | read | Objets définis (id, nom, pile max, valeur, poids, étiquettes) ; filtre `tag` facultatif |
| `data_load` | scripts | Charge (ou recharge) un fichier de définitions JSON relatif au dossier des ressources, ex. inventaire/data/objets.json |
| `data_shops` | read | Modèles de boutiques définis |
| `data_sources` | read | Fichiers de définitions chargés |
| `dialogue_choose` | scenes | Prend un choix proposé (numéro `choice` de dialogue.view) : ses actions sont jouées (quête lancée, objet donné…), puis nœud suivant ou fin |
| `dialogue_end` | scenes | Interrompt la conversation en cours |
| `dialogue_list` | read | Dialogues définis (nœuds, choix, conditions, actions) |
| `dialogue_start` | scenes | Commence un dialogue pour un joueur (actions du premier nœud jouées) ; renvoie le texte et les choix proposés |
| `dialogue_view` | read | Nœud courant du joueur : orateur, texte, choix proposés (numéro `choice`, conditions déjà filtrées) |
| `director_set` | scenes | Règle la tension et/ou met le directeur en pause |
| `director_status` | read | Directeur IA : tension (0 à 100), évènements déclenchés, pause, évènements possibles (`director_events`) |
| `director_trigger` | scenes | Déclenche tout de suite un évènement du directeur (effet sur les PNJ compris) |
| `dispatch_accept` | scenes | Prend un appel ouvert (policier pour police, médecin pour medic) |
| `dispatch_close` | scenes | Termine un appel qu'on a pris |
| `dispatch_list` | read | Appels de la centrale (status = open par défaut, accepted, closed ou all) |
| `dungeon_enter` | scenes | Le groupe entre dans une nouvelle instance du donjon (taille du groupe vérifiée) ; renvoie l'instance et les monstres de la 1re rencontre |
| `dungeon_leave` | scenes | Quitte le donjon ; le dernier sorti ferme l'instance |
| `dungeon_status` | read | État d'une instance : rencontre, monstres (PV), membres (PV), échecs, running/completed/failed |
| `economy_audit` | read | Vérifie qu'aucun objet ni aucune pièce n'a été dupliqué ou perdu : compare ce qui existe (inventaires, boutiques, porte-monnaie…) au grand livre (créé − détruit) |
| `estate_buy` | scenes | Achète une propriété à vendre : le prix va au vendeur (ou sort de l'économie si la ville vend) ; les anciennes clés sont annulées |
| `estate_create` | scenes | Fait d'une entité une propriété à vendre par la ville (fermée à clé) |
| `estate_enter` | scenes | Entre dans une propriété (clé nécessaire si fermée ; force = true : perquisition, police seulement) |
| `estate_get` | read | État d'une propriété : propriétaire, prix, à vendre, verrou, clés |
| `estate_give_key` | scenes | Donne (ou reprend avec give = false) un double des clés |
| `estate_list` | read | Propriétés, filtrées par propriétaire et/ou mise en vente |
| `estate_lock` | scenes | Verrouille (ou déverrouille avec locked = false) ; il faut la clé et être à 3 m |
| `estate_sell` | scenes | Met en vente (ou retire de la vente) sa propriété, au prix voulu |
| `events_emit` | scenes | Publie un évènement de gameplay (ex. kind = "killed", data = {killer = id, kind = "loup"}) : les quêtes et l'IA le voient |
| `events_since` | read | Évènements de gameplay (objet fabriqué, échange, achat…) de numéro > `since` |
| `inventory_count` | read | Quantité d'un objet dans un inventaire |
| `inventory_get` | read | Contenu d'un inventaire : cases (null = vide), total par objet, poids |
| `inventory_give` | scenes | Fait apparaître des objets dans un inventaire (récompense, butin, admin) |
| `inventory_has` | read | Vrai si l'inventaire contient tous les objets listés |
| `inventory_move` | scenes | Déplace une pile d'une case à une autre (échange, ou fusion si même objet) |
| `inventory_open` | scenes | Donne (ou redimensionne) l'inventaire d'une entité : `capacity` cases (défaut 20) |
| `inventory_take` | scenes | Détruit des objets d'un inventaire (consommation, quête) |
| `inventory_transfer` | scenes | Déplace des objets d'un inventaire à un autre (coffre, don), tout ou rien |
| `job_get` | read | Métier actuel d'une entité (null si aucun), paies reçues |
| `job_join` | scenes | Embauche une entité dans un métier (remplace l'ancien) ; salaire versé automatiquement |
| `job_leave` | scenes | Quitte le métier actuel |
| `job_list` | read | Métiers définis (salaire, fréquence de paie, compétence, niveau minimal) |
| `life_add_moodlet` | scenes | Donne une humeur passagère définie dans les données |
| `life_definitions` | read | Activités, interactions et humeurs passagères définies (données `activities`, `interactions`, `moodlets`) |
| `life_do` | scenes | Lance une activité (dormir, manger…) ; certaines demandent un objet (`object`) libre à 3 m |
| `life_interact` | scenes | Interaction sociale (discuter, plaisanter, flirter, se disputer…) : acceptée selon l'amitié et l'humeur de la cible ; change amitié, amour, besoins, humeurs |
| `life_make_object` | scenes | Fait d'une entité un objet utilisable (lit, frigo, douche…) pour des activités, avec une capacité |
| `life_relations` | read | Relations d'un personnage : amitié (-100 à 100), amour (0 à 100), nombre d'interactions, par ID |
| `life_set_autonomy` | scenes | Active ou coupe l'autonomie d'un personnage |
| `life_spawn` | scenes | Fait d'une entité un personnage : besoins (faim, énergie, hygiène, distraction, social à 80), humeur, relations ; autonome par défaut |
| `life_status` | read | Besoins, humeur (-100 à 100, libellé), humeurs passagères, activité en cours, nombre de relations |
| `life_stop` | scenes | Interrompt l'activité en cours (libère l'objet) |
| `lives_alert` | scenes | Déclenche un incendie (`fire` : les habitants fuient, les lieux touchés brûlent) ou une panne (`outage` : les lieux touchés ferment) |
| `lives_end_alert` | scenes | Termine une alerte : le feu s'éteint et ceux qui ont perdu leur toit se relogent, ou le courant revient |
| `lives_facts` | read | Chronique de la ville, du plus récent au plus ancien, avec le nombre d'habitants au courant |
| `lives_overview` | read | Vue d'ensemble : habitants par activité, sans-abri, lieux par état, alertes, derniers faits, activité du moteur |
| `lives_place` | scenes | Fait d'une entité un lieu de vie, ou en crée un à (x, y, z) : `home`, `work`, `leisure` ou `shelter` |
| `lives_recall` | read | Phrases exactes qu'un habitant peut raconter à quelqu'un, la plus marquante d'abord |
| `lives_repair` | scenes | Répare un lieu détruit : il rouvre |
| `lives_report` | scenes | Signale ce qui vient de se passer (vol, aide, cadeau, mort…) |
| `lives_reputation` | read | Ce que la ville pense de quelqu'un : moyenne de -100 à 100, et combien l'apprécient ou s'en méfient |
| `lives_settle` | scenes | Fait d'une entité un habitant (sens, mémoire, relations, dialogue, cerveau `habitant`), ou change son logement, son travail ou son métier |
| `lives_status` | read | Vie d'un habitant : logement, travail, proches, besoins, activité, opinions et souvenirs en clair |
| `lives_tell` | scenes | Fait raconter un fait à un habitant par un autre (ou par un joueur) |
| `lives_tie` | scenes | Relie deux habitants, dans les deux sens : `b` est l'ami, le conjoint, l'enfant, le parent ou la fratrie de `a` |
| `lives_town` | scenes | Crée une ville vivante : maisons, commerces, école, places, refuge, et des familles qui y habitent, y travaillent et se connaissent (5000 habitants au plus) |
| `lives_who_knows` | read | Qui est au courant d'un fait, d'où il le tient, et quelle part du voisinage |
| `medic_heal` | scenes | Soigne (médecin, à 3 m) : santé + amount (défaut 30) |
| `medic_revive` | scenes | Réanime une personne inconsciente (médecin, à 3 m) ; facture `fee` (défaut 20) payée au médecin si possible |
| `mmo_attack` | scenes | Frappe un monstre de son instance (recharge 1 s, menace = dégâts) ; à 0 PV : butin à un membre au hasard, rencontre suivante, récompense à la fin |
| `mmo_heal` | scenes | Soigne un membre de son instance (classes qui soignent ; recharge 1 s) |
| `mmo_set_class` | scenes | Donne une classe (données `classes` : points de vie, dégâts, soins, provocation) ; hors donjon |
| `mmo_taunt` | scenes | Provoque un monstre : il frappe ce joueur (classes qui provoquent) |
| `npc_memories` | read | Personnalité et souvenirs les plus pertinents pour `query` (mots communs, importance, récence) |
| `npc_observe` | scenes | Marque une entité (joueur, caméra) comme observateur : les PNJ proches passent au niveau de détail 0 |
| `npc_place` | scenes | Crée un lieu étiqueté (taverne, forge, lit…) où les actions `goto` envoient les PNJ |
| `npc_remember` | scenes | Ajoute un souvenir à un PNJ (importance 1 à 10) |
| `npc_say` | scenes | Le PNJ prononce la réplique rédigée par l'IA (évènement npc_said) et s'en souvient |
| `npc_set_var` | scenes | Pose une variable (0 à 100) et force une nouvelle réflexion |
| `npc_spawn` | scenes | Fait d'une entité un PNJ avec un cerveau (`npc_brains` : bt, utility ou goap) ; `persona` en fait un PNJ conversationnel avec mémoire |
| `npc_spawn_many` | scenes | Crée `count` PNJ (20 000 au plus) d'un cerveau, répartis dans un disque (x, y, radius), variables de départ variées (±20) |
| `npc_stats` | read | Simulation des PNJ : nombre, répartition par niveau de détail, réflexions, actions terminées par cerveau et par action |
| `npc_status` | read | Cerveau, variables, action, plan GOAP, niveau de détail, position, actions terminées |
| `npc_talk` | scenes | Parle à un PNJ : il s'en souvient et renvoie le prompt (personnalité, activité, souvenirs) pour que l'IA rédige la réponse, à donner ensuite à npc_say |
| `party_create` | scenes | Crée un groupe (5) ou un raid (40, raid = true) dont l'entité est le chef |
| `party_get` | read | Chef, membres, raid ou groupe |
| `party_join` | scenes | Rejoint un groupe ou un raid |
| `party_leave` | scenes | Quitte son groupe (hors donjon) ; un groupe vide disparaît |
| `phone_emergency` | scenes | Appelle les secours (service = police ou medic), avec un suspect éventuel : l'appel arrive à la centrale |
| `phone_get` | read | Numéro et derniers messages reçus |
| `phone_give` | scenes | Donne un téléphone (numéro 555-XXXX) ; renvoie le numéro |
| `phone_sms` | scenes | Envoie un SMS (280 caractères au plus) à un numéro |
| `police_arrest` | scenes | Met en prison (policier, à 3 m) pour `seconds` (1 à 1800) : plus d'achat ni d'entrée dans une propriété |
| `police_fine` | scenes | Amende (policier, à 3 m) : les pièces sortent de l'économie, notée au casier |
| `police_record` | read | Casier : amendes, arrestations, prison restante |
| `police_release` | scenes | Libère une personne |
| `quest_abandon` | scenes | Abandonne une quête en cours |
| `quest_accept` | scenes | Accepte une quête disponible (prérequis terminés, aucun embranchement exclu choisi, niveau suffisant) |
| `quest_list` | read | Quêtes définies (objectifs, prérequis, embranchements, récompenses) |
| `quest_progress` | scenes | Fait avancer un objectif à la main (scripts : zone atteinte, énigme résolue…) |
| `quest_set_flag` | scenes | Pose un drapeau sur le joueur (objectifs `flag`, conditions de dialogue) |
| `quest_status` | read | Journal d'une entité : quêtes en cours avec progression par objectif, terminées, disponibles, drapeaux |
| `quest_turn_in` | scenes | Rend une quête dont les objectifs sont atteints (quêtes `turn_in`) : objets consommés, récompenses données |
| `request_audio_mix` | run | Passe le jeu en cours à un mixage audio (menu, pause, combat…), en fondu |
| `request_music` | run | Demande un état musical pendant le jeu (ex. « combat ») : pendant `hold_secs` secondes, ou jusqu'à `release: true` |
| `senses_get` | read | Ce que les PNJ perçoivent |
| `senses_guard_create` | scenes | Crée un garde complet en un appel : il fait sa ronde, va voir quand il entend un bruit, poursuit le joueur qu'il voit, le cherche quand il le perd derrière un mur, puis abandonne et reprend son poste |
| `senses_noise` | run | Fait un bruit que les PNJ entendent au tick suivant (rien n'est joué) et dit qui l'entendra, avec le niveau reçu |
| `senses_probe` | read | Explique pourquoi un PNJ (`id`) voit ou ne voit pas, entend ou n'entend pas une autre entité (`target`) en ce moment : distance, angle, part visible, obstacle qui cache la vue, niveau sonore reçu en dB, perte due aux murs, détour par une porte |
| `senses_set` | scenes | Donne la vue, l'ouïe et une mémoire à une entité (composant Senses), ou règle les siennes ; seuls les réglages donnés changent |
| `shop_buy` | scenes | Achat à une boutique : pièces de l'acheteur → caisse, objets → inventaire de l'acheteur |
| `shop_get` | read | Articles d'une boutique avec stock, prix d'achat et de revente actuels, et caisse |
| `shop_open` | scenes | Ouvre une boutique tenue par une entité, depuis un modèle des données (`template`) ou une liste d'articles (`entries` : [{item, stock, price, target}]) |
| `shop_sell` | scenes | Revente à une boutique (au prix de rachat) |
| `skill_add_xp` | scenes | Donne de l'expérience dans une compétence ; renvoie le niveau (évènement skill_level_up au passage de niveau) |
| `skill_get` | read | Niveaux et expérience d'une entité, par compétence |
| `skill_list` | read | Compétences définies (niveau max, coût en expérience) |
| `survival_attack` | scenes | Frappe une créature (10 dégâts à mains nues, 25 avec une hache ou un arc ; coûte 10 d'endurance) |
| `survival_eat` | scenes | Mange ou boit un objet consommable (section `consumables` des données) : faim, soif, santé, endurance rendues |
| `survival_gather` | scenes | Récolte une ressource (arbre, rocher, source…) à 3 m au plus ; outil éventuellement requis ; la ressource repousse |
| `survival_harvest` | scenes | Récolte une culture mûre (le champ disparaît) |
| `survival_place` | scenes | Pose dans le monde une ressource récoltable (`what` = node, `kind` = définition) ou un terrier de créatures (`what` = spawner, `max`, `every` s) |
| `survival_plant` | scenes | Plante une culture (consomme sa graine) à la position du joueur ; renvoie l'ID du champ |
| `survival_revive` | scenes | Ranime une entité morte (santé 50) |
| `survival_set_time` | scenes | Règle l'heure (`hour`, 0 à 24) et/ou la durée d'un jour en secondes (`day_length`) |
| `survival_spawn_player` | scenes | Donne des besoins vitaux (santé, faim, soif, endurance à 100) et un inventaire à une entité |
| `survival_status` | read | Besoins vitaux d'une entité (0 à 100) et si elle est morte |
| `survival_time` | read | Jour, heure (0 à 24), nuit ou non, durée d'un jour |
| `survival_water` | scenes | Arrose une culture (consomme 1 eau) : elle pousse à pleine vitesse 10 min |
| `trade_exchange` | scenes | Échange atomique entre deux entités : a donne a_items + a_coins, b donne b_items + b_coins |
| `wallet_burn` | scenes | Détruit des pièces (taxe, amende, frais) |
| `wallet_get` | read | Pièces d'une entité |
| `wallet_grant` | scenes | Crée des pièces pour une entité (récompense, salaire ; porte-monnaie ajouté si absent) |
| `wallet_pay` | scenes | Paiement d'une entité à une autre, refusé si le solde est insuffisant |

## Gaz, pression et vérins

| Outil | Permission | Rôle |
|---|---|---|
| `gas_blast` | scenes | Pose une charge qui explose au premier tick de jeu : onde de choc réelle (surpression selon la distance, murs qui abritent), objets projetés, boule de feu et bruit entendu par les PNJ |
| `gas_ignite` | scenes | Allume une étincelle dans un volume de gaz (`id`) |
| `gas_link` | scenes | Relie deux volumes de gaz par un trou, une porte, un tuyau, une vanne ou une pompe (sans `id`), ou change une ouverture (`id`) |
| `gas_piston` | scenes | Crée un vérin (corps fixe et tige qui coulisse), ou commande celui dont la tige est `id` |
| `gas_state` | read | Mesure les gaz au dernier tick : pression (manomètre et absolue), température, masse et part de chaque gaz, liquide condensé, portance, pression où la paroi cède, risque d'explosion ; débit et vitesse de chaque ouverture ; force des vérins ; dernières explosions avec les objets atteints |
| `gas_volume` | scenes | Crée un volume de gaz (sans `id`) ou règle celui d'une entité (`id`) : seuls les champs donnés changent |

## Génération

| Outil | Permission | Rôle |
|---|---|---|
| `blender_model` | scripts | Modèle 3D construit par un script Python Blender (bpy), exécuté sans fenêtre, puis même chaîne que generate_model (retopologie, UV, LOD, manifeste, note de style) → generated/<nom>.glb |
| `blender_status` | read | Dit si Blender est installé sur cette machine (chemin, version) et, sinon, comment l'installer |
| `generate_model` | scenes | Texte → modèle 3D .glb dans generated/ : retopologie, UV, LOD (_lod1, _lod2), squelette auto pour les personnages, couleurs du guide de style (style.toml) |
| `generate_model_from_image` | scenes | Image PNG (chemin relatif aux assets) → modèle 3D .glb extrudé, couleurs ramenées à la palette du guide de style : pour un dessin ou un logo |
| `generate_music` | scenes | Musique d'ambiance WAV en boucle dans generated/ ; l'humeur est lue dans la description (calme, aventure, mystère, combat) |
| `generate_sound` | scenes | Bruitage WAV dans generated/ (pas, coup, ramasser, piece, porte, eau, clic) |
| `generate_texture` | scenes | Texture PNG tuilable dans generated/ (bois, pierre, herbe, brique, tuiles, tissu, metal, eau), teintée par le guide de style |
| `generate_voice` | scenes | Réplique d'un personnage en WAV (voix « babillage » style jeu de vie, hauteur `pitch` en Hz, 220 par défaut) dans generated/ |
| `get_style_guide` | read | Lit le guide de style du projet (style.toml) : palette par rôle de matériau, rugosité, budget de triangles, références, et les objets que sait faire le générateur intégré |
| `photo_models` | scenes | Modèles d'IA facultatifs des photos : présents ou non, taille, licence, à quoi ils servent |
| `photo_object` | scenes | Une ou plusieurs photos d'un objet réel → objet du jeu prêt à jouer, posé dans la scène : forme complète, vraie taille, matière reconnue, poids, texture sans la lumière de la pièce, niveaux de détail, collisions, son, casse, prise en main |
| `photo_object_status` | scenes | Avancement de photo_object ou d'un téléchargement de photo_models |
| `set_style_guide` | scenes | Modifie le guide de style : `palette` {rôle: "#rrggbb"}, `name`, `roughness`, `max_triangles`, `segments`, `notes`, `references` (PNG relatifs aux assets : la palette prend leurs couleurs dominantes) |

## Génération procédurale

| Outil | Permission | Rôle |
|---|---|---|
| `proc_caves` | scenes | Semis : grottes |
| `proc_dungeon` | scenes | Semis : donjon |
| `proc_forest` | scenes | Semis : forêt |
| `proc_graph_run` | scenes | Semis : exécute un graphe procédural complet et remplace celui de la zone |
| `proc_level_2d` | scenes | Semis : niveau 2D en tilemap (composant Tilemap + tileset généré) |
| `proc_maze` | scenes | Semis : labyrinthe 2D ou 3D (`levels` étages reliés par des escaliers) |
| `proc_rivers_roads` | scenes | Semis : rivières et routes |
| `proc_terrain` | scenes | Semis : terrain procédural |
| `proc_village` | scenes | Semis : village (rues, maisons basses du kit, place, jardins) sur un terrain aplani |

## Greffe (mods)

| Outil | Permission | Rôle |
|---|---|---|
| `mod_moddable_list` | read | Ce que le créateur du jeu ouvre aux mods (section [mods] du .seproj) : enabled, composants, prefabs, données, assets remplaçables, hooks, conversions totales |
| `mod_set_moddable` | scenes | Coche ou décoche la case « moddable » d'un élément : `kind` = component (nom de composant), prefab, data (scène ou table, motif `dossier/*.json` accepté), asset (asset remplaçable par chemin, motif accepté) ou hook (nom de hook Luau) |

## Greffe : création de mods

| Outil | Permission | Rôle |
|---|---|---|
| `mod_check` | read | Vérifie un mod sans lancer le jeu : manifeste, compatibilité, dépendances (graphe DOT), permissions demandées et accordées, signature, et pose de tous les mods du projet sur les assets du jeu (asset non remplaçable, donnée fermée, conflit) |
| `mod_create` | scripts | Crée un mod dans <projet>/mods/<id>/ : mod.toml (compatibilité avec le jeu), README, i18n/fr.json et, selon `kind`, un patch de données (`donnees`, sur le premier fichier moddable), un script Luau serveur (`script`) ou un dossier d'assets (`asset`) |
| `mod_publish` | scripts | Publie un mod : le signe avec la clé de l'auteur (créée au premier appel, gardée hors du mod), le vérifie (mod_check doit passer) et l'ajoute au dépôt <projet>/depot avec son journal de changements |
| `mod_test` | run | Teste un mod en une fois : il est posé sur le jeu, ses scripts serveur tournent `ticks` pas (défaut 100) sans fenêtre |
| `mod_translate` | scripts | Traduit les textes d'un mod (i18n/<langue>.json) |

## Grimper, nager, sauter, porter

| Outil | Permission | Rôle |
|---|---|---|
| `gesture_climbable` | scenes | Dit si l'on grimpe à un objet |
| `gesture_state` | read | Ce que fait le corps d'un personnage : marche, saute, grimpe, nage, plonge ; vitesse, charge portée (kg), part de l'allure gardée, buste penché, fatigue de 0 à 1, et où en est son trajet (arrivé ou bloqué, distance, secondes de nage et d'escalade) |
| `gesture_travel` | scenes | Mène un personnage à un ou plusieurs points du monde en franchissant ce qu'il rencontre, comme un joueur : il marche, nage si l'eau le porte, saute, s'agrippe, grimpe et se hisse |

## Instinct

| Outil | Permission | Rôle |
|---|---|---|
| `brain_attach` | scenes | Donne le cerveau `path` aux entités `ids` (composant Brain ; elles décident ensuite à chaque tick, avec un NavAgent pour se déplacer) |
| `brain_bench` | read | Banc d'essai de cette machine pour les mini vies : simule `npcs` mini vies (défaut 200 ; cerveau `brain` ou cerveau intégré, navigation, besoins) pendant `ticks` ticks (défaut 200) sur `threads` fils, mesure la vitesse des modèles de dialogue `petit_model` / `micro_model` (chemins .setalk, facultatifs), détecte une machine faible (cœurs, mémoire) et recommande : nombre de mini vies tenables, niveau de dialogue (petit, micro ou écrit) |
| `brain_compare` | read | Compare deux cerveaux (`a`, `b` : chemins .sebrain ; `a` peut être comparé à son propre entraînement avec `b` absent) sur les mêmes `maps` cartes jamais vues (terrain de `a`) : rapports côte à côte et gagnant (avant / après, A/B) |
| `brain_create` | scenes | Crée une mini IA Instinct (cerveau) : fichier `path` .sebrain (TOML lisible) + poids .sebrain.bin à côté, poids aléatoires reproductibles (`seed`) |
| `brain_eval` | read | Évalue un cerveau sur `maps` cartes jamais vues à l'entraînement (défaut 100) : taux de réussite, récompense moyenne, durée moyenne, temps bloqué |
| `brain_freeze` | scenes | Gèle le résultat de l'entraînement de `path` dans le cerveau : réécrit .sebrain et .sebrain.bin (quantifiés selon `precision` du cerveau, empreinte mise à jour), puis les PNJ qui le portent l'utilisent tout de suite |
| `brain_get` | read | Lit un cerveau `path` : description complète, plan des entrées (quel sens occupe quelles entrées) et des sorties, paramètres, taille des poids, entités qui l'utilisent |
| `brain_learning_reset` | run | Retour au cerveau gelé en un clic : tous les PNJ reprennent le fichier .sebrain, ce qui a été appris pendant la partie est oublié et l'apprentissage reprend de zéro s'il reste actif (le désactiver avec brain_learning_set enabled=false) |
| `brain_learning_set` | run | Règle l'apprentissage pendant la partie (désactivé par défaut) : `enabled`, `brains` (chemins .sebrain autorisés ; aucun autre n'apprend), `cpu_budget_ms` (budget moyen par tick, pause au-delà), `max_change` (écart maximal des poids au cerveau gelé, ex. 0.15), `window_s` (durée d'un essai) |
| `brain_learning_status` | read | État de l'apprentissage des mini IA Instinct pendant la partie : réglages (actif, cerveaux autorisés, budget CPU, écart maximal), pause éventuelle (budget dépassé, retour automatique), et pour chaque cerveau : fenêtres jouées, écart au cerveau gelé, satisfaction des groupes « plus » et « moins » |
| `brain_record_demo` | run | Enregistre des démonstrations (.sedemo, JSON) pour l'imitation : fait tourner le jeu `ticks` ticks (défaut 200) pendant que les entités `ids` (qui portent le cerveau `path`, mis en pause le temps de l'enregistrement) sont pilotées par un script ou le joueur ; à chaque décision, garde ce que le cerveau aurait perçu et ce qui a été fait (déplacement réel pour steer, destination du NavAgent pour move_to, vitesse du NavAgent pour speed, variables BrainVars du même nom pour choice / flag / value) |
| `brain_run` | read | Fait décider tout de suite les cerveaux des entités `ids` (toutes si absent, 50 au plus dans la réponse), sans rien modifier : renvoie pour chacune ce qu'elle perçoit (valeurs de chaque sens), les sorties brutes et la décision (destination, vitesse, choix) |
| `brain_set_actions` | scenes | Remplace les actions (sorties) du cerveau `path` |
| `brain_set_reward` | scenes | Règle l'entraînement d'un cerveau (section [training] du .sebrain) : `training` = {algorithm es\|ppo\|imitation, goals (buts dans l'ordre : noms d'entité ou [x,y,z] ; l'index du but courant est la variable « but »), goal_radius, area [x,z], obstacles [min,max], obstacle_size, players (joueurs qui se promènent), episode_s, maps, seed, generations, population, sigma, learning_rate, max_minutes, demos, threads} (seuls les champs donnés changent) |
| `brain_set_senses` | scenes | Remplace les sens (entrées) du cerveau `path` |
| `brain_status` | read | État des mini IA Instinct : cerveaux actifs, décisions au dernier tick, en attente (fréquence, niveau de détail), durée du dernier pas (ms), erreurs (cerveau refusé, cible introuvable), cerveaux chargés |
| `brain_stop` | run | Arrête l'entraînement de `path` ; le meilleur cerveau trouvé jusque-là reste disponible pour brain_eval / brain_freeze |
| `brain_train` | run | Lance l'entraînement du cerveau `path` en arrière-plan selon sa section [training] (brain_set_reward) : terrains headless accélérés, cartes générées, mêmes sens et actions qu'en jeu |
| `brain_train_status` | read | Avancement des entraînements (tous, ou celui de `path`) : état (running, done, stopped, failed), génération, courbe d'apprentissage (récompense moyenne, récompense et taux de réussite du cerveau courant), meilleur taux de réussite, accélération par rapport au temps réel, message d'erreur |
| `talk_add_lore` | scenes | Ajoute (ou remplace, même `id`) des faits du lore `facts` [{id, text}] et des quêtes `quests` [{id, title, summary}] au monde connu des PNJ (ressource TalkLore) et à la section [world] du modèle `model` (TOML réécrit, poids inchangés) |
| `talk_eval` | read | Évalue le modèle `model` sur `count` questions jamais vues (défaut 60) de sa fiche : note sur 1, intentions justes, réponses ancrées (fait du lore repris, bon prix, aveu d'ignorance), absence de contradiction (nombres et noms propres présents dans le contexte), par catégorie, avec les pires exemples |
| `talk_generate_dataset` | scenes | Écrit un jeu de données de dialogue (JSON, `out` en .json) pour le PNJ du modèle `model` : `count` échanges générés par le moteur à partir de sa fiche et de son lore (salut, identité, lore, sujet inconnu, achat, travail, accepter, insulte, au revoir), plus les `examples` écrits par l'IA [{topic, question, answer, intent: {action: aucune\|donner_quete\|vendre\|refuser, quete?, objet?}, fact?}] |
| `talk_save` | scenes | Garde la meilleure version de l'affinage de `model` : écrit .setalk (fiche, lore, historique des versions notées) et .setalk.bin (tokeniseur + poids i8, empreinte), puis les PNJ qui l'utilisent répondent avec tout de suite |
| `talk_set_persona` | scenes | Donne une fiche de dialogue IA aux PNJ `ids` (composant TalkNpc) : `model` (.setalk), `persona` = {name, role, home, traits [..], shop [{item, price}], quests [identifiants de quêtes qu'il propose], banned_words [..], max_tokens} |
| `talk_status` | read | Avancement des affinages (tous, ou celui de `model`) : itération, état, courbe de perte, note de chaque version et catégories renforcées, dernière évaluation par catégorie |
| `talk_test` | run | Fait dire `text` par le joueur `player` (entité, défaut 1) au PNJ `npc` (porteur de TalkNpc) : réponse générée et ancrée sur le monde, intention proposée et intention retenue par le serveur (ou refusée, avec la raison), temps jusqu'à la première phrase, mots par seconde |
| `talk_train` | run | Affine en arrière-plan le modèle de dialogue `model` (ou, s'il n'existe pas encore, le modèle de base `base`, ex. talk/base.setalk) sur la fiche `persona` (défaut : celle du modèle) et le lore du modèle, en `iterations` itérations (défaut 3) : génération d'exemples → entraînement (`steps` par itération) → évaluation automatique sur des tournures jamais vues → renfort des catégories ratées |

## Interface

| Outil | Permission | Rôle |
|---|---|---|
| `add_map_marker` | scenes | Montre une entité sur la minimap et la carte (composant MapMarker), et suit ses déplacements : magasin, objectif, ennemi |
| `add_world_panel` | scenes | Pose un écran d'interface dans la scène 3D : panneau, enseigne, écran d'ordinateur cliquable, nom au-dessus d'un personnage |
| `get_map_view` | read | Ce que montrent la minimap et les cartes de l'écran ouvert : point au centre, cap, portée en mètres et repères avec leur position |
| `show_subtitle` | run | Affiche un sous-titre (réplique, avec `speaker`) ou, avec `sound: true`, la légende d'un son important |
| `ui_add_minimap` | scenes | Ajoute au jeu une minimap qui suit le joueur, sans autre réglage : fond dessiné d'après la scène, flèche du joueur, repères (add_map_marker) |
| `ui_click` | run | Active un widget comme un clic / bouton A : exécute l'action d'un bouton (open:écran, back, play…) ou bascule un interrupteur / choix |
| `ui_get` | read | Valeur et description d'un widget de l'écran affiché (ou valeur mémorisée d'un écran fermé) |
| `ui_get_screen` | read | Renvoie le document JSON d'un écran .seui (pour le modifier puis le réécrire avec ui_write_screen) |
| `ui_get_theme` | read | Thème des écrans du jeu : base, couleurs changées, rayons, thèmes livrés (forge, light, midnight, parchment, arcade), noms des couleurs, et textes trop peu lisibles sur leur fond |
| `ui_import_template` | scenes | Importe un modèle d'écrans dans assets/ui/ en un appel (ex. « options » = 4 écrans d'options reliés par onglets) |
| `ui_input` | run | Envoie des entrées de manette / clavier à l'écran affiché, dans l'ordre : up, down, left, right, accept (A / Entrée), back (B / Échap) |
| `ui_list` | read | État de l'UI en jeu : écrans disponibles, pile ouverte (dernier = affiché) et widgets de l'écran affiché (identifiant, type, libellé, valeur, options, bornes, action, focus, zone [x, y, l, h] en unités virtuelles 1280 × 720) |
| `ui_list_templates` | read | Modèles d'écrans prêts à l'emploi livrés avec le moteur (menu d'options complet, graphismes avec préréglages de qualité, audio, contrôles, accessibilité) : nom, contenu, écrans créés, widgets |
| `ui_open` | run | Ouvre un écran : mode « open » (empile, défaut), « replace » (remplace le sommet), « reset » (vide la pile) ; ou mode « back » sans écran pour fermer le sommet |
| `ui_set` | run | Règle la valeur d'un widget comme le joueur : interrupteur true/false, curseur nombre (borné et arrondi au pas), choix libellé ou index, texte, emplacement {"item": "pomme", "qty": 3} |
| `ui_set_theme` | scenes | Change l'allure de tous les écrans du jeu d'un coup (assets/ui/theme.toml), visible tout de suite |
| `ui_set_transition` | scenes | Choisit comment un écran apparaît et disparaît : fade (défaut), none, slide_up, slide_down, slide_left, slide_right, zoom |
| `ui_type` | run | Écrit dans un champ de texte (`input`) de l'écran affiché, comme un joueur au clavier : `id` (défaut : le champ qui a le focus), `text` ajouté au curseur, dans toutes les écritures |
| `ui_write_screen` | scenes | Crée ou remplace un écran assets/ui/<name>.seui (JSON validé) |

## Jeu complet

| Outil | Permission | Rôle |
|---|---|---|
| `balance_game` | scenes | Équilibre l'économie d'un jeu : salaires, argent de départ, prix, récompenses des quêtes ; réglages optionnels (intervalle de paie, minutes par heure de jeu) |
| `create_game` | scenes | Une phrase → un jeu multijoueur complet dans games/<nom>/ : .seproj, niveau, PNJ employeurs, quêtes, économie équilibrée, serveur .seserver et script serveur Luau |
| `create_npc` | scenes | Ajoute un PNJ décrit en une phrase (« Malik le pêcheur », « un médecin à l'hôpital ») : métier proposé, dialogue, placé devant son lieu, salaire ajouté à l'économie, script serveur régénéré |
| `create_quest` | scenes | Ajoute une quête décrite en une phrase (« parler au pêcheur puis aller au marché ») : étapes déduites des PNJ et lieux cités, vérifiées, récompense équilibrée, script serveur régénéré |
| `generate_level` | scenes | Régénère le niveau d'un jeu (routes, bâtiments, décor) avec un autre décor ou une autre graine ; les PNJ sont replacés devant leur bâtiment |
| `get_game` | read | Détail d'un jeu généré : lieux, PNJ (métier, position, dialogue), quêtes et étapes, économie, problèmes de cohérence |
| `list_game_templates` | read | Modèles de projets (MMO, survie, RP, life, ferme), décors et métiers connus, à utiliser avec create_game |
| `list_games` | read | Jeux générés dans games/ : nom, titre, modèle, nombre de PNJ et de quêtes |

## Jeu de voiture

| Outil | Permission | Rôle |
|---|---|---|
| `race_cars` | scenes | Change les voitures, motos ou bateaux : `count` (nombre sur la grille), et pour la voiture `car` (0 = joueur, défaut ; "all" = toutes, "opponents" = adversaires) : `name`, `style`, `color` (rouge, bleu… ou #rrggbb), `handling` (facile, normale, glissante, realiste : pneus, suspension, freins, moteur, boîte et dégâts simulés), `suspension` (souple : la caisse plonge et penche davantage ; normale ; ferme : elle reste à plat), `max_speed` (km/h), `tuning` (réglages fins d'une voiture réaliste, posés sur ceux du style : {"mass": 1350, "power_kw": 300, "front_drive": 0.4, "tyre_grip": 1.1}, mêmes noms que vehicle_set_params ; null retire un réglage), `vehicle` (fichier .sevehicle des assets : la voiture réaliste reprend tous ses réglages et son modèle), `model` (.glb des assets à la place du modèle fourni, "" pour y revenir ; ses roues tournent et braquent si leurs objets s'appellent wheel_fl, wheel_fr, wheel_rl et wheel_rr), `engine` (bruit du moteur : berline, citadine, sportive, gt, muscle, rallye, police, piste, tout_terrain, camion, moto, diesel, electrique, ou un objet `{"preset": "muscle", "crackle": 0.8}` ; détail des réglages dans vehicle_sound), `tyres` (pneus qui glissent : `{"sound": 0.5, "smoke": 2, "dust": 1, "marks": 1}`, ou "auto" ; voir vehicle_tyres) |
| `race_control` | run | Conduit la partie comme un joueur : `action` start (départ), menu (retour au menu), pause, resume, autopilot (`on` : l'IA tient le volant du joueur), finish (l'IA termine la course tout de suite et rend le classement) |
| `race_create` | scenes | Une phrase → un jeu de course complet et jouable, sans code, en voiture, en moto ou en bateau : circuit ou route, relief, décor, véhicules, adversaires, menu, compteur, classement, sons, partie en réseau |
| `race_rules` | scenes | Change les règles : `title`, `mode`, `laps`, `duration` (s, poursuite), `countdown` (s), `difficulty`, `traffic` (voitures de circulation), `music` (fichier des assets, "" = aucune), `players` (places du serveur en ligne) |
| `race_scenery` | scenes | Change le paysage du jeu de course : `landscape`, `decor` (densité 0 à 1), `seed` (autre relief et autre décor), `time_of_day` (0 à 24 h), `weather`, `lights` (route éclairée ; suit l'heure sans ce réglage) |
| `race_status` | read | État du jeu de course : réglages, points de la route (index, position, largeur), véhicules, étape de la partie, classement et temps |
| `race_test_drive` | scenes | L'IA conduit le circuit seule, sans rien afficher : le tour se termine-t-il, en combien de temps, où est le passage le plus lent, a-t-elle quitté la route ? `laps` (défaut 1) |
| `race_track` | scenes | Change le tracé du jeu de course |
| `race_track_point` | scenes | Retouche un seul point de la route (voir race_status) : `action` move (déplacer : `position` [x, y, z] ou `offset` ajouté), add (insérer après `index`, au milieu du morceau suivant sauf `position`), remove |

## Jouer

| Outil | Permission | Rôle |
|---|---|---|
| `observe` | read | Ce que perçoit le personnage `id` : les entités dans un rayon `radius` (défaut 15 m), triées par distance, avec nom, position, distance, direction (« est », « nord-ouest »…), composants et données (Data) |
| `playtest_report` | scenes | Écrit le rapport d'un playtest en Markdown (`path` sous les assets, défaut reports/playtest.md ; écraser demande `confirm: true`) : `title`, `summary`, `result` (ex. « quête terminée »), `steps` (ce que l'IA a fait), `bugs` ([{"title", "severity": "bloquant\|majeur\|mineur", "steps", "expected", "actual"}]) |
| `press_action` | run | Joue comme un joueur : tient les actions d'input.toml `actions` (ex. ["move_right", "interact"]) pendant `ticks` ticks (défaut 1 ; 20 = 1 s), avec la valeur `value` (0 à 1, défaut 1), puis les relâche |
| `read_ui` | read | Lit l'interface affichée au joueur : chaque texte à l'écran (composants UiLabel) avec son rôle (objectif, dialogue…), sa position et s'il est visible |
| `record_video` | run | Filme une courte séquence : fait avancer la simulation de `ticks` en prenant `frames` images (vue `view`/`target` comme view_from) |
| `touch_play` | run | Joue avec des doigts, comme sur un téléphone, sans téléphone |
| `view_from` | read | Capture d'écran depuis un point de vue : `view: "top"` (dessus) ou `"character"` (proche du personnage `target` ; en 3D derrière et au-dessus de lui) |

## Laboratoire d'essais

| Outil | Permission | Rôle |
|---|---|---|
| `material_test` | read | Essaie une matière comme en laboratoire, par le calcul seul, sans rien poser dans la scène : `trial` tension (traction), compression, bending (flexion trois points) ou impact (choc) |
| `test_bench` | scenes | Casse une matière sur une vraie machine d'essai posée dans la scène, avec sa courbe qui se trace en direct à côté de la valeur mesurée |

## Langues et accessibilité

| Outil | Permission | Rôle |
|---|---|---|
| `get_accessibility` | read | Lit les réglages d'accessibilité par défaut du projet (assets/accessibility.toml, ou `file`) : taille du texte, contraste élevé, filtre daltonisme (none, protanopia, deuteranopia, tritanopia, grayscale ; mode correction ou simulation), sous-titres, légendes des sons, mouvement réduit |
| `list_missing_translations` | read | Ce qu'il reste à traduire, prêt pour l'IA : pour chaque langue (ou `language`), les clés manquantes avec le texte source, la note de contexte, les arguments {…} à recopier tels quels et les formes de pluriel attendues par la langue (ex. ru : .one/.few/.many/.other, ja : .other seulement) |
| `set_accessibility` | scripts | Modifie les réglages d'accessibilité par défaut du projet (assets/accessibility.toml, ou `file`) : `values` ne contient que les champs à changer, ex. {"text_scale": 1.5, "color_filter": "deuteranopia", "sound_captions": true} |
| `set_language` | run | Change la langue du jeu en cours (traductions vues par les scripts : i18n.t) |
| `set_translations` | scripts | Écrit plusieurs traductions d'un coup dans <dir>/<language>.json (créé s'il manque : `name` facultatif pour une langue livrée, sinon obligatoire) |
| `translation_coverage` | read | Rapport de couverture d'un dossier de traductions (un <langue>.json par langue) par rapport à la langue de référence (défaut « en ») : % traduit, clés manquantes, clés en trop, arguments {…} oubliés, et langues livrées par le moteur pas encore créées (fr, en, es, de, it, pt-BR, ru, pl, ja, zh-CN) |

## Liquides réels

| Outil | Permission | Rôle |
|---|---|---|
| `liquid_flow` | scenes | Crée une étendue où un liquide coule vraiment (sans `id`), ou la modifie (`id`) : il suit le terrain, contourne les maisons, passe sous les ponts, remplit les creux, déborde et inonde |
| `liquid_gate` | scenes | Crée une vanne solide et visible (sans `id`), ou la modifie (`id`) : fermée, elle retient l'eau ; levée, l'eau passe dessous avec le débit réel |
| `liquid_optics` | read | Aspect calculé d'un liquide : part de lumière reflétée selon l'angle (équations de Fresnel ; 0° = regard à la verticale) et couleur selon l'épaisseur traversée (`transmission` : ce qui passe, `glow` : ce qui est renvoyé, RGB linéaire) |
| `liquid_pour` | scenes | Verse un seau d'un coup à cet endroit, ou en retire (`liters` négatif) |
| `liquid_source` | scenes | Crée une source, un tuyau percé ou une pompe dans une étendue `liquid_flow` (sans `id`), ou la modifie (`id`) |
| `liquid_state` | read | Mesure les liquides au dernier tick : litres et hauteur de chaque couche d'une cuve, débit du tube (L/min, vitesse, nombre de Reynolds, régime), et pour chaque objet plongé la part immergée, la poussée d'Archimède et la vitesse |
| `liquid_surface` | scenes | Crée un lac, une mer, une rivière ou une nappe de n'importe quel liquide (sans `id`), ou modifie une étendue (`id`) : seuls les champs donnés changent |
| `liquid_tank` | scenes | Crée une cuve, un verre ou un aquarium rempli de vrais liquides (sans `id`), ou modifie une cuve (`id`) : seuls les champs donnés changent |
| `sea_check` | read | Vérifie une mer (`id`, sinon la première) : hauteur, période et longueur des vagues, part de mer blanche, puis `table` qui compare une bouée virtuelle de dix minutes aux lois publiées (attendu, mesuré, écart, `ok`) |
| `sea_create` | scenes | Crée une vraie mer (sans `id`), ou modifie une mer ou une étendue (`id`) : seuls les champs donnés changent |

## Lumières

| Outil | Permission | Rôle |
|---|---|---|
| `light_add` | scenes | Ajoute une lumière |
| `light_list` | read | Liste les lumières de la scène : soleil (DirectionalLight), lampes 3D (PointLight : ampoules, projecteurs, panneaux, tubes) et lumières 2D (Light2d) |
| `light_measure` | read | Luxmètre et luminancemètre de la scène 3D |
| `light_set` | scenes | Modifie la lumière de l'entité `id` : seuls les champs de `values` changent, les autres sont gardés |
| `material_set` | scenes | Modifie le matériau (Material3d) de l'entité `id` : seuls les champs de `values` changent (ex. {"roughness": 0.2, "metallic": 1}) |

## Machines, engrenages, treuils et vérins

| Outil | Permission | Rôle |
|---|---|---|
| `machine_create` | scenes | Construit une vraie machine qui marche tout de suite, d'après une phrase : « un moulin à eau qui fait tourner une scie », « un moteur électrique et un treuil », « une grue » |
| `machine_part` | scenes | Ajoute une pièce de machine |
| `machine_set` | scenes | Règle ou remplace la pièce `id` |
| `machine_snap` | scenes | Cale les pièces mal posées : rapproche ou écarte celles dont les dents ou les arbres ne se rencontrent pas tout à fait, chacune avec ce qu'elle a sur son arbre |
| `machine_state` | read | Mesure les machines et répond à « pourquoi elle ralentit ? » (`why`) : vitesse, rapport, couple ou force, limite de rupture et puissance de chaque pièce, énergie reçue, utile et perdue, pression et température de l'huile, montages impossibles avec le remède |

## Mains et objets tenus

| Outil | Permission | Rôle |
|---|---|---|
| `hand_give` | scenes | Donne l'objet tenu au personnage `to` (à moins de 1,35 m) : il le prend par un endroit libre, et l'objet change de main d'un coup chez tous les joueurs |
| `hand_lift` | scenes | Un personnage soulève un objet lourd ou encombrant à deux mains (caisse, planche, sac, meuble) |
| `hand_objects` | scenes | Crée des objets de tous les jours prêts à saisir (tasse, verre, marteau, clé, livre…), avec leur matière, leur poids et leur collision |
| `hand_push` | scenes | Pousse des deux mains à plat l'objet dynamique placé devant le personnage : `force` en newtons (250), pendant `seconds` (1) |
| `hand_put` | scenes | Pose l'objet tenu : `at` est le point du monde où arrive son origine, `yaw` son lacet (degrés, le plus commode par défaut) |
| `hand_state` | read | Ce que font les mains d'un personnage : objet tenu, prise, poids, serrage et force retenue (N), glissement, geste en cours, ordres qui attendent, derniers événements (pris, donné, glissé, impossible et pourquoi) |
| `hand_take` | scenes | Un personnage prend un objet à portée de bras (jusqu'au sol : il se baisse) |
| `hand_throw` | scenes | Lance l'objet tenu vers le point `at`, ou à la vitesse `velocity` (m/s), ou droit devant |
| `hand_turn` | scenes | Tourne sur place un objet fixe sans l'emporter : clé dans une serrure, levier, vanne, volant |

## Matériaux et effets

| Outil | Permission | Rôle |
|---|---|---|
| `check_shader` | read | Vérifie un shader de surface WGSL sans GPU |
| `effect_from_text` | scenes | Crée un effet de particules GPU à partir d'une description libre : « feu magique bleu », « grosse fumée », « étincelles », « fontaine », « explosion », « neige » |
| `layered_material_from_text` | scenes | Crée un matériau EN COUCHES à partir d'une description libre (FR ou EN), une couche par segment séparé par une virgule : « voiture rouge vernie, rouillée sur le bas, couverte de poussière », « métal, peinture verte écaillée sur les bords », « pierre, neige sur le dessus » |
| `material_from_text` | scenes | Crée un matériau à partir d'une description libre (FR ou EN) : « métal rouillé », « verre bleu », « bois foncé ciré », « lave lumineuse », « tissu rouge cartoon » |
| `set_material_layers` | scenes | Remplace la pile de couches (de bas en haut, 4 au plus) du Material3d de l'entité `id` (créé par défaut s'il manque), sans toucher au reste du matériau |
| `set_object_style` | scenes | Style de rendu PAR OBJET (Trait) : pbr, toon (cel-shading), hatching (hachures), watercolor (aquarelle), ink (encre), ps1 (rétro), painted (peinture) |
| `set_render_style` | scenes | Change le style de rendu de toute l'image : realistic, toon (aplats + contours), ps1 (basse résolution, couleurs réduites, tramage), painted (effet peinture) |
| `write_shader` | scripts | Écrit un shader de surface WGSL (`path` relatif aux assets, extension .wgsl) après vérification |

## Matériaux réels

| Outil | Permission | Rôle |
|---|---|---|
| `matter_apply` | scenes | « Mets cette caisse en chêne » : donne une matière réelle à une entité (`id`) ou à plusieurs (`ids`) et règle d'un coup son poids, son frottement, son rebond (Collider3d ou Collider), le son qui la traverse (AudioOccluder) et son aspect (Material3d d'un Model3d) |
| `matter_contact` | read | Frottement statique et dynamique, et rebond, entre deux matériaux |
| `matter_define` | scenes | Crée un matériau du projet dans `materials/<id>.semat` (texte lisible, annulable) |
| `matter_element` | read | Fiche d'un des 118 éléments du tableau périodique, par symbole (Fe), nom (fer, iron) ou numéro atomique : masse atomique, densité, état, fusion, ébullition, conductivités… Une propriété jamais mesurée est listée dans `unknown` |
| `matter_info` | read | Fiche complète d'un matériau (« acier », « chêne », « verre », « granite ») : chaque grandeur avec unité, température, marge, source et confirmation éventuelle par une seconde source ; frottement, rebond, absorption du son, couleur ; et la liste des propriétés inconnues, jamais inventées |
| `matter_list` | read | Cherche dans la bibliothèque de matériaux réels (plus de 730 : métaux, pierres, bétons, bois, verres, céramiques, plastiques, caoutchoucs, textiles, papiers, cuirs, sols, neige, glace, tissus vivants, liquides, gaz, et ceux du projet) |

## Matières (Patine)

| Outil | Permission | Rôle |
|---|---|---|
| `patine_apply` | scenes | Patine : pose une matière sur des objets 3D (Material3d.patine), à sa taille réelle : une brique garde sa taille sur un petit mur comme sur un grand |
| `patine_edit` | scenes | Patine : modifie une matière par une liste d'actions, toutes appliquées ou aucune, puis renvoie l'aperçu |
| `patine_export` | scenes | Patine : écrit une matière en .ptex, pour l'ouvrir dans Material Maker |
| `patine_from_text` | scenes | Patine : crée une matière réaliste (couleur, relief, rugosité, métal, ombres) à partir d'une phrase FR ou EN : « mur de briques mouillé », « vieux pavés moussus », « toit de tuiles enneigé », « rusty spaceship panels » |
| `patine_import` | scenes | Patine : ouvre une matière de Material Maker (.ptex) et l'enregistre en .sepatine |
| `patine_nodes` | read | Patine : catalogue des nœuds |
| `patine_preview` | read | Patine : image d'une matière |
| `patine_read` | read | Patine : contenu d'une matière : réglages simples, nœuds (type, réglages), liens, taille réelle |

## Mobile

| Outil | Permission | Rôle |
|---|---|---|
| `get_mobile_settings` | read | Ce que donnera le jeu sur téléphone : identifiant de l'application, sens de l'écran, icône, numéro de version, compteur d'images (`show_fps`), et commandes tactiles (`source` : « touch.toml », « manette » si elles sont déduites des liaisons de manette d'input.toml, « aucune » si le jeu ne reçoit que des touchers simples, comme des clics) avec leurs réglages, dont le gyroscope ; `touch.online` : commandes des parties en ligne, « moteur » si le jeu n'a pas de touch_online.toml |
| `set_mobile_settings` | scripts | Règle la section [mobile] du .seproj ; seuls les champs donnés changent |
| `set_touch_controls` | scripts | Écrit les manches, zones de visée et boutons à l'écran d'un téléphone (assets/touch.toml) |

## Monde

| Outil | Permission | Rôle |
|---|---|---|
| `action_object_add` | scenes | Pose un objet avec lequel les joueurs agissent (touche E), sans script |
| `animals_add` | scenes | Ajoute un groupe d'animaux sauvages ou d'élevage |
| `animals_check` | read | Mesure les animaux de la scène, ou d'un groupe, et compare aux valeurs publiées : Froude du passage au trot et au galop, glissement des pieds posés ; pour une nuée, voisins suivis, distance au plus proche, vitesse, collisions |
| `animals_hunt` | scenes | Tue des animaux : un animal visible (son ID), ou plusieurs d'un groupe |
| `animals_scene` | scenes | Crée des animaux depuis une phrase : espèces, nombres, humeur (craintifs, apprivoisés), lieu (à l'orée du bois, au bord de l'eau), espèce inventée par sa taille, sa masse, ses pattes et sa couleur |
| `animals_species` | read | Liste des animaux : durée de vie, petits par an, nourriture, froid supporté |
| `animals_state` | read | État d'un groupe, ou de tous : ce qu'il fait (grazes, listens, flees, hunts), nombre, petits, santé, naissances, morts, position |
| `city_generate` | scenes | Génère une ville procédurale : rues et avenues, îlots, parcelles, bâtiments assemblés depuis un kit modulaire .sekit (murs, fenêtres, portes, toits), places avec fontaine, parcs arborés, lampadaires, bancs, arbres d'alignement, lieux remarquables (Landmark, cibles des foules) et soleil |
| `crowd_alarm` | scenes | Déclenche l'alarme : chacun réagit, choisit une sortie et y va |
| `crowd_evacuate` | run | « Remplis le stade puis déclenche l'alarme » en un appel : construit le lieu (`venue` : stadium ou room) s'il n'y a ni gens ni sorties, le remplit de `people` personnes (défaut 500), sonne l'alarme et fait avancer le jeu jusqu'à ce que tout le monde soit dehors |
| `crowd_evacuation` | read | Où en est l'évacuation : temps écoulé, gens dehors, temps de sortie de la moitié, de 95 % et de tous, débit de chaque sortie, chutes, blessés, endroit le plus serré |
| `crowd_exit` | scenes | Pose une sortie au milieu d'une ouverture, ou change une sortie : largeur, ouverte, fermée (tout le monde le sait) ou bloquée (on le découvre en arrivant devant) |
| `crowd_fill` | scenes | Remplit un lieu de gens qui prennent de la place, se touchent et se poussent |
| `crowd_find_cover` | read | Cherche le meilleur abri autour d'une entité, face à des adversaires, sans la déplacer |
| `crowd_goto` | scenes | Envoie des PNJ (NavAgent) à une destination, à n'importe quel étage : `destination` [x, y, z] (y = hauteur du sol visé) |
| `crowd_group` | scenes | Fait marcher des PNJ ensemble : le premier mène, les autres l'entourent, passent en file dans un passage étroit, et il attend les retardataires |
| `crowd_join` | scenes | Envoie des PNJ faire la queue : ils prennent place dans l'ordre d'arrivée, avancent, sont servis (on_served) puis reprennent leur route |
| `crowd_leave` | scenes | Libère des PNJ : ils quittent leur file, leur groupe et leur abri, et reprennent leur allure |
| `crowd_line` | read | État d'une file : personnes dans l'ordre, celles qui arrivent, nombre de servis |
| `crowd_look_set` | scenes | Apparence d'un personnage de foule (`id`) : `seed` (nouvelle apparence tirée au sort) ou `look` {skin, top, bottom, hair : [r, g, b] sRGB 0..1, height 0,6..1,5, build 0,6..1,6} (champs absents gardés) |
| `crowd_map` | read | Carte de la foule, mètre carré par mètre carré : densité et pression, maintenant et au pire, des plus dangereux aux moins serrés |
| `crowd_plan` | read | Plan de la foule vu de dessus, en PNG : murs, sorties, personnes, et chaque mètre carré coloré selon le danger (jaune serré, orange dangereux, rouge la pression blesse) |
| `crowd_queue` | scenes | Crée une file d'attente (guichet, comptoir, arrêt de bus), ou en pose une sur une entité |
| `crowd_serve` | scenes | Sert tout de suite la personne en tête de la file |
| `crowd_set_friends` | scenes | Marque des personnages comme amis (`level` « friend », défaut) ou membres du groupe (« group ») : toujours au LOD maximal, hors budget |
| `crowd_settings_get` | read | Réglages du rendu de foule (assets/crowd.toml, valeurs par défaut s'il manque) : lod_distances [LOD1, LOD2] et impostor_distance (m, pour 1,8 m vu à 50°), hysteresis, fade_band, detailed_budget (personnages au LOD 0 hors amis), full_distance et full_budget (m et nombre de personnages proches dessinés avec le relief, la rugosité et les images complètes de leur modèle ; 0 = jamais), anim_rates (Hz par niveau, 0 = chaque image), max_distance, impostors, shadows, debug_colors (vert LOD 0, jaune LOD 1, orange LOD 2, rouge imposteur, bleu ami), enabled |
| `crowd_settings_set` | scenes | Modifie des réglages de foule : `settings` ne contient que les champs à changer (ex. {"detailed_budget": 50, "debug_colors": true}) |
| `crowd_spawn` | scenes | Fait apparaître `count` PNJ (1 à 5000) sur les rues de la ville (ou dans `min`/`max` [x, z]), qui marchent seuls à 20 Hz : `mode` « path » (A* individuel), « flow » (flow fields partagés par destination, pour les foules) ou « mixed » (moitié-moitié, défaut) |
| `crowd_spawn_test` | scenes | Crée une foule de test en grille : `count` personnages animés (défaut 1000, max 5000) du modèle `model` (défaut models/personnage_lod0.glb, LOD _lod1/_lod2 trouvés seuls), clip `clip` (défaut « marche »), espacement `spacing` m (défaut 1.7), équipements fusionnés `outfit` (défaut chapeau + sac, [] pour aucun), `friends` premiers personnages marqués amis |
| `crowd_spawn_unique` | scenes | Crée une foule de `count` personnages tous différents (défaut 1000, max 5000) qui se promènent : apparence propre à chacun (CrowdLook : teinte de peau, cheveux, couleurs du haut et du bas, taille, carrure, tirées de `seed`), tenues variées (avec ou sans chapeau, sac), boucles de promenade de vitesses différentes (certains s'arrêtent), démarche CrowdGait (clip repos / marche / course et vitesse de lecture choisis d'après le déplacement, sans glissement) |
| `crowd_stats` | read | Statistiques de la dernière image du rendu de foule : personnages soumis / hors champ, répartition par niveau [LOD0, LOD1, LOD2, imposteur], amis, rétrogradés faute de budget, appels de dessin, triangles, poses calculées sur le CPU (0 attendu : animation sur GPU), temps CPU de préparation |
| `crowd_status` | read | État de la foule : PNJ par état (moving, waiting, arrived, unreachable, idle, climbing, jumping, queuing, riding, opening), par hauteur (`by_height`), ascenseurs (étage, phase, passagers transportés) et par mode, bloqués (sans avancer depuis plus de 30 ticks), arrivées cumulées, chemins calculés / invalidés, abandons, écart entre les deux PNJ les plus proches (`closest_m`) et paires qui se chevauchent (`overlaps`), files, groupes, abris, durée du dernier pas de foule (ms), flow fields en cache, statistiques du navmesh |
| `crowd_style` | scenes | Règle la façon dont les foules s'évitent, pour tout le monde |
| `crowd_take_cover` | scenes | Met des PNJ à l'abri d'adversaires, derrière un mur, une caisse ou un talus |
| `crowd_uniqueness` | read | Compte les personnages de foule (Model3d + Animator) et combien sont uniques (apparence CrowdLook + tenue + modèle) ; liste quelques doublons s'il y en a |
| `crowd_venue` | scenes | Construit un lieu à remplir : une salle fermée (`room`) ou un stade avec ses gradins (`stadium`), sol, murs et sorties compris |
| `nav_add_obstacle` | scenes | Pose un obstacle dynamique (entité NavObstacle + barrière visible) en `position` [x, z] ou [x, y, z] : `half_extents` [x, z] (rectangle, défaut [1, 1]) ou `radius` (disque), `yaw` en degrés |
| `nav_build` | run | Construit le navmesh automatique depuis le sol et les entités NavObstacle (bâtiments, troncs, barrières) : grille marchable (rayon des agents, pente max), régions convexes, portails ; sert à A* et aux flow fields |
| `nav_door_add` | scenes | Pose une porte dans une ouverture : les PNJ l'ouvrent en arrivant, attendent qu'elle s'efface, elle se referme derrière eux |
| `nav_door_set` | scenes | Change une porte NavDoor existante (`id`) : `locked` true ou false (verrouillée, elle devient un mur pour la navigation), `open: true` l'ouvre (elle se referme ensuite seule, sauf avec `stay: true`), `open: false` la ferme |
| `nav_elevator_add` | scenes | Ajoute un ascenseur : une cabine qui dessert `stops` (hauteurs du sol en mètres, au moins 2, de bas en haut) en `position` [x, z] |
| `nav_link_add` | scenes | Relie deux endroits que la marche ne relie pas : `kind` « ladder » (échelle, barreaux visibles), « jump » (saut balistique, vers le haut, le bas ou par-dessus un vide), « climb » (paroi, arbre, corde ; `over` : hauteur du mur à passer par-dessus) ou « swim » (eau à traverser à la nage, d'une berge à l'autre) |
| `nav_path` | read | Chemin le plus court sur le navmesh de `from` à `to` ([x, z] ou [x, y, z]) : A* sur les régions puis entonnoir ; `y` choisit l'étage |
| `nav_tower_create` | scenes | Crée un immeuble à étages où les PNJ marchent vraiment : dalles, escalier, ascenseur, cloisons, portes qui s'ouvrent toutes seules, façades ouvertes |
| `plants_burn` | scenes | Brûle une plantation, en entier ou autour d'un point : certaines espèces résistent, le reste repousse aux printemps suivants |
| `plants_create` | scenes | Crée une forêt, un champ, un verger, une prairie ou un potager vivants : une seule entité, jusqu'à des millions de plantes |
| `plants_cut` | scenes | Coupe des plantes, en entier ou autour d'un point |
| `plants_extinguish` | scenes | Éteint l'incendie d'une plantation, en entier ou autour d'un point |
| `plants_harvest` | scenes | Récolte ce qui est mûr, en entier ou autour d'un point, et rend les kilos par produit |
| `plants_ignite` | scenes | Met vraiment le feu : l'incendie avance seul selon l'herbe, les feuilles mortes, l'humidité, le vent et la pente, gagne les cimes des conifères, et s'arrête devant un terrain sans plantes, l'eau, la neige ou la pluie |
| `plants_set` | scenes | Change l'arrosage, le sol, la repousse ou la distance d'affichage d'une plantation |
| `plants_sow` | scenes | Ressème une plantation à la date du jour : mêmes espèces, ou d'autres |
| `plants_species` | read | Liste des espèces : nom, taille, densité, besoins en eau, gel supporté, produit |
| `plants_state` | read | Santé d'une plantation, à jour : par espèce, nombre, taille, étape (seed, growing, flowering, ripe, leafy, autumn, bare, dry), récolte possible ; eau du sol, neige, feuilles mortes |
| `plants_water` | scenes | Arrose une plantation, en entier ou autour d'un point |
| `river_age` | scenes | Laisse passer `years` années (défaut 1000, de 1 à 100 000) sur la vallée : les méandres se déplacent et se coupent en bras morts, les cascades s'usent, les versants s'adoucissent, le delta avance |
| `river_check` | read | Mesure la rivière et la compare aux lois relevées sur de vraies rivières : longueur des méandres (10,9 fois la largeur), rayon des virages (2,7 largeurs), loi de Hack (exposant 0,50 à 0,57), pente toujours vers l'aval |
| `river_create` | scenes | Crée d'une phrase un pays traversé par une rivière, prêt à jouer, sans placer un point : « une rivière qui descend de la montagne à la mer », « un petit torrent avec trois cascades », « un fleuve de 40 m, 3 km × 3 km » |
| `river_flood` | scenes | Fait une crue sur la rivière de la scène (créée par `river_create`) : le débit monte, l'eau se trouble, déborde, emporte des berges et déplace les gués, puis tout se calme |
| `rock_check` | read | Vérifie un pays de roche : pentes, creux et rugosité comparés au relevé réel du même genre (Écrins, Grand Canyon, Namib), bassins versants (exposant de Hack : 0,385 à 0,464 dans les vraies Écrins, 0,50 à 0,57 pour une rivière moyenne), roches et couches, et blocs : combien flottent, combien bougent quand la physique les reprend pendant `seconds` (défaut 5) |
| `rock_create` | scenes | Crée d'une phrase un pays de roche où l'on marche et roule aussitôt : « falaise de calcaire sur la mer », « orgues de basalte », « éboulis sous un sommet de granite », « une vallée de montagne avec une falaise en strates », « un canyon », « des dunes » |
| `season_forecast` | read | Temps des prochains jours : températures, pluie ou neige |
| `season_set` | scenes | Fait vivre les saisons : date, climat, vitesse du temps |
| `season_skip` | scenes | Avance la date d'un coup : plantes, animaux, neige et glace rattrapent le temps passé, comme s'il s'était écoulé |
| `season_state` | read | Date, saison, temps du jour, neige au sol, glace des lacs, nombre de plantes et d'animaux |
| `season_stop` | scenes | Arrête les saisons : la scène garde sa saison actuelle, figée |
| `set_world_sounds` | scripts | Volumes des sons du monde (1 = normal, 0 = muet) : `impacts` (objets qui se cognent), `frictions` (qui glissent ou roulent), `steps` (pas des personnages), `breaks` (vitres, murs et objets qui cassent) |
| `terrain_add_cave` | scenes | Ajoute une grotte : tunnel de rayon `radius` m le long des points [x, y, z] (entrée d'abord, l'entrée est percée dans le maillage du terrain), ou placée automatiquement dans la pente la plus raide autour de `near` [x, z] et longue de `length` m |
| `terrain_add_spline` | scenes | Ajoute une route (`kind: road` : aplatit le sol en pente douce et peint la couche road) ou une rivière (`kind: river` : creuse un lit de `depth` m qui descend toujours, rempli d'eau au rendu) suivant une courbe Catmull-Rom passant par les points [x, z] |
| `terrain_bake` | scenes | Cuit le terrain pour l'affichage : morceaux .glb de `chunk_size` m (défaut 256) avec texture des couches embarquée (`texture_size` px, défaut 256) et `lods` niveaux de détail (défaut 3), plan d'eau et tubes des grottes, dans `out_dir` (défaut terrains/<nom>_baked) |
| `terrain_create` | scenes | Crée un terrain (.seterrain + PNG des hauteurs 16 bits et des poids de couches) depuis une `description` en texte libre français ou anglais (« vallée verte traversée par une rivière, lac au centre, montagnes enneigées au nord, route ouest-est, grotte dans la falaise, 2 km × 2 km ») OU depuis une `recipe` JSON : {"size": [2000, 2000], "resolution": 2, "seed": 1, "base_height": 20, "roughness": 8, "water_level": 0, "features": [{"type": "mountain", "center": [0, -700], "radius": 400, "height": 350, "snow": true, "sharpness": 0.6}, {"type": "lake", "center": [0, 0], "radius": 150, "depth": 10}, {"type": "river", "points": [[0, -900], [0, 900]], "width": 14, "depth": 3}, {"type": "road", "points": [[-990, 300], [990, 300]], "width": 8}, {"type": "cave", "near": [0, -400], "radius": 6, "length": 120}]} (types : mountain, hill, plateau, valley, lake, island, coast, plain, river, road, cave) |
| `terrain_height_at` | read | Pour chaque point [x, z] : hauteur du sol (m), normale, pente (°), couche dominante, surface de l'eau au-dessus (lac, rivière, mer), trou (entrée de grotte), sol/plafond d'un tunnel de grotte à cette verticale, et si le point est dans le terrain |
| `terrain_info` | read | Résumé d'un terrain : taille, résolution, altitudes min/max, niveau de l'eau, part immergée, ligne de neige, couches, routes, rivières, grottes, recette d'origine |
| `terrain_paint` | scenes | Peint une couche de texture (grass, rock, sand, dirt, snow, road) dans un disque de `radius` m autour de chaque point [x, z], force `strength` 0-1 |
| `terrain_sculpt` | scenes | Sculpte la heightmap avec un pinceau appliqué en chaque point [x, z] : `kind` raise (relever de `strength` m), lower (abaisser), smooth (lisser, strength 0-1), flatten (aplatir vers `target` m ou la hauteur du premier point, strength 0-1), noise (bosses de ± strength m, taille `scale` m, graine `seed`) |
| `trees_change` | scenes | Change un arbre déjà posé : une nouvelle phrase, ou seulement ce qui est donné (saison, neige, âge…) |
| `trees_fell` | scenes | Abat un arbre d'un coup : entaille, chute et souche |
| `trees_forest` | scenes | Plante une forêt décorative, jusqu'à des millions d'arbres : un champ par phrase, chacun avec plusieurs arbres différents |
| `trees_grow` | scenes | Fait pousser un arbre à partir d'une phrase, en français ou en anglais : « un vieux sapin enneigé », « a windswept young oak in autumn » |
| `trees_saw` | scenes | Débite un arbre couché : une bûche par appel, ou tout le tronc avec `all` |
| `trees_shake` | scenes | Secoue un arbre : la neige de ses branches tombe |
| `trees_species` | read | Espèces connues, avec leur taille publiée à trois âges et la source |
| `trees_state` | read | Un arbre en détail : espèce, âge, hauteur, tronc, stade (standing, falling, lying, stump, log), part déjà coupée, bois, temps avant la repousse |
| `trees_strike` | scenes | Un coup de hache |
| `vegetation_brush` | scenes | Pinceau de végétation sur le disque `center` [x, z] / `radius` (m) |
| `vegetation_scatter` | scenes | Placement procédural de végétation dans le rectangle `min` [x, z] – `max` [x, z] : échantillonnage de Poisson (espacement par espèce), mélange pondéré d'espèces filtrées par pente et altitude, à distance `clearance` des routes, trottoirs, places et obstacles |
| `world_add_interior` | scenes | Ajoute à une carte un intérieur (maison, magasin) lié à une porte : copie la scène `scene` (.sescene relative aux assets, coordonnées de l'intérieur) dans interiors/<name>.sescene à côté du .seworld et le déclare dans le .seworld |
| `world_create_instance` | scenes | Crée une instance (copie isolée : donjon, appartement) du modèle `template` déclaré par la carte `map` (instance_templates du .seworld) |
| `world_list_maps` | read | Liste les cartes ouvertes sur ce serveur (ID, nom, fichier, taille en m, côté de tuile, tuiles, entités, intérieurs, modèles d'instance, instances ouvertes) et les fichiers .seworld trouvés dans les assets (dossier worlds/) |
| `world_open_map` | scenes | Ouvre une carte streamée (.seworld relatif aux assets) dans le streamer de monde : ses tuiles se chargeront en arrière-plan autour des sources (world_set_source) |
| `world_partition` | scenes | Découpe une grande scène (.sescene) en carte streamée : écrit `<out_dir>/<name>.seworld` (JSON versionné : grille, intérieurs, modèles d'instance) et un fichier .sescene par tuile non vide (tiles/x_z.sescene), plus global.sescene pour les entités sans position |
| `world_set_source` | scenes | Place (ou crée) une source de streaming nommée — joueur, caméra, test de l'IA — : les tuiles autour d'elle sont chargées, celles devant elle préchargées selon sa vitesse |
| `world_sound_check` | read | Vérifie les sons du monde par la mesure, sans écouter et sans toucher au jeu |
| `world_sounds` | read | Sons du monde du jeu en cours : derniers chocs, pas et casses (matières, vitesse, niveau en dB à 1 m, objet qui l'a fait), frottements qui durent, volumes en place |
| `world_status` | read | État du streaming : cartes, espaces (carte + instance) avec tuiles chargées / en lecture / en création / en déchargement, intérieurs chargés, sources (position, vitesse), entités chargées et plafond, coût du fil principal (dernière image, p99, max en ms), « trous » (images où la tuile sous une source manquait), erreurs |

## Monde modifiable

| Outil | Permission | Rôle |
|---|---|---|
| `build_place` | scenes | Pose une pièce de construction sur la grille de 3 m (niveaux de 3 m) |
| `build_remove` | scenes | Démolit une pièce (`uid`, voir building_list) |
| `building_list` | read | Liste les objets du monde modifiable (uid, nature, composants) : pièces, meubles, sol creusé, plantes, arbres, propriétés, clés |
| `furniture_place` | scenes | Pose un meuble (`kind` : bed, table, chair, chest, lamp, shelf, sofa) à `position` [x, y, z] en mètres (`y` choisit le niveau), `rotation` en degrés |
| `ground_dig` | scenes | Creuse (`depth` > 0) ou remblaie (`depth` < 0) le sol en (x, z) sur un rayon `radius` (m), profil en cloche |
| `key_give` | scenes | Donne au joueur `to` une clé de la porte `door` (uid) : il pourra l'ouvrir même verrouillée |
| `plant_harvest` | scenes | Récolte une plante mûre (`uid`) ; refus avec le temps restant si elle ne l'est pas |
| `plant_seed` | scenes | Sème une graine (`species` : radis, carotte, ble) en (x, z) |
| `property_add_roommate` | scenes | Ajoute (ou met à jour) un colocataire `name` à une propriété, avec ses droits `rights` {build, furnish, open} (tous vrais par défaut) |
| `property_create` | scenes | Crée une parcelle (serveur uniquement) : cases [x, z] de `min` à `max` inclus, `owner` facultatif |
| `property_set_owner` | scenes | Change le propriétaire d'une propriété (`property` = uid ; `owner` absent ou vide = la libérer) |
| `tree_chop` | scenes | Donne un coup de hache à un arbre (`uid`) : dégâts fixés par le serveur ; à 0 PV il devient une souche qui repousse après un temps |
| `tree_spawn` | scenes | Plante un arbre adulte (`species` : oak, beech, birch, maple, pine, spruce, fir, apple, palm) en (x, z) |

## Personnages

| Outil | Permission | Rôle |
|---|---|---|
| `character_create` | scenes | Crée un personnage (entité avec Character + Transform3d) |
| `character_list_parts` | read | Liste les pièces de personnage par emplacement (corps, tete, yeux obligatoires ; cheveux, haut, bas, chaussures, chapeau, cape), leurs blend shapes, les clés de couleur et les bornes des proportions |
| `character_portrait` | read | Portrait d'un personnage (`id` d'une entité ou `path` d'un .secharacter), dessiné par le jeu et par l'image de référence qui suit la lumière sans raccourci |
| `character_preview` | read | Image PNG d'un personnage seul, de face (`id` d'une entité ou `path` d'un .secharacter), pour vérifier le résultat |
| `character_randomize` | scenes | Tire au hasard un personnage existant avec `seed` |
| `character_save` | scenes | Sauvegarde un personnage dans un fichier .secharacter (JSON versionné, relatif aux assets, ex. "characters/pnj/alix.secharacter") |
| `character_set` | scenes | Modifie un personnage par fusion partielle : `changes` = {"parts": {"cheveux": "cheveux_longs", "chapeau": null}, "colors": {"haut": "#aa3322"}, "morphs": {"sourire": 0.8}, "proportions": {"taille": 1.1}, "name": "…"} (`null` retire) |
| `cloth_attach` | scenes | Simule en tissu un habit du modèle de catalogue, déjà porté (pour de vrais vêtements taillés sur le corps : `clothes_dress`) (NeDO sur GPU si des poids sont présents, sinon solveur classique ; purement visuel, calculé par chaque client) |
| `cloth_set_params` | scenes | Règle le tissu d'un personnage (après cloth_attach) : `iterations` (1-50), `solver`, `density` (kg/m²), `stretch` (N/m), `bend`, `pin_height` (m attachés sous le haut du vêtement), `enabled` |

## Personnages réalistes

| Outil | Permission | Rôle |
|---|---|---|
| `figure_create` | scenes | Crée un personnage réaliste (entité Figure + Character + Transform3d) |
| `figure_lods` | read | Niveaux de détail automatiques d'une Figure (`id` ou `path` .sefigure) : distance, triangles, mèches de cheveux, cartes, carte de peau, yeux, dents ; avec `skin_map: true`, renvoie aussi la carte de détail de la peau en PNG (R pores, G rides, B taches, A maquillage), côté `size` (défaut 256) |
| `figure_save` | scenes | Sauvegarde la Figure d'une entité dans un fichier .sefigure (JSON lisible) relatif aux assets |
| `figure_set` | scenes | Modifie une Figure par un objet partiel `patch` fusionné (ex. {"body": {"poids": 0.4}, "face": {"blend": {"anguleux": 1}}, "skin": {"rides": 0.8}, "hair": {"style": "boucle"}} ; null retire une clé) |

## Physique

| Outil | Permission | Rôle |
|---|---|---|
| `collider_fit` | scenes | Donne à une entité une forme de collision tirée de son modèle 3D (.glb) |
| `joint_create` | scenes | Relie une entité à une autre, ou au monde : `hinge` (charnière : porte, roue, levier), `slider` (glissière : tiroir, piston, ascenseur), `ball` (rotule), `spring` (ressort), `rope` (corde, câble, treuil), `fixed` (soudure, accrocher une charge) |
| `joint_list` | read | Articulations d'une entité, ou de toute la scène sans `id`, avec leurs réglages et leur état : angle (°), déplacement ou longueur (m), force transmise (N), écart (m, proche de zéro si l'articulation tient bien) |
| `joint_remove` | scenes | Enlève une articulation (`index`), ou toutes celles que porte l'entité : décrocher une charge, casser un gond |
| `joint_set` | scenes | Règle une articulation existante, même en jeu : seuls les champs donnés changent, `null` en enlève un |
| `mechanism_create` | scenes | Crée un mécanisme qui marche tout de suite |
| `physics_load` | read | Mesure ce que cette machine peut simuler : `bodies` caisses dont `active` brassées sans arrêt (les autres dorment en piles), sur un seul fil puis sur plusieurs, avec les réglages du projet |
| `physics_raycast` | read | Lance un rayon dans le monde physique 3D (terrain, bâtiments, personnages, véhicules, ragdolls, objets) de `from` vers `to`, ou dans la direction `dir` sur `max_distance` mètres (1000 par défaut) |
| `physics_reference` | read | Banc de physique de référence : simule des scènes dont le résultat est connu par la formule (chute, pendule, rebond, plan incliné, choc, pile de 10 caisses pendant 60 s, corps articulé) avec le moteur et les réglages du projet, puis compare |
| `physics_show` | read | Dessine les formes de collision par-dessus les modèles, ou les cache (touche F9 en jeu et dans l'éditeur) : bleu le décor, orange les véhicules, vert ce qui bouge, violet les zones traversables, rouge les glissières et obstacles d'une course |
| `physics_sweep` | read | Déplace une forme de `from` à `to` dans le monde physique 3D et renvoie le premier contact : part du trajet parcourue (0 à 1), position atteinte, point, normale, couche et entité ; `hit: null` si le passage est libre |
| `physics_trials` | read | Vérifie la physique du moteur : rejoue dix essais de référence (chute dans le vide et dans l'air, rebonds, saut sur quatre mondes, frottement, pente et inertie, tir freiné par l'air, choc contre un mur de caisses, flottaison, décollage, décrochage) et les compare image par image |
| `physics_world` | read | État du monde physique 3D commun : nombre de corps (dont éveillés), morceaux de décor fixe (terrain, ville), sous-pas par tick, temps de calcul, fils employés, entités ignorées avec la raison et fichiers de terrain illisibles |

## Pixel art

| Outil | Permission | Rôle |
|---|---|---|
| `anim_add_frame` | scenes | Ajoute une frame à la position `at` (défaut : à la fin), copie de la frame `copy_from` ou transparente, avec `duration_ms` (défaut 100) |
| `anim_generate` | scenes | Définit les clips d'animation (`clips` : [{"name":"idle","from":0,"to":3,"looping":true}], facultatif) et régénère la spritesheet .png + le .seanim du sprite |
| `anim_remove_frame` | scenes | Supprime la frame `frame` (indice) ; demande `confirm: true` |
| `anim_set_timing` | scenes | Règle la durée des frames en millisecondes : `duration_ms` pour toutes (ou pour `frame` seule), ou `durations` : une valeur par frame |
| `sprite_add_layer` | scenes | Ajoute un calque (`name`, défaut « calque N ») au-dessus des autres, transparent sur toutes les frames |
| `sprite_bake_style` | scenes | Applique des options pixel art à une image PNG et écrit le résultat dans `output` : `palette_swap` {"#rrggbb": "#rrggbb"}, `rotsprite_degrees` (rotation RotSprite nette, sans flou), `outline` (couleur du contour d'1 pixel) |
| `sprite_create` | scenes | Crée un sprite pixel art .sesprite (calques, frames) et exporte aussitôt sa spritesheet .png + .seanim à côté |
| `sprite_draw` | scenes | Dessine sur un calque d'une frame (`frame`, `layer` : indices, défaut 0) |
| `sprite_normal_map` | scenes | Génère la normal map d'une image PNG (relief tiré de la luminosité ; `strength` 0.5 à 8, défaut 2) et l'écrit dans `output` (défaut : <image>_normal.png) |
| `sprite_preview` | read | Image PNG du sprite pour vérifier le dessin : toutes les frames côte à côte (ou `frame`), agrandies `scale` fois (défaut : environ 256 px de haut), sur un damier |
| `sprite_recolor` | scenes | Remplace une couleur par une autre (`from`, `to`), dans tout le sprite ou seulement `frame` et/ou `layer` |
| `sprite_remove_layer` | scenes | Supprime le calque `layer` (indice) sur toutes les frames ; demande `confirm: true` |
| `sprite_set_layer` | scenes | Règle un calque (`layer`, indice) : `name` (renommer), `visible` (masquer/afficher), `opacity` (0 à 255) |

## Plateformes et Steam

| Outil | Permission | Rôle |
|---|---|---|
| `deck_check` | read | Vérifie qu'un jeu est jouable au Steam Deck (manette seule) : chaque action d'input.toml doit avoir une liaison manette (Pad: ou PadAxis:), les actions de menu (ui_*) et pause sont attendues |
| `platform_info` | read | Appareil détecté (système, Steam Deck, SteamOS, raison), profil conseillé (fenêtre 1280×800 et plein écran sur Deck, échelle minimale du texte, manette d'abord, préréglage de rendu, limite d'i/s), état Steam (actif ou raison du mode local) et plateformes de build (windows, linux, macos, steamdeck, android ; iOS et consoles non pris en charge) |
| `steam_friends` | read | Amis Steam : pseudo, identifiant, état (online, away…), joue à ce jeu ou non |
| `steam_leaderboard` | read | Classement `board` (copie locale), du meilleur au moins bon, `max` entrées (défaut 10) |
| `steam_set_presence` | run | Présence enrichie Steam (ce que voient les amis) : pose `value` sur `key`, ou retire la clé sans `value` |
| `steam_set_stat` | run | Statistique Steam entière (déclarée dans Steamworks avec Steam actif) : `value` la fixe, `add` l'augmente (ex. parties_jouees +1) |
| `steam_submit_score` | run | Envoie un score au classement `board` (créé s'il manque ; plus grand = meilleur, le meilleur score du joueur est gardé) |

## Pluie et orages

| Outil | Permission | Rôle |
|---|---|---|
| `make_it_rain` | scenes | Fait pleuvoir, sans rien d'autre à régler : le tonnerre au loin, le vent qui se lève, la pluie, les flaques, les vitres mouillées, puis le ciel qui se dégage et la route qui sèche |
| `rain_trial` | read | Essai de pluie mesuré, sans rien changer à la scène : arrose le décor autour de `x`, `z` (sinon la caméra ou la première voiture) à `mm_h` (10 par défaut) pendant `minutes` (10), puis le laisse sécher `dry_minutes` (60) |

## Prefabs

| Outil | Permission | Rôle |
|---|---|---|
| `prefab_apply` | scenes | Reporte dans le prefab ce qu'un objet posé a de différent (changements, objets ajoutés dedans, parties effacées) : tous les autres objets posés suivent |
| `prefab_assemble` | scenes | Crée un objet prêt à poser : un seul fichier .seprefab qui relie un modèle 3D (.glb) ou une image, un ou plusieurs scripts, un son, une lampe, une collision, une zone et des valeurs |
| `prefab_create` | scenes | Crée un prefab .seprefab |
| `prefab_detach` | scenes | Coupe le lien entre un objet posé et son prefab : il reste tel quel dans la scène et ne suit plus les changements |
| `prefab_edit` | scenes | Change un prefab, et du même coup tous les objets déjà posés, dans la scène ouverte et dans les autres scènes du projet ; ce qui a été changé à la main sur un objet y reste |
| `prefab_info` | read | Sans argument : les prefabs du projet, leur rôle et combien d'objets posés les utilisent |
| `prefab_instantiate` | scenes | Pose un prefab dans la scène, en une seule annulation : le modèle, ses scripts, ses sons, ses lumières et ses collisions arrivent ensemble |
| `prefab_revert` | scenes | Rend un objet posé identique à son prefab : changements faits à la main perdus, parties effacées recréées |
| `prefab_set` | scenes | Change les réglages d'un seul objet posé, par leur nom : {"id": 12, "settings": {"vitesse": 45}} |
| `prefab_variant` | scenes | Crée une variante d'un prefab : `base` (prefab d'origine), `overrides` par nom d'entité ({"toit": {"Sprite": {"color": [1,0,0,1]}}} ; null retire un composant ; noms imbriqués « porte/poignee »), `entities` à ajouter |

## Projets et exemples

| Outil | Permission | Rôle |
|---|---|---|
| `create_project` | scenes | Crée un projet de jeu à partir d'un modèle et l'ouvre dans l'éditeur, comme « Créer le projet » |
| `create_scene` | scenes | Crée une scène vide `scenes/<name>.sescene` dans le projet et l'ouvre, comme Fichier > Nouvelle scène… |
| `list_examples` | read | Exemples livrés avec le moteur, à ouvrir avec open_example : `id`, nom, description |
| `list_project_templates` | read | Modèles de jeu disponibles pour create_project : `id`, titre, description, scène de départ, fichiers |
| `list_projects` | read | Projet ouvert (nom, dossier, scène de départ, multijoueur ou non) et projets récents (nom, dossier) |
| `open_example` | scenes | Copie un exemple du moteur dans `folder` (défaut Documents/SimpleEngine) et ouvre la copie |
| `open_project` | scenes | Ouvre un projet existant à la place du projet actuel |
| `read_console` | read | Dernières lignes de la console de l'éditeur (moteur, scripts, build, serveur et joueurs de play_multiplayer) |
| `reports_status` | read | Rapports envoyés à l'équipe du moteur : état des deux choix de la personne, `crashes` (plantages et journaux) et `usage` (statistiques d'usage), tous deux refusés par défaut, durée de conservation, et `preview` : le contenu exact qui partirait |
| `run_built_game` | run | Lance sur cet ordinateur le jeu produit par le dernier build_game réussi de la session |
| `search_help` | read | Cherche dans l'aide de l'éditeur, avec des mots simples (« éclairer », « jouer à plusieurs ») |
| `set_start_scene` | scenes | Choisit la scène sur laquelle le jeu démarre (ligne start_scene du .seproj) |
| `tutorial_skip` | scenes | Passe l'étape en cours du tutoriel sans la faire |
| `tutorial_start` | scenes | Commence le tutoriel interactif de l'éditeur (premier objet, premier script, premier build) dans un nouveau projet |
| `tutorial_status` | read | Étape en cours du tutoriel : numéro, titre, consigne, projet ; ou s'il peut être repris |
| `tutorial_stop` | scenes | Quitte le tutoriel |

## Publier

| Outil | Permission | Rôle |
|---|---|---|
| `publish_export` | run | Écrit dans dist/page le même jeu, prêt à déposer chez n'importe quel hébergeur de pages, sans service ni compte |
| `publish_game` | run | Envoie le jeu préparé par publish_prepare |
| `publish_page` | scenes | Page du jeu publié : titre, présentation, âge, commandes et image, proposés d'après le projet |
| `publish_prepare` | run | Prépare la publication : emballe le jeu, le lance pour de vrai quelques secondes et cherche ce qui empêcherait d'y jouer (fichier absent, erreur de script, taille, licences, accessibilité) |
| `publish_remove` | run | Retire le jeu de son service, avec toutes ses versions : son lien ne répond plus |
| `publish_status` | read | Où en est la publication : vérification et problèmes trouvés, demande en attente du oui, envoi, lien du jeu |
| `publish_version` | run | Remet en ligne une version précédente du jeu, au même lien |
| `publish_visibility` | run | Change qui peut trouver le jeu publié |

## Qualité du rendu

| Outil | Permission | Rôle |
|---|---|---|
| `auto_tune` | run | « Fais tourner mon jeu à 60 images par seconde » : essaie chaque réglage de rendu sur les scènes du jeu et la machine présente, mesure son temps et l'écart à l'image ultra (à l'arrêt et en mouvement), et garde pour cette machine la plus belle image qui tient `fps` (défaut 60) |
| `auto_tune_status` | read | Réglage automatique : `running` (scène, part faite de 0 à 1, réglages mesurés), puis `report` : pour chaque scène, si la cadence est tenue (`holds`), `fps` et `frame_ms` mesurés, `gap_to_ultra` (0 : la même image ; moins de 0.01 : à peine visible), les mesures des quatre préréglages, les réglages choisis et `why`, l'explication en clair à redire à l'utilisateur |
| `auto_tune_stop` | run | Arrête le réglage automatique en cours ; les scènes déjà réglées le restent |
| `compare_with_reference` | run | Vérifie que la lumière d'une scène 3D est juste : rend la même vue en temps réel et en image de référence (path tracing), à la même exposition, et mesure l'écart |
| `get_hdr_output` | read | État de la sortie HDR de la fenêtre : active ou non et pourquoi, blanc de l'interface et pointe en cd/m², marge des hautes lumières (multiple du blanc), pointe annoncée par l'écran, réglage de la scène |
| `get_render_capabilities` | read | Dit ce que le GPU sait faire : nom, ray tracing matériel (ombres RT, path tracing) ou la raison de son absence, agrandisseurs disponibles, et le réglage de qualité actuel (AdvancedRendering) |
| `screenshot_path_traced` | run | Image de référence PNG, calculée en path tracing complet (rebonds, textures, verre, lampes, objets lumineux, ciel) : mêmes paramètres que screenshot (`width`, `height`, `eye`, `look_at`) plus `samples` (1-4096, défaut 64 ; plus = moins de grain) et `bounces` (0-32, défaut 32 ; moins = trop sombre dans une pièce claire) |
| `set_frame_pacing` | scenes | Rythme des images à l'écran : `fps_limit` (0 = aucune limite, sinon 10-1000 ; limiteur à échéances fixes, sans rafale), `present` vsync (pas de déchirure), fast (mailbox : pas de déchirure, moins de latence ; repli vsync) ou immediate (latence minimale, déchirure possible ; repli fast puis vsync), `frame_latency` 1-3 (images en attente d'affichage : 1 = latence minimale, 2 = défaut, 3 = débit maximal), `render_thread` (défaut true : pendant un tick long, le rendu continue sur son propre fil avec des images interpolées ; false : tout sur un fil), `created_frames` (défaut false : ajoute une image calculée entre deux vraies, à partir du mouvement ; plus fluide sur un écran rapide, mais l'image suit la souris avec jusqu'à une image de retard en plus ; 3D en vue unique ; active seulement si l'écran a la place de deux images par vraie image, ex. 60 FPS sur 144 Hz ; jamais comptée dans les FPS) |
| `set_hdr_output` | scenes | Sortie HDR de la fenêtre du jeu : hautes lumières plus fortes que le blanc sur un écran HDR ; l'interface et les tons moyens ne changent pas |
| `set_raytracing` | scenes | Mode de ray tracing matériel : `auto` (le préréglage décide : high/ultra = tout en RT si le GPU le permet), `off` (rendu classique), `shadows` (ombres seulement), `full` (ombres douces + reflets + occlusion, débruités), `path_tracing` (image entière path tracée, référence très lourde) |
| `set_upscaling` | scenes | Règle l'agrandissement : `upscaler` temporal (TAAU maison, le plus fidèle, active la TAA), fsr (AMD FSR 1), bilinear ou off ; `render_scale` 0.25-1 (0.67 qualité, 0.5 performance) ; `sharpness` 0-1 ; `target_fps` > 0 active la résolution dynamique (échelle ajustée entre `min_scale` et 1) |

## Rendu

| Outil | Permission | Rôle |
|---|---|---|
| `apply_color_look` | scenes | Donne une ambiance de couleurs à toute l'image 3D en un appel : neutral (retire l'étalonnage), cinema (ombres bleutées, hautes lumières chaudes), warm (fin de journée), cold (hiver), vivid (couleurs franches), noir (noir et blanc contrasté), night (nuit américaine), vintage (film ancien), horror (terne et verdâtre) |
| `get_lueur` | read | État de Lueur (éclairage global dynamique) après la dernière image : actif ou non, rayons « matériel » (RT, TLAS) ou « logiciel » (champ de distance) et pourquoi, volumes (origine, taille d'un voxel), sondes, rayons par image, reconstructions du champ, réglages effectifs et surcharge de la scène |
| `get_myriade` | read | État de Myriade (milliers de lumières ombrées) après la dernière image : lumières reçues, rangées en grappes, visibles, ombrées par cubemap (4 au plus) ou par lancer de rayons, rayons par pixel, tirage au sort (avec TAA), grappes utilisées et pleines, réglages effectifs et surcharge de la scène |
| `get_ray_tracing` | read | État du ray tracing matériel après la dernière image : GPU compatible ou non et pourquoi, effets réellement tracés (ombres, reflets, occlusion, path tracing), débruitage, taille tracée, instances de la TLAS, échantillons du path tracing, replis utilisés (carte d'ombre, SSAO, SSR), réglages effectifs et surcharge de la scène |
| `get_render_profile` | read | Profil de la dernière image 3D (Tamis) : temps CPU de préparation, temps GPU par passe (ombres, sondes, Lueur, pré-passe et occlusion Hi-Z, scène, transparents, post-traitement ; si le GPU fournit des horodatages), objets reçus, dessinés par la caméra, écartés hors champ, trop petits ou cachés derrière d'autres objets (occlusion Hi-Z), dessinés avec un niveau de détail simplifié, dessinés et écartés dans les ombres et les sondes, appels de dessin et triangles, mémoire vidéo des modèles (budget, occupation, déchargés, en attente), palier de qualité automatique et la cadence à l'écran (FPS, médiane, 95ᵉ et 99ᵉ centiles, saccades, mode de présentation ; fenêtre seulement) |
| `get_render_settings` | read | Réglages de rendu 3D (HDR, post-traitement) : préréglage et surcharges de la scène (composant RenderSettings), réglages effectifs complets appliqués à la dernière image, GPU détecté et préréglage conseillé |
| `inspect_model` | read | Décrit un modèle 3D .glb (chemin relatif au dossier assets) : taille en mètres, maillages, matériaux (`material_details` : cartes affichées parmi couleur, relief, rugosité et métal, occlusion, émission ; vernis, transmission, découpe ; `hollow` : vrai creux, en part du côté de l'image), couleurs de sommets, os et animations (noms et durées, à utiliser dans le composant Animator) |
| `lights_add` | scenes | Ajoute des lampes en une commande annulable (jusqu'à 4096) : une entité par lumière avec Transform3d + PointLight |
| `model_relief` | scenes | Donne un vrai creux à une matière d'un modèle 3D .glb : vus de près, les joints d'un mur, les fentes d'une écorce ou les trous d'un sol s'enfoncent et se font de l'ombre, sans polygone de plus |
| `set_render_effect` | scenes | Règle un effet de rendu par-dessus le préréglage : lumière et exposition (light_scale, exposure, tonemap), ombres (shadows, contact_shadows, ssao), lumière indirecte (lueur, gi, myriade), reflets (ssr, reflections, ray_tracing), couleurs (color_grading ; ambiances toutes prêtes : apply_color_look), effets d'objectif (bloom, vignette, grain, depth_of_field, motion_blur…), netteté (anti_aliasing, msaa, render_scale, sharpen), vitesse (culling, streaming, budget, cadence), ciel, transparence, relief |
| `set_render_quality` | scenes | Choisit le préréglage de qualité du rendu : "auto" (selon le GPU : iGPU → low, GPU dédié → high), "low", "medium", "high", "ultra" |

## Ressources

| Outil | Permission | Rôle |
|---|---|---|
| `create_resource` | scripts | Crée une ressource vide (dossiers server/, client/, shared/ + manifeste .seres), arrêtée |
| `list_resources` | read | Liste les ressources du jeu (façon FiveM : dossier resources/<nom>/ avec <nom>.seres, server/, client/, shared/) : état (started, stopped, broken), version, dépendances, scripts globaux et scripts d'entité, nombre de redémarrages, dernière erreur |
| `push_assets` | scenes | Publie les assets modifiés (PNG, OGG…) vers les clients connectés : recalcule le manifeste (hash par fichier) du dossier assets, et les clients téléchargent en arrière-plan ce qui a changé puis l'affichent sans redémarrer |
| `restart_resource` | scripts | Recharge une ressource à chaud (niveau 1) : relit son manifeste, recompile ses scripts serveur/partagés, rappelle on_start() des scripts globaux et envoie ses scripts client/partagés aux clients connectés, sans déconnexion ni perte d'état (l'état vit dans l'ECS) |
| `start_resource` | scripts | Démarre une ressource et ses dépendances arrêtées |
| `stop_resource` | scripts | Arrête une ressource (et celles qui en dépendent) : ses scripts sont déchargés |

## Sable, neige et boue

| Outil | Permission | Rôle |
|---|---|---|
| `loose_ground` | scenes | Pose une étendue de sable, de neige ou de boue où l'on s'enfonce vraiment (sans `id`), ou la modifie (`id`) : roues, pieds et objets y laissent leur trace, les talus s'éboulent, une voiture s'enlise dans la neige profonde |
| `loose_shape` | scenes | Façonne un sol meuble à cet endroit |
| `loose_state` | read | Mesure les sables, neiges et boues : masse (kg, elle ne change que si on en verse ou en retire), surface couverte, point le plus haut et le plus bas, empreinte la plus profonde (`deepest_print`, m), `moving` tant que la matière glisse |
| `soil_bench` | scenes | Pose dans la scène un bac où un essai de sable, de neige ou de boue se rejoue en vrais grains (sans `id`), ou change ce banc (`id`) |
| `soil_trial` | read | Calcule un essai de sable, de neige ou de boue en vrais grains, sans rien poser dans la scène, et le compare aux lois et aux mesures publiées |
| `soil_walk` | run | Fait marcher un personnage (`CharacterController`) dans le sable, la neige ou la boue et rend la force du sol |

## Scène

| Outil | Permission | Rôle |
|---|---|---|
| `attach_entity` | scenes | Attache une entité à une autre : `id` suit alors `parent` (roue → voiture, phare → voiture, chapeau → personnage) |
| `create_entity` | scenes | Crée une entité |
| `delete_entity` | scenes | Supprime une entité et toutes celles qui lui sont attachées |
| `describe_component` | read | Explique un composant `name` : rôle, champs acceptés et valeur de départ à donner à create_entity ou set_component |
| `detach_entity` | scenes | Détache une entité de son parent ; elle reste où elle est dans le monde |
| `get_component` | read | Lit un composant d'une entité, ou tous ses composants si `name` est absent |
| `get_hierarchy` | read | Arbre des objets attachés : pour chaque entité, son ID, son nom, sa place dans le repère du parent (`local`) et ses `children` |
| `load_scene` | scenes | Remplace la scène par un fichier .sescene (chemin relatif au dossier assets, ex. scenes/demo.sescene) |
| `new_scene` | scenes | Vide la scène (nouvelle scène vierge) |
| `query_entities` | read | Liste les entités (ID, nom, composants) |
| `redo` | scenes | Rétablit la dernière commande annulée |
| `remove_component` | scenes | Retire un composant d'une entité (`id`, `name`) |
| `save_scene` | scenes | Enregistre la scène |
| `set_component` | scenes | Ajoute ou remplace un composant d'une entité (valeur JSON complète) |
| `undo` | scenes | Annule la dernière commande (de l'IA ou de l'éditeur) |

## Scripts

| Outil | Permission | Rôle |
|---|---|---|
| `add_script` | scripts | Crée un script de départ commenté (va-et-vient) et l'attache à l'entité `id`, comme « Ajouter un script » dans l'inspecteur |
| `check_script` | read | Vérifie la syntaxe d'un script Luau sans l'exécuter : `source` (texte) ou `path` (fichier du dossier des scripts, ou d'une ressource : « resources/arene/server/main.luau ») |
| `complete_script` | read | Auto-complétion Luau au curseur `line`/`column` (base 1) : mots-clés, API du moteur (entity, world, input, audio, i18n, log, math…), champs après « module |
| `explain_script` | scripts | À appeler juste après write_script : explique en français, pour un humain qui ne lit pas le code, le déroulé du script `path` en étapes |
| `get_script_flow` | read | Déroulé d'un script `path` : résumé et étapes expliquées en français (fichier .seflow écrit par explain_script, ou deviné depuis les fonctions et commentaires si absent : `auto: true`), étapes en cours d'exécution au dernier tick (`active`, la trace des lignes est activée au premier appel) et appels du journal IA sur ce script |
| `read_script` | read | Texte d'un script Luau du projet (`path`), à lire avant de le modifier avec write_script |
| `reload_script` | scripts | Recharge un script depuis le disque |
| `run_script_tests` | read | Lance les tests Luau (*.test.luau du dossier des scripts) dans la sandbox, chacun avec un monde neuf : test(nom, fn), expect(v).to_be / to_equal / to_be_truthy / to_be_near, expect_error(fn), use_script("x.luau") pour appeler les fonctions d'un script |
| `script_api` | read | Référence de l'API Luau, à lire avant d'écrire un script |
| `script_budget` | read | Temps des scripts Luau — par fichier : appels au dernier tick, µs du dernier tick, moyenne, pire appel, ticks au-dessus du budget (2 ms par fichier, 5 ms pour tous par défaut) ; compilation native active ou non ; compteurs du cache de bytecode |
| `script_events` | read | Ce que les scripts attendent : par entité (ou seulement `id`), abonnements aux messages (message.on), minuteries en cours avec le temps restant en secondes (timer.after / timer.every) et entités présentes dans sa Zone ; plus l'état des scripts globaux |
| `send_script_event` | run | Provoque un événement de script, reçu au prochain tick (faire step ensuite) |
| `write_script` | scripts | Écrit un script Luau (chemin relatif au dossier scripts, extension .luau), vérifie sa syntaxe puis le recharge à chaud |

## Serveur

| Outil | Permission | Rôle |
|---|---|---|
| `make_multiplayer` | scenes | Passe un jeu solo en ligne, à partir de la scène ouverte : crée la scène du serveur (décor sans héros, caméra ni scripts), les réglages du serveur, des règles Luau à compléter (score, objets à ramasser, retour au départ après une chute) et la section [multiplayer] du projet |
| `play_multiplayer` | run | Essaie un jeu en ligne sur cet ordinateur : enregistre la scène, lance le serveur du projet (127.0.0.1 seulement) et ouvre `players` fenêtres de jeu (1 à 4, défaut 2) |
| `stop_multiplayer` | run | Ferme les fenêtres de jeu et le serveur lancés par play_multiplayer |

## Structures et effondrement

| Outil | Permission | Rôle |
|---|---|---|
| `debris_clear` | scenes | Déblaie : retire les morceaux détachés et les éléments tombés, sans toucher à ce qui tient encore |
| `structure_object` | scenes | Crée un élément qui porte vraiment une charge (sans `id`), ou rend porteur, règle ou répare un objet existant (`id`, une boîte avec Collider3d) |
| `structure_push` | run | Pousse un élément porteur en place avec une `force` en newtons [x, y, z], au `point` donné (défaut : son milieu), pendant `seconds` (défaut : un tick) |
| `structure_state` | read | Mesure les structures au dernier tick : pour les éléments les plus chargés (40 au plus), `used` : part de la résistance employée (1 = rupture), `weakest` : ce qui céderait en premier, effort normal, moment, charge portée, flèche ; éléments tombés, brisés, dernières ruptures avec leur cause, problèmes avec leur remède |

## Testeur de jeu

| Outil | Permission | Rôle |
|---|---|---|
| `tester_check` | run | Après une correction, rejoue la partie du défaut numéro `defect` dans le jeu d'aujourd'hui et note s'il est corrigé ou toujours là (lire `state` dans tester_report) |
| `tester_fix` | scenes | Applique la correction toute prête du défaut numéro `defect` (annulable), puis rejoue la même partie pour vérifier : lire l'état avec tester_report |
| `tester_play` | run | « Joue à mon jeu et dis-moi ce qui ne va pas » : lance le testeur, qui joue seul au jeu ouvert avec les touches d'un joueur, sans image, plusieurs parties à la fois, et cherche plantages, trous dans le décor, pièges, objectifs impossibles, erreurs de script, ralentissements, sons et images absents, textes coupés, difficulté trop brutale |
| `tester_report` | read | Dernier rapport du testeur : défauts du plus grave au plus léger (ce qui arrive, cause probable, objet, endroit, joueur, partie `.sesession` qui le prouve, correction proposée), chiffres de la recherche et image de la carte (zones visitées, morts, défauts) |
| `tester_show` | read | Montre le défaut numéro `defect` à la personne : sélectionne et cadre l'objet en cause dans l'éditeur, et rend l'image prise au moment du défaut, les gestes qui y mènent et la demande de correction |
| `tester_status` | read | Où en est le testeur : étape, avancement, durée de jeu simulée, parties jouées, zones visitées, soupçons pas encore prouvés |
| `tester_stop` | run | Arrête la recherche du testeur : ce qu'il a déjà vu est vérifié, puis le rapport est écrit |

## Usure et saleté

| Outil | Permission | Rôle |
|---|---|---|
| `wear_age` | scenes | Vieillit un objet, un véhicule ou un bâtiment et tout ce qui y est attaché : rouille, bois grisé, peinture qui cloque, poussière, au bon endroit (creux, bas de caisse, dessus) |
| `wear_clean` | scenes | Nettoie ou remet en état : `jet` (défaut, enlève poussière et boue), `rain` (une averse, surtout le dessus), `cloth` (chiffon : la poussière), `sand` (ponce rouille, rayures et peinture), `paint` (ponce puis repeint : l'objet est comme neuf) |
| `wear_dirty` | scenes | Salit un objet : `with` vaut `mud` (boue, surtout en bas et dessous ; 400 g/m² par défaut) ou `dust` (poussière, surtout dessus ; 15 g/m²), `amount` en g/m² |
| `wear_scratch` | scenes | Raye un objet avec un `tool` (key, coin, nail, knife, stone, diamond) ou une `hardness_mpa`, appuyé de `force` newtons (20 par défaut) |
| `wear_settings` | scenes | Réglages de l'usure de toute la scène : `on` (vrai par défaut ; faux : plus rien ne s'use), `speed` (1 = réelle, 365 = un an par jour de jeu), `place` (air du lieu ; `auto` : bord de mer près d'un océan, campagne sinon), `effects` (pièces affaiblies, vitres et phares ternis) |
| `wear_state` | read | Usure d'un objet `id` (et de ce qui y est attaché), ou de tous les objets usés : peinture perdue, part rouillée, perte de matière (µm), poussière et boue (g/m²), rayures, résistance restante, lieu et abri ; `time_runs` dit si le calendrier avance (set_sky ou les saisons le font tourner) |
| `wear_trial` | read | Essai de corrosion mesuré, sans rien changer à la scène : perte d'un métal nu `material` (steel par défaut, zinc, copper, aluminium) après 1, 5, 10, 20 et 50 ans dans chaque lieu, d'après ISO 9223 et 9224, tenue d'une peinture de voiture, et écart entre une usure vécue jour après jour et la même rattrapée d'un coup |

## Véhicules

| Outil | Permission | Rôle |
|---|---|---|
| `trail_create` | scenes | Génère un trajet .setrail (relatif aux assets, ex. trails/poursuite.setrail) par points de passage : `points` [[x, y, z], …] (au moins 2, courbe lissée), `speed` (m/s) ou `speeds` (une par point), `kind` (vehicle, npc, helicopter, camera, other : règle la rotation ; l'hélicoptère s'incline dans les virages) |
| `trail_info` | read | Infos d'un trajet `path` (sorte, origine, échantillons, durée, longueur, vitesse max, départ, arrivée) ou état de la relecture / de l'enregistrement de l'entité `id` (mode, tick, statut following / avoiding / rejoining / finished, obstacles évités, erreur) |
| `trail_play` | run | Rejoue le trajet `path` sur l'entité `id` au pas fixe (serveur autoritaire : tous les clients voient la même chose) |
| `trail_record_start` | scenes | Commence à enregistrer la trajectoire de l'entité `id` (véhicule conduit, PNJ, caméra…) : un échantillon par tick (position, rotation, vitesse, entrées de conduite) |
| `trail_record_stop` | scenes | Arrête l'enregistrement de l'entité `id` et écrit le .setrail (nombre d'échantillons, durée, longueur renvoyés) |
| `trail_stop` | run | Arrête la relecture d'un trajet sur l'entité `id` (elle reste où elle est ; un véhicule repart avec sa physique) |
| `vehicle_arm` | scenes | Bras hydraulique et tourelle du véhicule `id` (pelleteuse, chargeuse, bulldozer, ou toute pièce « arm » et « turret ») : `angles` en degrés par nom de pièce ({"flèche": 15, "tourelle": 90}, 0 = pose du plan), `payload` = charge au bout (kg) |
| `vehicle_bench` | read | Banc d'essai, sans rien changer à la scène : `id` (véhicule de la scène), `type` (.sevehicle) ou `preset` (berline, citadine, sportive, muscle, rallye, tout_terrain, electrique, piste, camion, propulsion), réglages à essayer dans `params` |
| `vehicle_black_box` | read | Boîte noire du véhicule `id` : ses quatre derniers chocs, vrais ou d'essai, le plus violent toujours gardé |
| `vehicle_cabin` | scenes | Habitacle du véhicule `id` : comment et où l'on s'y assied |
| `vehicle_catalog` | read | Atelier de véhicules : exemples, sortes de pièces avec leurs réglages (valeur de départ, bornes, unité) |
| `vehicle_compare` | read | Compare un avion ou un bateau aux essais réels, sans rien changer à la scène |
| `vehicle_convert` | scenes | Traduit un ancien véhicule en pièces, avec les mêmes dimensions, la même masse et la même allure : `id` (véhicule de la scène, changé sur place) ou `type` (.sevehicle, réécrit sous `name`, ou sur lui-même avec `confirm: true`) |
| `vehicle_crash` | scenes | Frappe le véhicule `id` pour essai, sans le conduire ni le déplacer, avec la loi des vrais chocs, et dit ce qui a cassé |
| `vehicle_create_type` | scenes | Écrit un type de véhicule réutilisable vehicles/<name>.sevehicle (TOML versionné) : `kind` (car, moto, boat, plane, horse, helicopter, submarine, spaceship, train, aerostat) ou `preset` (voiture réaliste : berline, citadine, sportive, muscle, rallye, tout_terrain, electrique, piste, camion, propulsion), `params` (champs à changer par rapport aux valeurs par défaut de la sorte), `seats` (places, conducteur compris), `model` (.glb), `cabin` (habitacle, mêmes champs que vehicle_cabin) |
| `vehicle_damage` | read | État de la carrosserie du véhicule `id` : enfoncements (`dents` : face et profondeur en cm), vitres et feux cassés (`broken`), pièces qui pendent (`hanging`), pièces tombées (`fallen`) et celles encore au sol (`on_ground`), moteur (none, smoke, fire, burnt), effet sur la conduite en % (`driving_percent`), pièces que le modèle nomme (`known_parts` ; vide : un seul bloc, qui se plie sans perdre de pièce) et réglages (`shell`) |
| `vehicle_damage_settings` | scenes | Règle la casse du véhicule `id`, ou de tous les véhicules de la scène sans `id` |
| `vehicle_design` | scenes | Crée un véhicule fait de pièces et l'écrit dans vehicles/<name>.sevehicle avec son modèle 3D : le plus simple est `text`, une phrase (« une berline de 1 500 kg à traction », « un hélicoptère de 2 tonnes », « un bateau de 8 m et 300 ch », « un camion avec remorque ») |
| `vehicle_drive` | run | Commandes tenues d'un véhicule `id` sans conducteur réseau (les joueurs connectés conduisent avec leurs touches) : `throttle` -1/0/1 (avant / frein-arrière ; avion : manche), `steer` -1/0/1 (+1 = droite ; avion : roulis), `buttons` parmi use, jump, handbrake, sprint, throttle_up, slow, throttle_down, yaw_left, yaw_right, config, engine, indicator_left, indicator_right, lights, righting, aids |
| `vehicle_engine` | scenes | Pose un moteur complet dans la voiture, le camion ou la moto `id` : la pièce 3D, la puissance, le couple, le poids et le vrai bruit suivent ensemble |
| `vehicle_enter` | scenes | Fait monter l'entité `passenger` (joueur, PNJ ; ID d'entité ou nom du joueur) dans le véhicule `id`, à la place `seat` (0 = conducteur ; défaut : première libre en commençant par le volant) |
| `vehicle_equip` | scenes | Ouvre, règle ou commande l'équipement de la voiture `id` ; un champ absent ne change pas, et chaque mouvement prend le temps d'une vraie voiture |
| `vehicle_exit` | scenes | Fait descendre l'entité `passenger` de son véhicule ; elle est posée au sol à côté |
| `vehicle_leak` | scenes | Voie d'eau d'un bateau ou d'un sous-marin `id` : perce la coque (`hole_cm2`, 50 par défaut, 0 bouche le trou), remplit ou vide (`water_percent`) le compartiment `compartment` (0 à l'avant ; sans numéro : tous) |
| `vehicle_mechanics` | scenes | Montre et règle la mécanique visible de la voiture `id` : moteur, boîte, différentiel, échappement et roulements calculés d'après ses réglages ; toute voiture en a une, rien à assembler |
| `vehicle_part` | scenes | Change, ajoute ou retire une pièce du véhicule `id` de la scène, même pendant la partie : `part` = nom, `set` = champs et réglages ({"power_kw": 200}, {"position": [0, 0.1, -1.2]}, {"material": "cfrp"}) ; un nom nouveau avec `kind` et `size` ajoute la pièce ; `remove: true` la retire |
| `vehicle_rails` | scenes | Trace une voie ferrée courbe et lisse par `points` : [x, z] posés sur le terrain (bosses adoucies, ballast compris) ou [x, y, z] avec y = dessus du rail |
| `vehicle_repair` | scenes | Répare le véhicule `id` : toutes ses pièces, sa tôle et le plein, ou seulement `part` : une pièce de l'atelier (« moteur ») ou de carrosserie, en anglais ou en français (hood, door_fl, « portière avant gauche », « vitres », body pour la tôle) |
| `vehicle_set_params` | scenes | Modifie les paramètres physiques d'un véhicule `id` : `params` = champs à changer (ex. {"max_speed": 60, "grip": 9}) ; un champ inconnu renvoie la liste des champs de sa sorte (vehicle_status les montre) |
| `vehicle_show` | read | Dessine sous chaque roue des voitures réalistes sa charge, ou la cache (touche F4 en jeu et dans l'éditeur) : une flèche d'autant plus haute que la roue porte, bleue quand elle est allégée, grise au repos, rouge quand elle est surchargée |
| `vehicle_sonar` | read | Écoute depuis le véhicule `id`, muni d'une pièce « sonar » sous l'eau (vehicle_part l'ajoute ; réglages power_db, frequency_khz, beam) |
| `vehicle_sound` | scenes | Bruit du moteur du véhicule `id`, calculé pendant le jeu cylindre par cylindre (explosions, échappement, admission, turbo, passages de rapports, pneus, vent ; différent dedans et dehors) |
| `vehicle_spawn` | scenes | Crée un véhicule ou une monture (sortes : car, moto, boat, plane, horse, helicopter, submarine, spaceship, train, aerostat) : `kind` ou `type` (fichier .sevehicle relatif aux assets, ex. vehicles/sportive.sevehicle), `position` [x, y, z] (y ignoré sauf avion, hélicoptère ou vaisseau en vol : altitude), `yaw` (degrés, 0 = vers −Z) |
| `vehicle_status` | read | État des véhicules (ou du seul `id`) : sorte, type, position, vitesse (m/s et km/h), cap (degrés), altitude, au sol / dans l'eau / accidenté / épuisé, gaz, endurance, allure, places (occupants, conducteur), commandes tenues, bot, feux (`lights` : phares, clignotants, frein, recul), aéronef (`instruments` : vitesse dans l'air et au sol, hauteur, montée, assiette, rotor, volets, train, givre, vitesse de décrochage, alertes), moto (inclinaison, cabrage, chute), remorques (angles), bras, train, voiture réaliste (régime, rapport, températures des pneus et des freins, usure, dégâts, carburant, route mouillée), bateau ou sous-marin (`naval` : tirant d'eau, stabilité, gîte limite, profondeur et profondeur de rupture, eau et trou de chaque compartiment, ballasts, air comprimé), et la liste des paramètres modifiables |
| `vehicle_switch` | scenes | Manœuvre les aiguillages qui mènent à la voie `id` : `open: true` envoie les trains vers elle, `false` tout droit ; sans `open`, ils basculent |
| `vehicle_trailers` | scenes | Attelle au véhicule `id` les remorques ou wagons de `trailers`, à la place de ceux qu'il a, même pendant la partie : noms (remorque, caravane, semi-remorque, wagon, voiture-voyageurs) ou objets {"example": "caravane", "count": 1, "parts": {"chargement": {"position": [0, 0.2, 1.5], "mass": 300}}} |
| `vehicle_tyre` | scenes | Crève, gonfle ou change un pneu d'une voiture réaliste `id` |
| `vehicle_tyres` | scenes | Pneus du véhicule `id` quand ils glissent : `sound` (volume du crissement, des graviers, de l'herbe, 0 à 2), `smoke` (fumée de gomme sur sol dur et sec, 0 à 3), `dust` (poussière, cailloux, mottes, brins d'herbe et eau arrachés, 0 à 3), `marks` (traces au sol, 0 à 1) |

## Vent

| Outil | Permission | Rôle |
|---|---|---|
| `set_wind` | scenes | Règle le vent de la scène, mesuré à 10 m du sol |
| `wind_cloth` | scenes | Crée un drapeau, un rideau ou une voile qui bouge dans le vent (sans `id`), ou modifie celui de l'entité `id` |
| `wind_source` | scenes | Crée un vent local (sans `id`) ou modifie celui de l'entité `id` : seuls les champs donnés changent |
| `wind_state` | read | Mesure le vent au dernier tick |

## Versions (git)

| Outil | Permission | Rôle |
|---|---|---|
| `git_commit` | scripts | Valide les changements du projet avec `message` (une phrase en français) |
| `git_diff` | read | Différences non validées du projet (texte unifié), pour un fichier (`path`, relatif au dépôt) ou tout |
| `git_log` | read | Les `n` derniers commits (défaut 10) : hash, auteur, date, message |
| `git_status` | read | Statut Git du projet : branche, fichiers modifiés / ajoutés / supprimés / non suivis |

## Vêtements et tissus

| Outil | Permission | Rôle |
|---|---|---|
| `clothes_catalog` | read | Vêtements que le moteur sait tailler (place, couche, étoffe habituelle) et étoffes avec leurs grandeurs réelles : masse, raideurs, épaisseur, frottement |
| `clothes_dress` | scenes | Habille un personnage (`id` d'un `Character` ou d'un `Model3d` humain avec squelette) de vêtements simulés, taillés sur son corps : ils tombent, flottent au vent et à la course, et suivent la peau sans la traverser |
| `clothes_remove` | scenes | Ôte des vêtements simulés d'un personnage : ceux de `garments`, ou tous sans ce champ |
| `clothes_state` | read | Tenue simulée d'un personnage (`id`), ou de tous sans `id` : pièces de la peau vers l'extérieur, étoffes et grandeurs réelles, et `screen`, ce que la dernière image en calcule : `state` (`taille`, `habille`, `simule`, `dort` au repos, `colle` au loin, `refuse` avec la raison), `cell_cm` (finesse), `speeds` (point le plus rapide de chaque pièce, m/s), `air` (vent senti, vitesse du corps comprise) |

## Visage et parole

| Outil | Permission | Rôle |
|---|---|---|
| `face_feel` | scenes | Donne une émotion au visage d'un personnage : `emotions` en toutes lettres (joie, tristesse, peur, colère, surprise, dégoût, gêne, fatigue ; « un peu », « très », « et » pour mélanger, « puis » pour enchaîner) |
| `face_film` | scenes | Filme en gros plan un personnage qui dit une réplique et mesure l'accord du son et des lèvres : `text` et `emotion` comme `lipsync_say`, sur le personnage `id` ou sur un visage tiré d'une `description` (« femme de 50 ans aux cheveux gris ») |
| `face_muscles` | scenes | Règle à la main les muscles du visage d'un personnage, ajoutés à ses émotions : `muscles` = { nom : 0 à 1 }, « _g » ou « _d » pour un seul côté (sourire_g), 0 pour relâcher ; `clear` relâche tout d'abord |
| `lipsync_say` | scenes | Fait dire une réplique à un personnage : la bouche suit `text` son par son (treize langues, reconnues d'après le texte ou données par `lang`), sourcils, regard et émotion suivent les mots |

**Suite :** [Connecter une IA](Connecter-une-IA) · [Ce que l'IA peut faire](IA-et-MCP)
