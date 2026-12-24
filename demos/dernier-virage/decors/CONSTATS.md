# Constats sur les décors

## Deuxième passe (22 décembre 2026, au soir)

Vérifiée par des captures de la scène réunie (rendu logiciel, qualité basse). **Pas mesuré : images par seconde sur une vraie carte, qualité haute, conduite sur la route du port.**

| Ajout | Triangles posés | Fichiers | À baisser d'abord si l'image rame |
|---|---|---|---|
| Sol : gazon, terre, gravier, fleurs, cailloux | 472 000 | 24 Mo | nombre de groupes dans `modeles/sol.py` |
| Herbe du moteur (`GrassField`, 4 champs) | 521 000 brins calculés par image | 0 | `density` dans la table `HERBES` |
| Goudron : marques, flaques, peintures | 23 000 | 11 Mo | rien |
| Station, garage et vie autour | 247 000 | 24 Mo | `finesse` des affiches |
| Forêt : environ 8 000 arbres | 1,96 million (2,32 avant) | 0,6 à 0,95 Mo par arbre | `bouquet_fond_*` |
| Terrain habillé | 1 008 000 | 72 Mo, 73 Mo en mémoire vidéo si compressé | `FINESSE` et `FONDU` dans `habiller_terrain.py` |
| Montagnes lointaines | 129 000 | 5 Mo | rien |
| Abords du port | 385 000 | 12 Mo | galets et roseaux |

### Pluie

Sous la pluie de fin d'après-midi, la brume du moteur verdit toute l'image avec l'étalonnage de jour. Remettre l'étalonnage à neutre pour la pluie (`apply_color_look neutral`, non essayé).

### Mémoire des textures : à régler avant de juger l'image

Les images des modèles prennent 1,5 Go sans compression. Le budget par défaut de la qualité basse est de 768 Mo : au-delà, le moteur baisse la finesse, et les touffes d'herbe deviennent des taches sombres. Il faut un jeu construit avec textures compressées (quatre fois moins, calculé) ou, en essai depuis les sources, `set_render_effect {"effect": "streaming", "settings": {"budget_mb": 2048}}`.

### Ce qui manque au moteur

- **Vent sur les arbres** : un `Model3d` ne bouge pas. Seule l'herbe de `GrassField` suit le vent.
- **`ScatterField`** : ne suit pas le relief, n'a pas de tronc solide et dessine les feuillages découpés en cartes pleines. Les arbres sont donc posés un par un, ou par bouquets de cinq.
- **`GrassField`** : brins trop larges, zone plate seulement, calculée même hors de vue.
- **Images partagées entre modèles** : chaque `.glb` recharge sa copie.
- **Brume** : seule la météo la règle.
- **Simplification au loin** : elle ignore les couleurs de sommets, et les fusions d'objets lointains (HLOD) ignorent la découpe.
- **Feuillage à deux faces** : la normale vue de dos est fausse, d'où des cartes doublées.

### À reprendre

- La ligne de rive de la route du col continue devant l'entrée de la route du port.
- Les anciens modèles `sapin_*` ne sont plus posés ; les supprimer quand plus aucune scène ne les cite.

## Première passe

Relevés le 22 décembre 2026, dans un conteneur à 4 cœurs, sans carte graphique (rendu logiciel).

## Ce qui marche

- 141 modèles, tous comparés à leur collision par `fabriquer.py`. Un modèle est refusé au-delà de 6 cm d'écart, sauf les exceptions ci-dessous.
- Environ 2 000 décors posés par le MCP en 35 s, sans erreur.
- Relief, rugosité, métal et occlusion des `.glb` sont lus par le moteur depuis le lot 8.
- Serveur : 2 161 entités, tick moyen de 7,1 à 7,4 ms (maximum 10,2 ms) à 20 Hz avec un client automatique connecté, environ 7 Ko/s.

## Pas encore mesuré

- Images par seconde sur une vraie carte graphique. L'objectif de 60 n'est donc pas vérifié.
- Conduite réelle contre les décors : l'écart entre modèle et collision est calculé, pas ressenti au volant.
- Éclairage des 72 lampes de nuit, et plusieurs joueurs à la fois.

## Écarts de collision acceptés

| Modèle | Écart maximal |
|---|---|
| `pile_pneus` | 19 cm |
| `ponceau_bois` | 18 cm |
| `arche_depart` | 16 cm |
| `mural_boutique`, `rayonnage_garage` | 12 cm |
| `pont_elevateur` | 11 cm |
| `buse_beton` | 10 cm |
| `mur_soutenement` | 9 cm |
| `abri_bois` | 8 cm |
| `rayon_boutique` | 7 cm |

## À améliorer dans les décors

- Végétation : refaite à la deuxième passe.
- La scène complète pèse 16 Mo, surtout à cause des collisions de rochers.
- `falaise_3` est répétée 9 fois. Le ravin n'a pas d'eau. Les murs de soutènement s'arrêtent net.
- Contacts possibles à regarder : `mur_epingle_01` et `_04` avec `falaise_11` et `_12`, `sapin_1_16` avec `aiguille_3`, `arbre_mort_7` avec `falaise_2`.
- Pied de falaise : la roche proche est une couche découpée posée sur l'herbe. Son coût en images par seconde n'est pas mesuré sur une vraie carte graphique.

## Limites du moteur rencontrées

- La simplification automatique ne retire pas les sommets de bord ouvert : les brins et aiguilles séparés ne s'allègent pas de loin.
- Un modèle `_lod1.glb` posé à côté d'un modèle fixe n'est pas utilisé.
- La première capture par MCP après le lancement dépasse 30 s en rendu logiciel et échoue. La suivante passe.
- `light_add` demande `size` sous forme de liste, `[x, x]`, et refuse un nombre seul.
