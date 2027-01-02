# Envois réseau par lots et rang des fils sous Windows

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| envois-200-joueurs | un par un, médiane (ms) | 0.992 | 0.985 à 1.0875 | 3 |  |
| envois-200-joueurs | un par un, 99 % (ms) | 1.9625 | 1.826 à 3.66 | 3 |  |
| envois-200-joueurs | par lots, médiane (ms) | 0.0065 | 0.0065 à 0.007 | 3 |  |
| envois-200-joueurs | par lots, 99 % (ms) | 0.0615 | 0.054 à 0.0855 | 3 |  |
| envois-1000-joueurs | un par un, médiane (ms) | 5.172 | 5.134 à 5.1895 | 3 |  |
| envois-1000-joueurs | un par un, 99 % (ms) | 8.3035 | 8.0095 à 17.485 | 3 |  |
| envois-1000-joueurs | par lots, médiane (ms) | 0.019 | 0.019 à 0.019 | 3 |  |
| envois-1000-joueurs | par lots, 99 % (ms) | 0.1285 | 0.1035 à 0.137 | 3 |  |
| fils-aucun-avant | image médiane (ms) | 4.24 | 4.2 à 4.24 | 3 |  |
| fils-aucun-avant | 99 % (ms) | 5.13 | 5.11 à 5.23 | 3 |  |
| fils-aucun-avant | pire (ms) | 5.65 | 5.64 à 5.74 | 3 |  |
| fils-aucun-avant | en retard (%) | 0 | 0 à 0 | 3 |  |
| fils-aucun-apres | image médiane (ms) | 4.19 | 4.18 à 4.24 | 3 | -1.2 % contre fils-aucun-avant |
| fils-aucun-apres | 99 % (ms) | 5.25 | 5.08 à 5.94 | 3 | +2.3 % contre fils-aucun-avant |
| fils-aucun-apres | pire (ms) | 6.3 | 6.04 à 9.59 | 3 | +11.5 % contre fils-aucun-avant |
| fils-aucun-apres | en retard (%) | 0 | 0 à 0.6 | 3 |  |
| fils-programme-avant | image médiane (ms) | 15.2 | 11.03 à 16.31 | 3 |  |
| fils-programme-avant | 99 % (ms) | 24.92 | 24.16 à 26.95 | 3 |  |
| fils-programme-avant | pire (ms) | 28.08 | 27.04 à 37.35 | 3 |  |
| fils-programme-avant | en retard (%) | 99.4 | 99.1 à 99.6 | 3 |  |
| fils-programme-apres | image médiane (ms) | 4.11 | 4.1 à 4.14 | 3 | -73.0 % contre fils-programme-avant |
| fils-programme-apres | 99 % (ms) | 5.29 | 5.06 à 5.37 | 3 | -78.8 % contre fils-programme-avant |
| fils-programme-apres | pire (ms) | 6.49 | 5.88 à 15.35 | 3 | -76.9 % contre fils-programme-avant |
| fils-programme-apres | en retard (%) | 0 | 0 à 0.2 | 3 | -100.0 % contre fils-programme-avant |
| fils-chargement-avant | image médiane (ms) | 16.28 | 15.99 à 16.31 | 3 |  |
| fils-chargement-avant | 99 % (ms) | 25.74 | 25.66 à 27.83 | 3 |  |
| fils-chargement-avant | pire (ms) | 33.79 | 30.55 à 56.01 | 3 |  |
| fils-chargement-avant | en retard (%) | 99.8 | 97.9 à 100 | 3 |  |
| fils-chargement-avant | travail des chargements (s) | 56.2 | 56 à 56.4 | 3 |  |
| fils-chargement-apres | image médiane (ms) | 4.13 | 4.13 à 4.13 | 3 | -74.6 % contre fils-chargement-avant |
| fils-chargement-apres | 99 % (ms) | 5.22 | 5.2 à 5.27 | 3 | -79.7 % contre fils-chargement-avant |
| fils-chargement-apres | pire (ms) | 6.2 | 5.54 à 6.23 | 3 | -81.7 % contre fils-chargement-avant |
| fils-chargement-apres | en retard (%) | 0 | 0 à 0 | 3 | -100.0 % contre fils-chargement-avant |
| fils-chargement-apres | travail des chargements (s) | 44.9 | 44.8 à 45 | 3 | -20.1 % contre fils-chargement-avant |
