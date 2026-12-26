# Objets prêts à poser

Une porte, c'est un modèle 3D, un script qui l'ouvre, un grincement, une lanterne et une collision. SimpleEngine réunit tout cela dans un seul fichier, le **prefab** : tu le poses d'un geste, autant de fois que tu veux. Si tu connais les Blueprints d'Unreal ou les prefabs d'Unity, c'est la même idée.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/objets-prets-portes.jpg" alt="Trois portes posées depuis le même fichier, chacune avec ses réglages" width="760"></p>

Ces trois portes viennent du même fichier. Seuls leurs réglages changent : couleur de la lanterne, vitesse, angle d'ouverture.

## Demander à l'IA

« Avec `cadre.glb` et `battant.glb`, fais une porte qui s'ouvre toute seule quand on approche, avec un grincement et une lanterne, puis poses-en trois. »

L'IA écrit les scripts, réunit le tout avec `prefab_assemble`, puis pose les portes avec `prefab_instantiate`. La collision est tirée du modèle, et chaque valeur du script devient un réglage.

| Outil | Ce qu'il fait |
|---|---|
| `prefab_assemble` | Réunit modèles, scripts, son, lampe, collision, zone et réglages dans un `.seprefab` ; `from` part d'un objet déjà dans la scène |
| `prefab_edit` | Change le prefab, et tous les objets déjà posés avec lui |
| `prefab_instantiate`, `place_assets` | Posent un ou plusieurs objets |
| `prefab_info` | Liste les prefabs, leurs parties et leurs réglages, ou ce qu'un objet a de différent |
| `prefab_set` | Règle un seul objet posé |
| `prefab_apply`, `prefab_revert` | Reporte dans le prefab ce que tu as changé sur un objet, ou le rend identique au prefab |
| `prefab_detach` | Coupe le lien : l'objet ne suit plus le prefab |

Chaque appel s'annule d'un coup.

## Dans l'éditeur

1. Construis ton objet dans la scène : un modèle, des scripts, et ce qui doit le suivre attaché à lui.
2. Dans l'inspecteur, clique sur **En faire un objet prêt à poser**. Le fichier arrive dans `prefabs/`.
3. Glisse-le depuis le panneau Fichiers vers la scène, autant de fois que tu veux.

Un objet posé affiche une section **Objet prêt à poser**, avec ses réglages et trois boutons : **Mettre à jour le prefab**, **Revenir au prefab** et **Détacher du prefab**. Les deux premiers n'apparaissent que si l'objet a quelque chose de différent.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/objets-prets-panneau.jpg" alt="Une porte choisie dans l'éditeur, avec ses réglages" width="760"></p>

## Changer le modèle, garder les différences

Quand le prefab change, les objets posés suivent, dans la scène ouverte et dans les autres scènes du projet. Ce que tu as changé à la main sur un objet y reste, sa place et ses réglages aussi.

Le lien passe par les outils et l'éditeur. Si tu modifies le `.seprefab` à la main dans un autre programme, les objets déjà posés ne changent pas tout seuls : utilise **Revenir au prefab** sur chacun.

## Dans un script

Un objet peut porter plusieurs scripts. Chacun retrouve les parties de son propre objet par leur nom, même quand dix portes sont posées :

```lua
function on_enter(self: number, other: number)
    local lampe = entity.part(self, "lanterne")
    if lampe ~= nil then
        entity.patch(lampe, "PointLight", { intensity = 40 })
    end
end
```

Les valeurs communes à l'objet se rangent dans son composant `Data`, que tous ses scripts lisent et écrivent.

## Le fichier

```json
{
  "version": 3,
  "description": "Porte qui s'ouvre toute seule",
  "settings": {
    "vitesse": { "field": "Data.vitesse", "label": "Vitesse d'ouverture", "min": 10, "max": 400 },
    "couleur": { "entity": "lanterne", "field": "PointLight.color" }
  },
  "entities": [
    { "name": "porte", "components": { "Model3d": { "model": "models/cadre.glb" }, "Script": { "path": "porte.luau" }, "Data": { "vitesse": 90 } } },
    { "name": "lanterne", "parent": "porte", "local": { "translation": [0.86, 2.15, 0.42] }, "components": { "PointLight": { "range": 7 } } }
  ]
}
```

Un prefab peut en contenir d'autres, et avoir des variantes (`prefab_variant`) qui suivent les changements de leur base. Pour rester lié à ses copies, il doit avoir un seul objet principal ; les autres parties lui sont attachées.
