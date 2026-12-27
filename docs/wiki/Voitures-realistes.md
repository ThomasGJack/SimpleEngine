# Voitures réalistes

Une voiture de SimpleEngine peut être simulée pièce par pièce : pneus, suspension, freins, moteur, boîte, aérodynamique. Tu choisis un modèle, tu règles ce que tu veux, et l'IA vérifie le résultat au banc d'essai.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/course-pluie.jpg" alt="Voiture de course sous la pluie, compteur à 122 km/h" width="760"></p>

*La pluie de la scène mouille la route, et les pneus réalistes accrochent moins.*

## Choisir une voiture

« Mets une sportive ici », « ajoute un camion », « fais-moi un jeu de course réaliste en montagne ».

| Modèle | Caractère |
|---|---|
| `berline` | traction de 1 400 kg, 110 kW |
| `citadine` | petite traction de 1 000 kg, tambours arrière |
| `sportive` | propulsion de 1 350 kg, 300 kW, pneus tendres et appui |
| `muscle` | propulsion lourde de 1 750 kg, gros couple |
| `rallye` | quatre roues motrices, longs débattements |
| `tout_terrain` | 4x4 haut de 2 100 kg, pneus mixtes |
| `electrique` | quatre roues motrices, couple immédiat |
| `piste` | voiture de course légère, pneus lisses, sans aides |
| `camion` | porteur de 12 tonnes, huit rapports |
| `propulsion` | berline à propulsion de 1 250 kg, comparée roue par roue à une voiture de référence |

L'IA utilise l'outil `vehicle_spawn` avec le réglage `preset`. Dans un [jeu de voiture](Tutoriel-jeu-de-voiture), le mot « réaliste » suffit.

## Facile ou réaliste

Le réglage `arcade` va de 0 (réaliste) à 1 (très facile). 0,5 garde le poids de la voiture tout en pardonnant les erreurs. Les aides se règlent aussi une par une, de 0 à 1 : `abs`, `traction_control` (antipatinage), `stability_control` (trajectoire), `steer_help` (braquage au clavier).

Pour couper toutes les aides d'un coup : **G** en course (croix du bas sur la manette), ou `vehicle_equip` avec `aids: false`. La voiture ne se retient plus : un coup de volant pied au plancher la met en tête-à-queue. Le même bouton les rend.

## Régler

Demande-le avec tes mots, ou donne le nom du réglage à l'IA.

| Tu veux | Réglages |
|---|---|
| Plus d'adhérence | `tyre_grip`, `tyre_softness` (tendre : accroche, s'use vite) |
| Des pneus neige | `tyre_winter` à 1 |
| Des pneus comme les vrais | `measured: true` dans `vehicle_tyre` (voir « Pneus mesurés ») |
| Freiner plus court, plus longtemps | `brake_force`, `disc_front`, `brake_fade_temp` |
| Une voiture qui glisse de l'arrière | `front_drive` à 0, `stability_control` à 0, `antiroll_rear` plus grand |
| Une caisse qui bouge plus, ou reste à plat | `suspension` souple ou ferme dans `race_cars` ; en détail : `spring_front`, `spring_rear` (1,2 Hz souple, 2,2 ferme), `damper_bump`, `damper_rebound`, `antiroll_front`, `antiroll_rear` |
| Plus de puissance | `power_kw`, `torque_nm` |
| Tenir à grande vitesse | `downforce_front`, `downforce_rear` |
| Pas de dégâts | `damage_rate` à 0 |

L'outil `vehicle_set_params` change ces réglages, et `vehicle_status` montre la liste complète avec les valeurs de la voiture. Tout s'annule.

Dans une course, `race_cars` les prend dans `tuning`, posés sur ceux du style : « ma voiture pèse 1 200 kg et fait 300 kW ». Avec `vehicle`, la voiture reprend tout d'un fichier `.sevehicle` : réglages et modèle.

## Voir la mécanique

Capot ouvert ou carrosserie transparente, on voit tourner le moteur, la boîte et la direction : voir [Mécanique visible](Mecanique-visible).

## Essayer un réglage

« Combien de mètres pour s'arrêter sur la neige ? » L'outil `vehicle_bench` accélère, freine, tourne et enchaîne les freinages sur une piste virtuelle, sans toucher à la scène. Il compare chaque mesure à la loi du mouvement. Pour la berline, à 100 km/h :

| Sol | Distance d'arrêt |
|---|---|
| Asphalte sec | 40 m |
| Asphalte mouillé | 49 m |
| Neige | 152 m |

Après dix freinages de suite, les disques dépassent 500 °C et la même voiture a besoin de 51 m.

Le banc donne aussi les angles de la caisse (`body_deg`). À 100 km/h, la berline plonge de 1,9° au freinage et penche de 2,6° en virage ; la sportive, de 1,1° et 1,4°.

## Voir ce que fait chaque roue

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/voiture-reference.jpg" alt="Virage à 54 km/h : la vidéo de référence à gauche, SimpleEngine à droite, charge de chaque roue affichée" width="760"></p>

« Montre la charge des roues », ou la touche **F4** en jeu et dans l'éditeur : une flèche monte sous chaque roue, rouge si elle est surchargée, bleue si elle est allégée. Roues braquées, leurs axes se dessinent et se croisent au centre du virage.

« Compare cette voiture à la référence » : `vehicle_bench` avec `reference: true` joue cinq essais (accélération, freinage, braquage, virages, dos-d'âne) et rend chaque mesure à côté de la valeur attendue. Dans l'éditeur, l'atelier de véhicules fait la même chose et trace la courbe de chaque roue.

| Où | Quoi |
|---|---|
| `vehicle_status` | `wheels` : charge, débattement, dérive, glissement, vitesse et angle de chaque roue |
| Luau | `vehicle.wheels(voiture)`, `vehicle.compare(voiture)` |
| Ralenti | `scene.speed(0.1)` en Luau, `run` avec `speed` par MCP ; jeu en solo seulement |

La démo [`demos/voiture-reference`](https://github.com/ThomasGJack/SimpleEngine/tree/main/demos/voiture-reference) joue ces cinq essais, une scène par essai, et trois chocs au ralenti ([des voitures qui se déforment](Voitures-deformables#comparer-à-de-vrais-essais)).

## Les roues d'un modèle de Blender

Les roues tournent, braquent et suivent les bosses si chacune est un objet à part, avec son origine au centre de la roue :

| Nom | Roue |
|---|---|
| `wheel_fl`, `wheel_fr` | avant gauche, avant droite |
| `wheel_rl`, `wheel_rr` | arrière gauche, arrière droite |
| `hub_fl`, `hub_fr`, `hub_rl`, `hub_rr` | étrier : braque sans tourner (facultatif) |

Les noms français marchent aussi (`roue_avg`, `roue_avd`, `roue_arg`, `roue_ard`). La caisse, seule, plonge au freinage et penche en virage. Une matière de vitre transparente est dessinée en vrai verre de près.

## Volant, compteurs et feux

Ces objets s'animent tout seuls s'ils portent ces noms. Le nom avant le point est la pièce qui les porte :

| Nom | Effet |
|---|---|
| `interior.steering_wheel` | Le volant tourne avec les roues |
| `interior.needle_speed_280` | Aiguille de vitesse ; 280 km/h au bout du cadran |
| `interior.needle_rpm_8000` | Compte-tours ; 8 000 tr/min au bout du cadran |
| `interior.needle_fuel`, `interior.needle_temp` | Essence et température |
| `interior.dial` | Écran ou cadran éclairé, contact mis |
| `headlight_l.low`, `.high`, `.drl` | Croisement, plein phare, feu de jour (`headlight_r` à droite) |
| `taillight_l.tail`, `.brake`, `.reverse` | Position, frein, recul ; troisième feu de frein : `trunk.brake` |
| `headlight_l.indicator`, `taillight_l.indicator` | Clignotants ; aussi `mirror_l.indicator` |

- **Volant et aiguilles** : origine sur l'axe, Z local tourné vers le conducteur, rotation gardée (ne pas l'appliquer). Dessiner les aiguilles à zéro : elles tournent de 240° jusqu'au maximum, de 90° pour l'essence et la température.
- **Feux** : seulement la surface qui brille, avec une matière à **émission** de la couleur du feu allumé. Le moteur l'éteint et l'allume.

Les noms français marchent aussi : `habitacle.volant`, `habitacle.aiguille_vitesse_280`, `habitacle.aiguille_regime_8000`, `habitacle.cadran`, `phare_g.croisement`, `phare_g.route`, `phare_g.jour`, `feu_arriere_g.position`, `.frein`, `.recul`, `.clignotant`.

La nuit, les phares éclairent la route et les feux arrière rougissent le sol, même sur un modèle sans ces noms. Les phares sont automatiques ; une voiture garée reste éteinte. **H** klaxonne. En ligne : **C** pour les phares, **A** et **E** (Q et E en clavier anglais) pour les clignotants, qui s'arrêtent après le virage. « Mets les feux de détresse de la voiture » : `vehicle_set_params` avec `lights`. En Luau, c'est le composant `VehicleLights`.

## Sur le toit

Tiens **R** une seconde (croix du bas sur la manette, **Redresser** sur l'écran tactile) : la voiture se remet sur ses roues au même endroit. Le serveur décide ; elle doit être retournée et presque arrêtée. Pour une voiture sans joueur : `vehicle_drive` avec `buttons: ["righting"]`.

## Sol, météo et chocs

- L'adhérence change avec le sol : asphalte, terre, herbe, sable, neige, glace. La pluie et la neige de la scène comptent aussi.
- Sous la pluie, chaque roue sent l'eau qu'elle traverse. Dans une flaque, un pneu à 2,3 bar flotte vers 96 km/h ; un pneu usé ou mou flotte plus tôt.
- Les essuie-glaces partent seuls quand il pleut. `vehicle_equip` avec `wipers` les règle (`auto`, `off`, `pause`, `slow`, `fast`).
- Deux véhicules qui se percutent réagissent selon leur masse, leur vitesse et l'endroit du choc. Tous les joueurs voient le même choc.
- Un choc à l'avant affaiblit le moteur et freine la voiture dans l'air ; un choc sur le côté la fait tirer d'un côté, et un choc violent près d'une roue crève son pneu. `vehicle_status` montre les dégâts, `vehicle_set_params` avec `repair: true` répare.
- Un pneu trop chaud ou trop usé éclate.
- Un pneu percé se vide peu à peu, puis la voiture roule sur la jante. L'outil `vehicle_tyre` crève, gonfle ou remplace un pneu.

## Pneus mesurés

« Mets des pneus mesurés à cette voiture. » Ils suivent des mesures publiées et s'adaptent seuls à la voiture. Sans cela, elle garde ses pneus d'origine et sa conduite.

- **Chaleur.** La surface, le cœur et l'air du pneu ont chacun leur température. À froid, la voiture freine plus long ; tiède, elle accroche mieux ; trop chaud, le pneu glisse puis éclate.
- **Usure.** Environ 1 mm pour 10 000 km, plus vite s'il fait chaud ou si tu glisses. Pour un jeu où l'usure compte, monte `tyre_wear_rate`.
- **Dégâts.** Une roue bloquée fait un méplat. Un trottoir pris vite fait une hernie, qui finit par éclater. Les deux se voient sur la roue et font vibrer la manette.

« Fais chauffer ce pneu puis donne sa courbe » : l'outil `tyre_bench` essaie le pneu seul (`angle`, `slip`, `load`, `camber`, `speed`, `water`, `temperature`, `pressure`), et rend un tableau, les mesures en face et une image. `test: "road"` compare l'usure à six vraies routes.

## Le bruit du moteur

Le moteur est calculé pendant le jeu, cylindre par cylindre : il n'y a aucun fichier son à fournir. Chaque voiture en a déjà un, qui suit sa puissance, son régime et son poids. Pour le changer, demande-le :

- « Donne à ma voiture le bruit d'un gros V8 américain. »
- « Un échappement libre, avec des pétarades quand je lève le pied. »
- « Fais-moi écouter la voiture du joueur. »

| Caractère | Ce qu'on entend |
|---|---|
| `berline`, `citadine` | quatre ou trois cylindres, discrets |
| `sportive`, `gt`, `piste` | six cylindres à plat, V8 aigu, V10 de course |
| `muscle`, `police` | V8 américain qui gronde |
| `rallye` | quatre cylindres turbo, pétarades |
| `tout_terrain`, `camion` | diesels |
| `moto`, `electrique` | bicylindre, sifflement électrique |

### Changer tout le moteur

« Mets un V8 6,2 L avec double sortie sport » : la pièce 3D sous le capot, la puissance, le poids et le bruit suivent ensemble. Ça marche aussi pour un camion et une moto. Dans l'éditeur, c'est la section **Moteur** de l'Atelier.

- « Un flat-6 de 3,8 L », « un V6 turbo de 400 ch », « un vieux V8 froid sans silencieux ».
- « Ajoute un compresseur et enlève le silencieux. »
- « Passe l'angle du V à 60 degrés. »

```lua
vehicle.set_engine(voiture, { describe = "un V8 6,2 L avec double sortie sport" })
vehicle.set_engine(voiture, { change = { supercharger = 1, exhaust = { muffler_l = 0 } } })
vehicle.set_engine(voiture, { celsius = 5 }) -- froid : il chauffe en tournant
```

| Pièce | Ce qu'elle change |
|---|---|
| `muffler_l`, `resonator_l`, `packing` | Volume des silencieux et laine : plus gros, plus calme |
| `pipe_length`, `pipe_mm` | Un tuyau long sonne plus grave ; trop fin, il étouffe le moteur |
| `outlets` | Une ou deux sorties ; en V, une ligne par rangée |
| `bank_angle`, `firing_order` | Le rythme des explosions, régulier ou haché |
| `supercharger`, `turbo` | Sifflement et puissance en plus |
| `wear`, `celsius` | Usure et température |

L'outil MCP est `vehicle_engine`. Sans rien changer, il lit le moteur et compare les explosions entendues à celles du calcul. Sans voiture, `describe` et `position` posent le moteur seul au sol.

### Régler seulement le bruit

L'outil MCP est `vehicle_sound` : `preset` choisit le caractère, `settings` règle le détail (cylindres, silencieux, turbo, pétarades…), `preview` enregistre un essai complet en `.wav`. Dans une course, `race_cars` a le même réglage sous le nom `engine`. En Luau : `entity.set(id, "EngineSound", { cylinders = 8, layout = "v", cross_plane = true })`.

Les pneus, le vent et l'eau sur la route s'entendent aussi. Vu de l'habitacle, tout est plus sourd.

## Les dérapages

Le bruit et la fumée des pneus suivent ce que fait chaque roue : sa vitesse de glissement, sa charge et le sol qu'elle touche. Rien à régler.

| Sol | On entend | On voit |
|---|---|---|
| Goudron, béton | un crissement qui baisse quand la voiture ralentit | fumée de gomme, traces noires |
| Pavés | un crissement haché | fumée, traces |
| Gravier | des cailloux qui claquent | poussière, cailloux, sillons |
| Terre, sable, neige | un frottement grave | poussière ou poudre, mottes |
| Herbe | un frottement sourd, sans crissement | mottes, brins arrachés, terre à nu |
| Route mouillée | un chuintement | gerbes d'eau, pas de fumée |

Le sol vient de la couche de terrain (`road`, `grass`, `gravel`…) ou du matériau réel de l'objet (`asphalt`, `earth`, `granite`…).

- « Mets plus de fumée à cette voiture. »
- « Baisse le crissement des pneus. »
- « Fais-moi écouter un dérapage sur le gravier. »

L'IA utilise `vehicle_tyres`. À la main, le composant **Effets des pneus** (`TyreEffects`) règle `sound`, `smoke`, `dust` et `marks`. Les traces s'effacent au bout d'une minute et demie.

## Casser le décor

Une voiture lancée brise ce qui est cassable, seule ou en ligne : chaque joueur voit les mêmes morceaux. La voiture perd l'élan qu'elle donne. À 70 km/h, une berline garde presque toute sa vitesse après un poteau ou une clôture, et la moitié après un muret de 1,9 tonne.

| Obstacle | Outil et réglages |
|---|---|
| Muret | `destruction_object` : `kind: "wall"`, `size: [4, 1.2, 0.22]` (brique) |
| Poteau de bois | `structure_object` : `kind: "post"`, `material: "pine"`, `size: [0.2, 5, 0.2]` |
| Poteau de béton | le même avec `material: "concrete"`, `size: [0.25, 5, 0.25]` |
| Lampadaire d'acier | le même avec `material: "steel"`, `size: [0.12, 5, 0.12]`, `shell: 0.004` (creux) |
| Clôture | pieux `post` de `[0.1, 1.2, 0.1]` tous les 1,5 m, planches `beam` de `[3.1, 0.12, 0.04]` posées contre eux, en `pine` |
| Glissière | poteaux d'acier de `[0.1, 0.7, 0.1]`, `shell: 0.005`, et une lisse `beam` de `[3.1, 0.3, 0.08]`, `shell: 0.003` |
| Cabane | quatre `wall` de brique et une `slab` de béton par-dessus : elle s'effondre quand la voiture emporte un mur porteur |

`position` est le milieu du dessous de l'élément. Deux éléments tiennent ensemble s'ils se touchent à 2 cm près. Un objet cassable ne porte pas de modèle détaillé une fois brisé : ses morceaux reprennent sa matière.

Les glissières et les obstacles qu'un jeu de course pose lui-même le long du tracé ne cassent pas. Pour en avoir de cassables, mettre `barriers` à `false` et poser les siens.

## À savoir

- Les camions ont deux essieux.
- Pour les remorques, les motos, les engins, les bateaux et les avions, voir l'[atelier de véhicules](Atelier-de-vehicules).

Suite : [Jeu de voiture](Tutoriel-jeu-de-voiture) ou [Physique et matières](Physique-et-matieres).
