# Dernier Virage en jeu, et ouverture sans blocage de l'éditeur

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| jeu-virage-avant | carte graphique (ms) | 9.31 | 9.29 à 9.33 | 3 |  |
| jeu-virage-avant | processeur (ms) | 3.85 | 3.84 à 3.86 | 3 |  |
| jeu-virage-avant | scène (ms) | 3.141 | 3.134 à 3.157 | 3 |  |
| jeu-virage-avant | mémoire vidéo des modèles (Mo) | 518 | 518 à 518 | 3 |  |
| jeu-virage-apres | carte graphique (ms) | 9.17 | 9.14 à 9.18 | 3 | -1.5 % contre jeu-virage-avant |
| jeu-virage-apres | processeur (ms) | 4.02 | 3.89 à 4.04 | 3 | +4.4 % contre jeu-virage-avant |
| jeu-virage-apres | scène (ms) | 3.137 | 3.095 à 3.137 | 3 | -0.1 % contre jeu-virage-avant |
| jeu-virage-apres | mémoire vidéo des modèles (Mo) | 186 | 186 à 186 | 3 | -64.1 % contre jeu-virage-avant |
| ouverture-lac-avant | mémoire vidéo des modèles (Mo) | 1022 | 1022 à 1022 | 2 |  |
| ouverture-lac-avant | ouverture (ms) | 31372 | 31243 à 31501 | 2 |  |
| ouverture-lac-avant | première image (ms) | 31317.5 | 31189 à 31446 | 2 |  |
| ouverture-lac-avant | image la plus longue (ms) | 31317.5 | 31189 à 31446 | 2 |  |
| ouverture-lac-avant | mémoire vive des modèles (Mo) | 793 | 793 à 793 | 2 |  |
| ouverture-lac-apres | mémoire vidéo des modèles (Mo) | 801 | 801 à 936 | 3 | -21.6 % contre ouverture-lac-avant |
| ouverture-lac-apres | ouverture (ms) | 14967 | 14714 à 15160 | 3 | -52.3 % contre ouverture-lac-avant |
| ouverture-lac-apres | première image (ms) | 16 | 16 à 16 | 3 | -99.9 % contre ouverture-lac-avant |
| ouverture-lac-apres | image la plus longue (ms) | 270 | 229 à 293 | 3 | -99.1 % contre ouverture-lac-avant |
| ouverture-lac-apres | mémoire vive des modèles (Mo) | 494 | 494 à 584 | 3 | -37.7 % contre ouverture-lac-avant |
| ouverture-virage-avant | mémoire vidéo des modèles (Mo) | 551 | 551 à 551 | 3 |  |
| ouverture-virage-avant | ouverture (ms) | 26669 | 26652 à 26783 | 3 |  |
| ouverture-virage-avant | première image (ms) | 21243 | 21236 à 21368 | 3 |  |
| ouverture-virage-avant | image la plus longue (ms) | 21243 | 21236 à 21368 | 3 |  |
| ouverture-virage-avant | mémoire vive des modèles (Mo) | 44 | 44 à 44 | 3 |  |
| ouverture-virage-apres | mémoire vidéo des modèles (Mo) | 200 | 200 à 200 | 3 | -63.7 % contre ouverture-virage-avant |
| ouverture-virage-apres | ouverture (ms) | 17446 | 17438 à 17546 | 3 | -34.6 % contre ouverture-virage-avant |
| ouverture-virage-apres | première image (ms) | 45 | 44 à 46 | 3 | -99.8 % contre ouverture-virage-avant |
| ouverture-virage-apres | image la plus longue (ms) | 175 | 175 à 180 | 3 | -99.2 % contre ouverture-virage-avant |
| ouverture-virage-apres | mémoire vive des modèles (Mo) | 34 | 34 à 34 | 3 | -22.7 % contre ouverture-virage-avant |

Passages écartés :
- ouverture-lac-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-lac-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-apres n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-lac-avant n° 3 : mémoire de la carte ralentie pendant 100% du passage
