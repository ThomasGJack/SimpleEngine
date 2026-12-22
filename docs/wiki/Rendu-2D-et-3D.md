# Rendu 2D et 3D

Le rendu de SimpleEngine repose sur **wgpu** (Vulkan et DirectX 12 sous Windows, Vulkan sous Linux). Il fonctionne sur un GPU intégré récent : la forêt d'un million d'arbres tourne à plus de 60 images par seconde sur une Radeon 780M.

## 2D

- Sprites dessinés **par lots** (des milliers en un seul appel au GPU).
- Filtrage par projet ou par asset : `nearest` (pixel art net) ou `linear` (HD lissé), mélangeables.
- **Tilemaps**, **lumières et ombres 2D**, mode **2.5D** (décor 3D vu de dessus avec des sprites).
- Éditeur **pixel art** intégré (`.sesprite`, `.seanim`, `.sepalette`), import Aseprite.

## 3D

- Modèles **`.glb`** (export direct de Blender), matériaux **PBR**, squelettes animés.
- Pipeline **HDR** : bloom, tonemapping, étalonnage des couleurs (LUT), préréglages.
- **Ombres** en cascades, éclairage global par sondes, reflets, cycle jour/nuit.
- **Géométrie massive** instanciée et niveaux de détail : forêts, foules, villes.
- **Ciel** physique, saisons, 6 météos (clair, nuageux, brouillard, pluie, neige, orage), eau.
- **Styles** : réaliste, toon, peint, PS1.
- Shaders **WGSL** validés hors GPU par `naga` : l'IA peut écrire un shader et vérifier qu'il compile.
- Upscaling pour les petites cartes graphiques : **temporel** (TAAU maison, le plus fidèle) ou FSR 1.

### Nuages et météo vivants

Le ciel vivant remplace la météo unique par de vrais nuages et des averses qui se déplacent. Dites à l'IA « fais passer un orage de la ville vers le port » ou « des petits nuages de beau temps », ou ouvrez **Ciel et météo** dans l'inspecteur de l'environnement.

- On voit l'averse arriver de loin ; elle arrose un endroit puis un autre, au même moment pour tous les joueurs.
- L'éclair illumine le nuage, le tonnerre suit : 3 secondes par kilomètre.
- La pluie assombrit le sol et laisse des flaques, puis tout sèche.
- Halo autour du soleil sous un voile de glace, arc-en-ciel quand le soleil est dans le dos et l'averse devant.

| Outil | Rôle |
|---|---|
| `add_weather` | averse (`shower`), orage (`storm`) ou front (`front`) : départ, arrivée, vitesse, pluie, éclairs |
| `set_sky` | part de chaque sorte de nuages, température, humidité, vitesse du ciel (`speed` 60 = une heure en une minute) |
| `get_sky` | nuages et phénomènes en cours, et temps qu'il fait en un lieu |
| `sky_forecast` | quand il pleuvra à chaque lieu, combien, et les prochains éclairs, sans lancer le jeu |
| `remove_weather` | retirer un phénomène |

Les éclairs qui touchent le sol frappent pour de vrai : ils allument, blessent et grillent les appareils électriques. Pour un orage de décor, sans danger, demandez `lightning: 0`. La pluie éteint les feux qu'elle arrose.

Une scène d'avant garde son ciel simple jusqu'au premier `set_sky` ou `add_weather`. Scène d'exemple : `scenes/orage.sescene`.

### Fumée, feu et explosions

Un feu se décrit par sa puissance, une explosion par sa masse de combustible ; le moteur simule le gaz chaud, l'oxygène, la suie et la lumière. Dites à l'IA « ajoute un feu de camp devant la maison » ou « une explosion avec des étincelles toutes les 8 secondes », ou utilisez les boutons de l'onglet **Particules**.

- Les flammes éclairent la scène et la fumée, avec des ombres.
- La fumée contourne les murs et suit le vent de l'`Environment`.
- Les étincelles rebondissent sur le sol, le terrain et les objets.
- Une torche tenue en main laisse sa fumée derrière elle.

| `SmokeFire` | Rôle | Repères |
|---|---|---|
| `power` | puissance du feu (kW) | torche 5, feu de camp 100, voiture 4000 |
| `burst` | combustible brûlé d'un coup (kg) | grenade 0,15, bidon d'essence 5 |
| `smoke` | fumée sans feu (g/s) | fumigène 2,5 |
| `soot` | suie du feu (fumée noire) | bois 0,015, pneu 0,1 |
| `duration`, `repeat` | durée et répétition (s) | 0 = sans fin, une seule fois |

Côté IA : `fire_create`, `fire_set`, `fire_measure` (image et mesures à l'âge voulu, sans lancer le jeu). Huit effets simulés au plus par image, les plus proches de la caméra ; pour des dizaines de petits effets, préférer `effect_from_text`. Scène d'exemple : `scenes/explosion_nuit.sescene`.

### Lampes réalistes

Quatre lampes : ampoule (`point`), projecteur (`spot`), panneau (`panel`) et tube (`tube`), plus le soleil. Leur puissance s'écrit en **lumens**, comme sur l'emballage, et celle du soleil en **lux**. Dites à l'IA « ajoute un néon rose de 2 mètres au-dessus de la porte » ou « mets une lampe torche de 1000 lumens dans la main du joueur » : elle utilise `light_add` (`kind`, `lumens`, `angle`, `size`, `direction`), puis `light_set` pour ajuster.

- Un fichier **IES** d'un fabricant de luminaires, déposé dans les assets et nommé dans `ies`, donne la vraie forme de sa lumière.
- Un objet au matériau lumineux (`emissive`) éclaire vraiment ce qui l'entoure, à partir du préréglage moyen.
- « Vérifie que la lumière de ma scène est juste » : `compare_with_reference` compare l'image du jeu à une image calculée rayon par rayon et montre les écarts.

### Image finale : mouvement, couleurs, HDR

- **Mouvement net** : l'anticrénelage temporel suit chaque objet. Rien à régler : une voiture qui passe ne laisse pas de traînée. Le flou de mouvement (`motion_blur`) suit la caméra et les objets.
- **Ambiances toutes prêtes** : `apply_color_look` avec `cinema`, `warm`, `cold`, `vivid`, `noir`, `night`, `vintage`, `horror` ou `neutral`, et `strength` (0 à 1) pour doser.
- **Réglage fin** : effet `color_grading`, avec une couleur pour les ombres (`shadows`), les tons moyens (`midtones`) et les hautes lumières (`highlights`), `vibrance` et `hue`, en plus du contraste, de la saturation, de la température et d'une LUT.
- **Sortie HDR** : `set_hdr_output {"mode": "auto"}` l'active si l'écran est en mode HDR ; `get_hdr_output` dit si elle marche, et sinon pourquoi. Elle est coupée par défaut, car elle n'a pas encore été vérifiée sur un écran HDR réel.

### Caméra du joueur

« Mets une caméra à la troisième personne » : le composant `PlayerCamera` suffit, avec ses valeurs par défaut. En solo, pose-le sur l'entité qui porte `Camera3d` ; en ligne, sur n'importe quelle entité de la scène.

| Où | Vues | Réglages principaux |
|---|---|---|
| À pied | `third_person`, `first_person` | `foot_views`, `distance`, `height`, `shoulder`, `smooth`, `fov` |
| En véhicule | `chase`, `hood`, `interior`, `top` | `drive_views`, `drive_distance`, `drive_height`, `drive_smooth`, `drive_fov` |
| Effets | vitesse, chocs, accident | `speed_fov`, `shake`, `motion_blur`, `crash_seconds`, `crash_slow`, `crash_speed` |

- **Commandes en ligne** : souris ou stick droit pour regarder, C, V ou RB pour changer de vue.
- **Commandes en solo** : nomme les actions `camera_view`, `camera_look_left`, `camera_look_right`, `camera_look_up` et `camera_look_down` dans `input.toml`.
- **Menu d'options sans script** : un écran dont les réglages s'appellent `options.camera.shake`, `fov`, `motion_blur`, `crash`, `sensitivity` et `invert_y` règle la caméra du joueur.
- **Vue intérieure** : par défaut, sa propre voiture n'y est pas dessinée, car les vitres d'un modèle sont opaques. Si le tien a un habitacle et un pare-brise ouvert, mets `cabin` à `true`.
- Un script qui prend la caméra (`camera.place`, `camera.follow`) garde la main.

### Une logique lourde ne fige plus l'image

Quand un calcul de jeu prend trop de temps, le rendu continue sur son propre fil et complète le mouvement entre deux ticks. Rien à régler. Pour comparer : `set_frame_pacing {"render_thread": false}`, et `--tick-cost 40` au lancement du client pour simuler des ticks de 40 ms (`--logic-cost 40` avec `--connect`, où le même mécanisme couvre une réception ou une prédiction trop longue). `get_render_profile` donne le nombre d'images montrées pendant les ticks et le retard d'affichage. Dans le navigateur, tout reste sur un seul fil.

### Ray tracing matériel (« Rayons »)

Sur une carte qui le permet (NVIDIA RTX, AMD Radeon RX 6000 et plus, Intel Arc, avec un pilote Vulkan ou DirectX 12 récent), le moteur trace des rayons pour :

- les **ombres douces** du soleil (pénombre réglable par la taille du soleil) ;
- les **reflets** : sols mouillés, métaux, vitres reflètent aussi ce qui est hors de l'écran ;
- l'**occlusion ambiante** : coins, pieds des murs et dessous des objets s'assombrissent ;
- un mode **path tracing** « référence » : toute l'image est tracée et s'affine tant que la caméra ne bouge pas.

Un **débruiteur** (accumulation dans le temps + filtre qui respecte les bords) lisse le résultat. Les préréglages **haut** et **ultra** l'activent tout seuls. Sur une carte sans ray tracing (ou avec `SE_RAYTRACING=off`), rien ne casse : le moteur garde ses ombres en carte, son SSAO et son SSR, et l'outil MCP `get_ray_tracing` explique pourquoi.

Côté IA : `set_raytracing` (`auto`, `off`, `shadows`, `full`, `path_tracing`), `set_render_effect` avec l'effet `ray_tracing` pour les réglages fins, `get_ray_tracing` pour l'état. Banc d'essai : `cargo run --release -p se_render --example rayons`.

## Performance des scènes chargées (Tamis)

- Chaque vue ne dessine que ce qu'elle voit : la caméra, chaque cascade d'ombre, chaque face de lumière et de sonde trient les objets (grille au sol, pyramide de vue). Les objets plus petits qu'un pixel sont écartés. Réglage `culling` (`enabled`, `min_screen_px`, `shadow_min_texels`) dans `RenderSettings`, ou par MCP : `set_render_effect {"effect": "culling", ...}`.
- **Objets cachés non dessinés** (occlusion Hi-Z) : les plus gros objets à l'écran (immeubles, murs, sol) sont d'abord dessinés en profondeur seule ; le GPU compare ensuite la boîte de chaque objet à cette profondeur et ne dessine que ceux qui dépassent. Dans une rue, les objets derrière les façades ne coûtent plus rien. Le test est fait sur l'image en cours : pas d'objet qui apparaît en retard quand la caméra tourne. Réglage `culling.occlusion` (actif par défaut, sur les GPU qui savent faire le calcul et le dessin indirect).
- **Profil de l'image** : temps GPU de chaque passe, temps CPU par étape, objets dessinés et écartés. L'IA le lit avec `get_render_profile` après un `screenshot` pour savoir ce qui coûte dans une scène lente.
- Banc d'essai : `cargo run --release -p se_render --example tamis -- --scene ville` (50 000 objets ; `--no-cull` ou `--no-occlusion` pour comparer, `--capture` pour mesurer des captures isolées).
- **Post-traitement allégé** (phase 96) : SSAO et reflets en espace écran calculés en demi-résolution (`half_res_effects`, actif sauf en ultra), dernière passe écrite directement à l'écran (une passe plein écran de moins), temps de chaque passe du post-traitement dans le profil.
- **Upscaling temporel** (phase 96) : la scène est rendue plus petite (67 % ou 50 % par axe) et la TAA accumule les images décalées pour rendre l'image à la taille de l'écran. Plus net que FSR 1 au même rapport. Par MCP : `set_upscaling {"upscaler": "temporal", "render_scale": 0.67}` ; dans les réglages : `anti_aliasing = "taa"` et `render_scale` < 1. Banc : `--example tamis -- --taau 0.67`.
- Anticrénelage par défaut : FXAA en bas, SMAA en moyen, TAA en haut et ultra. Le VRS (ombrage à taux variable) n'est pas encore exposé par wgpu : il viendra quand wgpu le proposera.
- **Ombres en cache** (phase 95) : une carte d'ombre n'est redessinée que si quelque chose a bougé dedans. Les cascades lointaines restent fixes quand la caméra bouge un peu et sont redessinées une image sur `far_cascade_interval` ; les faces des lumières ponctuelles sont redessinées par priorité (`point_faces_per_frame` par image, 0 = sans limite). `set_render_effect {"effect": "shadows", "cache": false}` pour comparer ; le profil compte les cartes redessinées, gardées et différées.
- **Niveaux de détail automatiques** : chaque modèle statique reçoit au chargement des versions simplifiées. Chaque vue prend la plus simple qui reste à moins d'un pixel d'écart (`lod_error_px`), les ombres tolèrent davantage (`shadow_lod_scale`). Rien à faire côté jeu.
- **HLOD** : au-delà de `hlod_distance` (250 m en moyen), les objets immobiles d'un carré de 64 m sont fusionnés en un seul maillage. Un objet qui bouge fait repasser son carré en objets séparés. `hlod_distance = 0` coupe la fusion.
- **Mémoire vidéo sous budget** (phase 94) : réglage `streaming` (`budget_mb`, `upload_mb` envoyés par image, `keep_seconds`, `prefetch_m`). Les modèles non vus sont déchargés quand le budget serait dépassé, puis renvoyés à l'approche ; les textures sont envoyées à la résolution utile selon la taille à l'écran. Une copie de chaque modèle reste en mémoire vive (compter environ 1,3 fois la taille des textures). Banc : `--example tamis -- --scene vram --budget 1024`.
- **Budget de temps** (phase 94) : réglage `budget` (`enabled`, `target_ms`, `min_render_scale`) ; la qualité baisse d'un palier quand l'image dépasse le temps visé, et remonte quand il y a de la marge. Les animations et particules au-delà de `far_update_m` (40 m) sont mises à jour moins souvent.
- Attention aux mesures : une capture isolée (`screenshot`) recalcule tout l'éclairage global à chaque fois, elle est bien plus lente qu'une image en jeu.

## Monde ouvert

- **Terrain** sculptable avec grottes, **streaming** par tuiles autour du joueur.
- **Peuplement** automatique (végétation, villes, rues) et **navigation** des PNJ.
- **Construction** par les joueurs (murs, meubles, cultures), **véhicules**.

### Très grands mondes

Une carte peut s'étendre sur plus de 100 km. À cette distance du centre, l'image ne tremble pas et la physique donne le même résultat qu'au centre, à moins d'un millimètre près. Il n'y a rien à activer : placez vos objets où vous voulez, dans l'éditeur, par le MCP ou en Luau.

Les positions données par les outils et les scripts sont exactes partout. Dans un script, gardez-les telles quelles : arrondir une coordonnée de 100 000 m fait perdre des millimètres.

## Personnages

- Animation avancée : graphes d'animation, IK (pieds qui suivent les marches), retargeting, émotes.
- **Créateur de personnage**, vêtements et **tissu** (cape) simulés.
- **Foules** de 1000 personnages animés, **ragdoll actif** (le personnage se rattrape en tombant).

## Captures

Toute vue peut être capturée en PNG (`screenshot` via MCP), y compris sans fenêtre (`--headless`) : c'est ainsi que l'IA vérifie ce qu'elle a construit.
