# Saisons et nature

Une forêt qui jaunit, un champ qui meurt de soif, un lac qui gèle, des cerfs qui descendent dans la vallée en hiver : dans SimpleEngine, la nature vit toute seule, à partir de la date et du climat.

## En une phrase

Dites à l'IA :

- « Fais vivre les saisons, avec une année en deux heures. »
- « Plante une forêt de chênes et de bouleaux de 300 m. »
- « Ajoute un champ de maïs arrosé et un troupeau de cerfs. »

Dans l'éditeur, sélectionnez l'environnement : la section **Saisons** de l'inspecteur choisit la saison, la durée d'une année et le climat.

## Le temps qui passe

`season_set` lance tout avec des réglages qui marchent : climat tempéré, 15 avril, un jour en 24 minutes.

| Réglage | Effet |
|---|---|
| `climate` | `temperate`, `oceanic`, `continental`, `mediterranean`, `mountain`, `boreal`, `tropical` |
| `month`, `day` | la date |
| `year_minutes` | durée réelle d'une année ; 0 fige la date |
| `active_radius` | distance aux joueurs où les plantes sont calculées chaque jour |

`season_skip` avance de plusieurs jours d'un coup, `season_forecast` donne les prévisions, `season_state` dit la date, la température, la neige et la glace.

La durée du jour, la hauteur du soleil, la neige et la météo suivent la date et la latitude.

## Les plantes

| Outil | Ce qu'il fait |
|---|---|
| `plants_create` | forêt, champ, verger, prairie ou potager, en une seule entité |
| `plants_state` | nombre, taille, étape, eau du sol, récolte possible |
| `plants_water`, `plants_set` | arroser une fois, ou un peu chaque jour |
| `plants_harvest` | récolter ce qui est mûr, en kilos |
| `plants_cut`, `plants_burn` | couper ou brûler d'un coup, en entier ou autour d'un point |
| `plants_ignite`, `plants_extinguish` | allumer un vrai incendie qui avance seul, l'éteindre |
| `plants_sow` | ressemer un champ |

Une plante a besoin d'eau, de lumière et de chaleur. Sans eau, un champ sèche puis meurt. Une forêt coupée ou brûlée repousse aux printemps suivants.

## Les animaux et la glace

`animals_add` crée un groupe : cerfs, moutons, vaches, chevaux, lapins, loups, oies. Ils broutent, ont des petits au printemps, partent quand l'herbe manque ou que le froid arrive, et meurent de faim ou de vieillesse. `animals_hunt` en retire et donne la viande.

Un lac gèle quand le froid dure. À partir de 10 cm, on marche dessus ; au dégel, ce qui est resté dessus tombe à l'eau.

## Un grand monde sans ralentir

Seules les zones proches d'un joueur sont calculées chaque jour. Les autres attendent, puis rattrapent les jours manqués quand quelqu'un revient : le résultat est le même que si elles n'avaient jamais cessé de vivre. Un million de plantes calculées chaque jour coûte environ 0,2 ms par tick, dans une année de 30 minutes.

Tout s'écrit aussi en Luau : `season.set`, `plants.create`, `animals.add`… Voir l'[API Luau](API-Luau).

Pas encore fait : la fonte des neiges ne gonfle pas les rivières (elle attend l'eau à grande échelle).

## Incendies

« Mets le feu à la forêt » suffit : `plants_ignite` allume, et le feu avance ensuite tout seul pendant que le jeu tourne.

- **Ce qui le fait avancer :** l'herbe et les feuilles mortes, l'air sec, le vent, la montée. Une prairie de fin d'été part vite, une prairie verte de printemps ne prend pas.
- **Ce qui l'allume :** `plants_ignite`, un objet en flammes, la lave, la foudre d'un orage.
- **Ce qui l'arrête :** la pluie, un jet d'eau (`spray_create`), un terrain sans plantes, l'eau, la neige, ou `plants_extinguish`.
- **Les arbres :** un feu bas roussit les troncs et tue les petits. Assez fort sous des conifères, il gagne les cimes et va bien plus vite. Les espèces à écorce épaisse survivent mieux.
- **Les objets :** les flammes chauffent ce qu'elles touchent. Une toile de tente prend feu tout de suite ; une grosse planche résiste au passage d'un feu d'herbe, qui ne dure que quelques secondes.

`plants_state` donne `fire` (surface en feu, part brûlée, puissance, plantes tuées) et `fire_risk` : la vitesse et la hauteur de flamme qu'aurait un feu maintenant. Les plantes repoussent aux printemps suivants.
