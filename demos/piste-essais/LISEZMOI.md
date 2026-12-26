# Piste d'essai

Le break **Cévenne** (diesel 2,0 L de 150 ch, boîte manuelle à six rapports) sur le centre d'essai d'un constructeur. Le vilebrequin, les pistons, la boîte, la crémaillère et la suspension bougent pour de vrai ; le bruit du moteur est calculé en temps réel.

```
cargo run --release -p client -- --project demos/piste-essais
```

## Touches

| Touche | Action |
|---|---|
| Z Q S D ou flèches | Conduire |
| Espace | Frein à main |
| E / A | Rapport supérieur / inférieur. Sur l'automatique : P, R, N, D |
| G | Boîte manuelle ou automatique |
| C | Vue : poursuite, conducteur, écran central, roue, moteur, dessous, ciel |
| X | Carrosserie transparente |
| V | Mécanique ralentie 10 puis 100 fois |
| 1 à 4, 5 à 8 | Portières, vitres |
| 9 / 0 | Coffre, capot |
| L / H / W | Phares, détresse, essuie-glaces |
| F | Appuyer sur le bouton regardé (poste de conduite, clic droit pour tourner la tête) |
| I / M / R | Moteur, musique, remettre la voiture au départ |
| Tab | Cacher l'aide |

La voiture démarre au point mort : **E** passe la première. L'écran central se touche à la souris.

## La piste

| Voie | Obstacles | Vitesse conseillée |
|---|---|---|
| Ville | dos-d'âne, plateaux, coussins, ralentisseurs en caoutchouc | 30 km/h |
| Bosses alternées | une roue après l'autre, puis en travers | 25 km/h |
| Pavés et tôle | pavés, tôle ondulée, nids-de-poule | 30 à 50 km/h |
| Tremplins | un petit, puis une table | 50 puis 70 km/h |
| Pente à 30 % | montée, sommet, descente à 20 % | 30 km/h |
| Terre et boue | ornières, bourbier plein d'eau, vagues de terre ; la voiture se salit, le gué la lave | 30 à 50 km/h |
| Gué | 32 cm d'eau, puis du gravier | 20 km/h |
| Anneau | virage relevé à 24° au nord | 90 km/h |
| Cercle de dérapage | 38 m de rayon | à toi de voir |

`crates/server/tests/piste_essais.rs` fait rouler la voiture sur chaque voie et vérifie qu'elle sent les obstacles sans se casser.

## Refaire les fichiers

| Dossier | Contenu |
|---|---|
| `blender/` | La voiture : `blender --background --factory-startup --python blender/construire.py -- assets/models/voitures` |
| `terrain/` | La piste et la scène (`construire.py`), les écrans (`ecrans.py`), les deux musiques (`musique.py`). Python avec numpy, scipy, shapely et pillow |
| `outils/` | `mesure_vues.py` (images par seconde vue par vue, deux modèles comparés), `mesure_derapage.py` (coût des dérapages), `presentation.py` et `essai_routier.py` (films image par image), `plateau.py` (leur outil commun) |

Refaire la voiture demande de relancer `terrain/construire.py` : la scène reprend la fiche `assets/vehicles/cevenne.sevehicle`.

Le script accepte aussi le module `bpy` de Python : `python blender/construire.py -- assets/models/voitures`.

La voiture, son dessin, son nom et son logo sont inventés.
