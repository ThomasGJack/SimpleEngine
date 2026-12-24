# Décors de Dernier Virage

Tous les décors sortent de scripts Blender rejouables. Rien n'est téléchargé ni copié.

| Fichier | Rôle |
|---|---|
| `outils/matieres.py` | 42 matières calculées : couleur, relief, occlusion / rugosité / métal |
| `outils/matieres_<sujet>.py` | Matières propres au sol, au goudron, à la station, à la forêt |
| `outils/commun.py` | Formes, UV en mètres, collisions, contrôle, export `.glb` et fiche |
| `outils/col.py` | Tracé et hauteur réels de la route du col, lus dans le terrain du jeu |
| `modeles/<famille>.py` | Les modèles |
| `fiches/<modele>.json` | Taille, triangles, lampes, points d'accroche et composant `Collider3d` prêt à poser |
| `poses/<famille>.json` | Où poser chaque modèle sur la carte |
| `outils/poser.py` | Pose le tout dans le moteur, par son MCP |
| `CONSTATS.md` | Ce qui marche, manque ou casse |

Refaire un modèle : `python decors/fabriquer.py --apercu banc` (Python 3.11, `pip install bpy==5.0.1 numpy scipy pillow`).

## Règles

- Blender : mètres, Z en haut, avant = +Y. Origine au sol, au centre de la base. L'export convertit vers le moteur (avant = −Z).
- **Collision posée sur ce qu'on voit.** `fabriquer.py` compare les deux et refuse un modèle dont la collision dépasse de plus de 6 cm (chocs dans le vide). Il indique aussi où l'on passe à travers.
- Peu de matières par modèle (2 à 5) : chacune est un appel de dessin et trois images.
- Niveaux de détail : le moteur simplifie seul chaque modèle fixe (4 niveaux). Il ne retire jamais un sommet de couture ni de bord ouvert : préférer des surfaces continues aux morceaux séparés.
- Feuillage en cartes découpées : `m.matiere(nom, decoupe=0.5)`. Sans `decoupe`, une matière à quatrième carte est fondue (taches, bords).
- `m.teinter(objet, f)` : couleurs de sommets, pour casser la répétition à grande échelle.

## Terrain

Le terrain versionné est prêt : ne rien relancer pour assembler le jeu. **Un `terrain_bake` seul efface l'herbe, la roche et leur relief** : lancer `habiller_terrain.py` juste après, quelle que soit la finesse de cuisson.

Pour tout refaire depuis `outils/monde.py`, dans l'ordre :

1. `poser.py terrain` : route, pont, sol sous le parking ;
2. `outils/port_terrain.py appliquer` : bassin et route du port ;
3. moteur arrêté, `outils/montagnes.py` : sommets érodés ;
4. moteur relancé, `outils/aerodrome_terrain.py appliquer` : aire des avions, places d'hélicoptère, sol sous le quai ;
5. `terrain_bake` (morceaux de 200 m), puis `outils/habiller_terrain.py` ;
6. si une route ou un décor a bougé : `fabriquer.py sol_prairie`, puis `modeles/sol.py`, `modeles/port.py` et `modeles/vegetation.py`, dans cet ordre.

`poses/ambiance_brume.json` donne les réglages de ciel et d'image du jour. Avant une pluie : `set_sky {"follow_weather": true}`.

## Pose

`poses/<famille>.json` : `[{"nom": "decors/banc_1", "modele": "banc", "position": [x, y, z], "lacet": 90, "echelle": 1}]`, en repère moteur. `lacet` tourne autour de Y, en degrés ; 0 = l'avant vers −Z.
