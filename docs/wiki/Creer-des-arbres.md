# Créer des arbres

Tu vas demander un arbre en une phrase, le régler, le couper et en planter une forêt. L'arbre n'est pas un modèle tout fait : il pousse, branche par branche, à la taille que son espèce atteint vraiment à cet âge.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/arbres.jpg" alt="Neuf arbres créés d'une phrase : sapin enneigé, chêne en automne, bouleau, pin, palmier" width="760"></p>

## En une phrase

Dis à l'IA :

- « Pose un vieux sapin enneigé devant la maison. »
- « Un jeune bouleau penché par le vent, au printemps. »
- « Plante cent mille épicéas et bouleaux sur 2 km. »

Dans l'éditeur, ouvre le panneau **Arbres**. Tape ta phrase, ou choisis un exemple : l'aperçu suit chaque réglage. **Un autre** garde ta demande et change l'arbre. **Poser cet arbre** le met devant la caméra.

Ce que tu ne dis pas a une valeur crédible : « un chêne » donne un adulte en bonne santé, en été.

## Ce que la phrase comprend

| Tu peux dire | Exemples |
|---|---|
| L'espèce | sapin, épicéa, pin, chêne, hêtre, bouleau, érable, pommier, palmier (`trees_species` donne la liste, les tailles et leur source) |
| L'âge | jeune, vieux, de 40 ans |
| La saison | au printemps, en automne, en hiver |
| La santé | malade, mort |
| La neige | enneigé, sous 30 cm de neige |
| Le vent | penché par le vent |

La même phrase avec la même graine (`seed`) donne le même arbre sur tous les ordinateurs.

## Le vent, la neige et la hache

Rien à régler. Le tronc bouge à peine, les petites branches beaucoup. La neige fait plier les branches et tombe quand on secoue l'arbre, ou par grand vent.

```lua
local arbre = trees.grow({ phrase = "un sapin enneigé de 30 ans", x = 4, z = -6 })
trees.shake({ entity = arbre.entity })
local coup = trees.strike({ entity = arbre.entity, x = 6, z = -6 })
log.info("part coupée :", coup.cut)
```

Un arbre s'entaille là où il est frappé et tombe de ce côté. Il faut environ un coup de hache par tranche de 6 cm de tronc. Couché, il se débite en bûches, qui se fendent et rendent du bois. La souche repousse en quatre étapes. Les coups d'une arme de mêlée comptent aussi.

| Outil | Ce qu'il fait |
|---|---|
| `trees_grow`, `trees_change` | Pose un arbre, ou change celui qui est là |
| `trees_strike` | Un coup de hache |
| `trees_fell` | L'abat d'un coup, du côté voulu |
| `trees_saw` | Débite un arbre couché, en bûches de 2 m par défaut |
| `trees_shake` | Fait tomber sa neige |
| `trees_state` | Espèce, taille, part déjà coupée, temps avant la repousse |

En ligne, le serveur décide de la chute et de la repousse : tous les joueurs voient l'arbre au même endroit.

## Une forêt

`trees_forest` sème un décor, jusqu'à des millions d'arbres, avec huit arbres différents par phrase :

```json
{ "phrases": ["un épicéa", "un vieux bouleau en automne"], "count": 100000, "width": 2000, "length": 2000 }
```

Pour une forêt qui pousse et change avec les mois, utilise `plants_create` : vois [Saisons et nature](Saisons-et-nature).

## Le garder ou l'emporter

**Enregistrer la recette** écrit un `.setree` de quelques lignes. Il se pose comme un modèle, et se donne aussi à `ScatterField` :

```json
{ "version": 1, "species": "fir", "age": 90, "season": "winter", "health": 1.0, "snow": 25, "seed": 7 }
```

**Exporter l'arbre en .glb** écrit les triangles et les images, pour Blender ou un autre logiciel. Ce fichier-là ne bouge plus au vent. Par MCP, `tree_export` fait les deux.

## Limites

- Les racines ne se voient pas, et les branches ne se cassent pas une par une.
- Dans le navigateur, les arbres sont plus simples et ne bougent pas au vent.
- Un arbre de forêt (`ScatterField`) est un décor : on ne le coupe pas.

Suite : [Saisons et nature](Saisons-et-nature) ou [Monde et génération](Monde-et-generation).
