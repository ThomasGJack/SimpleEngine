# Lumière précalculée des décors fixes, lampes et reflets corrigés

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| low-sans | piece_fenetre : image (ms) | 0.58 | 0.57 à 0.58 | 3 |  |
| low-sans | piece_fenetre : écart immobile | 0.641 | 0.641 à 0.641 | 3 |  |
| low-sans | piece_fenetre : écart en mouvement | 0.641 | 0.641 à 0.641 | 3 |  |
| low-sans | piece_fermee : image (ms) | 0.39 | 0.39 à 0.39 | 3 |  |
| low-sans | piece_fermee : écart immobile | 0.793 | 0.793 à 0.793 | 3 |  |
| low-sans | piece_fermee : écart en mouvement | 0.793 | 0.793 à 0.793 | 3 |  |
| low-sans | salle_lampes : image (ms) | 0.81 | 0.81 à 0.81 | 3 |  |
| low-sans | salle_lampes : écart immobile | 0.451 | 0.451 à 0.451 | 3 |  |
| low-sans | salle_lampes : écart en mouvement | 0.451 | 0.451 à 0.451 | 3 |  |
| low-sans | exterieur_soleil : image (ms) | 0.61 | 0.61 à 0.61 | 3 |  |
| low-sans | exterieur_soleil : écart immobile | 0.255 | 0.255 à 0.255 | 3 |  |
| low-sans | exterieur_soleil : écart en mouvement | 0.255 | 0.255 à 0.255 | 3 |  |
| low-sans | piece_reference_jour : image (ms) | 0.43 | 0.43 à 0.43 | 3 |  |
| low-sans | piece_reference_jour : écart immobile | 0.864 | 0.864 à 0.864 | 3 |  |
| low-sans | piece_reference_jour : écart en mouvement | 0.864 | 0.864 à 0.864 | 3 |  |
| low-avec | piece_fenetre : image (ms) | 0.62 | 0.62 à 0.62 | 3 | +6.9 % contre low-sans |
| low-avec | piece_fenetre : écart immobile | 0.127 | 0.127 à 0.127 | 3 | -80.2 % contre low-sans |
| low-avec | piece_fenetre : écart en mouvement | 0.127 | 0.127 à 0.127 | 3 | -80.2 % contre low-sans |
| low-avec | piece_fermee : image (ms) | 0.43 | 0.43 à 0.43 | 3 | +10.3 % contre low-sans |
| low-avec | piece_fermee : écart immobile | 0.077 | 0.077 à 0.077 | 3 | -90.3 % contre low-sans |
| low-avec | piece_fermee : écart en mouvement | 0.077 | 0.077 à 0.077 | 3 | -90.3 % contre low-sans |
| low-avec | salle_lampes : image (ms) | 0.85 | 0.85 à 0.85 | 3 | +4.9 % contre low-sans |
| low-avec | salle_lampes : écart immobile | 0.09 | 0.09 à 0.09 | 3 | -80.0 % contre low-sans |
| low-avec | salle_lampes : écart en mouvement | 0.09 | 0.09 à 0.09 | 3 | -80.0 % contre low-sans |
| low-avec | exterieur_soleil : image (ms) | 0.68 | 0.68 à 0.68 | 3 | +11.5 % contre low-sans |
| low-avec | exterieur_soleil : écart immobile | 0.073 | 0.073 à 0.073 | 3 | -71.4 % contre low-sans |
| low-avec | exterieur_soleil : écart en mouvement | 0.073 | 0.073 à 0.073 | 3 | -71.4 % contre low-sans |
| low-avec | piece_reference_jour : image (ms) | 0.49 | 0.49 à 0.5 | 3 | +14.0 % contre low-sans |
| low-avec | piece_reference_jour : écart immobile | 0.153 | 0.153 à 0.153 | 3 | -82.3 % contre low-sans |
| low-avec | piece_reference_jour : écart en mouvement | 0.153 | 0.153 à 0.153 | 3 | -82.3 % contre low-sans |
| low-avec | calcul (s) | 18.5 | 18.5 à 18.6 | 3 |  |
| low-avec | mémoire (Mo) | 0.49 | 0.49 à 0.49 | 3 |  |
| medium-sans | piece_fenetre : image (ms) | 1.34 | 1.34 à 1.34 | 3 |  |
| medium-sans | piece_fenetre : écart immobile | 0.164 | 0.164 à 0.164 | 3 |  |
| medium-sans | piece_fenetre : écart en mouvement | 0.164 | 0.164 à 0.164 | 3 |  |
| medium-sans | piece_fermee : image (ms) | 1.21 | 1.21 à 1.21 | 3 |  |
| medium-sans | piece_fermee : écart immobile | 0.178 | 0.178 à 0.178 | 3 |  |
| medium-sans | piece_fermee : écart en mouvement | 0.176 | 0.176 à 0.176 | 3 |  |
| medium-sans | salle_lampes : image (ms) | 1.83 | 1.83 à 1.83 | 3 |  |
| medium-sans | salle_lampes : écart immobile | 0.183 | 0.183 à 0.183 | 3 |  |
| medium-sans | salle_lampes : écart en mouvement | 0.185 | 0.185 à 0.185 | 3 |  |
| medium-sans | exterieur_soleil : image (ms) | 1.53 | 1.53 à 1.53 | 3 |  |
| medium-sans | exterieur_soleil : écart immobile | 0.117 | 0.117 à 0.117 | 3 |  |
| medium-sans | exterieur_soleil : écart en mouvement | 0.118 | 0.118 à 0.118 | 3 |  |
| medium-sans | piece_reference_jour : image (ms) | 1.51 | 1.51 à 1.51 | 3 |  |
| medium-sans | piece_reference_jour : écart immobile | 0.328 | 0.328 à 0.328 | 3 |  |
| medium-sans | piece_reference_jour : écart en mouvement | 0.321 | 0.321 à 0.321 | 3 |  |
| medium-avec | piece_fenetre : image (ms) | 0.89 | 0.89 à 0.89 | 3 | -33.6 % contre medium-sans |
| medium-avec | piece_fenetre : écart immobile | 0.139 | 0.139 à 0.139 | 3 | -15.2 % contre medium-sans |
| medium-avec | piece_fenetre : écart en mouvement | 0.139 | 0.139 à 0.139 | 3 | -15.2 % contre medium-sans |
| medium-avec | piece_fermee : image (ms) | 0.65 | 0.65 à 0.65 | 3 | -46.3 % contre medium-sans |
| medium-avec | piece_fermee : écart immobile | 0.107 | 0.107 à 0.107 | 3 | -39.9 % contre medium-sans |
| medium-avec | piece_fermee : écart en mouvement | 0.107 | 0.107 à 0.107 | 3 | -39.2 % contre medium-sans |
| medium-avec | salle_lampes : image (ms) | 1.11 | 1.11 à 1.11 | 3 | -39.3 % contre medium-sans |
| medium-avec | salle_lampes : écart immobile | 0.107 | 0.107 à 0.107 | 3 | -41.5 % contre medium-sans |
| medium-avec | salle_lampes : écart en mouvement | 0.107 | 0.107 à 0.107 | 3 | -42.2 % contre medium-sans |
| medium-avec | exterieur_soleil : image (ms) | 1 | 1 à 1 | 3 | -34.6 % contre medium-sans |
| medium-avec | exterieur_soleil : écart immobile | 0.073 | 0.073 à 0.073 | 3 | -37.6 % contre medium-sans |
| medium-avec | exterieur_soleil : écart en mouvement | 0.073 | 0.073 à 0.073 | 3 | -38.1 % contre medium-sans |
| medium-avec | piece_reference_jour : image (ms) | 0.74 | 0.74 à 0.74 | 3 | -51.0 % contre medium-sans |
| medium-avec | piece_reference_jour : écart immobile | 0.176 | 0.176 à 0.176 | 3 | -46.3 % contre medium-sans |
| medium-avec | piece_reference_jour : écart en mouvement | 0.176 | 0.176 à 0.176 | 3 | -45.2 % contre medium-sans |
| medium-avec | calcul (s) | 18.8 | 18.6 à 19 | 3 |  |
| medium-avec | mémoire (Mo) | 0.49 | 0.49 à 0.49 | 3 |  |
