# Vaisseaux spatiaux

Décoller, faire le tour de la Terre, s'amarrer à une station et revenir se poser, sans écran de chargement. Les orbites suivent les vraies lois de la gravité ; l'ordinateur de bord pilote à ta place si tu le veux.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/station.jpg" alt="Station en orbite au-dessus de la Terre, avec les côtes et la fine couche d'air" width="760"></p>

## Premier vol

Demande à l'IA : « Pose une fusée ici, mets une station en orbite à 400 km, et va t'y amarrer. » L'éditeur n'a pas de panneau pour l'espace : tout passe par l'IA ou par un script Luau.

| Étape | Outil MCP | Luau |
|---|---|---|
| Station en orbite | `space_ship` avec `kind: "station"`, `orbit: { altitude: 400000, ahead: 40 }` | `space.ship` |
| Fusée au sol | `space_ship` avec `kind: "rocket"`, `position: [0, 0, 0]` | `space.ship` |
| Monter à bord | `space_board` avec `id` (toi) et `ship` | `space.board` |
| S'amarrer | `space_fly` avec `goal: "dock"`, `target` | `space.fly` |
| Se détacher, rentrer | `space_fly` avec `goal: "undock"`, puis `goal: "land"` | `space.fly` |
| Tout mesurer | `space_state` | `space.state` |

La fusée revient à moins de 100 m de son pas de tir, la navette à moins de 200 m. Pour un autre endroit, donne `at: [x, y, z]`. Il doit se trouver sous l'orbite : pars de l'équateur (latitude 0) pour retrouver une station qui tourne au-dessus de lui.

## Choisir un vaisseau

| Modèle | Caractère |
|---|---|
| `rocket` | fusée à deux étages et capsule, va en orbite et en revient |
| `shuttle` | navette de science-fiction : va où tu pousses et s'arrête quand tu lâches, sans carburant à surveiller |
| `lander` | module d'atterrissage, pour la Lune |
| `station` | sans moteur, à laisser en orbite |

`plan` change les étages, la poussée, le bouclier ou la vitesse d'atterrissage ; `cabin` change la pesanteur à bord.

## Piloter en ligne

Rien à régler : dès qu'un vaisseau est posé dans une partie en ligne, approche-toi de son pied et appuie sur F. Tu montes à bord, aux commandes si personne ne pilote. Les touches s'affichent à l'écran.

| Clavier | Manette | Effet |
|---|---|---|
| F | bouton du haut | monter, prendre ou quitter les commandes, descendre près de la porte quand le vaisseau est posé |
| Espace, X | gâchettes | avancer, reculer |
| Z, S, Q, D | stick gauche | baisser ou lever le nez, pencher |
| A, E | L1, R1 | tourner sur soi |
| C | croix haut | larguer un étage, ou se détacher d'une station |
| O | croix gauche | l'ordinateur de bord va en orbite |
| G | croix droite | il rentre se poser au point de départ |

- Un seul pilote à la fois ; les autres marchent à bord et voient le même vol.
- Pour poser la navette, tiens X : elle se redresse et ralentit toute seule. Pour une fusée, appuie sur G.
- Si le pilote quitte les commandes ou perd sa connexion, la navette reste en l'air et la fusée va se poser toute seule. Un passager peut reprendre les commandes avec F.

Pour choisir toi-même qui pilote :

| Demande | Outil MCP | Luau |
|---|---|---|
| Mettre quelqu'un aux commandes | `space_board` avec `ship` et `pilot: true` | `space.board`, puis `space.pilot(joueur)` |
| Lui retirer les commandes | `space_board` avec `pilot: false` | `space.pilot(joueur, false)` |
| Désactiver la touche F | `space_ship` avec `cabin: { open: false }` | `space.ship` |
| Tenir des touches à la place du pilote, pour un essai | `space_fly` avec `keys: ["push", "left"]` | `space.fly` |

## Piloter au clavier en solo

Le moteur fournit un script de pilotage, [`piloter_vaisseau.luau`](https://github.com/ThomasGJack/SimpleEngine/blob/main/assets/scripts/piloter_vaisseau.luau). Copie-le dans le dossier `assets/scripts` de ton projet, puis donne au vaisseau un composant **Script** dont `path` vaut `piloter_vaisseau.luau`. En ligne, il ne sert à rien : voir plus haut.

| Touche | Effet |
|---|---|
| Espace, X | avancer, reculer |
| Z, S | baisser ou lever le nez |
| Q, D | pencher à gauche ou à droite |
| A, E | tourner sur soi |
| F | larguer un étage |
| O | l'ordinateur de bord va en orbite |
| G | il rentre se poser au point de départ |

La navette s'arrête quand tu lâches tout. En orbite, elle garde son élan, comme dans l'espace.

## Choisir un ciel

`space_system` avec `preset` : `terre`, `terre_lune` ou `petite`, une planète de 60 km de rayon où une orbite dure quelques minutes, pratique pour un jeu court. Tu peux aussi décrire tes propres astres.

Quand tu joues seul, `warp` accélère le temps : à 1 000, un tour de la Terre passe en 6 secondes. À plusieurs, le temps reste normal.

## Marcher à bord

On marche dans la cabine comme au sol, pendant tout le vol, seul ou à plusieurs. Les joueurs, les PNJ et les objets y sont stables, même quand la fusée accélère ou tourne.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/terre.jpg" alt="La Terre vue de l'orbite, sous ses nuages" width="760"></p>

## Dans un script

```lua
function on_start(self: EntityId)
    local fusee = space.ship({ kind = "rocket", position = { 0, 0, 30 } })
    space.board(self, fusee)
    space.fly({ id = fusee, goal = "orbit", altitude = 400000 })
end
```

Suite : [Atelier de véhicules](Atelier-de-vehicules) ou [API Luau](API-Luau).
