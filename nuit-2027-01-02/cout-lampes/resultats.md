# Ce que coûte une lampe

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| parking-tout | carte graphique (ms) | 17.61 | 17.59 à 17.63 | 2 |  |
| parking-tout | scène (ms) | 10.156 | 10.146 à 10.166 | 2 |  |
| parking-aucune-lampe | carte graphique (ms) | 8.7 | 8.68 à 8.72 | 2 | -50.6 % contre parking-tout |
| parking-aucune-lampe | scène (ms) | 2.6015 | 2.593 à 2.61 | 2 | -74.4 % contre parking-tout |
| parking-sans-myriade | carte graphique (ms) | 12.455 | 12.42 à 12.49 | 2 | -29.3 % contre parking-tout |
| parking-sans-myriade | scène (ms) | 5.836 | 5.801 à 5.871 | 2 | -42.5 % contre parking-tout |
| parking-sans-cartes | carte graphique (ms) | 12.535 | 12.52 à 12.55 | 2 | -28.8 % contre parking-tout |
| parking-sans-cartes | scène (ms) | 5.904 | 5.897 à 5.911 | 2 | -41.9 % contre parking-tout |
| parking-cartes-sans-ombre | carte graphique (ms) | 14.495 | 14.49 à 14.5 | 2 | -17.7 % contre parking-tout |
| parking-cartes-sans-ombre | scène (ms) | 7.7865 | 7.782 à 7.791 | 2 | -23.3 % contre parking-tout |
| parking-cartes-sans-rayons | carte graphique (ms) | 14.84 | 14.82 à 14.86 | 2 | -15.7 % contre parking-tout |
| parking-cartes-sans-rayons | scène (ms) | 8.0665 | 8.041 à 8.092 | 2 | -20.6 % contre parking-tout |
| parking-rayons-seuls | carte graphique (ms) | 17.22 | 17.2 à 17.24 | 2 | -2.2 % contre parking-tout |
| parking-rayons-seuls | scène (ms) | 9.845 | 9.834 à 9.856 | 2 | -3.1 % contre parking-tout |
| parking-vernis-sans-lampes | carte graphique (ms) | 17.02 | 17.02 à 17.02 | 2 | -3.4 % contre parking-tout |
| parking-vernis-sans-lampes | scène (ms) | 9.6915 | 9.679 à 9.704 | 2 | -4.6 % contre parking-tout |
| parking-myriade-sans-rayons | carte graphique (ms) | 15.075 | 15.07 à 15.08 | 2 | -14.4 % contre parking-tout |
| parking-myriade-sans-rayons | scène (ms) | 8.129 | 8.122 à 8.136 | 2 | -20.0 % contre parking-tout |
| parking-parcours-seul | carte graphique (ms) | 14.84 | 14.82 à 14.86 | 2 | -15.7 % contre parking-tout |
| parking-parcours-seul | scène (ms) | 7.846 | 7.844 à 7.848 | 2 | -22.7 % contre parking-tout |
| parking-matiere-simple | carte graphique (ms) | 16.73 | 16.7 à 16.76 | 2 | -5.0 % contre parking-tout |
| parking-matiere-simple | scène (ms) | 9.6195 | 9.586 à 9.653 | 2 | -5.3 % contre parking-tout |
| parking-panneaux-simples | carte graphique (ms) | 14.735 | 14.66 à 14.81 | 2 | -16.3 % contre parking-tout |
| parking-panneaux-simples | scène (ms) | 7.66 | 7.612 à 7.708 | 2 | -24.6 % contre parking-tout |
| marche-tout | carte graphique (ms) | 3.49 | 3.49 à 3.49 | 1 |  |
| marche-tout | scène (ms) | 0.817 | 0.817 à 0.817 | 1 |  |
| marche-aucune-lampe | carte graphique (ms) | 2.85 | 2.85 à 2.85 | 1 | -18.3 % contre marche-tout |
| marche-aucune-lampe | scène (ms) | 0.181 | 0.181 à 0.181 | 1 | -77.8 % contre marche-tout |
| marche-sans-myriade | carte graphique (ms) | 2.9 | 2.9 à 2.9 | 1 | -16.9 % contre marche-tout |
| marche-sans-myriade | scène (ms) | 0.239 | 0.239 à 0.239 | 1 | -70.7 % contre marche-tout |
| marche-sans-cartes | carte graphique (ms) | 3.365 | 3.36 à 3.37 | 2 | -3.6 % contre marche-tout |
| marche-sans-cartes | scène (ms) | 0.695 | 0.694 à 0.696 | 2 | -14.9 % contre marche-tout |
| marche-cartes-sans-ombre | carte graphique (ms) | 3.48 | 3.47 à 3.49 | 2 | -0.3 % contre marche-tout |
| marche-cartes-sans-ombre | scène (ms) | 0.813 | 0.813 à 0.813 | 2 | -0.5 % contre marche-tout |
| marche-myriade-sans-rayons | carte graphique (ms) | 3.32 | 3.32 à 3.32 | 1 | -4.9 % contre marche-tout |
| marche-myriade-sans-rayons | scène (ms) | 0.654 | 0.654 à 0.654 | 1 | -20.0 % contre marche-tout |
| marche-parcours-seul | carte graphique (ms) | 3.08 | 3.07 à 3.09 | 2 | -11.7 % contre marche-tout |
| marche-parcours-seul | scène (ms) | 0.415 | 0.414 à 0.416 | 2 | -49.2 % contre marche-tout |

Passages écartés :
- marche-sans-myriade n° 0 : mémoire de la carte ralentie pendant 50% du passage
- marche-sans-cartes n° 0 : mémoire de la carte ralentie pendant 25% du passage
- marche-cartes-sans-ombre n° 0 : mémoire de la carte ralentie pendant 25% du passage
- marche-myriade-sans-rayons n° 0 : mémoire de la carte ralentie pendant 33% du passage
- marche-parcours-seul n° 1 : mémoire de la carte ralentie pendant 33% du passage
- marche-myriade-sans-rayons n° 1 : mémoire de la carte ralentie pendant 25% du passage
- marche-myriade-sans-rayons n° 1 : mémoire de la carte ralentie pendant 25% du passage
- marche-sans-cartes n° 1 : mémoire de la carte ralentie pendant 25% du passage
- marche-aucune-lampe n° 1 : mémoire de la carte ralentie pendant 25% du passage
- parking-rayons-seuls n° 1 : clavier ou souris utilisés
- marche-tout n° 2 : mémoire de la carte ralentie pendant 33% du passage
- marche-tout n° 2 : mémoire de la carte ralentie pendant 25% du passage
- marche-aucune-lampe n° 2 : mémoire de la carte ralentie pendant 50% du passage
- marche-aucune-lampe n° 2 : mémoire de la carte ralentie pendant 50% du passage
- marche-sans-myriade n° 2 : mémoire de la carte ralentie pendant 25% du passage
- marche-sans-myriade n° 2 : mémoire de la carte ralentie pendant 50% du passage
- marche-myriade-sans-rayons n° 2 : mémoire de la carte ralentie pendant 25% du passage
- marche-parcours-seul n° 2 : mémoire de la carte ralentie pendant 25% du passage
