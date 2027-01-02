# Vingt flaques posées, troisième version (phase 185)

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| fixe-sans-liquide | image (ms) | 3.25 | 3.25 à 3.25 | 1 |  |
| fixe-sans-liquide | tick (ms) | 0.02 | 0.02 à 0.02 | 1 |  |
| fixe-sans-liquide | carte graphique (ms) | 1.97 | 1.97 à 1.97 | 1 |  |
| fixe-sans-liquide | envoi à la carte (ms) | 0.653 | 0.653 à 0.653 | 1 |  |
| fixe-sans-liquide | préparation (ms) | 0.015 | 0.015 à 0.015 | 1 |  |
| fixe-avant | aucun passage valide lu | | | 0 | |
| fixe-apres | image (ms) | 3.75 | 3.75 à 3.75 | 1 | +15.4 % contre fixe-sans-liquide |
| fixe-apres | tick (ms) | 0.1 | 0.1 à 0.1 | 1 | +400.0 % contre fixe-sans-liquide |
| fixe-apres | carte graphique (ms) | 2.06 | 2.06 à 2.06 | 1 | +4.6 % contre fixe-sans-liquide |
| fixe-apres | liquides, dessin (ms) | 0.042 | 0.042 à 0.042 | 1 |  |
| fixe-apres | envoi à la carte (ms) | 0.756 | 0.756 à 0.756 | 1 | +15.8 % contre fixe-sans-liquide |
| fixe-apres | préparation (ms) | 0.042 | 0.042 à 0.042 | 1 | +180.0 % contre fixe-sans-liquide |

Passages écartés :
- fixe-avant n° 0 : clavier ou souris utilisés
- fixe-apres n° 0 : clavier ou souris utilisés
- fixe-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- fixe-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage

Essai complet : à faire.
