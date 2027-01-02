# Rendu 2D et 3D

Le rendu, c'est tout ce qui transforme ta scène en image. Après cette page, tu sauras afficher des sprites et des modèles, changer leur matière, donner un style à ton jeu et régler la qualité selon la machine du joueur.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/foret-sylve.jpg" alt="Forêt de feuillus en 3D, avec la lumière du ciel entre les arbres" width="760"></p>

## Un jeu en 2D

Une image posée dans la scène s'appelle un **sprite**. Glisse un PNG du panneau **Fichiers** dans la vue, ou dis à l'IA : « crée un donjon en 2D avec des torches ».

| Besoin | Composant | Outil MCP |
|---|---|---|
| Une image | `Sprite` | `create_entity`, `place_assets` |
| Une image retournée gauche-droite | `Sprite.size` avec une largeur négative, ex. `[-1, 1]` | `set_component` |
| Une image devant les autres | `Sprite.layer` (le plus grand est devant) | `set_component` |
| Un décor en cases (carrées, isométriques ou hexagonales) | `Tilemap` | `tilemap_create`, `tilemap_paint` |
| Une carte dessinée avec le logiciel Tiled | `Tilemap` | `tilemap_import_tmx` |
| Une torche, un projecteur | `Light2d` | `light_add` avec `kind: "2d"` |
| La pénombre générale | `Lighting2d` | `set_component` |
| Un mur qui fait de l'ombre | `Occluder2d` | `set_component` |
| Du relief sur un sprite éclairé | `SpriteNormal` | `sprite_normal_map` |
| Un fond qui défile moins vite | `ParallaxLayer` | `set_component` |
| De la pluie ou de la neige | `Weather2d` | `set_component` |

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/2d_donjon.jpg" alt="Donjon en 2D vu de dessus, éclairé par trois torches et un projecteur bleu" width="760"></p>

*La scène `scenes/donjon_2d.sescene` du moteur : trois torches, un projecteur et des caisses qui font de l'ombre.*

Une torche se décrit ainsi :

```json
{
  "components": {
    "Name": "torche",
    "Transform": { "translation": [2, 3] },
    "Light2d": { "color": [1.0, 0.62, 0.3], "radius": 7.5, "intensity": 1.6 }
  }
}
```

Pour du pixel art net, écris `filter = "nearest"` dans le fichier `.seproj` ; `"linear"` lisse les images HD. Chaque image peut avoir son propre réglage. L'onglet **Pixel art** dessine et anime tes sprites, et `import_asset` convertit les fichiers Aseprite et Photoshop. Le composant `PixelStyle` ajoute un contour ou échange des couleurs, par exemple pour une équipe rouge et une équipe bleue.

Un décor 3D peut aussi accueillir des images qui font face à la caméra, avec le composant `Billboard`. La scène `scenes/village_25d.sescene` en est un exemple.

## Un jeu en 3D

Le moteur lit les modèles `.glb`, le format que Blender exporte directement. Glisse le fichier depuis **Fichiers**, ou utilise une forme intégrée comme `@cube`, `@sphere`, `@arbre` ou un des meubles.

| Besoin | Composant | Outil MCP |
|---|---|---|
| Un modèle | `Model3d` | `place_assets`, `inspect_model` |
| Sa couleur et sa matière | `Material3d` | `material_from_text`, `material_set` |
| La caméra du jeu | `Camera3d` | `create_entity` |
| Des milliers d'arbres ou de rochers identiques | `ScatterField` | `create_entity` |
| Un modèle très détaillé, allégé tout seul au loin (« Maille ») | `Maille` | `create_entity` |

Un modèle Blender garde toutes ses images : couleur, relief, rugosité et métal, occlusion, émission, couleurs de sommets, vernis, verre et découpe. Branche-les sur le nœud *Principled BSDF*, puis exporte en *glTF Binary*. Ce qui n'est pas affiché (velouté, irisation, images du vernis) est signalé dans la console, et l'IA le voit avec `inspect_model`.

Un sol ou un mur peut aussi avoir un [vrai creux](Creer-des-matieres#du-vrai-creux) entre ses pierres.

La lumière a sa propre page : [Lumière](Lumiere).

## Les matériaux

Décris la matière et l'IA la fabrique : « métal rouillé », « verre bleu », « bois foncé ciré », « lave lumineuse ». Elle appelle `material_from_text`, puis `material_set` pour retoucher une valeur.

```json
"Material3d": { "base_color": [0.8, 0.1, 0.1, 1], "metallic": 1, "roughness": 0.2 }
```

`metallic` va de 0 (plastique, bois, pierre) à 1 (métal). `roughness` va de 0 (miroir) à 1 (mat). `emissive` donne à l'objet sa propre couleur lumineuse.

Un matériau peut porter jusqu'à quatre couches, grâce à **Alliage** : peinture, vernis, rouille, poussière, neige, peinture écaillée, eau, boue. Écris par exemple « rouge vernie, rouillée sur le bas, couverte de poussière » dans l'onglet **Alliage**, ou demande-le à l'IA (`layered_material_from_text`).

`Material3d` ne change que l'aspect. Pour qu'une caisse en chêne ait aussi le poids, le frottement et le bruit du chêne, vois [Physique et matières](Physique-et-matieres).

Besoin d'un effet unique ? L'IA écrit un **shader**, un petit programme qui calcule la surface sur la carte graphique, avec `write_shader`. `check_shader` le vérifie avant de l'utiliser.

## La transparence

Vitres, bouteilles et fumée se croisent sans défaut d'ordre : le moteur trie la transparence pixel par pixel (technologie **Vitrail**). Pour du verre, choisis `"shading": "glass"` et règle `opacity`.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/transparence.jpg" alt="Des centaines de plaques de verre colorées qui se croisent" width="560"></p>

En qualité basse, une méthode plus rapide mais approchée prend le relais. `set_render_effect` avec l'effet `transparency` permet de choisir (`exact` ou `weighted`).

## Donner un style

| Envie | Phrase à l'IA | Outil |
|---|---|---|
| Changer toute l'image | « passe le jeu en dessin animé » | `set_render_style` : `realistic`, `toon`, `ps1`, `painted` |
| Styliser un seul objet | « dessine la voiture à l'encre » | `set_object_style` : `toon`, `hatching`, `watercolor`, `ink`, `ps1`, `painted` |
| Changer l'ambiance des couleurs | « une ambiance de film d'horreur » | `apply_color_look` : `cinema`, `warm`, `cold`, `vivid`, `noir`, `night`, `vintage`, `horror`, `neutral` |

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/styles.jpg" alt="La même scène en dessin animé, en hachures, en aquarelle et à l'encre" width="760"></p>

`strength`, de 0 à 1, dose l'ambiance de couleurs. L'effet `color_grading` règle ensuite les ombres, les tons moyens et les hautes lumières séparément.

## L'heure, le ciel et la météo

Le composant `Environment` donne à une scène 3D un ciel, une heure, une météo et une saison. Dis « il est 18 h et il pleut ».

| Outil | Ce qu'il règle |
|---|---|
| `set_time_of_day` | `hour` de 0 à 24 ; `day_length` : durée d'une journée en secondes réelles, 0 pour figer l'heure |
| `set_weather` | `clear`, `cloudy`, `rain`, `storm`, `fog`, `snow` |
| `set_season` | `spring`, `summer`, `autumn`, `winter` : couleur des feuilles et hauteur du soleil |

```json
"Environment": { "time_of_day": 16.5, "day_length": 0, "wind": [4, 1] }
```

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/rendu_meteo.jpg" alt="Le même lac par beau temps, sous la pluie, dans le brouillard, sous la neige et la nuit" width="760"></p>

### Un ciel vivant

Le ciel vivant (composant `LivingSky`) remplace la météo unique par de vrais nuages et des averses qui se déplacent. Dis « fais passer un orage de la ville vers le port », ou ouvre **Ciel et météo** dans l'inspecteur de l'environnement.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/nuages.jpg" alt="Cumulus éclairés par le soleil et averse qui approche d'un village" width="760"></p>

On voit l'averse arriver de loin. Elle arrose un endroit puis un autre, au même moment pour tous les joueurs. L'éclair illumine le nuage, et le tonnerre suit à la vitesse du son. Le sol mouillé garde des flaques, puis sèche.

| Outil | Rôle |
|---|---|
| `make_it_rain` | Toute la scène d'un coup : tonnerre au loin, vent, pluie, éclaircie, route qui sèche |
| `rain_trial` | Tableau mesuré : eau au sol, adhérence, distance d'arrêt et séchage |
| `add_weather` | Averse (`shower`), orage (`storm`) ou front (`front`) : départ, arrivée, vitesse, pluie, éclairs |
| `set_sky` | Part de chaque sorte de nuages, température, humidité ; `speed: 60` fait passer une heure de ciel en une minute |
| `get_sky` | Les nuages en cours, et le temps qu'il fait en un lieu |
| `sky_forecast` | Quand il pleuvra à chaque endroit et où tomberont les prochains éclairs, sans lancer le jeu |
| `remove_weather` | Retirer un phénomène |

### La pluie

Dis « fais pleuvoir », ou clique sur **Faire pleuvoir** ou **Faire venir un orage** dans l'inspecteur de l'environnement, puis lance le jeu. La pluie arrive au bout d'une minute et demie, après le vent.

- **Flaques :** l'eau va dans les creux du décor. Pour en avoir une, creuse le sol de quelques centimètres.
- **Séchage :** il suit la température, le vent et le soleil, et prend en général une heure. `set_sky` avec `speed: 20` le montre en trois minutes.
- **Vitres :** toute matière `glass` qui voit le ciel reçoit des gouttes ; elle s'embue par temps froid et humide.
- **Son :** il change sous un toit et dans une voiture, sans réglage.

Une scène existante garde son ciel simple jusqu'au premier `set_sky` ou `add_weather`. La scène `scenes/orage.sescene` montre le résultat.

> [!WARNING]
> Les éclairs qui touchent le sol allument des feux, blessent et grillent les appareils électriques. Pour un orage de décor, demande `lightning: 0`.

Pour que la date avance et que les plantes suivent, vois [Saisons et nature](Saisons-et-nature).

## Les effets de particules

« Un feu magique bleu », « une fontaine », « des étincelles » : `effect_from_text` crée l'effet, et l'onglet **Particules** le règle. Ces effets sont légers et tu peux en mettre beaucoup. Pour un feu ou une explosion simulés, avec une vraie fumée, vois [Physique et matières](Physique-et-matieres).

## Choisir la qualité

`set_render_quality` applique un préréglage. En `auto`, une puce graphique intégrée reçoit `low` et une carte dédiée `high`.

| | `low` | `medium` | `high` | `ultra` |
|---|---|---|---|---|
| Pour | puce intégrée | carte modeste | carte dédiée | carte récente haut de gamme |
| Lumière qui rebondit | uniforme | Lueur | Lueur, plus fine | Lueur, la plus fine |
| Ray tracing, si la carte le permet | non | non | oui | oui, en pleine résolution |
| Ombres du soleil | jusqu'à 40 m | réglage de base | jusqu'à 80 m | jusqu'à 120 m |
| Bords lissés | FXAA | SMAA | TAA | TAA et MSAA |

Un préréglage se nuance effet par effet, avec `set_render_effect` ou dans le composant `RenderSettings` :

```json
"RenderSettings": { "quality": "medium", "bloom": { "intensity": 0.3 } }
```

Si le jeu rame, `set_upscaling` calcule une image plus petite puis l'agrandit :

```json
{ "upscaler": "temporal", "render_scale": 0.67 }
```

L'agrandissement `temporal` est le plus fidèle, `fsr` le plus simple. `target_fps` ajuste la taille tout seul pour tenir une cadence. `get_render_profile` dit ensuite quelle étape coûte le plus. La page [Performances](Performances) explique comment lire ces mesures.

### Caméra du joueur

« Mets une caméra à la troisième personne » : le composant `PlayerCamera` suffit, avec ses valeurs par défaut. En solo, pose-le sur l'entité qui porte `Camera3d` ; en ligne, sur n'importe quelle entité de la scène.

| Où | Vues | Réglages principaux |
|---|---|---|
| À pied | `third_person`, `first_person` | `foot_views`, `distance`, `height`, `shoulder`, `smooth`, `fov` |
| En véhicule | `chase`, `hood`, `interior`, `top` | `drive_views`, `drive_distance`, `drive_height`, `drive_smooth`, `drive_fov` |
| Effets | vitesse, chocs, accident | `speed_fov`, `shake`, `motion_blur`, `crash_seconds`, `crash_slow`, `crash_speed` |

- **Commandes en ligne** : souris ou stick droit pour regarder, V ou RB pour changer de vue (C aussi, à pied).
- **Commandes en solo** : nomme les actions `camera_view`, `camera_look_left`, `camera_look_right`, `camera_look_up` et `camera_look_down` dans `input.toml`.
- **Menu d'options sans script** : un écran dont les réglages s'appellent `options.camera.shake`, `fov`, `motion_blur`, `crash`, `sensitivity` et `invert_y` règle la caméra du joueur.
- **Vue intérieure** : par défaut, sa propre voiture n'y est pas dessinée, car les vitres d'un modèle sont opaques. Si le tien a un habitacle et un pare-brise ouvert, mets `cabin` à `true`.
- Un script qui prend la caméra (`camera.place`, `camera.follow`) garde la main.
- **Regard immédiat** : à pied, la vue tourne avec la souris à chaque image, sans attendre la logique du jeu. Rien à régler.

**Ta caméra est tournée par un script ?** Ajoute-lui `CameraLook` : le moteur montre d'avance ce que le script fera au prochain tick. Le script ne change pas et garde la main.

## Images créées : plus fluide, sans être plus rapide

Si l'écran affiche 120 ou 144 images par seconde et que le jeu en calcule 60, le moteur peut en ajouter une entre chaque paire, calculée à partir du mouvement. C'est coupé par défaut.

- **L'activer** : demande à l'IA « ajoute des images créées » (outil `set_frame_pacing`, `created_frames`), ou lance le jeu avec `--created-frames on`.
- **Le prix** : la vue finit de tourner jusqu'à une image plus tard. À éviter pour un jeu de tir, agréable pour une balade ou une course.
- **Le compteur** les écrit à part, par exemple « 60 FPS (+ 60 images créées) » : les vraies images par seconde ne changent pas.
- **Quand il ne se passe rien** : l'écran n'a pas la place de deux images par vraie image (jeu à 50 sur un écran à 60 Hz), ou plusieurs joueurs partagent l'écran.

```json
{ "CameraLook": { "player": 1, "left": "look_left", "right": "look_right", "up": "look_up", "down": "look_down", "scale": 1, "pitch": [-80, 80], "pivot": [0, 0, 0] } }
```

| Réglage | Sens |
|---|---|
| `left`, `right`, `up`, `down` | Actions d'`input.toml` que le script lit avec `input.motion` |
| `scale` | Degrés tournés par le script pour un degré de `input.motion` |
| `pitch` | Limites vers le bas et vers le haut, les mêmes que dans le script (degrés) |
| `pivot` | Point autour duquel la caméra tourne, dans son repère (m) : `[0, 0, 0]` pour une vue dans les yeux, `[0, 0, -4]` pour un personnage 4 m devant elle |

Si la caméra ne tourne pas comme la souris (cinématique, joueur à terre), le moteur le voit et la laisse à sa place. L'exemple `arène` s'en sert pour ses quatre joueurs.

### Appareil photo

Choisis une caméra 3D : la section **Appareil photo** de l'inspecteur propose quatre boutons.

| Bouton | Ce qu'il donne |
|---|---|
| **Jeu** | Image nette partout, bien exposée de jour comme de nuit |
| **Portrait** | 85 mm à f/1,8 : sujet net, fond flou |
| **Paysage** | 24 mm à f/11 : grand-angle, net du premier plan à l'horizon |
| **Cinéma** | Objectif anamorphique, pose de 1/48 s : flous étirés, mouvements filés |

L'exposition est automatique. Pour aller plus loin, le composant `PhotoCamera` se règle comme un vrai appareil ; tout réglage absent reste automatique.

| Réglage | Effet |
|---|---|
| `aperture` | 1,8 : beaucoup de lumière et un fond flou ; 11 : presque tout est net |
| `shutter` | Temps de pose en secondes. Avec `motion_blur`, ce qui bouge file d'autant |
| `iso` | Sensibilité. Avec `noise`, une valeur haute donne du grain |
| `focal`, `sensor`, `lens` | Cadrage, taille du capteur et caractère de l'objectif |
| `focus_on`, `focus` | Nom de l'objet à garder net, ou distance en mètres ; sinon l'autofocus vise le centre |
| `depth_blur`, `defects` | Flou du fond ; distorsion, coins sombres, franges et reflets |
| `shadow_lift` | Éclaircit les zones sombres, comme l'habitacle d'une voiture en plein soleil |

- **Par l'IA** : « fais un portrait d'Alice à 85 mm f/1,8 au coucher du soleil » (`photo_capture`) rend la photo et ses réglages. « Passe la caméra du jeu en cinéma » (`photo_camera`) règle la partie.
- **En Luau** : `entity.set(camera, "PhotoCamera", { aperture = 2.8, depth_blur = true })`.
- **Pour le joueur** : l'option d'accessibilité « Image nette » coupe flous, défauts et bruit.

## Vérifier l'image

`screenshot` enregistre la vue en PNG, même sans fenêtre. C'est ainsi que l'IA contrôle ce qu'elle vient de construire. Demande-lui de regarder avant de te rendre la main : « prends une capture et vérifie que la porte est bien éclairée ».

## Limites

- La sortie HDR (`set_hdr_output`) existe, mais elle est coupée par défaut : elle n'a pas encore été vérifiée sur un vrai écran HDR.
- Une grande scène très détaillée dépasse une puce graphique intégrée. Sur une Radeon 780M, 200 000 objets détaillés tournent entre 2 et 6 images par seconde.
- `Maille` a besoin d'une carte récente. Pour une forêt (`ScatterField` avec `"maille": true`), le moteur revient seul à des arbres simplifiés si elle manque.

**Suite :** [Lumière](Lumiere) · [Monde et génération](Monde-et-generation) · [Personnages et animation](Personnages-et-animation)
