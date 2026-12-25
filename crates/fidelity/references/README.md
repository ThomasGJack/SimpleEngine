# Références du tableau de fidélité

Un fichier `.seref` par sujet, une `[[line]]` par valeur comparée. Un jeu peut avoir les siens.

## Ajouter une référence sans code

```toml
[[line]]
id = "bille"
title = "Bille lâchée de 5 m : hauteur après une demi-seconde"
expected = 3.774
unit = "m"
tolerance = "2 %"
source = "h − g t² / 2"

[line.scene]
file = "bille.sescene"
entity = "Bille"
field = "Transform3d.translation.1"
seconds = 0.5
```

- `tolerance` s'écrit en % ou dans l'unité de la valeur. `accept = [28.0, 48.0]` donne une plage à la place.
- `take` choisit la valeur gardée : `last` (par défaut), `max`, `min`, `mean`, `time_below` ou `time_above` avec `level`. `from` fait commencer la mesure plus tard.
- `source` est obligatoire. Une valeur publiée passe avant un CSV, un CSV avant une vidéo.
- `phase = 188` à la place de `scene` : la ligne attend sa phase et s'affiche « pas encore branché ».
- `full = true` : essai long, laissé au mode complet.

## Brancher un banc

Un banc qui existe déjà devient une sonde : un type qui implémente `Probe` et rend des `Reading` (nom de la mesure, valeur, coût, et si besoin valeur attendue, tolérance, courbe ou images). Les lignes le citent par `probe` et `measure`. Voir `src/probes/physics.rs`.

Une tolérance ne s'élargit qu'avec une raison écrite dans `docs/decisions.md`.
