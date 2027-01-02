# Mémoire des surfaces : gain maximal possible

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| parking-sans | carte graphique (ms) | 17.76 | 17.73 à 17.79 | 2 |  |
| parking-sans | processeur (ms) | 7.3 | 7.29 à 7.31 | 2 |  |
| parking-sans | scène (ms) | 10.21 | 10.172 à 10.248 | 2 |  |
| parking-sans | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| parking-avec | carte graphique (ms) | 17.865 | 17.83 à 17.9 | 2 | +0.6 % contre parking-sans |
| parking-avec | processeur (ms) | 7.23 | 7.16 à 7.3 | 2 | -1.0 % contre parking-sans |
| parking-avec | scène (ms) | 10.307 | 10.279 à 10.335 | 2 | +1.0 % contre parking-sans |
| parking-avec | surfaces reprises (%) | 53 | 53 à 53 | 2 |  |
| parking-plafond-lumiere | carte graphique (ms) | 10.5 | 10.5 à 10.5 | 2 | -40.9 % contre parking-sans |
| parking-plafond-lumiere | processeur (ms) | 6.74 | 6.65 à 6.83 | 2 | -7.7 % contre parking-sans |
| parking-plafond-lumiere | scène (ms) | 2.905 | 2.896 à 2.914 | 2 | -71.5 % contre parking-sans |
| parking-plafond-lumiere | surfaces reprises (%) | 100 | 100 à 100 | 2 |  |
| parking-plafond-soleil | carte graphique (ms) | 9.345 | 9.29 à 9.4 | 2 | -47.4 % contre parking-sans |
| parking-plafond-soleil | processeur (ms) | 7.035 | 6.74 à 7.33 | 2 | -3.6 % contre parking-sans |
| parking-plafond-soleil | scène (ms) | 1.7495 | 1.735 à 1.764 | 2 | -82.9 % contre parking-sans |
| parking-plafond-soleil | surfaces reprises (%) | 100 | 100 à 100 | 2 |  |
| parking-plafond-tout | carte graphique (ms) | 7.32 | 7.29 à 7.35 | 2 | -58.8 % contre parking-sans |
| parking-plafond-tout | processeur (ms) | 6.175 | 6.1 à 6.25 | 2 | -15.4 % contre parking-sans |
| parking-plafond-tout | scène (ms) | 1.0615 | 1.06 à 1.063 | 2 | -89.6 % contre parking-sans |
| parking-plafond-tout | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| course-sans | carte graphique (ms) | 9.125 | 9.1 à 9.15 | 2 |  |
| course-sans | processeur (ms) | 4.01 | 3.98 à 4.04 | 2 |  |
| course-sans | scène (ms) | 2.9055 | 2.892 à 2.919 | 2 |  |
| course-sans | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| course-avec | carte graphique (ms) | 9.38 | 9.38 à 9.38 | 2 | +2.8 % contre course-sans |
| course-avec | processeur (ms) | 4.005 | 3.95 à 4.06 | 2 | -0.1 % contre course-sans |
| course-avec | scène (ms) | 3.1775 | 3.175 à 3.18 | 2 | +9.4 % contre course-sans |
| course-avec | surfaces reprises (%) | 60 | 60 à 60 | 2 |  |
| course-plafond-lumiere | carte graphique (ms) | 8.525 | 8.5 à 8.55 | 2 | -6.6 % contre course-sans |
| course-plafond-lumiere | processeur (ms) | 3.995 | 3.99 à 4 | 2 | -0.4 % contre course-sans |
| course-plafond-lumiere | scène (ms) | 2.3505 | 2.339 à 2.362 | 2 | -19.1 % contre course-sans |
| course-plafond-lumiere | surfaces reprises (%) | 100 | 100 à 100 | 2 |  |
| course-plafond-soleil | carte graphique (ms) | 7.805 | 7.79 à 7.82 | 2 | -14.5 % contre course-sans |
| course-plafond-soleil | processeur (ms) | 3.99 | 3.98 à 4 | 2 | -0.5 % contre course-sans |
| course-plafond-soleil | scène (ms) | 1.5955 | 1.585 à 1.606 | 2 | -45.1 % contre course-sans |
| course-plafond-soleil | surfaces reprises (%) | 100 | 100 à 100 | 2 |  |
| course-plafond-tout | carte graphique (ms) | 6.285 | 6.28 à 6.29 | 2 | -31.1 % contre course-sans |
| course-plafond-tout | processeur (ms) | 3.99 | 3.98 à 4 | 2 | -0.5 % contre course-sans |
| course-plafond-tout | scène (ms) | 1.206 | 1.203 à 1.209 | 2 | -58.5 % contre course-sans |
| course-plafond-tout | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| lac-sans | carte graphique (ms) | 9.305 | 9.27 à 9.34 | 2 |  |
| lac-sans | processeur (ms) | 8.045 | 8.04 à 8.05 | 2 |  |
| lac-sans | scène (ms) | 1.118 | 1.115 à 1.121 | 2 |  |
| lac-sans | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| lac-avec | carte graphique (ms) | 9.375 | 9.37 à 9.38 | 2 | +0.8 % contre lac-sans |
| lac-avec | processeur (ms) | 8.03 | 8.02 à 8.04 | 2 | -0.2 % contre lac-sans |
| lac-avec | scène (ms) | 1.1525 | 1.127 à 1.178 | 2 | +3.1 % contre lac-sans |
| lac-avec | surfaces reprises (%) | 67 | 67 à 67 | 2 |  |
| lac-plafond-lumiere | carte graphique (ms) | 9.145 | 9.13 à 9.16 | 2 | -1.7 % contre lac-sans |
| lac-plafond-lumiere | processeur (ms) | 8.035 | 7.99 à 8.08 | 2 | -0.1 % contre lac-sans |
| lac-plafond-lumiere | scène (ms) | 0.9265 | 0.922 à 0.931 | 2 | -17.1 % contre lac-sans |
| lac-plafond-lumiere | surfaces reprises (%) | 100 | 100 à 100 | 2 |  |
| lac-plafond-soleil | carte graphique (ms) | 9.06 | 9.04 à 9.08 | 2 | -2.6 % contre lac-sans |
| lac-plafond-soleil | processeur (ms) | 7.96 | 7.94 à 7.98 | 2 | -1.1 % contre lac-sans |
| lac-plafond-soleil | scène (ms) | 0.8505 | 0.835 à 0.866 | 2 | -23.9 % contre lac-sans |
| lac-plafond-soleil | surfaces reprises (%) | 100 | 100 à 100 | 2 |  |
| lac-plafond-tout | carte graphique (ms) | 8.555 | 8.55 à 8.56 | 2 | -8.1 % contre lac-sans |
| lac-plafond-tout | processeur (ms) | 7.605 | 7.58 à 7.63 | 2 | -5.5 % contre lac-sans |
| lac-plafond-tout | scène (ms) | 0.6555 | 0.653 à 0.658 | 2 | -41.4 % contre lac-sans |
| lac-plafond-tout | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| ville-sans | image (ms) | 29.34 | 29.29 à 29.39 | 2 |  |
| ville-sans | pire image (ms) | 44.8 | 44.5 à 45.1 | 2 |  |
| ville-avec | image (ms) | 29.495 | 29.4 à 29.59 | 2 | +0.5 % contre ville-sans |
| ville-avec | pire image (ms) | 45.1 | 43.9 à 46.3 | 2 | +0.7 % contre ville-sans |
| ville-plafond-lumiere | image (ms) | 24.4 | 24.39 à 24.41 | 2 | -16.8 % contre ville-sans |
| ville-plafond-lumiere | pire image (ms) | 41.65 | 40.2 à 43.1 | 2 | -7.0 % contre ville-sans |
| ville-plafond-soleil | image (ms) | 24.555 | 24.42 à 24.69 | 2 | -16.3 % contre ville-sans |
| ville-plafond-soleil | pire image (ms) | 67.5 | 40.3 à 94.7 | 2 | +50.7 % contre ville-sans |
| ville-plafond-tout | image (ms) | 21.635 | 21.59 à 21.68 | 2 | -26.3 % contre ville-sans |
| ville-plafond-tout | pire image (ms) | 36.8 | 36.6 à 37 | 2 | -17.9 % contre ville-sans |

Passages écartés :
- ville-plafond-tout n° 1 : mémoire de la carte ralentie pendant 44% du passage
- ville-plafond-tout n° 1 : mémoire de la carte ralentie pendant 14% du passage
- ville-plafond-tout n° 2 : mémoire de la carte ralentie pendant 12% du passage
- ville-plafond-tout n° 2 : mémoire de la carte ralentie pendant 12% du passage
