# Affichage léger : les trois techniques, avec et sans la mémoire des ombres

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| lac-avant | carte graphique (ms) | 26.65 | 26.57 à 26.72 | 3 |  |
| lac-avant | processeur (ms) | 6.44 | 6.42 à 6.48 | 3 |  |
| lac-avant | scène (ms) | 13.674 | 13.631 à 13.7 | 3 |  |
| lac-sans | carte graphique (ms) | 20.59 | 20.55 à 20.66 | 3 | -22.7 % contre lac-avant |
| lac-sans | processeur (ms) | 6.35 | 6.28 à 6.37 | 3 | -1.4 % contre lac-avant |
| lac-sans | scène (ms) | 7.462 | 7.449 à 7.481 | 3 | -45.4 % contre lac-avant |
| lac-avec | carte graphique (ms) | 20.72 | 20.68 à 20.87 | 3 | +0.6 % contre lac-sans |
| lac-avec | processeur (ms) | 6.56 | 6.53 à 6.57 | 3 | +3.3 % contre lac-sans |
| lac-avec | scène (ms) | 7.51 | 7.473 à 7.533 | 3 | +0.6 % contre lac-sans |
| lac-avec | pixels au soleil sans rayon (%) | 38 | 38 à 38 | 3 |  |
| course-avant | carte graphique (ms) | 9.27 | 9.26 à 9.28 | 3 |  |
| course-avant | processeur (ms) | 3.9 | 3.89 à 3.93 | 3 |  |
| course-avant | scène (ms) | 3.14 | 3.135 à 3.141 | 3 |  |
| course-sans | carte graphique (ms) | 8.66 | 8.64 à 8.66 | 3 | -6.6 % contre course-avant |
| course-sans | processeur (ms) | 3.94 | 3.94 à 3.95 | 3 | +1.0 % contre course-avant |
| course-sans | scène (ms) | 1.746 | 1.731 à 1.75 | 3 | -44.4 % contre course-avant |
| course-avec | carte graphique (ms) | 8.76 | 8.75 à 8.77 | 3 | +1.2 % contre course-sans |
| course-avec | processeur (ms) | 4.01 | 4 à 4.02 | 3 | +1.8 % contre course-sans |
| course-avec | scène (ms) | 1.816 | 1.816 à 1.822 | 3 | +4.0 % contre course-sans |
| course-avec | pixels au soleil sans rayon (%) | 70 | 70 à 70 | 3 |  |
| parking-avant | carte graphique (ms) | 28.15 | 28.11 à 28.16 | 3 |  |
| parking-avant | processeur (ms) | 7.55 | 7.5 à 7.56 | 3 |  |
| parking-avant | scène (ms) | 20.743 | 20.714 à 20.748 | 3 |  |
| parking-sans | carte graphique (ms) | 19.5 | 19.37 à 19.51 | 3 | -30.7 % contre parking-avant |
| parking-sans | processeur (ms) | 7.1 | 7.09 à 7.12 | 3 | -6.0 % contre parking-avant |
| parking-sans | scène (ms) | 11.653 | 11.516 à 11.685 | 3 | -43.8 % contre parking-avant |
| parking-avec | carte graphique (ms) | 18.62 | 18.59 à 18.68 | 3 | -4.5 % contre parking-sans |
| parking-avec | processeur (ms) | 7.33 | 7.31 à 7.33 | 3 | +3.2 % contre parking-sans |
| parking-avec | scène (ms) | 10.772 | 10.739 à 10.8 | 3 | -7.6 % contre parking-sans |
| parking-avec | pixels au soleil sans rayon (%) | 64 | 64 à 64 | 3 |  |
| ville-avant | image (ms) | 33.1 | 33.1 à 33.14 | 3 |  |
| ville-avant | pire image (ms) | 50.5 | 47.7 à 57.4 | 3 |  |
| ville-apres | image (ms) | 35.56 | 35.47 à 35.58 | 3 | +7.4 % contre ville-avant |
| ville-apres | pire image (ms) | 2091.2 | 2047 à 2091.6 | 3 | +4041.0 % contre ville-avant |

Passages écartés :
- course-avec n° 0 : mémoire de la carte ralentie pendant 15% du passage
