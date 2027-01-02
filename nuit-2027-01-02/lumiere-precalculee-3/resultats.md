# Reflets éclairés du bon côté, et lumière précalculée sans taches sombres

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| medium-avant | piece_fenetre : image (ms) | 1.25 | 1.25 à 1.25 | 3 |  |
| medium-avant | piece_fenetre : écart immobile | 0.164 | 0.164 à 0.164 | 3 |  |
| medium-avant | piece_fenetre : écart en mouvement | 0.164 | 0.164 à 0.164 | 3 |  |
| medium-avant | piece_fermee : image (ms) | 1.15 | 1.15 à 1.15 | 3 |  |
| medium-avant | piece_fermee : écart immobile | 0.178 | 0.178 à 0.178 | 3 |  |
| medium-avant | piece_fermee : écart en mouvement | 0.176 | 0.176 à 0.176 | 3 |  |
| medium-avant | salle_lampes : image (ms) | 1.75 | 1.75 à 1.76 | 3 |  |
| medium-avant | salle_lampes : écart immobile | 0.183 | 0.183 à 0.183 | 3 |  |
| medium-avant | salle_lampes : écart en mouvement | 0.185 | 0.185 à 0.185 | 3 |  |
| medium-avant | exterieur_soleil : image (ms) | 1.4 | 1.4 à 1.41 | 3 |  |
| medium-avant | exterieur_soleil : écart immobile | 0.117 | 0.117 à 0.117 | 3 |  |
| medium-avant | exterieur_soleil : écart en mouvement | 0.118 | 0.118 à 0.118 | 3 |  |
| medium-avant | piece_reference_jour : image (ms) | 1.35 | 1.35 à 1.35 | 3 |  |
| medium-avant | piece_reference_jour : écart immobile | 0.328 | 0.328 à 0.328 | 3 |  |
| medium-avant | piece_reference_jour : écart en mouvement | 0.321 | 0.321 à 0.321 | 3 |  |
| medium-sans | piece_fenetre : image (ms) | 1.27 | 1.27 à 1.27 | 3 | +1.6 % contre medium-avant |
| medium-sans | piece_fenetre : écart immobile | 0.125 | 0.125 à 0.125 | 3 | -23.8 % contre medium-avant |
| medium-sans | piece_fenetre : écart en mouvement | 0.125 | 0.125 à 0.125 | 3 | -23.8 % contre medium-avant |
| medium-sans | piece_fermee : image (ms) | 1.17 | 1.17 à 1.17 | 3 | +1.7 % contre medium-avant |
| medium-sans | piece_fermee : écart immobile | 0.181 | 0.181 à 0.181 | 3 | +1.7 % contre medium-avant |
| medium-sans | piece_fermee : écart en mouvement | 0.179 | 0.179 à 0.179 | 3 | +1.7 % contre medium-avant |
| medium-sans | salle_lampes : image (ms) | 1.78 | 1.78 à 1.79 | 3 | +1.7 % contre medium-avant |
| medium-sans | salle_lampes : écart immobile | 0.173 | 0.173 à 0.173 | 3 | -5.5 % contre medium-avant |
| medium-sans | salle_lampes : écart en mouvement | 0.176 | 0.176 à 0.176 | 3 | -4.9 % contre medium-avant |
| medium-sans | exterieur_soleil : image (ms) | 1.42 | 1.41 à 1.43 | 3 | +1.4 % contre medium-avant |
| medium-sans | exterieur_soleil : écart immobile | 0.113 | 0.113 à 0.113 | 3 | -3.4 % contre medium-avant |
| medium-sans | exterieur_soleil : écart en mouvement | 0.114 | 0.114 à 0.114 | 3 | -3.4 % contre medium-avant |
| medium-sans | piece_reference_jour : image (ms) | 1.37 | 1.37 à 1.37 | 3 | +1.5 % contre medium-avant |
| medium-sans | piece_reference_jour : écart immobile | 0.332 | 0.332 à 0.332 | 3 | +1.2 % contre medium-avant |
| medium-sans | piece_reference_jour : écart en mouvement | 0.326 | 0.326 à 0.326 | 3 | +1.6 % contre medium-avant |
| medium-avec | piece_fenetre : image (ms) | 0.86 | 0.86 à 0.86 | 3 | -32.3 % contre medium-sans |
| medium-avec | piece_fenetre : écart immobile | 0.14 | 0.14 à 0.14 | 3 | +12.0 % contre medium-sans |
| medium-avec | piece_fenetre : écart en mouvement | 0.14 | 0.14 à 0.14 | 3 | +12.0 % contre medium-sans |
| medium-avec | piece_fermee : image (ms) | 0.63 | 0.63 à 0.63 | 3 | -46.2 % contre medium-sans |
| medium-avec | piece_fermee : écart immobile | 0.107 | 0.107 à 0.107 | 3 | -40.9 % contre medium-sans |
| medium-avec | piece_fermee : écart en mouvement | 0.107 | 0.107 à 0.107 | 3 | -40.2 % contre medium-sans |
| medium-avec | salle_lampes : image (ms) | 1.07 | 1.07 à 1.07 | 3 | -39.9 % contre medium-sans |
| medium-avec | salle_lampes : écart immobile | 0.101 | 0.101 à 0.101 | 3 | -41.6 % contre medium-sans |
| medium-avec | salle_lampes : écart en mouvement | 0.101 | 0.101 à 0.101 | 3 | -42.6 % contre medium-sans |
| medium-avec | exterieur_soleil : image (ms) | 0.91 | 0.91 à 0.91 | 3 | -35.9 % contre medium-sans |
| medium-avec | exterieur_soleil : écart immobile | 0.07 | 0.07 à 0.07 | 3 | -38.1 % contre medium-sans |
| medium-avec | exterieur_soleil : écart en mouvement | 0.07 | 0.07 à 0.07 | 3 | -38.6 % contre medium-sans |
| medium-avec | piece_reference_jour : image (ms) | 0.62 | 0.61 à 0.62 | 3 | -54.7 % contre medium-sans |
| medium-avec | piece_reference_jour : écart immobile | 0.205 | 0.205 à 0.205 | 3 | -38.3 % contre medium-sans |
| medium-avec | piece_reference_jour : écart en mouvement | 0.205 | 0.205 à 0.205 | 3 | -37.1 % contre medium-sans |
| medium-avec | calcul (s) | 18.6 | 18.6 à 18.7 | 3 |  |
| medium-avec | mémoire (Mo) | 0.49 | 0.49 à 0.49 | 3 |  |
| high-avant | piece_fenetre : image (ms) | 3.36 | 3.35 à 3.36 | 3 |  |
| high-avant | piece_fenetre : écart immobile | 0.107 | 0.107 à 0.107 | 3 |  |
| high-avant | piece_fenetre : écart en mouvement | 0.114 | 0.114 à 0.114 | 3 |  |
| high-avant | piece_fermee : image (ms) | 3.3 | 3.28 à 3.3 | 3 |  |
| high-avant | piece_fermee : écart immobile | 0.141 | 0.141 à 0.141 | 3 |  |
| high-avant | piece_fermee : écart en mouvement | 0.145 | 0.145 à 0.145 | 3 |  |
| high-avant | salle_lampes : image (ms) | 6.49 | 6.47 à 6.49 | 3 |  |
| high-avant | salle_lampes : écart immobile | 0.115 | 0.115 à 0.115 | 3 |  |
| high-avant | salle_lampes : écart en mouvement | 0.116 | 0.116 à 0.116 | 3 |  |
| high-avant | exterieur_soleil : image (ms) | 3.4 | 3.39 à 3.45 | 3 |  |
| high-avant | exterieur_soleil : écart immobile | 0.061 | 0.061 à 0.061 | 3 |  |
| high-avant | exterieur_soleil : écart en mouvement | 0.061 | 0.061 à 0.061 | 3 |  |
| high-avant | piece_reference_jour : image (ms) | 4.39 | 4.38 à 4.39 | 3 |  |
| high-avant | piece_reference_jour : écart immobile | 0.097 | 0.097 à 0.097 | 3 |  |
| high-avant | piece_reference_jour : écart en mouvement | 0.123 | 0.123 à 0.123 | 3 |  |
| high-apres | piece_fenetre : image (ms) | 3.38 | 3.37 à 3.38 | 3 | +0.6 % contre high-avant |
| high-apres | piece_fenetre : écart immobile | 0.107 | 0.107 à 0.107 | 3 | +0.0 % contre high-avant |
| high-apres | piece_fenetre : écart en mouvement | 0.114 | 0.114 à 0.114 | 3 | +0.0 % contre high-avant |
| high-apres | piece_fermee : image (ms) | 3.32 | 3.31 à 3.33 | 3 | +0.6 % contre high-avant |
| high-apres | piece_fermee : écart immobile | 0.141 | 0.141 à 0.141 | 3 | +0.0 % contre high-avant |
| high-apres | piece_fermee : écart en mouvement | 0.145 | 0.145 à 0.145 | 3 | +0.0 % contre high-avant |
| high-apres | salle_lampes : image (ms) | 6.49 | 6.47 à 6.52 | 3 | +0.0 % contre high-avant |
| high-apres | salle_lampes : écart immobile | 0.115 | 0.115 à 0.115 | 3 | +0.0 % contre high-avant |
| high-apres | salle_lampes : écart en mouvement | 0.116 | 0.116 à 0.116 | 3 | +0.0 % contre high-avant |
| high-apres | exterieur_soleil : image (ms) | 3.44 | 3.43 à 3.45 | 3 | +1.2 % contre high-avant |
| high-apres | exterieur_soleil : écart immobile | 0.061 | 0.061 à 0.061 | 3 | +0.0 % contre high-avant |
| high-apres | exterieur_soleil : écart en mouvement | 0.061 | 0.061 à 0.061 | 3 | +0.0 % contre high-avant |
| high-apres | piece_reference_jour : image (ms) | 4.4 | 4.37 à 4.43 | 3 | +0.2 % contre high-avant |
| high-apres | piece_reference_jour : écart immobile | 0.097 | 0.097 à 0.097 | 3 | +0.0 % contre high-avant |
| high-apres | piece_reference_jour : écart en mouvement | 0.123 | 0.123 à 0.123 | 3 | +0.0 % contre high-avant |
