# Lumière précalculée et reflets, version finale, complet

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| medium-avant | piece_fenetre : image (ms) | 1.27 | 1.27 à 1.27 | 1 |  |
| medium-avant | piece_fenetre : écart immobile | 0.164 | 0.164 à 0.164 | 1 |  |
| medium-avant | piece_fenetre : écart en mouvement | 0.164 | 0.164 à 0.164 | 1 |  |
| medium-avant | piece_fermee : image (ms) | 1.17 | 1.17 à 1.17 | 1 |  |
| medium-avant | piece_fermee : écart immobile | 0.178 | 0.178 à 0.178 | 1 |  |
| medium-avant | piece_fermee : écart en mouvement | 0.176 | 0.176 à 0.176 | 1 |  |
| medium-avant | salle_lampes : image (ms) | 1.74 | 1.74 à 1.74 | 1 |  |
| medium-avant | salle_lampes : écart immobile | 0.183 | 0.183 à 0.183 | 1 |  |
| medium-avant | salle_lampes : écart en mouvement | 0.185 | 0.185 à 0.185 | 1 |  |
| medium-avant | exterieur_soleil : image (ms) | 1.4 | 1.4 à 1.4 | 1 |  |
| medium-avant | exterieur_soleil : écart immobile | 0.117 | 0.117 à 0.117 | 1 |  |
| medium-avant | exterieur_soleil : écart en mouvement | 0.118 | 0.118 à 0.118 | 1 |  |
| medium-avant | piece_reference_jour : image (ms) | 1.35 | 1.35 à 1.35 | 1 |  |
| medium-avant | piece_reference_jour : écart immobile | 0.328 | 0.328 à 0.328 | 1 |  |
| medium-avant | piece_reference_jour : écart en mouvement | 0.321 | 0.321 à 0.321 | 1 |  |
| medium-sans | piece_fenetre : image (ms) | 1.35 | 1.35 à 1.35 | 1 | +6.3 % contre medium-avant |
| medium-sans | piece_fenetre : écart immobile | 0.125 | 0.125 à 0.125 | 1 | -23.8 % contre medium-avant |
| medium-sans | piece_fenetre : écart en mouvement | 0.124 | 0.124 à 0.124 | 1 | -24.4 % contre medium-avant |
| medium-sans | piece_fermee : image (ms) | 1.26 | 1.26 à 1.26 | 1 | +7.7 % contre medium-avant |
| medium-sans | piece_fermee : écart immobile | 0.182 | 0.182 à 0.182 | 1 | +2.2 % contre medium-avant |
| medium-sans | piece_fermee : écart en mouvement | 0.179 | 0.179 à 0.179 | 1 | +1.7 % contre medium-avant |
| medium-sans | salle_lampes : image (ms) | 2.04 | 2.04 à 2.04 | 1 | +17.2 % contre medium-avant |
| medium-sans | salle_lampes : écart immobile | 0.172 | 0.172 à 0.172 | 1 | -6.0 % contre medium-avant |
| medium-sans | salle_lampes : écart en mouvement | 0.175 | 0.175 à 0.175 | 1 | -5.4 % contre medium-avant |
| medium-sans | exterieur_soleil : image (ms) | 1.53 | 1.53 à 1.53 | 1 | +9.3 % contre medium-avant |
| medium-sans | exterieur_soleil : écart immobile | 0.112 | 0.112 à 0.112 | 1 | -4.3 % contre medium-avant |
| medium-sans | exterieur_soleil : écart en mouvement | 0.113 | 0.113 à 0.113 | 1 | -4.2 % contre medium-avant |
| medium-sans | piece_reference_jour : image (ms) | 1.63 | 1.63 à 1.63 | 1 | +20.7 % contre medium-avant |
| medium-sans | piece_reference_jour : écart immobile | 0.305 | 0.305 à 0.305 | 1 | -7.0 % contre medium-avant |
| medium-sans | piece_reference_jour : écart en mouvement | 0.298 | 0.298 à 0.298 | 1 | -7.2 % contre medium-avant |

Essai complet après les autres, plus lent : medium-sans +6.3 % (piece_fenetre : image (ms)).
