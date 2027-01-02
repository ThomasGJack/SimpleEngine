# Mémoire des surfaces : toutes les lampes gardées, image corrigée

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| parking-sans | carte graphique (ms) | 20.06 | 20.01 à 20.11 | 2 |  |
| parking-sans | processeur (ms) | 7.165 | 7.13 à 7.2 | 2 |  |
| parking-sans | scène (ms) | 12.2265 | 12.183 à 12.27 | 2 |  |
| parking-sans | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| parking-avec | carte graphique (ms) | 20.045 | 20.04 à 20.05 | 2 | -0.1 % contre parking-sans |
| parking-avec | processeur (ms) | 7.25 | 7.22 à 7.28 | 2 | +1.2 % contre parking-sans |
| parking-avec | scène (ms) | 12.188 | 12.185 à 12.191 | 2 | -0.3 % contre parking-sans |
| parking-avec | surfaces reprises (%) | 66 | 66 à 66 | 2 |  |
| course-sans | carte graphique (ms) | 9.025 | 8.99 à 9.06 | 2 |  |
| course-sans | processeur (ms) | 3.945 | 3.94 à 3.95 | 2 |  |
| course-sans | scène (ms) | 2.057 | 2.048 à 2.066 | 2 |  |
| course-sans | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| course-avec | carte graphique (ms) | 9.285 | 9.25 à 9.32 | 2 | +2.9 % contre course-sans |
| course-avec | processeur (ms) | 4.035 | 3.94 à 4.13 | 2 | +2.3 % contre course-sans |
| course-avec | scène (ms) | 2.3035 | 2.295 à 2.312 | 2 | +12.0 % contre course-sans |
| course-avec | surfaces reprises (%) | 78 | 78 à 78 | 2 |  |
| lac-sans | carte graphique (ms) | 21.615 | 21.6 à 21.63 | 2 |  |
| lac-sans | processeur (ms) | 6.395 | 6.37 à 6.42 | 2 |  |
| lac-sans | scène (ms) | 8.3845 | 8.35 à 8.419 | 2 |  |
| lac-sans | surfaces reprises (%) | 0 | 0 à 0 | 2 |  |
| lac-avec | carte graphique (ms) | 22.145 | 22.05 à 22.24 | 2 | +2.5 % contre lac-sans |
| lac-avec | processeur (ms) | 6.42 | 6.42 à 6.42 | 2 | +0.4 % contre lac-sans |
| lac-avec | scène (ms) | 8.887 | 8.88 à 8.894 | 2 | +6.0 % contre lac-sans |
| lac-avec | surfaces reprises (%) | 72 | 72 à 72 | 2 |  |
| ville-sans | image (ms) | 44.45 | 44.4 à 44.5 | 2 |  |
| ville-sans | pire image (ms) | 3047 | 3044.7 à 3049.3 | 2 |  |
| ville-avec | image (ms) | 44.845 | 44.7 à 44.99 | 2 | +0.9 % contre ville-sans |
| ville-avec | pire image (ms) | 3054 | 3034 à 3074 | 2 | +0.2 % contre ville-sans |
