# Vingt flaques posées, troisième version (phase 185)

État : interrompu (essai en cours). Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| fixe-sans-liquide | image (ms) | 3.33 | 3.25 à 3.41 | 2 |  |
| fixe-sans-liquide | tick (ms) | 0.02 | 0.02 à 0.02 | 2 |  |
| fixe-sans-liquide | carte graphique (ms) | 2 | 1.97 à 2.03 | 2 |  |
| fixe-sans-liquide | envoi à la carte (ms) | 0.6665 | 0.653 à 0.68 | 2 |  |
| fixe-sans-liquide | préparation (ms) | 0.0155 | 0.015 à 0.016 | 2 |  |
| fixe-avant | image (ms) | 4.26 | 4.14 à 4.38 | 2 | +27.9 % contre fixe-sans-liquide |
| fixe-avant | tick (ms) | 0.11 | 0.11 à 0.11 | 2 | +450.0 % contre fixe-sans-liquide |
| fixe-avant | carte graphique (ms) | 2.35 | 2.32 à 2.38 | 2 | +17.5 % contre fixe-sans-liquide |
| fixe-avant | liquides, dessin (ms) | 0.3305 | 0.324 à 0.337 | 2 |  |
| fixe-avant | envoi à la carte (ms) | 0.8025 | 0.747 à 0.858 | 2 | +20.4 % contre fixe-sans-liquide |
| fixe-avant | préparation (ms) | 0.052 | 0.05 à 0.054 | 2 | +235.5 % contre fixe-sans-liquide |
| fixe-apres | image (ms) | 4.005 | 3.75 à 4.26 | 2 | +20.3 % contre fixe-sans-liquide |
| fixe-apres | tick (ms) | 0.105 | 0.1 à 0.11 | 2 | +425.0 % contre fixe-sans-liquide |
| fixe-apres | carte graphique (ms) | 2.01 | 1.96 à 2.06 | 2 | +0.5 % contre fixe-sans-liquide |
| fixe-apres | liquides, dessin (ms) | 0.0405 | 0.039 à 0.042 | 2 |  |
| fixe-apres | envoi à la carte (ms) | 0.748 | 0.74 à 0.756 | 2 | +12.2 % contre fixe-sans-liquide |
| fixe-apres | préparation (ms) | 0.0365 | 0.031 à 0.042 | 2 | +135.5 % contre fixe-sans-liquide |
| mouvement-sans-liquide | image (ms) | 3.25 | 3.25 à 3.25 | 1 |  |
| mouvement-sans-liquide | tick (ms) | 0.02 | 0.02 à 0.02 | 1 |  |
| mouvement-sans-liquide | carte graphique (ms) | 1.89 | 1.89 à 1.89 | 1 |  |
| mouvement-sans-liquide | envoi à la carte (ms) | 0.654 | 0.654 à 0.654 | 1 |  |
| mouvement-sans-liquide | préparation (ms) | 0.015 | 0.015 à 0.015 | 1 |  |
| mouvement-avant | image (ms) | 4.195 | 4.16 à 4.23 | 2 | +29.1 % contre mouvement-sans-liquide |
| mouvement-avant | tick (ms) | 0.1 | 0.09 à 0.11 | 2 | +400.0 % contre mouvement-sans-liquide |
| mouvement-avant | carte graphique (ms) | 2.415 | 2.37 à 2.46 | 2 | +27.8 % contre mouvement-sans-liquide |
| mouvement-avant | liquides, dessin (ms) | 0.383 | 0.373 à 0.393 | 2 |  |
| mouvement-avant | envoi à la carte (ms) | 0.8035 | 0.737 à 0.87 | 2 | +22.9 % contre mouvement-sans-liquide |
| mouvement-avant | préparation (ms) | 0.0535 | 0.051 à 0.056 | 2 | +256.7 % contre mouvement-sans-liquide |
| mouvement-apres | image (ms) | 4.225 | 4.09 à 4.36 | 2 | +30.0 % contre mouvement-sans-liquide |
| mouvement-apres | tick (ms) | 0.105 | 0.1 à 0.11 | 2 | +425.0 % contre mouvement-sans-liquide |
| mouvement-apres | carte graphique (ms) | 2.42 | 2.3 à 2.54 | 2 | +28.0 % contre mouvement-sans-liquide |
| mouvement-apres | liquides, dessin (ms) | 0.2025 | 0.197 à 0.208 | 2 |  |
| mouvement-apres | envoi à la carte (ms) | 0.7535 | 0.752 à 0.755 | 2 | +15.2 % contre mouvement-sans-liquide |
| mouvement-apres | préparation (ms) | 0.04 | 0.039 à 0.041 | 2 | +166.7 % contre mouvement-sans-liquide |
| fixe-apres-complet | image (ms) | 4.955 | 4.87 à 5.04 | 2 | +48.8 % contre fixe-sans-liquide |
| fixe-apres-complet | tick (ms) | 0.105 | 0.1 à 0.11 | 2 | +425.0 % contre fixe-sans-liquide |
| fixe-apres-complet | carte graphique (ms) | 2.76 | 2.7 à 2.82 | 2 | +38.0 % contre fixe-sans-liquide |
| fixe-apres-complet | liquides, dessin (ms) | 0.5165 | 0.513 à 0.52 | 2 |  |
| fixe-apres-complet | envoi à la carte (ms) | 1.0195 | 0.93 à 1.109 | 2 | +53.0 % contre fixe-sans-liquide |
| fixe-apres-complet | préparation (ms) | 0.0535 | 0.051 à 0.056 | 2 | +245.2 % contre fixe-sans-liquide |
| fixe-sans-liquide-1440p | image (ms) | 7.24 | 7.14 à 7.34 | 2 |  |
| fixe-sans-liquide-1440p | tick (ms) | 0.02 | 0.02 à 0.02 | 2 |  |
| fixe-sans-liquide-1440p | carte graphique (ms) | 5.835 | 5.78 à 5.89 | 2 |  |
| fixe-sans-liquide-1440p | envoi à la carte (ms) | 0.6285 | 0.622 à 0.635 | 2 |  |
| fixe-sans-liquide-1440p | préparation (ms) | 0.014 | 0.014 à 0.014 | 2 |  |
| fixe-avant-1440p | image (ms) | 7.915 | 7.68 à 8.15 | 2 | +9.3 % contre fixe-sans-liquide-1440p |
| fixe-avant-1440p | tick (ms) | 0.1 | 0.1 à 0.1 | 2 | +400.0 % contre fixe-sans-liquide-1440p |
| fixe-avant-1440p | carte graphique (ms) | 6.09 | 5.96 à 6.22 | 2 | +4.4 % contre fixe-sans-liquide-1440p |
| fixe-avant-1440p | liquides, dessin (ms) | 0.6005 | 0.598 à 0.603 | 2 |  |
| fixe-avant-1440p | envoi à la carte (ms) | 0.738 | 0.73 à 0.746 | 2 | +17.4 % contre fixe-sans-liquide-1440p |
| fixe-avant-1440p | préparation (ms) | 0.054 | 0.053 à 0.055 | 2 | +285.7 % contre fixe-sans-liquide-1440p |
| fixe-apres-1440p | image (ms) | 8.02 | 7.49 à 8.55 | 2 | +10.8 % contre fixe-sans-liquide-1440p |
| fixe-apres-1440p | tick (ms) | 0.1 | 0.1 à 0.1 | 2 | +400.0 % contre fixe-sans-liquide-1440p |
| fixe-apres-1440p | carte graphique (ms) | 6.27 | 5.86 à 6.68 | 2 | +7.5 % contre fixe-sans-liquide-1440p |
| fixe-apres-1440p | liquides, dessin (ms) | 0.0965 | 0.096 à 0.097 | 2 |  |
| fixe-apres-1440p | envoi à la carte (ms) | 0.726 | 0.692 à 0.76 | 2 | +15.5 % contre fixe-sans-liquide-1440p |
| fixe-apres-1440p | préparation (ms) | 0.0335 | 0.032 à 0.035 | 2 | +139.3 % contre fixe-sans-liquide-1440p |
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
