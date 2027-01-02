# Vingt flaques posées, troisième version (phase 185)

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| fixe-sans-liquide | image (ms) | 3.33 | 3.25 à 3.41 | 2 |  |
| fixe-sans-liquide | tick (ms) | 0.02 | 0.02 à 0.02 | 2 |  |
| fixe-sans-liquide | carte graphique (ms) | 2 | 1.97 à 2.03 | 2 |  |
| fixe-sans-liquide | envoi à la carte (ms) | 0.6665 | 0.653 à 0.68 | 2 |  |
| fixe-sans-liquide | préparation (ms) | 0.0155 | 0.015 à 0.016 | 2 |  |
| fixe-avant | image (ms) | 4.38 | 4.14 à 4.69 | 3 | +31.5 % contre fixe-sans-liquide |
| fixe-avant | tick (ms) | 0.11 | 0.11 à 0.11 | 3 | +450.0 % contre fixe-sans-liquide |
| fixe-avant | carte graphique (ms) | 2.38 | 2.32 à 2.41 | 3 | +19.0 % contre fixe-sans-liquide |
| fixe-avant | liquides, dessin (ms) | 0.337 | 0.324 à 0.339 | 3 |  |
| fixe-avant | envoi à la carte (ms) | 0.807 | 0.747 à 0.858 | 3 | +21.1 % contre fixe-sans-liquide |
| fixe-avant | préparation (ms) | 0.054 | 0.05 à 0.056 | 3 | +248.4 % contre fixe-sans-liquide |
| fixe-apres | image (ms) | 3.84 | 3.75 à 4.26 | 3 | +15.3 % contre fixe-sans-liquide |
| fixe-apres | tick (ms) | 0.11 | 0.1 à 0.11 | 3 | +450.0 % contre fixe-sans-liquide |
| fixe-apres | carte graphique (ms) | 2.06 | 1.96 à 2.11 | 3 | +3.0 % contre fixe-sans-liquide |
| fixe-apres | liquides, dessin (ms) | 0.042 | 0.039 à 0.042 | 3 |  |
| fixe-apres | envoi à la carte (ms) | 0.74 | 0.717 à 0.756 | 3 | +11.0 % contre fixe-sans-liquide |
| fixe-apres | préparation (ms) | 0.031 | 0.031 à 0.042 | 3 | +100.0 % contre fixe-sans-liquide |
| mouvement-sans-liquide | image (ms) | 3.25 | 3.25 à 3.25 | 1 |  |
| mouvement-sans-liquide | tick (ms) | 0.02 | 0.02 à 0.02 | 1 |  |
| mouvement-sans-liquide | carte graphique (ms) | 1.89 | 1.89 à 1.89 | 1 |  |
| mouvement-sans-liquide | envoi à la carte (ms) | 0.654 | 0.654 à 0.654 | 1 |  |
| mouvement-sans-liquide | préparation (ms) | 0.015 | 0.015 à 0.015 | 1 |  |
| mouvement-avant | image (ms) | 4.23 | 4.16 à 4.51 | 3 | +30.2 % contre mouvement-sans-liquide |
| mouvement-avant | tick (ms) | 0.1 | 0.09 à 0.11 | 3 | +400.0 % contre mouvement-sans-liquide |
| mouvement-avant | carte graphique (ms) | 2.46 | 2.37 à 2.63 | 3 | +30.2 % contre mouvement-sans-liquide |
| mouvement-avant | liquides, dessin (ms) | 0.393 | 0.373 à 0.395 | 3 |  |
| mouvement-avant | envoi à la carte (ms) | 0.737 | 0.717 à 0.87 | 3 | +12.7 % contre mouvement-sans-liquide |
| mouvement-avant | préparation (ms) | 0.053 | 0.051 à 0.056 | 3 | +253.3 % contre mouvement-sans-liquide |
| mouvement-apres | image (ms) | 4.09 | 4.05 à 4.36 | 3 | +25.8 % contre mouvement-sans-liquide |
| mouvement-apres | tick (ms) | 0.1 | 0.1 à 0.11 | 3 | +400.0 % contre mouvement-sans-liquide |
| mouvement-apres | carte graphique (ms) | 2.3 | 2.28 à 2.54 | 3 | +21.7 % contre mouvement-sans-liquide |
| mouvement-apres | liquides, dessin (ms) | 0.204 | 0.197 à 0.208 | 3 |  |
| mouvement-apres | envoi à la carte (ms) | 0.752 | 0.751 à 0.755 | 3 | +15.0 % contre mouvement-sans-liquide |
| mouvement-apres | préparation (ms) | 0.04 | 0.039 à 0.041 | 3 | +166.7 % contre mouvement-sans-liquide |
| fixe-apres-complet | image (ms) | 4.87 | 4.77 à 5.04 | 3 | +46.2 % contre fixe-sans-liquide |
| fixe-apres-complet | tick (ms) | 0.1 | 0.1 à 0.11 | 3 | +400.0 % contre fixe-sans-liquide |
| fixe-apres-complet | carte graphique (ms) | 2.7 | 2.65 à 2.82 | 3 | +35.0 % contre fixe-sans-liquide |
| fixe-apres-complet | liquides, dessin (ms) | 0.513 | 0.513 à 0.52 | 3 |  |
| fixe-apres-complet | envoi à la carte (ms) | 0.934 | 0.93 à 1.109 | 3 | +40.1 % contre fixe-sans-liquide |
| fixe-apres-complet | préparation (ms) | 0.052 | 0.051 à 0.056 | 3 | +235.5 % contre fixe-sans-liquide |
| fixe-sans-liquide-1440p | image (ms) | 7.14 | 6.78 à 7.34 | 3 |  |
| fixe-sans-liquide-1440p | tick (ms) | 0.02 | 0.02 à 0.02 | 3 |  |
| fixe-sans-liquide-1440p | carte graphique (ms) | 5.78 | 5.38 à 5.89 | 3 |  |
| fixe-sans-liquide-1440p | envoi à la carte (ms) | 0.627 | 0.622 à 0.635 | 3 |  |
| fixe-sans-liquide-1440p | préparation (ms) | 0.014 | 0.014 à 0.015 | 3 |  |
| fixe-avant-1440p | image (ms) | 7.8 | 7.68 à 8.15 | 3 | +9.2 % contre fixe-sans-liquide-1440p |
| fixe-avant-1440p | tick (ms) | 0.1 | 0.1 à 0.1 | 3 | +400.0 % contre fixe-sans-liquide-1440p |
| fixe-avant-1440p | carte graphique (ms) | 6.01 | 5.96 à 6.22 | 3 | +4.0 % contre fixe-sans-liquide-1440p |
| fixe-avant-1440p | liquides, dessin (ms) | 0.601 | 0.598 à 0.603 | 3 |  |
| fixe-avant-1440p | envoi à la carte (ms) | 0.73 | 0.687 à 0.746 | 3 | +16.4 % contre fixe-sans-liquide-1440p |
| fixe-avant-1440p | préparation (ms) | 0.053 | 0.05 à 0.055 | 3 | +278.6 % contre fixe-sans-liquide-1440p |
| fixe-apres-1440p | image (ms) | 8.55 | 7.49 à 12.37 | 3 | +19.7 % contre fixe-sans-liquide-1440p |
| fixe-apres-1440p | tick (ms) | 0.1 | 0.1 à 0.41 | 3 | +400.0 % contre fixe-sans-liquide-1440p |
| fixe-apres-1440p | carte graphique (ms) | 5.86 | 5.57 à 6.68 | 3 | +1.4 % contre fixe-sans-liquide-1440p |
| fixe-apres-1440p | liquides, dessin (ms) | 0.097 | 0.096 à 0.1 | 3 |  |
| fixe-apres-1440p | envoi à la carte (ms) | 0.76 | 0.692 à 4.879 | 3 | +21.2 % contre fixe-sans-liquide-1440p |
| fixe-apres-1440p | préparation (ms) | 0.035 | 0.032 à 0.043 | 3 | +150.0 % contre fixe-sans-liquide-1440p |
| mouvement-sans-liquide-1440p | image (ms) | 6.885 | 6.86 à 6.91 | 2 |  |
| mouvement-sans-liquide-1440p | tick (ms) | 0.02 | 0.02 à 0.02 | 2 |  |
| mouvement-sans-liquide-1440p | carte graphique (ms) | 5.58 | 5.48 à 5.68 | 2 |  |
| mouvement-sans-liquide-1440p | envoi à la carte (ms) | 0.7965 | 0.649 à 0.944 | 2 |  |
| mouvement-sans-liquide-1440p | préparation (ms) | 0.016 | 0.015 à 0.017 | 2 |  |
| mouvement-avant-1440p | image (ms) | 9.9 | 9.48 à 10.29 | 3 | +43.8 % contre mouvement-sans-liquide-1440p |
| mouvement-avant-1440p | tick (ms) | 0.12 | 0.12 à 0.12 | 3 | +500.0 % contre mouvement-sans-liquide-1440p |
| mouvement-avant-1440p | carte graphique (ms) | 7.73 | 7.23 à 7.95 | 3 | +38.5 % contre mouvement-sans-liquide-1440p |
| mouvement-avant-1440p | liquides, dessin (ms) | 0.915 | 0.895 à 0.981 | 3 |  |
| mouvement-avant-1440p | envoi à la carte (ms) | 0.8 | 0.793 à 0.822 | 3 | +0.4 % contre mouvement-sans-liquide-1440p |
| mouvement-avant-1440p | préparation (ms) | 0.057 | 0.056 à 0.058 | 3 | +256.2 % contre mouvement-sans-liquide-1440p |
| mouvement-apres-1440p | image (ms) | 8.82 | 8.56 à 10.49 | 3 | +28.1 % contre mouvement-sans-liquide-1440p |
| mouvement-apres-1440p | tick (ms) | 0.13 | 0.11 à 0.15 | 3 | +550.0 % contre mouvement-sans-liquide-1440p |
| mouvement-apres-1440p | carte graphique (ms) | 6.67 | 6.45 à 7.94 | 3 | +19.5 % contre mouvement-sans-liquide-1440p |
| mouvement-apres-1440p | liquides, dessin (ms) | 0.404 | 0.392 à 0.447 | 3 |  |
| mouvement-apres-1440p | envoi à la carte (ms) | 0.827 | 0.795 à 0.898 | 3 | +3.8 % contre mouvement-sans-liquide-1440p |
| mouvement-apres-1440p | préparation (ms) | 0.047 | 0.045 à 0.051 | 3 | +193.8 % contre mouvement-sans-liquide-1440p |

Passages écartés :
- fixe-apres n° 3 : mémoire de la carte ralentie pendant 100% du passage
