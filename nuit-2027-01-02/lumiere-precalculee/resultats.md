# Lumière précalculée des décors fixes

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| low-avant | piece_fenetre : image (ms) | 0.57 | 0.57 à 0.57 | 3 |  |
| low-avant | piece_fenetre : écart immobile | 0.641 | 0.641 à 0.641 | 3 |  |
| low-avant | piece_fenetre : écart en mouvement | 0.641 | 0.641 à 0.641 | 3 |  |
| low-avant | piece_fermee : image (ms) | 0.39 | 0.39 à 0.39 | 3 |  |
| low-avant | piece_fermee : écart immobile | 0.793 | 0.793 à 0.793 | 3 |  |
| low-avant | piece_fermee : écart en mouvement | 0.793 | 0.793 à 0.793 | 3 |  |
| low-avant | salle_lampes : image (ms) | 0.79 | 0.79 à 0.8 | 3 |  |
| low-avant | salle_lampes : écart immobile | 0.451 | 0.451 à 0.451 | 3 |  |
| low-avant | salle_lampes : écart en mouvement | 0.451 | 0.451 à 0.451 | 3 |  |
| low-avant | exterieur_soleil : image (ms) | 0.61 | 0.61 à 0.61 | 3 |  |
| low-avant | exterieur_soleil : écart immobile | 0.255 | 0.255 à 0.255 | 3 |  |
| low-avant | exterieur_soleil : écart en mouvement | 0.255 | 0.255 à 0.255 | 3 |  |
| low-avant | piece_reference_jour : image (ms) | 0.42 | 0.42 à 0.42 | 3 |  |
| low-avant | piece_reference_jour : écart immobile | 0.864 | 0.864 à 0.864 | 3 |  |
| low-avant | piece_reference_jour : écart en mouvement | 0.864 | 0.864 à 0.864 | 3 |  |
| low-sans | piece_fenetre : image (ms) | 0.57 | 0.57 à 0.58 | 3 | +0.0 % contre low-avant |
| low-sans | piece_fenetre : écart immobile | 0.641 | 0.641 à 0.641 | 3 | +0.0 % contre low-avant |
| low-sans | piece_fenetre : écart en mouvement | 0.641 | 0.641 à 0.641 | 3 | +0.0 % contre low-avant |
| low-sans | piece_fermee : image (ms) | 0.39 | 0.39 à 0.39 | 3 | +0.0 % contre low-avant |
| low-sans | piece_fermee : écart immobile | 0.793 | 0.793 à 0.793 | 3 | +0.0 % contre low-avant |
| low-sans | piece_fermee : écart en mouvement | 0.793 | 0.793 à 0.793 | 3 | +0.0 % contre low-avant |
| low-sans | salle_lampes : image (ms) | 0.8 | 0.8 à 0.81 | 3 | +1.3 % contre low-avant |
| low-sans | salle_lampes : écart immobile | 0.451 | 0.451 à 0.451 | 3 | +0.0 % contre low-avant |
| low-sans | salle_lampes : écart en mouvement | 0.451 | 0.451 à 0.451 | 3 | +0.0 % contre low-avant |
| low-sans | exterieur_soleil : image (ms) | 0.62 | 0.61 à 0.62 | 3 | +1.6 % contre low-avant |
| low-sans | exterieur_soleil : écart immobile | 0.255 | 0.255 à 0.255 | 3 | +0.0 % contre low-avant |
| low-sans | exterieur_soleil : écart en mouvement | 0.255 | 0.255 à 0.255 | 3 | +0.0 % contre low-avant |
| low-sans | piece_reference_jour : image (ms) | 0.43 | 0.43 à 0.43 | 3 | +2.4 % contre low-avant |
| low-sans | piece_reference_jour : écart immobile | 0.864 | 0.864 à 0.864 | 3 | +0.0 % contre low-avant |
| low-sans | piece_reference_jour : écart en mouvement | 0.864 | 0.864 à 0.864 | 3 | +0.0 % contre low-avant |
| low-avec | piece_fenetre : image (ms) | 0.62 | 0.62 à 0.62 | 3 | +8.8 % contre low-sans |
| low-avec | piece_fenetre : écart immobile | 0.127 | 0.127 à 0.127 | 3 | -80.2 % contre low-sans |
| low-avec | piece_fenetre : écart en mouvement | 0.127 | 0.127 à 0.127 | 3 | -80.2 % contre low-sans |
| low-avec | piece_fermee : image (ms) | 0.43 | 0.43 à 0.43 | 3 | +10.3 % contre low-sans |
| low-avec | piece_fermee : écart immobile | 0.077 | 0.077 à 0.077 | 3 | -90.3 % contre low-sans |
| low-avec | piece_fermee : écart en mouvement | 0.077 | 0.077 à 0.077 | 3 | -90.3 % contre low-sans |
| low-avec | salle_lampes : image (ms) | 0.85 | 0.85 à 0.86 | 3 | +6.2 % contre low-sans |
| low-avec | salle_lampes : écart immobile | 0.262 | 0.262 à 0.262 | 3 | -41.9 % contre low-sans |
| low-avec | salle_lampes : écart en mouvement | 0.262 | 0.262 à 0.262 | 3 | -41.9 % contre low-sans |
| low-avec | exterieur_soleil : image (ms) | 0.68 | 0.68 à 0.69 | 3 | +9.7 % contre low-sans |
| low-avec | exterieur_soleil : écart immobile | 0.073 | 0.073 à 0.073 | 3 | -71.4 % contre low-sans |
| low-avec | exterieur_soleil : écart en mouvement | 0.073 | 0.073 à 0.073 | 3 | -71.4 % contre low-sans |
| low-avec | piece_reference_jour : image (ms) | 0.5 | 0.5 à 0.5 | 3 | +16.3 % contre low-sans |
| low-avec | piece_reference_jour : écart immobile | 0.153 | 0.153 à 0.153 | 3 | -82.3 % contre low-sans |
| low-avec | piece_reference_jour : écart en mouvement | 0.153 | 0.153 à 0.153 | 3 | -82.3 % contre low-sans |
| low-avec | calcul (s) | 18.8 | 18.8 à 19 | 3 |  |
| low-avec | mémoire (Mo) | 0.49 | 0.49 à 0.49 | 3 |  |
| medium-avant | piece_fenetre : image (ms) | 1.33 | 1.33 à 1.33 | 3 |  |
| medium-avant | piece_fenetre : écart immobile | 0.164 | 0.164 à 0.164 | 3 |  |
| medium-avant | piece_fenetre : écart en mouvement | 0.164 | 0.164 à 0.164 | 3 |  |
| medium-avant | piece_fermee : image (ms) | 1.2 | 1.2 à 1.2 | 3 |  |
| medium-avant | piece_fermee : écart immobile | 0.178 | 0.178 à 0.178 | 3 |  |
| medium-avant | piece_fermee : écart en mouvement | 0.176 | 0.176 à 0.176 | 3 |  |
| medium-avant | salle_lampes : image (ms) | 1.82 | 1.78 à 1.82 | 3 |  |
| medium-avant | salle_lampes : écart immobile | 0.183 | 0.183 à 0.183 | 3 |  |
| medium-avant | salle_lampes : écart en mouvement | 0.185 | 0.185 à 0.185 | 3 |  |
| medium-avant | exterieur_soleil : image (ms) | 1.52 | 1.51 à 1.53 | 3 |  |
| medium-avant | exterieur_soleil : écart immobile | 0.117 | 0.117 à 0.117 | 3 |  |
| medium-avant | exterieur_soleil : écart en mouvement | 0.118 | 0.118 à 0.118 | 3 |  |
| medium-avant | piece_reference_jour : image (ms) | 1.5 | 1.49 à 1.5 | 3 |  |
| medium-avant | piece_reference_jour : écart immobile | 0.328 | 0.328 à 0.328 | 3 |  |
| medium-avant | piece_reference_jour : écart en mouvement | 0.321 | 0.321 à 0.321 | 3 |  |
| medium-sans | piece_fenetre : image (ms) | 1.34 | 1.34 à 1.34 | 3 | +0.8 % contre medium-avant |
| medium-sans | piece_fenetre : écart immobile | 0.164 | 0.164 à 0.164 | 3 | +0.0 % contre medium-avant |
| medium-sans | piece_fenetre : écart en mouvement | 0.164 | 0.164 à 0.164 | 3 | +0.0 % contre medium-avant |
| medium-sans | piece_fermee : image (ms) | 1.21 | 1.21 à 1.21 | 3 | +0.8 % contre medium-avant |
| medium-sans | piece_fermee : écart immobile | 0.178 | 0.178 à 0.178 | 3 | +0.0 % contre medium-avant |
| medium-sans | piece_fermee : écart en mouvement | 0.176 | 0.176 à 0.176 | 3 | +0.0 % contre medium-avant |
| medium-sans | salle_lampes : image (ms) | 1.83 | 1.8 à 1.84 | 3 | +0.5 % contre medium-avant |
| medium-sans | salle_lampes : écart immobile | 0.183 | 0.183 à 0.183 | 3 | +0.0 % contre medium-avant |
| medium-sans | salle_lampes : écart en mouvement | 0.185 | 0.185 à 0.185 | 3 | +0.0 % contre medium-avant |
| medium-sans | exterieur_soleil : image (ms) | 1.53 | 1.53 à 1.53 | 3 | +0.7 % contre medium-avant |
| medium-sans | exterieur_soleil : écart immobile | 0.117 | 0.117 à 0.117 | 3 | +0.0 % contre medium-avant |
| medium-sans | exterieur_soleil : écart en mouvement | 0.118 | 0.118 à 0.118 | 3 | +0.0 % contre medium-avant |
| medium-sans | piece_reference_jour : image (ms) | 1.5 | 1.5 à 1.51 | 3 | +0.0 % contre medium-avant |
| medium-sans | piece_reference_jour : écart immobile | 0.328 | 0.328 à 0.328 | 3 | +0.0 % contre medium-avant |
| medium-sans | piece_reference_jour : écart en mouvement | 0.321 | 0.321 à 0.321 | 3 | +0.0 % contre medium-avant |
| medium-avec | piece_fenetre : image (ms) | 0.89 | 0.89 à 0.89 | 3 | -33.6 % contre medium-sans |
| medium-avec | piece_fenetre : écart immobile | 0.139 | 0.139 à 0.139 | 3 | -15.2 % contre medium-sans |
| medium-avec | piece_fenetre : écart en mouvement | 0.139 | 0.139 à 0.139 | 3 | -15.2 % contre medium-sans |
| medium-avec | piece_fermee : image (ms) | 0.65 | 0.65 à 0.65 | 3 | -46.3 % contre medium-sans |
| medium-avec | piece_fermee : écart immobile | 0.107 | 0.107 à 0.107 | 3 | -39.9 % contre medium-sans |
| medium-avec | piece_fermee : écart en mouvement | 0.107 | 0.107 à 0.107 | 3 | -39.2 % contre medium-sans |
| medium-avec | salle_lampes : image (ms) | 1.12 | 1.11 à 1.12 | 3 | -38.8 % contre medium-sans |
| medium-avec | salle_lampes : écart immobile | 0.238 | 0.238 à 0.238 | 3 | +30.1 % contre medium-sans |
| medium-avec | salle_lampes : écart en mouvement | 0.238 | 0.238 à 0.238 | 3 | +28.6 % contre medium-sans |
| medium-avec | exterieur_soleil : image (ms) | 1 | 1 à 1 | 3 | -34.6 % contre medium-sans |
| medium-avec | exterieur_soleil : écart immobile | 0.073 | 0.073 à 0.073 | 3 | -37.6 % contre medium-sans |
| medium-avec | exterieur_soleil : écart en mouvement | 0.073 | 0.073 à 0.073 | 3 | -38.1 % contre medium-sans |
| medium-avec | piece_reference_jour : image (ms) | 0.74 | 0.74 à 0.74 | 3 | -50.7 % contre medium-sans |
| medium-avec | piece_reference_jour : écart immobile | 0.29 | 0.29 à 0.29 | 3 | -11.6 % contre medium-sans |
| medium-avec | piece_reference_jour : écart en mouvement | 0.29 | 0.29 à 0.29 | 3 | -9.7 % contre medium-sans |
| medium-avec | calcul (s) | 19 | 19 à 19.1 | 3 |  |
| medium-avec | mémoire (Mo) | 0.49 | 0.49 à 0.49 | 3 |  |
| high-sans | piece_fenetre : image (ms) | 3.4 | 3.4 à 3.41 | 3 |  |
| high-sans | piece_fenetre : écart immobile | 0.107 | 0.107 à 0.107 | 3 |  |
| high-sans | piece_fenetre : écart en mouvement | 0.114 | 0.114 à 0.114 | 3 |  |
| high-sans | piece_fermee : image (ms) | 3.34 | 3.33 à 3.43 | 3 |  |
| high-sans | piece_fermee : écart immobile | 0.141 | 0.141 à 0.141 | 3 |  |
| high-sans | piece_fermee : écart en mouvement | 0.145 | 0.145 à 0.145 | 3 |  |
| high-sans | salle_lampes : image (ms) | 6.6 | 6.56 à 6.63 | 3 |  |
| high-sans | salle_lampes : écart immobile | 0.115 | 0.115 à 0.115 | 3 |  |
| high-sans | salle_lampes : écart en mouvement | 0.116 | 0.116 à 0.116 | 3 |  |
| high-sans | exterieur_soleil : image (ms) | 3.57 | 3.57 à 3.67 | 3 |  |
| high-sans | exterieur_soleil : écart immobile | 0.061 | 0.061 à 0.061 | 3 |  |
| high-sans | exterieur_soleil : écart en mouvement | 0.061 | 0.061 à 0.061 | 3 |  |
| high-sans | piece_reference_jour : image (ms) | 4.48 | 4.47 à 4.55 | 3 |  |
| high-sans | piece_reference_jour : écart immobile | 0.097 | 0.097 à 0.097 | 3 |  |
| high-sans | piece_reference_jour : écart en mouvement | 0.123 | 0.123 à 0.123 | 3 |  |
