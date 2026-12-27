# Eau et liquides

Tu vas apprendre à poser un lac, à remplir une cuve et à faire flotter des objets selon leur matière.
La page montre aussi comment faire couler une rivière et inonder une vallée.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/flottaison.jpg" alt="Une cuve d'eau où flottent ou coulent des objets de matières différentes" width="760"></p>

## Quel composant choisir

| Besoin | Composant | Outil MCP | Menu Autre |
|---|---|---|---|
| Mer avec ses vagues et sa plage | `Water` et `Sea` | `sea_create` | |
| Océan ou lac dont le niveau ne change pas | `Water` | `liquid_surface` | Étendue d'eau |
| Bidon, aquarium, citerne avec robinet | `LiquidTank` | `liquid_tank` | Cuve d'eau |
| Rivière, inondation, plage, bassin qui se remplit | `LiquidFlow` | `liquid_flow` | Eau qui coule |
| Robinet, tuyau percé, pompe | `LiquidSource` | `liquid_source` | Source d'eau |
| Barrage qui s'ouvre | `LiquidGate` | `liquid_gate` | Vanne |

Le menu **Autres** se trouve dans la Hiérarchie de l'éditeur.

## Un lac

Dis « mets un lac de 40 m avec 5 m de fond ». En script :

```lua
local lac = liquid.surface({ position = { 0, 0, 0 }, size = { 40, 40 }, depth = 5, liquid = "eau" })
```

La hauteur de `position` est le niveau de l'eau. Le fond n'est pas créé : creuse le terrain ou pose un sol dessous. `wave_height` règle les vagues et `flow` le courant.

## Une mer

Dis « une plage avec du vent » : `sea_create` pose le sable, la mer et le vent. En script :

```lua
local mer = liquid.sea({ wind = 9, toward = { 1, 0 } })
```

La hauteur des vagues ne se règle pas, le vent la donne : 4 m/s pour une petite brise, 9 pour des vagues de plage, 15 pour une mer de 5 m, 20 pour une tempête de 9 m. Pour un lac ou une baie, `fetch_km` donne la largeur d'eau libre devant le vent. Les vagues se brisent selon la pente du fond : douce, elles moussent de loin ; raide, elles roulent près du bord.

Dis ensuite « vérifie la mer » : `sea_check` compare une bouée virtuelle aux lois publiées et joint une image.

## Une cuve

```lua
local cuve = liquid.tank({ size = { 1, 1, 1 }, contents = { { liquid = "eau", liters = 200 } } })
liquid.tank({ id = cuve, add = { { liquid = "huile de tournesol", liters = 50 } } })
```

L'huile se place au-dessus de l'eau, car elle est plus légère. Dans l'inspecteur, la section **Liquide réel** ouvre le robinet et vide la cuve. `outlet` décrit le trou de sortie : la cuve se vide plus vite quand elle est pleine, comme en vrai.

## Faire flotter

Donne une vraie matière à l'objet avec `matter_apply` : le chêne flotte, l'acier coule. Un objet dont la matière est inconnue flotte selon la densité de son collider. `liquid_state` indique quelle part de chaque objet est sous l'eau :

```lua
for _, corps in liquid.state({}).bodies do
    log.info(corps.id, corps.submerged_percent)
end
```

Les couleurs et les reflets viennent aussi de mesures réelles ; `liquid_optics` les donne pour chaque liquide.

## Une rivière d'une phrase

Dis « crée une rivière qui descend de la montagne à la mer ». Tu obtiens un pays entier : la montagne, ses ruisseaux, des cascades, des méandres et un delta. Il n'y a aucun point à placer, et l'eau coule dès que tu lances le jeu.

| Tu dis | L'IA utilise |
|---|---|
| « Un petit torrent avec trois cascades » | `river_create` |
| « Fais une crue » | `river_flood` |
| « Avance de mille ans » | `river_age` |
| « La rivière est-elle réaliste ? » | `river_check` |

Pendant une crue, l'eau se trouble et emporte la berge à l'extérieur des virages. Elle dépose le sable à l'intérieur. Les personnages, les voitures et les plantes suivent le nouveau sol. Un `wear` de 1 donne la vitesse réelle ; la valeur ordinaire, 60, montre en une minute ce qui prend une heure.

Quand la rivière est calme, le moteur ne la recalcule plus. Chaque geste s'annule avec Ctrl+Z.

## De l'eau qui coule

`LiquidFlow` calcule une eau qui suit le terrain, contourne les murs et ne disparaît pas.

| Tu dis | L'IA utilise |
|---|---|
| « Mets une source en haut de la colline » | `liquid_flow`, puis `liquid_source` |
| « Verse du miel sur la table » | `liquid_source` ou `liquid_pour` avec `position` et `liquid`, sans autre réglage |
| « Fais un barrage avec une vanne » | `liquid_gate` |
| « Renverse un seau d'eau sur la table » | `liquid_pour` |
| « Combien d'eau y a-t-il dans la cave ? » | `liquid_state` |

Tout mur fixe retient l'eau. Supprime-le et la vallée est inondée.

```lua
local vallee = liquid.flow({ position = { 0, 0, 0 }, size = { 200, 200 } })
liquid.source({ position = { -80, 12, 0 }, liters_per_second = 500 })
if liquid.at({ 0, 1, 0 }).wet then
    log.info("la tête est sous l'eau")
end
```

L'étendue est découpée en cases, dont `cell` donne la taille : 2 m pour une vallée de 1 km, 25 cm pour un ruisseau sur 100 m. `rain` fait pleuvoir dessus.

Pour une plage avec des vagues, règle le bord de l'étendue :

```json
{ "position": [0, 0, 0], "size": [100, 100], "edges": { "swell": { "level": 0, "height": 1, "period": 8 } } }
```

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/plage.jpg" alt="Des vagues qui arrivent sur une plage" width="760"></p>

### Un liquide versé

Un liquide versé avec `liquid_pour` est calculé en entier pendant le jeu dès la qualité moyenne : pression, viscosité, tension de surface, adhérence aux parois. La boue ne coule qu'au-delà d'une certaine pente et la lave refroidit en s'étalant. Le miel s'enroule et fait un tas, l'eau file le long des bords, sans réglage particulier.

Le calcul tourne à côté de l'image et sa finesse suit la qualité choisie. Si la machine ne suit pas, il s'allège tout seul, et un calcul en retard ne bloque jamais l'image. Sur le PC fixe de la page [Performances](Performances), cinq liquides versés en même temps en qualité haute, en 1280 × 720, tiennent 60 images par seconde, à quelques images près. En qualité ultra, le miel et l'eau versés ensemble prennent environ 13,7 ms par image.

### Le courant creuse le terrain

`erosion` règle la vitesse à laquelle l'eau use un terrain : 0 jamais (par défaut), 1 comme dans la réalité, 60 pour voir une heure en une minute. Le sable part vite, l'argile résiste, la roche ne bouge pas. Ta carte n'est pas modifiée : `reset` la remet comme au départ.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/erosion.jpg" alt="Une rivière qui a creusé son lit dans le terrain" width="760"></p>

### Boue, lave et autres

`liquid` accepte les liquides de la bibliothèque : « boue », « lave », « pétrole », « miel »… La boue s'arrête sur une pente. La lave luit, chauffe ce qu'elle touche et enflamme le bois.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/lave.jpg" alt="Une coulée de boue et une coulée de lave" width="760"></p>

### Avec le reste du jeu

L'eau d'une crue éteint les feux qu'elle recouvre et conduit le courant d'une lampe tombée dedans. Les personnages sont freinés, nagent et sont emportés sans réglage. En ligne, le serveur calcule l'eau : tous les joueurs voient la même crue, pour moins de 20 Ko/s chacun.

## Limites

- Un lac `Water` garde toujours le même niveau : il ne déborde pas et ne se vide pas.
- Un objet qui tombe dans un lac ou une cuve ne fait pas d'éclaboussure.
- Une eau qui coule n'a qu'une hauteur à chaque endroit : elle ne peut pas inonder deux étages l'un au-dessus de l'autre.
- Une étendue qui coule contient un seul liquide.
- Dans une étendue qui coule, la lave ne refroidit pas. Elle ne blesse pas non plus toute seule les personnages. Un script peut le faire avec `liquid.at`.
- La pression de l'eau ne casse pas un mur trop faible, et l'herbe ne remarque pas que le sol a été creusé.

**Suite :** [Physique et matières](Physique-et-matieres) · [Monde et génération](Monde-et-generation) · [API Luau](API-Luau)
