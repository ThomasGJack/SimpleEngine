# Ouverture, images compressées et ordre des triangles

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| modeles-sans-cache | attente des modèles (ms) | 3933 | 3912 à 3941 | 3 |  |
| modeles-avec-cache | attente des modèles (ms) | 404 | 362 à 1403 | 3 | -89.7 % contre modeles-sans-cache |
| ouverture-virage-avant | mémoire vidéo des modèles (Mo) | 542 | 542 à 542 | 3 |  |
| ouverture-virage-avant | ouverture (ms) | 28965 | 28898 à 29382 | 3 |  |
| ouverture-virage-avant | première image (ms) | 23557 | 23511 à 23892 | 3 |  |
| ouverture-virage-avant | image la plus longue (ms) | 23557 | 23511 à 23892 | 3 |  |
| ouverture-virage-avant | mémoire vive des modèles (Mo) | 35 | 35 à 35 | 3 |  |
| ouverture-virage-neuf | mémoire vidéo des modèles (Mo) | 194 | 194 à 194 | 1 | -64.2 % contre ouverture-virage-avant |
| ouverture-virage-neuf | ouverture (ms) | 15054 | 15054 à 15054 | 1 | -48.0 % contre ouverture-virage-avant |
| ouverture-virage-neuf | première image (ms) | 38 | 38 à 38 | 1 | -99.8 % contre ouverture-virage-avant |
| ouverture-virage-neuf | image la plus longue (ms) | 929 | 929 à 929 | 1 | -96.1 % contre ouverture-virage-avant |
| ouverture-virage-neuf | mémoire vive des modèles (Mo) | 27 | 27 à 27 | 1 | -22.9 % contre ouverture-virage-avant |
| ouverture-virage-apres | mémoire vidéo des modèles (Mo) | 194 | 194 à 194 | 1 | -64.2 % contre ouverture-virage-avant |
| ouverture-virage-apres | ouverture (ms) | 14667 | 14667 à 14667 | 1 | -49.4 % contre ouverture-virage-avant |
| ouverture-virage-apres | première image (ms) | 39 | 39 à 39 | 1 | -99.8 % contre ouverture-virage-avant |
| ouverture-virage-apres | image la plus longue (ms) | 853 | 853 à 853 | 1 | -96.4 % contre ouverture-virage-avant |
| ouverture-virage-apres | mémoire vive des modèles (Mo) | 27 | 27 à 27 | 1 | -22.9 % contre ouverture-virage-avant |
| ouverture-lac-avant | mémoire vidéo des modèles (Mo) | 1022 | 1022 à 1022 | 3 |  |
| ouverture-lac-avant | ouverture (ms) | 34462 | 34315 à 35496 | 3 |  |
| ouverture-lac-avant | première image (ms) | 34405 | 34259 à 35427 | 3 |  |
| ouverture-lac-avant | image la plus longue (ms) | 34405 | 34259 à 35427 | 3 |  |
| ouverture-lac-avant | mémoire vive des modèles (Mo) | 793 | 793 à 793 | 3 |  |
| ouverture-lac-neuf | mémoire vidéo des modèles (Mo) | 1029 | 1012 à 1041 | 3 | +0.7 % contre ouverture-lac-avant |
| ouverture-lac-neuf | ouverture (ms) | 19370 | 19304 à 20741 | 3 | -43.8 % contre ouverture-lac-avant |
| ouverture-lac-neuf | première image (ms) | 16 | 16 à 16 | 3 | -100.0 % contre ouverture-lac-avant |
| ouverture-lac-neuf | image la plus longue (ms) | 4854 | 4819 à 4874 | 3 | -85.9 % contre ouverture-lac-avant |
| ouverture-lac-neuf | mémoire vive des modèles (Mo) | 646 | 635 à 654 | 3 | -18.5 % contre ouverture-lac-avant |
| ouverture-lac-apres | mémoire vidéo des modèles (Mo) | 801 | 801 à 801 | 2 | -21.6 % contre ouverture-lac-avant |
| ouverture-lac-apres | ouverture (ms) | 17842.5 | 17733 à 17952 | 2 | -48.2 % contre ouverture-lac-avant |
| ouverture-lac-apres | première image (ms) | 41 | 16 à 66 | 2 | -99.9 % contre ouverture-lac-avant |
| ouverture-lac-apres | image la plus longue (ms) | 4556.5 | 4505 à 4608 | 2 | -86.8 % contre ouverture-lac-avant |
| ouverture-lac-apres | mémoire vive des modèles (Mo) | 494 | 494 à 494 | 2 | -37.7 % contre ouverture-lac-avant |
| jeu-virage-avant | carte graphique (ms) | 5.16 | 5.1 à 5.19 | 3 |  |
| jeu-virage-avant | processeur (ms) | 3.78 | 3.75 à 3.79 | 3 |  |
| jeu-virage-avant | scène (ms) | 2.053 | 1.977 à 2.059 | 3 |  |
| jeu-virage-avant | mémoire vidéo des modèles (Mo) | 508 | 508 à 508 | 3 |  |
| jeu-virage-triangles | carte graphique (ms) | 4.96 | 4.91 à 4.97 | 3 | -3.9 % contre jeu-virage-avant |
| jeu-virage-triangles | processeur (ms) | 3.84 | 3.81 à 3.85 | 3 | +1.6 % contre jeu-virage-avant |
| jeu-virage-triangles | scène (ms) | 1.966 | 1.903 à 1.983 | 3 | -4.2 % contre jeu-virage-avant |
| jeu-virage-triangles | mémoire vidéo des modèles (Mo) | 508 | 508 à 508 | 3 | +0.0 % contre jeu-virage-avant |
| jeu-virage-apres | carte graphique (ms) | 5.05 | 5.01 à 5.05 | 3 | -2.1 % contre jeu-virage-avant |
| jeu-virage-apres | processeur (ms) | 3.82 | 3.81 à 3.84 | 3 | +1.1 % contre jeu-virage-avant |
| jeu-virage-apres | scène (ms) | 1.974 | 1.971 à 1.987 | 3 | -3.8 % contre jeu-virage-avant |
| jeu-virage-apres | mémoire vidéo des modèles (Mo) | 180 | 180 à 180 | 3 | -64.6 % contre jeu-virage-avant |
| jeu-lac-avant | carte graphique (ms) | 26.64 | 26.58 à 26.68 | 3 |  |
| jeu-lac-avant | processeur (ms) | 6.56 | 6.54 à 6.58 | 3 |  |
| jeu-lac-avant | scène (ms) | 13.707 | 13.621 à 13.737 | 3 |  |
| jeu-lac-avant | mémoire vidéo des modèles (Mo) | 1205 | 1205 à 1205 | 3 |  |
| jeu-lac-triangles | carte graphique (ms) | 26.99 | 26.99 à 27.03 | 3 | +1.3 % contre jeu-lac-avant |
| jeu-lac-triangles | processeur (ms) | 5.94 | 5.94 à 6.2 | 3 | -9.5 % contre jeu-lac-avant |
| jeu-lac-triangles | scène (ms) | 14.29 | 14.28 à 14.352 | 3 | +4.3 % contre jeu-lac-avant |
| jeu-lac-triangles | mémoire vidéo des modèles (Mo) | 1205 | 1205 à 1205 | 3 | +0.0 % contre jeu-lac-avant |
| jeu-lac-apres | carte graphique (ms) | 26.27 | 26.22 à 26.4 | 3 | -1.4 % contre jeu-lac-avant |
| jeu-lac-apres | processeur (ms) | 6.74 | 6.72 à 6.78 | 3 | +2.7 % contre jeu-lac-avant |
| jeu-lac-apres | scène (ms) | 13.392 | 13.235 à 13.492 | 3 | -2.3 % contre jeu-lac-avant |
| jeu-lac-apres | mémoire vidéo des modèles (Mo) | 777 | 777 à 777 | 3 | -35.5 % contre jeu-lac-avant |
| jeu-piste-avant | carte graphique (ms) | 4.93 | 4.92 à 4.94 | 3 |  |
| jeu-piste-avant | processeur (ms) | 2.08 | 2.03 à 2.14 | 3 |  |
| jeu-piste-avant | scène (ms) | 1.775 | 1.761 à 1.784 | 3 |  |
| jeu-piste-avant | mémoire vidéo des modèles (Mo) | 2926 | 2926 à 2926 | 3 |  |
| jeu-piste-triangles | carte graphique (ms) | 4.91 | 4.74 à 4.94 | 3 | -0.4 % contre jeu-piste-avant |
| jeu-piste-triangles | processeur (ms) | 2.2 | 2.12 à 2.21 | 3 | +5.8 % contre jeu-piste-avant |
| jeu-piste-triangles | scène (ms) | 1.71 | 1.708 à 1.716 | 3 | -3.7 % contre jeu-piste-avant |
| jeu-piste-triangles | mémoire vidéo des modèles (Mo) | 2926 | 2926 à 2926 | 3 | +0.0 % contre jeu-piste-avant |
| jeu-piste-apres | carte graphique (ms) | 5.08 | 4.97 à 5.11 | 3 | +3.0 % contre jeu-piste-avant |
| jeu-piste-apres | processeur (ms) | 2.16 | 2.15 à 2.17 | 3 | +3.8 % contre jeu-piste-avant |
| jeu-piste-apres | scène (ms) | 1.676 | 1.67 à 1.698 | 3 | -5.6 % contre jeu-piste-avant |
| jeu-piste-apres | mémoire vidéo des modèles (Mo) | 851 | 851 à 851 | 3 | -70.9 % contre jeu-piste-avant |

Passages écartés :
- ouverture-virage-neuf n° 0 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-apres n° 0 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-lac-avant n° 0 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-lac-neuf n° 0 : mémoire de la carte ralentie pendant 33% du passage
- ouverture-lac-apres n° 0 : mémoire de la carte ralentie pendant 14% du passage
- ouverture-lac-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-lac-avant n° 1 : mémoire de la carte ralentie pendant 50% du passage
- ouverture-virage-apres n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-apres n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-apres n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-neuf n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-neuf n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-avant n° 1 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-avant n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-neuf n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-neuf n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-neuf n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-apres n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-apres n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-apres n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-lac-avant n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-lac-avant n° 2 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-lac-neuf n° 2 : mémoire de la carte ralentie pendant 33% du passage
- ouverture-lac-apres n° 2 : mémoire de la carte ralentie pendant 12% du passage
- ouverture-lac-apres n° 2 : mémoire de la carte ralentie pendant 12% du passage
- ouverture-lac-apres n° 2 : mémoire de la carte ralentie pendant 11% du passage
- jeu-piste-avant n° 2 : mémoire de la carte ralentie pendant 11% du passage
- ouverture-lac-apres n° 3 : mémoire de la carte ralentie pendant 12% du passage
- ouverture-lac-apres n° 3 : mémoire de la carte ralentie pendant 12% du passage
- ouverture-lac-avant n° 3 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-lac-avant n° 3 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-neuf n° 3 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-neuf n° 3 : mémoire de la carte ralentie pendant 100% du passage
- ouverture-virage-neuf n° 3 : mémoire de la carte ralentie pendant 100% du passage
