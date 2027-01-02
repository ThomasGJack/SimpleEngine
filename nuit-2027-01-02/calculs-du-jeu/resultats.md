# Calculs du jeu (Rémanence)

État : interrompu. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| ville-immobile-avant | processeur (ms) | 7.145 | 6.83 à 7.46 | 2 |  |
| ville-immobile-avant | carte graphique (ms) | 4.585 | 4.5 à 4.67 | 2 |  |
| ville-immobile-avant | objets dessinés | 11991 | 11991 à 11991 | 2 |  |
| ville-immobile-avant | image médiane (ms) | 11.115 | 11.09 à 11.14 | 2 |  |
| ville-immobile-avant | image, 99e centile (ms) | 12.92 | 12.81 à 13.03 | 2 |  |
| ville-immobile-apres | processeur (ms) | 4.27 | 4.02 à 4.52 | 2 | -40.2 % contre ville-immobile-avant |
| ville-immobile-apres | carte graphique (ms) | 4.625 | 4.5 à 4.75 | 2 | +0.9 % contre ville-immobile-avant |
| ville-immobile-apres | objets dessinés | 11991 | 11991 à 11991 | 2 | +0.0 % contre ville-immobile-avant |
| ville-immobile-apres | image médiane (ms) | 7.595 | 7.57 à 7.62 | 2 | -31.7 % contre ville-immobile-avant |
| ville-immobile-apres | image, 99e centile (ms) | 8.9 | 8.75 à 9.05 | 2 | -31.1 % contre ville-immobile-avant |
| ville-500-mobiles-avant | processeur (ms) | 62.605 | 62.49 à 62.72 | 2 |  |
| ville-500-mobiles-avant | carte graphique (ms) | 12.165 | 11.61 à 12.72 | 2 |  |
| ville-500-mobiles-avant | objets dessinés | 57161 | 57161 à 57161 | 2 |  |
| ville-500-mobiles-avant | image médiane (ms) | 68.31 | 67.81 à 68.81 | 2 |  |
| ville-500-mobiles-avant | image, 99e centile (ms) | 80.945 | 79.49 à 82.4 | 2 |  |
| ville-500-mobiles-apres | processeur (ms) | 4.585 | 4.38 à 4.79 | 2 | -92.7 % contre ville-500-mobiles-avant |
| ville-500-mobiles-apres | carte graphique (ms) | 4.725 | 4.72 à 4.73 | 2 | -61.2 % contre ville-500-mobiles-avant |
| ville-500-mobiles-apres | objets dessinés | 12321 | 12321 à 12321 | 2 | -78.4 % contre ville-500-mobiles-avant |
| ville-500-mobiles-apres | image médiane (ms) | 8.835 | 8.74 à 8.93 | 2 | -87.1 % contre ville-500-mobiles-avant |
| ville-500-mobiles-apres | image, 99e centile (ms) | 56.73 | 56.44 à 57.02 | 2 | -29.9 % contre ville-500-mobiles-avant |
| lac-avant | carte graphique (ms) | 9.395 | 9.36 à 9.43 | 2 |  |
| lac-avant | processeur (ms) | 7.945 | 7.93 à 7.96 | 2 |  |
| lac-apres | carte graphique (ms) | 9.39 | 9.37 à 9.41 | 2 | -0.1 % contre lac-avant |
| lac-apres | processeur (ms) | 7.255 | 7.25 à 7.26 | 2 | -8.7 % contre lac-avant |
| course-avant | carte graphique (ms) | 9.305 | 9.29 à 9.32 | 2 |  |
| course-avant | processeur (ms) | 3.955 | 3.94 à 3.97 | 2 |  |
| course-apres | carte graphique (ms) | 9.315 | 9.31 à 9.32 | 2 | +0.1 % contre course-avant |
| course-apres | processeur (ms) | 3.915 | 3.91 à 3.92 | 2 | -1.0 % contre course-avant |
| ville-rp-avant | image (ms) | 24.965 | 24.89 à 25.04 | 2 |  |
| ville-rp-avant | pire image (ms) | 38.55 | 38 à 39.1 | 2 |  |
| ville-rp-apres | image (ms) | 21.48 | 21.48 à 21.48 | 1 | -14.0 % contre ville-rp-avant |
| ville-rp-apres | pire image (ms) | 36.9 | 36.9 à 36.9 | 1 | -4.3 % contre ville-rp-avant |

Passages écartés :
- ville-500-mobiles-avant n° 0 : mémoire de la carte ralentie pendant 100% du passage
- ville-500-mobiles-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ville-500-mobiles-avant n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ville-500-mobiles-avant n° 2 : mémoire de la carte ralentie pendant 100% du passage
