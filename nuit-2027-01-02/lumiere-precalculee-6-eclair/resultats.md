# Lumière précalculée et reflets, version finale, complet

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| medium-avant | piece_fenetre : image (ms) | 1.25 | 1.25 à 1.25 | 1 |  |
| medium-avant | piece_fenetre : écart immobile | 0.164 | 0.164 à 0.164 | 1 |  |
| medium-avant | piece_fenetre : écart en mouvement | 0.164 | 0.164 à 0.164 | 1 |  |
| medium-avant | piece_fermee : image (ms) | 1.15 | 1.15 à 1.15 | 1 |  |
| medium-avant | piece_fermee : écart immobile | 0.178 | 0.178 à 0.178 | 1 |  |
| medium-avant | piece_fermee : écart en mouvement | 0.176 | 0.176 à 0.176 | 1 |  |
| medium-avant | salle_lampes : image (ms) | 1.73 | 1.73 à 1.73 | 1 |  |
| medium-avant | salle_lampes : écart immobile | 0.183 | 0.183 à 0.183 | 1 |  |
| medium-avant | salle_lampes : écart en mouvement | 0.185 | 0.185 à 0.185 | 1 |  |
| medium-avant | exterieur_soleil : image (ms) | 1.4 | 1.4 à 1.4 | 1 |  |
| medium-avant | exterieur_soleil : écart immobile | 0.117 | 0.117 à 0.117 | 1 |  |
| medium-avant | exterieur_soleil : écart en mouvement | 0.118 | 0.118 à 0.118 | 1 |  |
| medium-avant | piece_reference_jour : image (ms) | 1.35 | 1.35 à 1.35 | 1 |  |
| medium-avant | piece_reference_jour : écart immobile | 0.328 | 0.328 à 0.328 | 1 |  |
| medium-avant | piece_reference_jour : écart en mouvement | 0.321 | 0.321 à 0.321 | 1 |  |
| medium-sans | piece_fenetre : image (ms) | 1.335 | 1.33 à 1.34 | 2 | +6.8 % contre medium-avant |
| medium-sans | piece_fenetre : écart immobile | 0.125 | 0.125 à 0.125 | 2 | -23.8 % contre medium-avant |
| medium-sans | piece_fenetre : écart en mouvement | 0.124 | 0.124 à 0.124 | 2 | -24.4 % contre medium-avant |
| medium-sans | piece_fermee : image (ms) | 1.23 | 1.23 à 1.23 | 2 | +7.0 % contre medium-avant |
| medium-sans | piece_fermee : écart immobile | 0.182 | 0.182 à 0.182 | 2 | +2.2 % contre medium-avant |
| medium-sans | piece_fermee : écart en mouvement | 0.179 | 0.179 à 0.179 | 2 | +1.7 % contre medium-avant |
| medium-sans | salle_lampes : image (ms) | 1.915 | 1.91 à 1.92 | 2 | +10.7 % contre medium-avant |
| medium-sans | salle_lampes : écart immobile | 0.173 | 0.173 à 0.173 | 2 | -5.5 % contre medium-avant |
| medium-sans | salle_lampes : écart en mouvement | 0.176 | 0.176 à 0.176 | 2 | -4.9 % contre medium-avant |
| medium-sans | exterieur_soleil : image (ms) | 1.46 | 1.46 à 1.46 | 2 | +4.3 % contre medium-avant |
| medium-sans | exterieur_soleil : écart immobile | 0.112 | 0.112 à 0.112 | 2 | -4.3 % contre medium-avant |
| medium-sans | exterieur_soleil : écart en mouvement | 0.113 | 0.113 à 0.113 | 2 | -4.2 % contre medium-avant |
| medium-sans | piece_reference_jour : image (ms) | 1.49 | 1.48 à 1.5 | 2 | +10.4 % contre medium-avant |
| medium-sans | piece_reference_jour : écart immobile | 0.307 | 0.307 à 0.307 | 2 | -6.4 % contre medium-avant |
| medium-sans | piece_reference_jour : écart en mouvement | 0.3 | 0.3 à 0.3 | 2 | -6.5 % contre medium-avant |

Essai complet après les autres, plus lent : medium-sans +6.4 % (piece_fenetre : image (ms)).
