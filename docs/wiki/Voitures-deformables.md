# Des voitures qui se déforment

Une voiture de SimpleEngine se plie là où elle est touchée, perd ses vitres, ses phares, ses portières et ses roues. Un modèle en un seul bloc se déforme déjà. Un modèle découpé en pièces nommées se casse pièce par pièce. Cette page explique comment le découper dans Blender.

## Les règles en bref

1. Une pièce = un objet, avec un nom de la liste ci-dessous.
2. L'origine de l'objet est sa charnière, ou l'axe de la roue.
3. Appliquer rotation et échelle avant l'export (`Ctrl+A`, « Rotation & Scale »), pas la position.
4. Tôle en carreaux réguliers d'environ 5 cm, sans grande face plate d'un seul tenant.
5. Fermer ce qui se voit quand une pièce tombe : baie moteur, intérieur, intérieur du coffre.

## Repère

- Unité : le mètre, taille réelle.
- Dans Blender, l'avant de la voiture regarde vers **+Y**, le haut vers **+Z**. L'export glTF (« +Y Up » coché) donne alors l'avant vers −Z, comme le moteur.
- La gauche de la voiture (côté conducteur en France) est vers **−X**.
- L'origine du monde est au milieu des deux essieux, au centre de la largeur, à la hauteur `ride_height` au-dessus du sol (0,45 à 0,5 m pour une voiture basse). Les pneus touchent donc le sol à `Z = −ride_height`.
- Centres de roue : `X = ± track / 2`, `Y = ± wheelbase / 2`, `Z = wheel_radius − ride_height`. Mettre les mêmes valeurs dans `vehicle_set_params` (`wheelbase`, `track`, `wheel_radius`, `ride_height`, `length`, `width`, `height`).

## Les pièces

Suffixes : `fl` avant gauche, `fr` avant droit, `rl` arrière gauche, `rr` arrière droit.

| Nom | Pièce | Origine de l'objet |
|---|---|---|
| `body` | caisse, montants, toit, bas de caisse, plancher | origine du monde |
| `hood` | capot | milieu de la charnière, côté pare-brise |
| `trunk` | coffre ou hayon | milieu de la charnière, côté toit |
| `door_fl` `door_fr` `door_rl` `door_rr` | portières | charnière, à l'avant de la portière, à mi-hauteur |
| `bumper_front` `bumper_rear` | pare-chocs | milieu du pare-chocs, sur la face contre la caisse |
| `fender_fl` `fender_fr` `fender_rl` `fender_rr` | ailes | milieu de l'aile |
| `wheel_fl` `wheel_fr` `wheel_rl` `wheel_rr` | jante et pneu | centre de la roue, sur l'axe |
| `hub_fl` `hub_fr` `hub_rl` `hub_rr` | étrier, ce qui braque sans tourner | centre de la roue |
| `windshield` `rear_window` | pare-brise, lunette | centre de la vitre |
| `window_fl` `window_fr` `window_rl` `window_rr` | vitres des portières | centre de la vitre |
| `headlight_l` `headlight_r` | phares | centre |
| `taillight_l` `taillight_r` | feux arrière | centre |
| `mirror_l` `mirror_r` | rétroviseurs | point d'attache sur la portière |
| `spoiler` | aileron | milieu des attaches |
| `interior` | sièges, volant, tableau de bord | origine du monde |
| `engine` | moteur visible sous le capot | centre du moteur |

Seul `body` est utile à toutes les voitures. Une pièce absente ne se casse pas, et un nom inconnu suit la caisse.

Un détail fixé à une pièce porte le nom de cette pièce, un point, puis ce qu'on veut : `door_fl.handle`, `hood.badge`, `bumper_front.plate`. Il tombe et se plie avec elle. Un numéro ajouté par Blender (`hood.001`) ne gêne pas. Les noms français sont compris aussi : `caisse`, `capot`, `coffre`, `portiere_avg` (`avd`, `arg`, `ard`), `parechocs_av`, `parechocs_ar`, `aile_avg`, `roue_avg`, `pare_brise`, `lunette`, `vitre_avg`, `phare_g`, `phare_d`, `feu_g`, `retro_g`, `aileron`, `interieur`, `moteur`.

Un objet qui regroupe plusieurs pièces (`vitres`, `phares`, `feux`, `roues`) est séparé d'après la place de chaque morceau, si les morceaux ne sont pas reliés entre eux.

La vitre d'une portière la suit : `window_fl` s'ouvre et tombe avec `door_fl`.

## Les collisions

La forme de collision est calculée à partir du modèle : il n'y a rien à dessiner en plus. Elle suit la tôle à 3 cm près, sans les roues (`wheel_…`) ni les rétroviseurs (`mirror_…`), d'où l'importance de leurs noms. Un modèle réexporté est relu en quelques secondes.

**F9**, en jeu ou dans l'éditeur, la dessine par-dessus la voiture. Avec l'IA : « montre les collisions ». Pour imposer une autre forme, donner un composant `VehicleHull` au véhicule.

## Le maillage

- **Tôle** (caisse, capot, portières, ailes, coffre) : arêtes de 4 à 6 cm, carreaux presque carrés. Un pli ne peut pas être plus fin que les carreaux. Resserrer à 3 cm sur les 60 premiers centimètres à l'avant et à l'arrière si le budget le permet.
- **Bords communs** : deux pièces voisines qui se touchent gardent la même découpe de sommets le long du joint, pour rester jointives quand elles se plient ensemble.
- **Épaisseur** : donner un revers aux portières, au capot et au coffre (modificateur Solidify d'environ 2 cm, puis appliqué). Leur envers se voit quand ils pendent.
- **Dessous** : fermer la baie moteur, les passages de roue, l'encadrement des portières et le fond du coffre. Une surface sombre et simple suffit.
- **Vitres** : une surface de 10 à 60 triangles par vitre, avec sa propre matière. Le moteur fabrique les fissures et les éclats.
- **Roues** : 1 500 à 4 000 triangles chacune. Elles ne se plient pas.
- **Budget** : 40 000 à 80 000 triangles pour une voiture vue de près, 120 000 au plus. Pas de Subdivision Surface à l'export sans l'appliquer et compter.
- Pas d'armature ni de clé de forme : le moteur calcule la déformation.

## Les matières

Une matière par rôle, pour que la peinture, le verre et le caoutchouc réagissent bien : `paint`, `glass`, `rubber`, `chrome`, `plastic`, `interior`, `light_front`, `light_rear`. Textures en PNG.

## Exporter

`File > Export > glTF 2.0` : format `.glb`, « +Y Up », « Apply Modifiers », normales et UV cochées, animations décochées, images en PNG.

En script :

```python
import bpy

def pivot(obj, point):
    """Place l'origine de obj au point donné (repère du monde) sans bouger la pièce."""
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
    bpy.context.scene.cursor.location = point
    bpy.ops.object.origin_set(type="ORIGIN_CURSOR")

pivot(bpy.data.objects["door_fl"], (-0.86, 0.62, 0.15))

bpy.ops.export_scene.gltf(
    filepath="voiture.glb",
    export_format="GLB",
    export_yup=True,
    export_apply=True,
    export_animations=False,
)
```
