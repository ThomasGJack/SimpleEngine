# Calculs du jeu (Rémanence)

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| ville-immobile-avant | processeur (ms) | 7.07 | 6.83 à 7.48 | 3 |  |
| ville-immobile-avant | carte graphique (ms) | 4.71 | 4.49 à 4.86 | 3 |  |
| ville-immobile-avant | objets dessinés | 11991 | 11991 à 11991 | 3 |  |
| ville-immobile-avant | image médiane (ms) | 10.97 | 10.96 à 11.1 | 3 |  |
| ville-immobile-avant | image, 99e centile (ms) | 13.15 | 12.68 à 26.7 | 3 |  |
| ville-immobile-apres | processeur (ms) | 4.4 | 4.27 à 5 | 3 | -37.8 % contre ville-immobile-avant |
| ville-immobile-apres | carte graphique (ms) | 4.48 | 4.47 à 4.49 | 3 | -4.9 % contre ville-immobile-avant |
| ville-immobile-apres | objets dessinés | 11991 | 11991 à 11991 | 3 | +0.0 % contre ville-immobile-avant |
| ville-immobile-apres | image médiane (ms) | 7.67 | 7.64 à 7.71 | 3 | -30.1 % contre ville-immobile-avant |
| ville-immobile-apres | image, 99e centile (ms) | 9.69 | 8.92 à 9.79 | 3 | -26.3 % contre ville-immobile-avant |
| ville-500-mobiles-avant | processeur (ms) | 58.26 | 57.93 à 58.59 | 2 |  |
| ville-500-mobiles-avant | carte graphique (ms) | 11.08 | 10.21 à 11.95 | 2 |  |
| ville-500-mobiles-avant | objets dessinés | 57161 | 57161 à 57161 | 2 |  |
| ville-500-mobiles-avant | image médiane (ms) | 64.355 | 64.01 à 64.7 | 2 |  |
| ville-500-mobiles-avant | image, 99e centile (ms) | 80.375 | 78.42 à 82.33 | 2 |  |
| ville-500-mobiles-apres | processeur (ms) | 5.04 | 4.94 à 5.19 | 3 | -91.3 % contre ville-500-mobiles-avant |
| ville-500-mobiles-apres | carte graphique (ms) | 4.72 | 4.71 à 4.76 | 3 | -57.4 % contre ville-500-mobiles-avant |
| ville-500-mobiles-apres | objets dessinés | 12321 | 12321 à 12321 | 3 | -78.4 % contre ville-500-mobiles-avant |
| ville-500-mobiles-apres | image médiane (ms) | 8.9 | 8.76 à 8.97 | 3 | -86.2 % contre ville-500-mobiles-avant |
| ville-500-mobiles-apres | image, 99e centile (ms) | 57.34 | 56.84 à 57.87 | 3 | -28.7 % contre ville-500-mobiles-avant |
| lac-avant | carte graphique (ms) | 9.39 | 9.38 à 9.42 | 3 |  |
| lac-avant | processeur (ms) | 7.9 | 7.9 à 7.96 | 3 |  |
| lac-apres | carte graphique (ms) | 9.41 | 9.36 à 9.44 | 3 | +0.2 % contre lac-avant |
| lac-apres | processeur (ms) | 7.26 | 7.24 à 7.28 | 3 | -8.1 % contre lac-avant |
| course-avant | carte graphique (ms) | 9.3 | 9.28 à 9.33 | 3 |  |
| course-avant | processeur (ms) | 3.96 | 3.95 à 3.97 | 3 |  |
| course-apres | carte graphique (ms) | 9.3 | 9.3 à 9.33 | 3 | +0.0 % contre course-avant |
| course-apres | processeur (ms) | 3.93 | 3.92 à 3.93 | 3 | -0.8 % contre course-avant |
| ville-rp-avant | image (ms) | 25.37 | 25.23 à 25.38 | 3 |  |
| ville-rp-avant | pire image (ms) | 58.2 | 39.2 à 90.2 | 3 |  |
| ville-rp-apres | image (ms) | 21.48 | 21.4 à 21.63 | 3 | -15.3 % contre ville-rp-avant |
| ville-rp-apres | pire image (ms) | 35.6 | 35.5 à 47.2 | 3 | -38.8 % contre ville-rp-avant |

Passages écartés :
- ville-500-mobiles-avant n° 0 : mémoire de la carte ralentie pendant 75% du passage
- ville-500-mobiles-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ville-500-mobiles-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ville-500-mobiles-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ville-500-mobiles-avant n° 2 : mémoire de la carte ralentie pendant 50% du passage
- ville-500-mobiles-avant n° 3 : mémoire de la carte ralentie pendant 100% du passage
