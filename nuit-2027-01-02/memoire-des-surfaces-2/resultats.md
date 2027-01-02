# Mémoire des surfaces : toutes les lampes gardées, d'où vient le gain

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| parking-sans | carte graphique (ms) | 20.09 | 20.08 à 20.1 | 2 |  |
| parking-sans | processeur (ms) | 7.27 | 7.23 à 7.31 | 2 |  |
| parking-sans | scène (ms) | 12.244 | 12.24 à 12.248 | 2 |  |
| parking-sans | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| parking-avec | carte graphique (ms) | 20.025 | 20 à 20.05 | 2 | -0.3 % contre parking-sans |
| parking-avec | processeur (ms) | 7.2 | 7.17 à 7.23 | 2 | -1.0 % contre parking-sans |
| parking-avec | scène (ms) | 12.1955 | 12.177 à 12.214 | 2 | -0.4 % contre parking-sans |
| parking-avec | surfaces reprises (%) | 66 | 66 à 66 | 2 |  |
| parking-plafond-lumiere | carte graphique (ms) | 10.955 | 10.95 à 10.96 | 2 | -45.5 % contre parking-sans |
| parking-plafond-lumiere | processeur (ms) | 6.69 | 6.67 à 6.71 | 2 | -8.0 % contre parking-sans |
| parking-plafond-lumiere | scène (ms) | 3.1215 | 3.12 à 3.123 | 2 | -74.5 % contre parking-sans |
| parking-plafond-lumiere | surfaces reprises (%) | 100 | 100 à 100 | 2 |  |
| parking-rebonds-seuls | carte graphique (ms) | 19.255 | 19.21 à 19.3 | 2 | -4.2 % contre parking-sans |
| parking-rebonds-seuls | processeur (ms) | 7.22 | 7.17 à 7.27 | 2 | -0.7 % contre parking-sans |
| parking-rebonds-seuls | scène (ms) | 11.4235 | 11.406 à 11.441 | 2 | -6.7 % contre parking-sans |
| parking-rebonds-seuls | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| parking-lampes-seules | carte graphique (ms) | 11.65 | 11.63 à 11.67 | 2 | -42.0 % contre parking-sans |
| parking-lampes-seules | processeur (ms) | 6.665 | 6.65 à 6.68 | 2 | -8.3 % contre parking-sans |
| parking-lampes-seules | scène (ms) | 3.806 | 3.791 à 3.821 | 2 | -68.9 % contre parking-sans |
| parking-lampes-seules | surfaces reprises (%) | 100 | 100 à 100 | 2 |  |
| parking-un-pixel-sur-deux | carte graphique (ms) | 20.04 | 20.02 à 20.06 | 2 | -0.2 % contre parking-sans |
| parking-un-pixel-sur-deux | processeur (ms) | 7.21 | 7.19 à 7.23 | 2 | -0.8 % contre parking-sans |
| parking-un-pixel-sur-deux | scène (ms) | 12.189 | 12.169 à 12.209 | 2 | -0.4 % contre parking-sans |
| parking-un-pixel-sur-deux | surfaces reprises (%) | 50 | 50 à 50 | 2 |  |
| parking-un-carreau-sur-deux | carte graphique (ms) | 18.74 | 18.74 à 18.74 | 2 | -6.7 % contre parking-sans |
| parking-un-carreau-sur-deux | processeur (ms) | 7.13 | 7.1 à 7.16 | 2 | -1.9 % contre parking-sans |
| parking-un-carreau-sur-deux | scène (ms) | 10.919 | 10.908 à 10.93 | 2 | -10.8 % contre parking-sans |
| parking-un-carreau-sur-deux | surfaces reprises (%) | 50 | 50 à 50 | 2 |  |
| course-sans | carte graphique (ms) | 9.045 | 8.99 à 9.1 | 2 |  |
| course-sans | processeur (ms) | 3.99 | 3.95 à 4.03 | 2 |  |
| course-sans | scène (ms) | 2.0465 | 2.043 à 2.05 | 2 |  |
| course-sans | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| course-avec | carte graphique (ms) | 9.3 | 9.29 à 9.31 | 2 | +2.8 % contre course-sans |
| course-avec | processeur (ms) | 4.035 | 4.03 à 4.04 | 2 | +1.1 % contre course-sans |
| course-avec | scène (ms) | 2.282 | 2.28 à 2.284 | 2 | +11.5 % contre course-sans |
| course-avec | surfaces reprises (%) | 78 | 78 à 78 | 2 |  |
| lac-sans | carte graphique (ms) | 21.57 | 21.48 à 21.66 | 2 |  |
| lac-sans | processeur (ms) | 6.38 | 6.37 à 6.39 | 2 |  |
| lac-sans | scène (ms) | 8.351 | 8.333 à 8.369 | 2 |  |
| lac-sans | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| lac-avec | carte graphique (ms) | 22.12 | 22.1 à 22.14 | 2 | +2.5 % contre lac-sans |
| lac-avec | processeur (ms) | 6.425 | 6.42 à 6.43 | 2 | +0.7 % contre lac-sans |
| lac-avec | scène (ms) | 8.8795 | 8.847 à 8.912 | 2 | +6.3 % contre lac-sans |
| lac-avec | surfaces reprises (%) | 72 | 72 à 72 | 2 |  |
| ville-sans | image (ms) | 44.34 | 44.26 à 44.42 | 2 |  |
| ville-sans | pire image (ms) | 3051 | 3035.4 à 3066.6 | 2 |  |
| ville-avec | image (ms) | 44.71 | 44.69 à 44.73 | 2 | +0.8 % contre ville-sans |
| ville-avec | pire image (ms) | 3074.3 | 3057.9 à 3090.7 | 2 | +0.8 % contre ville-sans |
| ville-plafond-lumiere | image (ms) | 39.17 | 39.17 à 39.17 | 1 | -11.7 % contre ville-sans |
| ville-plafond-lumiere | pire image (ms) | 3023.4 | 3023.4 à 3023.4 | 1 | -0.9 % contre ville-sans |
| ville-rebonds-seuls | image (ms) | 43.89 | 43.82 à 43.96 | 2 | -1.0 % contre ville-sans |
| ville-rebonds-seuls | pire image (ms) | 3018.7 | 3017.9 à 3019.5 | 2 | -1.1 % contre ville-sans |
| ville-lampes-seules | image (ms) | 40.06 | 39.9 à 40.22 | 2 | -9.7 % contre ville-sans |
| ville-lampes-seules | pire image (ms) | 3039.6 | 3025.6 à 3053.6 | 2 | -0.4 % contre ville-sans |
| ville-un-pixel-sur-deux | image (ms) | 44.255 | 44.21 à 44.3 | 2 | -0.2 % contre ville-sans |
| ville-un-pixel-sur-deux | pire image (ms) | 3024.3 | 3006.7 à 3041.9 | 2 | -0.9 % contre ville-sans |
| ville-un-carreau-sur-deux | image (ms) | 43.465 | 43.43 à 43.5 | 2 | -2.0 % contre ville-sans |
| ville-un-carreau-sur-deux | pire image (ms) | 3029.4 | 3014.6 à 3044.2 | 2 | -0.7 % contre ville-sans |

Passages écartés :
- ville-lampes-seules n° 0 : mémoire de la carte ralentie pendant 20% du passage
- ville-plafond-lumiere n° 1 : mémoire de la carte ralentie pendant 25% du passage
- ville-plafond-lumiere n° 1 : mémoire de la carte ralentie pendant 13% du passage
