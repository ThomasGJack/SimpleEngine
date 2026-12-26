# Sable, neige et boue

Trois essais dont le résultat est connu, calculés en vrais grains. Les mesures à comparer sont dans [`docs/references-calculees`](../../docs/references-calculees).

| Scène | À regarder |
|---|---|
| `01_cylindres` | Trois cylindres de 20 cm lâchés ensemble : le sable s'étale en tas, la neige reste debout, la boue s'affaisse |
| `02_pas` | Le pas d'une personne de 80 kg dans 10 cm de matière |
| `03_roue` | Une roue de 64 cm chargée de 3 300 N dans 15 cm de matière |

Pendant le jeu, les grains se calculent en direct sur la carte graphique. Les mesures viennent d'un calcul plus lent, fait en arrière-plan : de quelques secondes à une minute par bac. Au premier tour, le pied et la roue suivent ce calcul au ralenti ; ensuite, à leur vraie vitesse. Choisir un bac montre ses mesures dans l'inspecteur : hauteur, rayon, forces, enfoncement, et l'écart avec la valeur attendue.

Demander à une IA branchée au moteur : « donne la force du sol quand une personne marche dans la neige ». Les outils sont `soil_walk`, `soil_trial` et `soil_bench` ; dans un script, `soil.felt` et `soil.trial`.
