# Référence physique SimpleEngine

Unités SI, Y vers le haut, 60 images/s, g = 9,81 m/s², air 1,225 kg/m³, eau 1000 kg/m³.
Chaque clip commence par 0,8 s figée à t = 0 et finit par 0,8 s figée. La vitesse est réelle, sans ralenti.
Les CSV donnent l'état à chaque image (t = image / 60) : ce sont eux la vérité, la vidéo sert au contrôle visuel.

## Valeurs à retrouver dans le moteur

| Test | Résultat attendu | Tolérance conseillée |
|---|---|---|
| 01 Chute de 6 m, vide | 1,106 s pour tous les objets | 1 image |
| 01 Chute de 6 m, air | bowling 1,11 s, ballon de plage 1,52 s | 2 images |
| 02 Rebond depuis 2,5 m | hauteur = e² × 2,5 m : 1,94 / 1,52 / 0,31 / 0,06 m | 2 % |
| 03 Saut à 3 m/s | Lune 2,78 m, Mars 1,21 m, Terre 0,46 m, Jupiter 0,18 m | 2 % |
| 04 250 N pendant 0,6 s | 20 kg : 7,31 m ; 40 kg : 1,26 m ; 200 kg : immobile | 3 % |
| 05 Pente 10°, 6 m | cube 2,65 s, boule 3,14 s, cylindre 3,25 s, anneau 3,75 s | 2 images |
| 06 Tir 45°, 20 m/s | vide 40,8 m, acier 40,1 m, foot 29,1 m, plage 4,9 m | 2 % |
| 07 Impact | 1 kg : le mur tient ; 60 kg : le mur explose | comportement |
| 08 Flottaison | volume immergé au repos = densité objet / densité eau | 2 points |
| 09 Décollage | vers 30 m/s, quand portance > poids | 1 m/s |
| 10 Décrochage | au-delà de 16° d'incidence | comportement |

## Paramètres

- 01 : bowling 6 kg r 0,108 m Cd 0,47 ; ballon 0,1 kg r 0,20 m Cd 0,47 ; feuille 5 g, 0,0624 m², Cd 1,2
- 04 : µ statique 0,4, µ dynamique 0,3
- 05 : r 0,15 m, k = I/(m r²) : boule 0,4, cylindre 0,5, anneau 1,0
- 06 : acier 5 kg r 0,053 Cd 0,47 ; foot 0,43 kg r 0,11 Cd 0,25 ; plage 0,1 kg r 0,20 Cd 0,47
- 07 : caisses 5 kg de 0,5 m, frottement 0,5, restitution 0,15 ; projectile r 0,22 m, vitesse (10 ; 1,8) m/s
- 08 : sphères r 0,25 m, Cd 0,47, masse ajoutée 0,5 × masse d'eau déplacée, amortissement de surface 55 N·s/m
- 09 et 10 : 1100 kg, aile 16,2 m², Cz = 0,35 + 0,092 × incidence (degrés) jusqu'à 13°, maximum vers 14°, Cz 0,75 après 24°
- 09 : traction 4200 × (1 - v/80) N ; 10 : 2600 × (1 - v/80) N

## Limites

- 01 : le balancement de la feuille est imposé, sa chute (5,12 s) est donc indicative.
- 02, 03, 04, 05 : air ignoré.
- 06 : objets dessinés 3 fois plus gros.
- 07 : solveur 2D Chipmunk ; ne pas comparer caisse par caisse.
- 08 : à la fin du clip la glace oscille encore autour de sa valeur de repos (92 %).
- 08 : vagues et gouttes décoratives ; les forces utilisent une surface plate.
- 08 : la flèche du poids de l'acier est plafonnée à l'écran.
- 09 et 10 : l'assiette de l'avion est imposée ; masse ponctuelle, sans couple aérodynamique.
