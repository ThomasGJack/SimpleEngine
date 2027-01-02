# Physique et matières

Cette page t'apprend à faire tomber, rouler, casser et brûler des objets. Le moteur utilise les vraies grandeurs : une caisse en chêne pèse son poids, flotte et se fend comme du chêne.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/destruction-mur.jpg" alt="Un mur de briques qui s'écroule en morceaux" width="760"></p>

## Corps et colliders

Un objet a besoin de deux composants pour obéir à la physique. Le **corps** (`RigidBody3d`) dit s'il bouge. Le **collider** (`Collider3d`) est sa forme simplifiée, celle qui sert aux contacts.

```json
"RigidBody3d": { "kind": "dynamic" },
"Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
```

| `kind` | Comportement |
|---|---|
| `dynamic` | Tombe et réagit aux chocs |
| `fixed` | Ne bouge jamais : sol, mur |
| `kinematic` | Déplacé par un script, pousse les autres : ascenseur, plateforme |

Pour un modèle 3D, demande « donne-lui une collision adaptée » : `collider_fit` essaie les formes et garde la plus simple qui convient. Évite `mesh` sur un objet qui bouge. En 2D, les composants s'appellent `RigidBody` et `Collider`.

En Luau, une impulsion pousse un objet d'un coup sec :

```lua
function on_start(self: EntityId)
    timer.after(0.1, "frapper")
end

function frapper(self: EntityId)
    physics.impulse(self, { 0, 0, -20 })
end
```

`physics.raycast` dit ce qui se trouve dans une direction. `physics.set_gravity({ 0, -1.62, 0 })` te met sur la Lune.

## Articulations

Une articulation relie deux objets, ou un objet au décor. Dis « fais une porte qui s'ouvre à 110 degrés » :

```json
{ "id": 12, "kind": "hinge", "at": [2, 1, 0], "limits": [0, 110] }
```

| `kind` | Pour |
|---|---|
| `hinge` | Porte, roue, levier |
| `slider` | Tiroir, ascenseur |
| `ball` | Rotule |
| `spring` | Ressort |
| `rope` | Corde, treuil |
| `fixed` | Soudure |

`joint_create` pose le lien et `joint_set` le motorise, par exemple avec `{ "id": 12, "motor": { "position": 90 } }`. `mechanism_create` fabrique d'un coup une porte, un pont de cordes, une grue ou une corde.

## Matières réelles

Plus de 730 matières sont décrites avec leur densité, leur frottement et leur résistance. « Mets cette caisse en chêne raboté » appelle `matter_apply`. Dans l'éditeur, c'est la section **Matière réelle** de l'inspecteur.

```lua
material.apply({ entity = self, material = "chêne", finish = "raboté" })
```

L'objet reçoit alors un composant `RealMaterial`, son poids, ses frottements et son apparence. `matter_list` cherche une matière, `matter_info` donne ses valeurs et `matter_contact` dit comment deux matières glissent l'une sur l'autre. `matter_define` ajoute la tienne.

## Casser

« Un mur de briques de 4 m que je peux casser » appelle `destruction_object`. En script :

```lua
local vase = destruction.object({ kind = "vase", position = { 0, 1, 0 } })
if destruction.hit({ id = vase, speed = 12, mass = 1 }) then
    log.info("cassé !")
end
```

Les sortes sont `wall`, `pane` (vitre), `floor`, `crate`, `vase` et `block`. L'objet cède quand le choc dépasse la résistance de sa matière, et le script reçoit `on_break`, une seule fois par objet. Il porte le composant `Breakable` tant qu'il est entier, puis `Rubble` une fois brisé : `world.query("Rubble")` retrouve les objets brisés, et `"repair": true` les remet entiers.

Dans l'éditeur, le menu **Autres** crée un **Objet cassable**. L'inspecteur a les boutons **Rendre cassable**, **Frapper** et **Réparer**.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/destruction-verre.jpg" alt="Une vitre brisée en éclats" width="760"></p>

Chaque matière casse à sa façon : longs éclats, petits dés du verre trempé, échardes du bois, fissures du béton. La page [Casse en laboratoire](Casse-en-laboratoire) les montre, avec une machine d'essai.

En ligne, tous les joueurs voient les mêmes morceaux. `destruction_settings` limite leur nombre : 800 débris au plus par défaut.

## Objets mous

`soft_body` crée un objet qui s'écrase puis reprend sa forme (composant `SoftBody`). Sa souplesse vient de sa matière, ou de `young` si tu veux un effet précis : 0,01 pour de la gelée, 0,5 pour de la mousse, 5 pour du caoutchouc.

```lua
destruction.soft({ shape = "box", size = { 0.6, 0.6, 0.6 }, position = { 0, 2, 0 }, young = 0.03 })
```

## Feu, fumée et explosions

`fire_create` part d'une phrase : « feu de camp », « fumigène rouge », « grosse explosion avec des étincelles ». La flamme éclaire autour d'elle, la fumée contourne les murs et suit le vent.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/feu-de-camp.jpg" alt="Un feu de camp simulé, avec sa fumée" width="760"></p>

Le composant `SmokeFire` se règle avec la puissance du feu en kilowatts : 5 pour une torche, 100 pour un feu de camp.

```json
"SmokeFire": { "power": 100 }
```

Essaie `scenes/explosion_nuit.sescene`. Le feu suit les lois mesurées sur de vrais feux : une flamme de 60 kW monte à 0,80 m, un feu de camp à 1 m. Pour le vérifier, demande à l'IA « ce feu brûle-t-il comme un vrai ? » (`fire_check`), ouvre **Comparer aux vrais feux** sous les réglages du feu dans l'éditeur, ou lis `heat.fire_profile` dans un script. Le vent, presque nul au ras du sol, couche surtout la pointe des flammes ; un feu lointain se calcule plus grossièrement en gardant sa hauteur et sa lumière.

Au plus douze effets sont simulés dans une image ; pour des dizaines de petites flammes, préfère les particules (`effect_from_text`).

## Chaleur et incendies

Ici, le feu se propage pour de bon. Donne d'abord une vraie matière à tes objets, puis allume :

```lua
local caisse = entity.create({ Transform3d = { translation = { 0, 1, 0 } } })
material.apply({ entity = caisse, material = "pin" })
heat.object({ id = caisse, ignite = true })
```

Le bois noircit et perd sa solidité, le métal rougit, la glace fond. Le script de l'objet reçoit `on_fire`.

| Outil | Ce qu'il fait |
|---|---|
| `heat_object` | Chauffe, allume ou refroidit un objet |
| `heat_room` | Ajoute l'air d'une pièce, qui se remplit de fumée chaude |
| `heat_spray` | Arrose avec de l'eau ou de la mousse. Seule la mousse éteint un liquide en feu |
| `heat_state` | Donne la température et l'état des objets |
| `heat_at` | Dit si un endroit est dangereux pour quelqu'un |

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/incendie.jpg" alt="Un incendie qui gagne une forêt, le soir" width="760"></p>

## Électricité

Un circuit a besoin d'une source, d'un appareil et d'un câble :

```lua
local secteur = electric.device({ kind = "generator" })
local lampe = electric.device({ kind = "lamp", position = { 3, 2, 0 } })
electric.cable({ from = secteur, to = lampe, section = 1.5 })
```

`section` est la grosseur du câble en mm². Trop fin pour l'appareil, il chauffe et peut prendre feu. `electric_device` crée aussi batterie, moteur, radiateur, interrupteur, fusible et disjoncteur. `electric_magnet` pose un aimant, `electric_strike` fait tomber la foudre, `electric_state` mesure tensions et courants.

Pour un cordon qui peut casser, ajoute `flexible = true` et une longueur (`length`, en mètres). Si l'appareil s'éloigne trop, ses brins lâchent un à un ; avec moins de cuivre, le même courant chauffe le cordon jusqu'à faire fondre sa gaine. `repair = true` en pose un neuf.

## Cordes, câbles et ponts suspendus

Demande simplement : « attache la caisse à la grue avec un câble », « un pont suspendu sur le ravin », puis « combien de voitures avant qu'il casse ? ».

| Outil | Ce qu'il fait |
|---|---|
| `rope_create` | Tend une ficelle, une corde, un câble d'acier, une chaîne, un élastique ou un tuyau entre deux objets ou deux points |
| `rope_set` | Change la longueur, le genre, le diamètre, ou met le treuil en marche (`winch`) |
| `rope_state` | Donne la tension, la charge en kilos, l'usure et la part de la rupture |
| `bridge_create` | Crée un pont suspendu entre deux points, pour voitures ou pour piétons |
| `bridge_load` | Dit combien de voitures il tient |

Une corde pèse, s'enroule autour d'un poteau, frotte, s'use sur les arêtes et casse à sa vraie charge. Passée dans plusieurs poulies (`via`), elle démultiplie l'effort. Depuis un script, tout se règle par le composant `Rope` :

```lua
local corde = entity.get(id, "Rope")
corde.winch = -0.5 -- remonte la charge de 50 cm par seconde
entity.set(id, "Rope", corde)
```

Le pont se creuse sous les charges et se balance sous les pas et le vent. Trop chargé, ses câbles lâchent et le tablier tombe. Essaie le projet `demos/pont-suspendu`.

## Usure : rouille, saleté et rayures

Demande simplement : « vieillis cette grange de vingt ans », « une vieille voiture rouillée », « lave cette voiture ».

| Outil | Ce qu'il fait |
|---|---|
| `wear_age` | Vieillit un objet et ce qui y est attaché, d'après une phrase ou un nombre d'années, et montre l'avant et l'après |
| `wear_scratch` | Raye avec une clé, un clou, un caillou… si l'objet est assez tendre |
| `wear_clean` | Lave au jet, essuie, ponce ou repeint |
| `wear_dirty` | Ajoute de la boue ou de la poussière |
| `wear_state` | Donne la part rouillée, l'épaisseur perdue, la saleté et la résistance restante |
| `wear_settings` | Arrête l'usure, l'accélère, choisit l'air du lieu |
| `wear_trial` | Compare la rouille du moteur à la norme ISO 9223 |

Pendant le jeu, l'usure vit seule. Le calendrier fait rouiller ce qui est dehors, les chocs et les frottements rayent, les roues lèvent la boue, la pluie lave. L'air change tout : un acier nu perd quelques microns par an à la campagne, dix fois plus au bord de la mer, presque rien dans une pièce.

```lua
wear.age({ id = grange, text = "abandonnée depuis vingt ans au bord de la mer" })
wear.clean({ id = voiture, method = "jet" })
wear.settings({ speed = 365 }) -- un an d'usure par jour de jeu
```

Une matière réelle (`matter_apply`) dit comment l'objet s'use. Sans elle, le moteur devine d'après son nom : « tracteur » est une tôle peinte, « cabane » est en bois. Dans un modèle, les matières dont le nom contient « vitre », « glass », « pneu », « rubber » ou « cuir » se salissent sans rouiller.

## Machines : engrenages, treuils, grues et vérins

Demande simplement : « un moulin à eau qui fait tourner une scie », « une grue », puis « pourquoi elle ralentit ? ». Dans l'éditeur, **Autres > Machine** pose la même chose à la souris.

| Outil | Ce qu'il fait |
|---|---|
| `machine_create` | Construit une machine entière d'après une phrase, avec les bons rapports |
| `machine_part` | Ajoute une pièce ; donnée contre une autre (`to`), elle se pose à la bonne distance et se relie |
| `machine_set` | Règle, remplace ou répare une pièce ; ses voisines s'écartent si elle grandit |
| `machine_snap` | Recale les pièces mal posées |
| `machine_state` | Donne vitesses, efforts, énergie, et la phrase qui dit ce qui freine la machine |

Trente pièces : moteurs, manivelle, roue à eau, ailes de moulin, ressort, engrenages droits, coniques, à vis et planétaires, courroies, chaînes, bielles, cames, cliquets, freins, tambour de treuil, pompe, distributeur, vérin, scie, meule, ventilateur, dynamo.

Une machine a des limites. Une courroie trop chargée patine, des dents trop chargées sautent puis cassent, un vérin s'arrête quand la soupape s'ouvre, une grue trop chargée bascule. Un montage impossible s'explique : « ces deux roues tournent dans le même sens et se bloquent ».

Pour faire suivre une porte ou un bras, donne son numéro à `moves` : sa charnière ou sa glissière tourne avec la pièce. Pour lever une charge, un tambour enroule une vraie corde (`rope`). Depuis un script, tout passe par le composant `MachinePart` :

```lua
local moteur = entity.get(id, "MachinePart")
moteur.part.motor.on = -1 -- marche arrière
entity.set(id, "MachinePart", moteur)
```

Essaie le projet `demos/moulin-et-grue`.

## Gaz et pression

`gas_volume` crée l'air d'une pièce (`room`), un réservoir (`tank`), un ballon d'hélium (`balloon`) ou une cabine (`cabin`). `gas_link` les relie par une vanne, `gas_piston` pousse un vérin.

```lua
gas.blast({ position = { 0, 1, 0 }, tnt = 0.5 })
```

`gas_blast` fait exploser une charge, donnée en kilos de TNT : 0,1 pour une grenade. Les murs abritent ce qui est derrière. Une pièce pleine de méthane explose aussi si tu l'allumes avec `gas_ignite`.

## Bâtiments qui s'effondrent

`structure_object` crée des poteaux, poutres, dalles, murs porteurs ou un immeuble entier (`"kind": "building"`). Chaque élément porte son poids et ce qui repose dessus. Retire un poteau : la charge passe aux voisins, qui tiennent ou cèdent.

| Avant | Après |
|---|---|
| <img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/immeuble-avant.jpg" alt="Un immeuble intact" width="380"> | <img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/immeuble-apres.jpg" alt="Le même immeuble après la perte de poteaux" width="380"> |

`structure_state` montre les éléments les plus chargés, `structure_push` en pousse un, `debris_clear` déblaie. Avec `"kind": "pieces"`, les maisons bâties par les joueurs deviennent porteuses à leur tour.

Dans l'éditeur, ces objets sont dans le menu **Autres** du panneau Objets. Leurs réglages apparaissent dans l'inspecteur : **Chaleur et feu**, **Électricité**, **Gaz**, **Structure porteuse**.

## Des tas de gravats

Dis à ton IA « verse un tas de gravats ici », ou donne le composant `LooseDebris` à un objet. Des milliers de morceaux tombent, s'empilent et roulent quand quelque chose les pousse.

| Réglage | Rôle | Par défaut |
|---|---|---|
| `count` | nombre de morceaux, 60 000 au plus | 2 000 |
| `area` | zone de chute, en mètres | 3 × 3 |
| `size` | côté du plus petit et du plus grand, en mètres | 0,06 à 0,22 |
| `pour` | morceaux versés par seconde ; 0 : tous à la fois | 0 |
| `settled` | le tas est déjà posé quand on arrive | oui |
| `broken` | coins cassés, de 0 (caisses) à 1 (pierres) | 1 |
| `color` | couleur | gris pierre |

C'est du décor : chaque joueur calcule son tas sur sa carte graphique. Il ne bloque personne et ne ralentit pas le serveur. Pour des morceaux qui comptent dans la partie, casse un vrai objet.

## Choisir le solveur

Le **solveur** calcule comment les objets se poussent. Il y en a deux, et le moteur prend le plus rapide à chaque instant : le sien dans une foule de plus de mille objets en mouvement, celui de Rapier sinon. Tu n'as rien à régler. Le solveur du moteur tient aussi mieux les charges très lourdes posées sur des objets légers et les longues chaînes : pour l'imposer, pose `PhysicsBudget` sur un objet de la scène, avec `"solver": "simple"`. Pour comparer, demande à ton IA « compare les deux solveurs ».

## Limites

- Les métaux et les caoutchoucs ne peuvent pas être rendus cassables : en vrai, ils plient.
- Les objets mous coûtent plus cher que les autres. `cells`, de 2 à 10, règle leur finesse.
- L'eau retenue derrière un mur ne le fait pas céder par sa pression.

**Suite :** [Eau et liquides](Eau-et-liquides) · [Voitures réalistes](Voitures-realistes) · [Scripts Luau](Scripts-Luau)
