# Vingt flaques posées (phase 185)

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| fixe-sans-liquide | image (ms) | 3.16 | 3.09 à 3.2 | 3 |  |
| fixe-sans-liquide | tick (ms) | 0.02 | 0.02 à 0.02 | 3 |  |
| fixe-sans-liquide | carte graphique (ms) | 1.98 | 1.95 à 1.99 | 3 |  |
| fixe-sans-liquide | envoi à la carte (ms) | 0.606 | 0.604 à 0.638 | 3 |  |
| fixe-sans-liquide | préparation (ms) | 0.014 | 0.013 à 0.015 | 3 |  |
| fixe-avant | image (ms) | 3.93 | 3.92 à 4 | 3 | +24.4 % contre fixe-sans-liquide |
| fixe-avant | tick (ms) | 0.09 | 0.09 à 0.1 | 3 | +350.0 % contre fixe-sans-liquide |
| fixe-avant | carte graphique (ms) | 2.39 | 2.38 à 2.39 | 3 | +20.7 % contre fixe-sans-liquide |
| fixe-avant | liquides, dessin (ms) | 0.349 | 0.347 à 0.351 | 3 |  |
| fixe-avant | envoi à la carte (ms) | 0.672 | 0.667 à 0.674 | 3 | +10.9 % contre fixe-sans-liquide |
| fixe-avant | préparation (ms) | 0.045 | 0.044 à 0.046 | 3 | +221.4 % contre fixe-sans-liquide |
| fixe-apres | image (ms) | 4.14 | 4.14 à 4.14 | 1 | +31.0 % contre fixe-sans-liquide |
| fixe-apres | tick (ms) | 0.09 | 0.09 à 0.09 | 1 | +350.0 % contre fixe-sans-liquide |
| fixe-apres | carte graphique (ms) | 2.6 | 2.6 à 2.6 | 1 | +31.3 % contre fixe-sans-liquide |
| fixe-apres | liquides, dessin (ms) | 0.574 | 0.574 à 0.574 | 1 |  |
| fixe-apres | envoi à la carte (ms) | 0.704 | 0.704 à 0.704 | 1 | +16.2 % contre fixe-sans-liquide |
| fixe-apres | préparation (ms) | 0.026 | 0.026 à 0.026 | 1 | +85.7 % contre fixe-sans-liquide |
| mouvement-sans-liquide | image (ms) | 3.21 | 3.13 à 3.27 | 3 |  |
| mouvement-sans-liquide | tick (ms) | 0.02 | 0.02 à 0.02 | 3 |  |
| mouvement-sans-liquide | carte graphique (ms) | 1.99 | 1.98 à 2.01 | 3 |  |
| mouvement-sans-liquide | envoi à la carte (ms) | 0.627 | 0.602 à 0.636 | 3 |  |
| mouvement-sans-liquide | préparation (ms) | 0.014 | 0.013 à 0.017 | 3 |  |
| mouvement-avant | image (ms) | 4.02 | 4.02 à 4.02 | 1 | +25.2 % contre mouvement-sans-liquide |
| mouvement-avant | tick (ms) | 0.08 | 0.08 à 0.08 | 1 | +300.0 % contre mouvement-sans-liquide |
| mouvement-avant | carte graphique (ms) | 2.46 | 2.46 à 2.46 | 1 | +23.6 % contre mouvement-sans-liquide |
| mouvement-avant | liquides, dessin (ms) | 0.397 | 0.397 à 0.397 | 1 |  |
| mouvement-avant | envoi à la carte (ms) | 0.667 | 0.667 à 0.667 | 1 | +6.4 % contre mouvement-sans-liquide |
| mouvement-avant | préparation (ms) | 0.047 | 0.047 à 0.047 | 1 | +235.7 % contre mouvement-sans-liquide |
| mouvement-apres | aucun passage valide lu | | | 0 | |
| fixe-apres-complet | image (ms) | 4.86 | 4.86 à 4.86 | 1 | +53.8 % contre fixe-sans-liquide |
| fixe-apres-complet | tick (ms) | 0.09 | 0.09 à 0.09 | 1 | +350.0 % contre fixe-sans-liquide |
| fixe-apres-complet | carte graphique (ms) | 2.87 | 2.87 à 2.87 | 1 | +44.9 % contre fixe-sans-liquide |
| fixe-apres-complet | liquides, dessin (ms) | 0.706 | 0.706 à 0.706 | 1 |  |
| fixe-apres-complet | envoi à la carte (ms) | 0.945 | 0.945 à 0.945 | 1 | +55.9 % contre fixe-sans-liquide |
| fixe-apres-complet | préparation (ms) | 0.047 | 0.047 à 0.047 | 1 | +235.7 % contre fixe-sans-liquide |

Passages écartés :
- fixe-avant n° 0 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-avant n° 0 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-apres n° 0 : mémoire de la carte ralentie pendant 100% du passage
- fixe-apres-complet n° 0 : mémoire de la carte ralentie pendant 100% du passage
- fixe-apres-complet n° 1 : mémoire de la carte ralentie pendant 100% du passage
- fixe-apres-complet n° 1 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-apres n° 1 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-apres n° 1 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- fixe-apres n° 1 : mémoire de la carte ralentie pendant 100% du passage
- fixe-apres n° 1 : mémoire de la carte ralentie pendant 100% du passage
- fixe-avant n° 2 : mémoire de la carte ralentie pendant 100% du passage
- fixe-apres n° 2 : mémoire de la carte ralentie pendant 100% du passage
- fixe-apres n° 2 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-avant n° 2 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-apres n° 2 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-apres n° 2 : mémoire de la carte ralentie pendant 100% du passage
- fixe-apres-complet n° 2 : mémoire de la carte ralentie pendant 100% du passage
- fixe-apres-complet n° 2 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-apres n° 3 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-apres n° 3 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-avant n° 3 : mémoire de la carte ralentie pendant 100% du passage
- mouvement-avant n° 3 : mémoire de la carte ralentie pendant 100% du passage
- fixe-apres n° 3 : mémoire de la carte ralentie pendant 100% du passage
- fixe-avant n° 3 : mémoire de la carte ralentie pendant 100% du passage
