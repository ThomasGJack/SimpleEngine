# Eau et liquides

Une rivière, une inondation, un seau renversé : l'eau de SimpleEngine coule pour de vrai. Elle suit le terrain, contourne les murs et rien ne se perd.

## Demander à l'IA

- « Mets une source en haut de la colline » : `liquid_flow`, puis `liquid_source`.
- « Fais un barrage avec une vanne » : `liquid_gate`. Tout mur fixe retient aussi l'eau ; supprime-le, la vallée est inondée.
- « Renverse un seau d'eau sur la table » : `liquid_pour`.
- « Fais une plage avec des vagues » : `liquid_flow` avec `edges: {"swell": {"height": 1, "period": 8}}`.
- « Combien d'eau y a-t-il dans la cave ? » : `liquid_state`.

Dans l'éditeur, les boutons **Eau qui coule**, **Source d'eau** et **Vanne** sont dans le menu **Autres** du panneau Objets.

## Quel composant choisir

| Besoin | Composant | Outil MCP |
|---|---|---|
| Rivière, inondation, plage, bassin qui se remplit | `LiquidFlow` | `liquid_flow` |
| Océan ou lac dont le niveau ne change pas | `Water` | `liquid_surface` |
| Bidon, aquarium, citerne avec robinet | `LiquidTank` | `liquid_tank` |
| Robinet, tuyau percé, pompe | `LiquidSource` | `liquid_source` |

Une étendue de 1 km se calcule avec des cases de 2 m ; pour un ruisseau, prends une étendue plus petite et des cases de 25 cm (`cell`).

## En Luau

```lua
local vallee = liquid.flow({ position = { 0, 0, 0 }, size = { 200, 200 } })
liquid.source({ position = { -80, 12, 0 }, liters_per_second = 500 })
if liquid.at({ 0, 1, 0 }).wet then
    log.info("la tête est sous l'eau")
end
```

## Creuser le terrain

`erosion` règle la vitesse à laquelle le courant use un terrain (`terrain_create`) : 0 jamais (par défaut), 1 comme dans la réalité, 60 pour voir une heure en une minute. Le sable part vite, l'argile résiste, la roche ne bouge pas. Ta carte n'est pas modifiée : `reset` la remet comme au départ.

## Autres liquides

`liquid` accepte tous les liquides de la bibliothèque : « boue », « lave », « pétrole », « miel »… Chacun coule selon sa densité et sa viscosité. La boue s'arrête sur une pente, la lave luit, éclaire autour d'elle, chauffe ce qu'elle touche et enflamme le bois en quelques minutes.

L'eau d'une crue éteint les feux qu'elle recouvre, conduit le courant d'une lampe tombée dedans, étouffe les sons et reçoit l'eau de la glace qui fond.

## En ligne

Le serveur calcule l'eau et l'envoie : tous les joueurs voient la même crue, pour moins de 20 Ko/s chacun. Les personnages sont freinés, nagent et sont emportés sans réglage.

## Limites

- Il n'y a qu'une hauteur d'eau à chaque endroit : une étendue ne peut pas inonder deux étages l'un au-dessus de l'autre.
- Une étendue contient un seul liquide.
- La lave ne refroidit pas et ne blesse pas toute seule les personnages : un script peut le faire avec `liquid.at`.
