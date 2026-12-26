# Mécanique visible

Toute voiture a un vrai moteur sous son capot : le vilebrequin entraîne les bielles et les pistons, les soupapes s'ouvrent au bon moment, les pignons ont le bon nombre de dents. Rien à assembler : ouvre le capot. Capot fermé, la mécanique ne coûte rien.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/mecanique-coupe.jpg" alt="Moteur en coupe, avec le nom de ses pièces" width="760"></p>

## Demander une vue

« Montre le moteur de cette voiture en vue éclatée, puis passe la troisième au ralenti » : l'IA utilise l'outil `vehicle_mechanics`. Dans l'éditeur, la section **Mécanique** de l'atelier fait la même chose. Dans un script :

```lua
vehicle.show_mechanics(voiture, { view = "exploded" })
vehicle.show_mechanics(voiture, { gear = 3, slow_motion = 0.05 })
vehicle.show_mechanics(voiture, { view = "section", focus = "gearbox", flow = true })
```

| Réglage | Effet |
|---|---|
| `view` | `hood` (capot ouvert), `transparent`, `section` (coupe), `exploded` (pièces écartées et nommées), `closed` |
| `focus` | Un seul groupe : `engine`, `gearbox`, `differential`, `exhaust`, `bearings`, ou `all` |
| `flow` | Allume le chemin du couple, du moteur aux roues |
| `labels` | Nom de chaque pièce, dans la langue du joueur |
| `slow_motion`, `gear` | Ralenti de la mécanique à l'écran, et rapport engagé |
| `bench` | Le moteur tourne sans conducteur, voiture arrêtée |

## Choisir son moteur

`cylinders` va de 1 à 16 (12 en ligne), `layout` vaut `en_ligne`, `v`, `a_plat` ou `electrique`, et `gears` donne les démultiplications de la boîte. L'image et le bruit suivent ; la puissance se règle à part, avec `vehicle_set_params`. Pour changer aussi la puissance et l'échappement, d'une phrase : [le moteur complet](Voitures-realistes#changer-tout-le-moteur).

## Démonter et mettre en panne

```lua
vehicle.show_mechanics(voiture, { faults = { dead_cylinders = { 3 } } }) -- il boite, pousse moins et tremble
vehicle.show_mechanics(voiture, { remove = "crankshaft" })               -- le moteur s'arrête
vehicle.show_mechanics(voiture, { repair = true })
```

| Panne | Ce qui change |
|---|---|
| `dead_cylinders` | Un cylindre ne donne plus : bruit qui boite, moins de couple |
| `belt` | Courroie cassée : plus d'alternateur ni de direction assistée |
| `timing` | Distribution cassée : le moteur s'arrête |
| `mount` | Silentbloc mort : le bloc saute et cogne |
| `gear` | Dent abîmée sur ce rapport : claquement et couple qui passe mal |

`remove` et `refit` démontent et remontent une pièce par son nom. `replace` met un `.glb` à sa place : `{ replace = { piston_2 = "models/mon_piston.glb" } }`. En ligne, tous les joueurs voient la même panne et le même rapport. `vehicle.mechanics(voiture)` rend l'état, les dents, les régimes et les noms.

## Un moteur dans son propre modèle

Un modèle qui contient déjà ses pièces garde les siennes : donne à ses objets les noms du tableau plus bas. SimpleEngine anime aussi la direction, la suspension et les ouvertures.

Le break Cévenne de [`demos/piste-essais`](https://github.com/ThomasGJack/SimpleEngine/tree/main/demos/piste-essais) montre tout cela sur une piste d'essai.

## Commander la voiture

« Ouvre le coffre », « baisse la vitre du conducteur », « montre-moi le moteur au ralenti » : l'IA utilise l'outil `vehicle_equip`. Dans un script :

```lua
vehicle.equip(voiture, { doors = { fl = 1 }, windows = 1 })
vehicle.equip(voiture, { press = "window_fl" })               -- comme un doigt sur le bouton
vehicle.equip(voiture, { gearbox = "manual", gear = 2 })
vehicle.equip(voiture, { cutaway = true, slow_motion = 0.01 }) -- mécanique 100 fois plus lente
local bouton = vehicle.control_at(voiture, oeil, direction)    -- bouton regardé
```

| Réglage | Effet |
|---|---|
| `doors`, `windows`, `hood`, `trunk` | De 0 (fermé) à 1 (ouvert). Une vitre met environ quatre secondes à descendre, comme une vraie |
| `wipers`, `rear_wiper` | Essuie-glaces : `off`, `pause`, `slow`, `fast` |
| `gearbox`, `gear` | `automatic`, ou `manual` avec un rapport de −1 (marche arrière) à 8 ; 0 est le point mort |
| `engine`, `parking_brake` | Moteur en marche, frein à main serré |
| `cutaway` | Carrosserie et carters transparents |
| `slow_motion` | Vitesse de la mécanique à l'écran seulement ; la voiture roule normalement |
| `press` | Appuie sur un bouton du modèle, par son nom |

Les portières, les vitres et la boîte sont les mêmes pour tous les joueurs d'une partie en ligne.

## Noms des objets

Un objet par pièce dans le `.glb`, avec son origine sur son axe. L'avant de la voiture regarde vers −Z. `fl`, `fr`, `rl` et `rr` désignent les roues et les portières : avant gauche, avant droite, arrière gauche, arrière droite.

| Partie | Noms |
|---|---|
| Moteur | `engine.crankshaft`, `engine.flywheel`, `engine.rod_1`…, `engine.piston_1`…, `engine.camshaft_in`, `engine.camshaft_ex`, `engine.valve_in_1`…, `engine.pulley_crank`, `engine.fan`, `engine.turbo_shaft` |
| Carters | `engine.block`, `engine.head`, `engine.sump`, `engine.gearbox_case`… Transparents en vue éclatée |
| Boîte | `engine.shaft_in`, `engine.shaft_out`, `engine.gear_1`…, `engine.dog_12`, `engine.fork_12`, `engine.differential` |
| Direction | `chassis.column`, `chassis.pinion`, `chassis.rack`, `chassis.tie_rod_l`, `chassis.tie_rod_r` |
| Suspension | `chassis.arm_fl`, `chassis.strut_fl`, `chassis.spring_fl`, `chassis.damper_rl`, `chassis.link_rl`, `chassis.upper_rl`, `chassis.toe_rl`, `chassis.driveshaft_fl` |
| Ouvertures | `door_fl`, `door_fl.window`, `door_fl.handle`, `hood`, `trunk`, `body.gas_rod_trunk_l`, `body.gas_tube_trunk_l` |
| Habitacle | `interior.steering_wheel`, `interior.gear_lever`, `interior.handbrake`, `interior.pedal_gas`, `interior.pedal_brake`, `interior.pedal_clutch`, `interior.stalk_l`, `interior.button_…`, `interior.knob_…`, `interior.screen` |
| Essuie-glaces | `body.wiper_l`, `body.wiper_r`, `trunk.wiper` |

Une pièce absente ne gêne pas les autres. La course des pistons, les engrenages et la longueur des bras sont lus dans le modèle.

## Un écran dans la voiture

L'écran central est une [interface en jeu](Interface-en-jeu) posée sur le modèle. Il peut montrer une carte, des boutons, et l'image d'une caméra : c'est la caméra de recul de la démo.

## Ce qui est calculé

- Les pistons suivent la vraie loi bielle-manivelle, et l'arbre à cames tourne deux fois moins vite que le vilebrequin.
- Chaque roue suit le sol sous son pneu : un pavé de 1 cm se sent, et l'amortisseur se comprime d'autant.
- Le bruit vient de l'allumage de chaque cylindre et traverse la ligne d'échappement. Aucun enregistrement : voir [Son et musique](Son-et-musique).

Le flux de l'air et la combustion ne sont pas simulés.
