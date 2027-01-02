# Images créées : ce qu'elles coûtent aux vraies images (ouvre une fenêtre)

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| lac-60-sans | vraies images par seconde | 21 | 20.9 à 21.2 | 3 |  |
| lac-60-sans | image (ms, médiane) | 29.1 | 29 à 29.2 | 3 |  |
| lac-60-sans | carte graphique (ms) | 26.97 | 26.42 à 28.53 | 3 |  |
| lac-60-images-creees | vraies images par seconde | 15.7 | 15.6 à 16 | 3 | -25.2 % contre lac-60-sans |
| lac-60-images-creees | image (ms, médiane) | 29.9 | 29.4 à 30.2 | 3 | +2.7 % contre lac-60-sans |
| lac-60-images-creees | carte graphique (ms) | 26.48 | 25.53 à 26.66 | 3 | -1.8 % contre lac-60-sans |
| lac-60-images-creees | images montrées toutes les (ms) | 24.5 | 24.1 à 25.1 | 3 |  |
| lac-60-images-creees | irrégularité (%) | 32 | 26 à 32 | 3 |  |
| lac-60-images-creees | calcul de l'image créée (ms) | 0.24 | 0.21 à 0.25 | 3 |  |
| lac-60-images-creees | attente entre les moitiés (ms) | 1.145 | 1.1 à 1.19 | 2 |  |
| arene-30-sans | vraies images par seconde | 29.7 | 29.7 à 29.7 | 1 |  |
| arene-30-sans | image (ms, médiane) | 33.6 | 33.6 à 33.6 | 1 |  |
| arene-30-sans | carte graphique (ms) | 4.51 | 4.51 à 4.51 | 1 |  |
| arene-30-images-creees | vraies images par seconde | 29.6 | 29.6 à 29.6 | 3 | -0.3 % contre arene-30-sans |
| arene-30-images-creees | image (ms, médiane) | 33.5 | 33.5 à 33.6 | 3 | -0.3 % contre arene-30-sans |
| arene-30-images-creees | carte graphique (ms) | 5.34 | 2.76 à 5.39 | 3 | +18.4 % contre arene-30-sans |
| arene-30-images-creees | images montrées toutes les (ms) | 19.5 | 3.8 à 19.7 | 3 |  |
| arene-30-images-creees | irrégularité (%) | 27 | 25 à 29 | 3 |  |
| arene-30-images-creees | calcul de l'image créée (ms) | 0.71 | 0.22 à 0.78 | 3 |  |

Passages écartés :
- arene-30-sans n° 0 : mémoire de la carte ralentie pendant 100% du passage
- arene-30-sans n° 1 : mémoire de la carte ralentie pendant 100% du passage
- arene-30-sans n° 1 : mémoire de la carte ralentie pendant 100% du passage
- arene-30-sans n° 2 : mémoire de la carte ralentie pendant 100% du passage
- arene-30-sans n° 2 : mémoire de la carte ralentie pendant 100% du passage
- arene-30-images-creees n° 3 : mémoire de la carte ralentie pendant 100% du passage
