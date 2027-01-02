# Compilation guidée par de vraies parties (PGO), calculs du serveur

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| ville-vivante-normale | tick médian (ms) | 1.657 | 1.651 à 1.671 | 3 |  |
| ville-vivante-normale | 95 % (ms) | 1.988 | 1.967 à 1.988 | 3 |  |
| ville-vivante-guidee | tick médian (ms) | 1.503 | 1.481 à 1.514 | 3 | -9.3 % contre ville-vivante-normale |
| ville-vivante-guidee | 95 % (ms) | 1.836 | 1.784 à 1.871 | 3 | -7.6 % contre ville-vivante-normale |
| foule-et-caisses-normale | tick moyen (ms) | 1.51 | 1.44 à 1.52 | 3 |  |
| foule-et-caisses-normale | pire (ms) | 5.53 | 4.88 à 5.62 | 3 |  |
| foule-et-caisses-normale | physique (ms) | 1.05 | 0.99 à 1.05 | 3 |  |
| foule-et-caisses-guidee | tick moyen (ms) | 1.42 | 1.4 à 1.46 | 3 | -6.0 % contre foule-et-caisses-normale |
| foule-et-caisses-guidee | pire (ms) | 4.71 | 4.67 à 5.37 | 3 | -14.8 % contre foule-et-caisses-normale |
| foule-et-caisses-guidee | physique (ms) | 1 | 0.99 à 1.04 | 3 | -4.8 % contre foule-et-caisses-normale |
