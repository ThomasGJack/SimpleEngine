# 12 Choc de voiture : mur, poteau de face, poteau de côté

Images calculées, pas filmées. Une berline de 1 250 kg, faite de tôles soudées, est écrasée par un vrai calcul
de crash (éléments finis explicites sur la carte graphique). Rien n'est animé à la main pendant le choc : la forme,
le ralentissement et le rebond sortent des équations.

**À lire avant les chiffres : notre voiture est plus molle que les vraies.** Elle ne doit pas être prise pour une mesure.

- Contre le mur, le pic calculé est de 26,7 g ; les vraies voitures donnent 38 g. Le rebond est trois fois trop faible. L'avant reste enfoncé de 0,49 à 0,57 m à 50 km/h ; deux vraies berlines plus lourdes,
  lancées à 56 km/h, ne gardent que 0,33 à 0,49 m.
- Sur le poteau de côté, la porte s'enfonce 25 % trop loin, soit 40 à 50 % de trop à énergie égale. Le haut de la vitre, deux fois trop.
- Sur le poteau de face, la force monte trop haut (471 kN contre 150 à 393 kN), car le moteur est un bloc rigide.
- La caisse plie derrière la porte arrière et les vitres latérales éclatent en 12a et 12b. Les vraies berlines vérifiées, lancées plus vite contre un mur,
  ne le font pas (voir « À ne pas reproduire »).

Les cibles sont dans « Mesuré sur de vraies voitures ». Tout le reste (vidéos, CSV, maillages) montre notre calcul.

| Clip | Obstacle | Vitesse | Épreuve réelle proche |
|---|---|---|---|
| `12a_choc_mur` | mur rigide, toute la largeur | 50 km/h | choc frontal pleine largeur d'Euro NCAP (50 km/h) |
| `12b_choc_poteau` | poteau rigide de 254 mm, au centre de la face avant | 40 km/h | essais américains sur poteau instrumenté (FHWA) |
| `12c_choc_poteau_lateral` | même poteau, dans la porte avant droite, voiture de biais à 75° | 32 km/h | choc latéral poteau d'Euro NCAP (32 km/h, 254 mm, 75°) et FMVSS 214 américain |

## Ce qu'on voit

Caméra fixe. Le sol porte un trait blanc tous les mètres, une mire rouge et blanche de 1 m est posée au sol, la porte porte
une règle de 1 m (cases de 10 cm). Chaque vidéo montre 0,8 s figée, puis la vitesse réelle (0,2 s d'approche et 0,25 s de
choc), puis le ralenti 20 fois (de −5 à +140 ms), puis 0,8 s figée. À l'écran : vitesse, masse, décélération, avance de
la caisse (et son maximum), force, et pendant le ralenti les deux courbes. L'énergie affichée est celle du CSV, roues qui tournent comprises
(124,3, 79,5 et 49,5 kJ).

- Mur : les absorbeurs se plient les premiers, le capot se cintre et ondule, les ailes se gonflent, le moteur touche vers 30 ms et s'arrête en 20 ms. La caisse avance de 0,59 m, s'arrête à 75 ms et repart en arrière à environ 0,5 m/s. Vitres arrière brisées vers 48 ms, avant vers 62 et 69 ms, pare-brise fissuré par le bas.
- Poteau de face : la poutre de pare-chocs se plie en V autour du poteau, qui entre entre les longerons sans presque rien rencontrer pendant 40 ms (moins de 7 g), puis bute sur le moteur (pic de force à 50 ms) et le pousse contre le tablier. Écrasement 0,80 m, arrêt à 106 ms, l'avant plonge de 2,9°. Les coins de la face avant ne reculent que de 16 cm. Les vitres arrière éclatent vers 111 ms.
  **Le V ne se voit pas dans la vidéo** : la vue est de côté, l'aile le cache et la voiture semble passer devant le poteau. Il se voit sur
  `images/12b_choc_poteau_photo.png` (trois quarts, à 140 ms) et sur `images/12b_choc_poteau_carte_ecrasement.png`. Il se mesure dans
  `csv/12b_choc_poteau_carte_ecrasement.csv` : à 47,5 cm du sol, 0,76 m au milieu, 0,63 m à 20 cm du milieu, 0,42 m à 40 cm, 0,19 m à 60 cm.
  La forme complète est dans `scenes/12b_choc_poteau_maillage_fin.glb`.
- Poteau de côté : le poteau entre dans la porte avant droite, plie le bas de caisse, le pied avant et le bord du toit. La vitre de la porte éclate à 14 ms, le pare-brise se fissure en grand. La voiture avance de 0,48 m avant de s'arrêter, la doublure de la porte entre de 0,35 m dans l'habitacle.

## Valeurs à retrouver dans le moteur

Le temps est compté depuis le premier contact (`t_choc_s`). Pics de décélération et de force : filtre CFC 60, la norme des essais de choc.
**Durée de l'impulsion et décélération moyenne : filtre CFC 18 et seuil à 5 % du pic. Pour la durée, c'est la méthode de Locey 2012.** La durée va du contact au premier
instant, après le pic, où la décélération filtrée CFC 18 passe sous 5 % de son pic. La décélération moyenne est la vitesse perdue (non filtrée) entre
ces deux instants, divisée par la durée. Avec la colonne CFC 60 du CSV on trouverait 92, 123 et 135 ms, et 16,1, 10,1 et 7,8 g.
Deux tableaux : d'abord ce qui a été **mesuré sur de vraies voitures**, à viser en premier ; ensuite ce que donne **notre calcul**.
Là où les deux se contredisent, c'est la mesure qui compte, et la valeur calculée n'est pas une cible.

### Mesuré sur de vraies voitures

| Choc | Valeur | Mesure | Accepter |
|---|---|---|---|
| Mur | pic de décélération de la caisse | **38 g** à 48 km/h (voitures moyennes, 74 essais) ; 40,6 g à 56 km/h (130 essais) | 28 à 48 g |
| Mur | instant du pic | 51 ms | 40 à 62 ms |
| Mur | durée de l'impulsion (CFC 18, seuil 5 % du pic) | 98 ms | 83 à 113 ms |
| Mur | variation de vitesse | 54,2 km/h à 48 km/h ; 64,2 km/h à 56 km/h ; soit environ 56,5 km/h à 50 km/h (interpolé) | 10 % |
| Mur | restitution (rebond / arrivée) | **0,12** à 48 km/h, 0,14 à 56 km/h en moyenne ; 0,16 et 0,22 sur deux berlines à 56 km/h (déduite, voir dessous) | 0,10 à 0,22 |
| Mur, **56 km/h** | enfoncement final de la face avant, six points de gauche à droite (C1 à C6) | Ford Focus 2012, 1 530 kg : 0,37 ; 0,47 ; 0,45 ; 0,44 ; 0,42 ; 0,34 m. Honda Accord 2013, 1 718 kg : 0,35 ; 0,43 ; 0,48 ; 0,49 ; 0,47 ; 0,33 m | 20 % |
| Mur | l'arrière, à partir du montant milieu | reste droit : montant milieu à montant arrière 0 mm, à essieu arrière −5 et −8 mm (les deux mêmes berlines, 56 km/h) | 10 mm |
| Poteau de côté | enfoncement de la porte, selon la hauteur | tableau de la Jetta ci-dessous | 20 % |
| Poteau de côté | pic au bas de caisse opposé | 17,5 g à 34 ms | 25 % |
| Poteau de côté | rebond / arrivée, au bas de caisse opposé | 0,169 | 0,12 à 0,22 |

La restitution n'est pas dans l'article de Locey. Elle est déduite de la variation de vitesse divisée par la vitesse d'arrivée, moins 1 :
54,2 / 48,3 − 1 = 0,12 et 64,2 / 56,3 − 1 = 0,14. Même calcul avec les rapports de la Focus et de l'Accord : 65,5 / 56,26 − 1 = 0,16 et 68,7 / 56,26 − 1 = 0,22
(voiture séparée du mur à 70,8 et 75,4 ms).

**Mur, une vraie petite voiture instant par instant** : Toyota Yaris 2010, 1 245 et 1 271 kg, 56 km/h (essais NHTSA 5677 et 6221, capteurs
sous les sièges arrière, lus sur les courbes à quelques unités près).

| | Yaris, 56 km/h | Notre calcul, 50 km/h |
|---|---|---|
| Décélération de 10 à 30 ms | 15 à 35 g | 12 à 22 g |
| Décélération de 30 à 60 ms | 35 à 55 g | 20 à 27 g |
| Pic | 45 à 55 g | 26,7 g |
| Vitesse nulle | 61 à 66 ms | 75 ms |
| Vitesse de rebond | 6 à 8 km/h, soit 0,11 à 0,14 de l'arrivée | 2,1 km/h, soit 0,042 |
| Force maximale sur le mur | 425 et 535 kN | 460 kN |

Seule la force maximale tombe dans la plage. Le reste dit la même chose : l'avant de notre voiture ne durcit pas assez après 30 ms.

**Poteau de côté, vraie porte** : Volkswagen Jetta 2012, 1 518 kg, 31,3 km/h, 75°, poteau de 254 mm, 57,4 kJ (essai NHTSA CC5803).

| Hauteur au-dessus du sol (mm) | 221 | 493 | 594 | 895 | 1 345 |
|---|---|---|---|---|---|
| Enfoncement final (mm) | 305 | 318 | 330 | 293 | 101 |

La dernière hauteur est le haut de la vitre de la Jetta. Sur notre voiture il est vers 1,20 m : comparer au haut de la vitre, pas à la même hauteur
(à 1,35 m, c'est déjà notre toit, enfoncé de 27 mm seulement dans notre calcul).

**Poteau de face** : pas d'essai qui corresponde vraiment au clip 12b. Les essais trouvés (poteau instrumenté de la FHWA, face avant de 305 mm et non 254 mm) :

| Voiture | Choc | Écrasement | Force maximale |
|---|---|---|---|
| Geo Metro 1997, 820 kg, poteau au centre | 35 km/h, 39 kJ | 515 mm (reste après le choc) | 245 kN |
| Ford Festiva (96F011), poteau au centre | 36 km/h, 42 kJ | 490 et 520 mm par les capteurs, mais 361 mm sur le film et 370 mm après le choc | 190 kN |
| Ford Festiva (96F012), poteau décalé côté conducteur | 37 km/h, 43 kJ | 500 et 530 mm par les capteurs, 538 mm sur le film, 546 mm après le choc | 150 kN |
| Volkswagen Rabbit 1979, « vieille et rouillée », vidée de ses fluides, 907 kg | 53 km/h, 99 kJ | 750 à 850 mm selon la mesure | 393 kN |

### À ne pas reproduire : le pli arrière, le toit ondulé, les vitres latérales

En 12a et 12b, un pli vertical apparaît derrière la porte arrière et le bord du toit ondule. **C'est la caisse calculée, pas le dessin** : l'image
montre les noeuds du calcul tels quels. **Une vraie voiture ne plie pas là. Ne pas chercher à reproduire ce pli.**

| Mesuré dans nos données, à la fin (250 ms) | 12a mur | 12b poteau |
|---|---|---|
| Bosse de l'aile arrière vers l'extérieur, juste derrière la porte (0,70 m du sol) | 32 mm | 33 mm |
| Creux de la porte arrière, au plus | 51 mm | 38 mm |
| Montée de l'arrière de la caisse (pendant le choc / à la fin) | 122 / 52 mm | 76 / 38 mm |
| Déformation plastique de la tôle du pli, 99 % des mailles sous | 3,7 % | 2,4 % |
| Maximum : tôle extérieure / plancher / bas de caisse / longeron arrière | 58 (quelques mailles, sous la vitre) / 13 / 9 / 4 % | 6 / 12 / 5 / 2 % |
| Énergie absorbée par le pli (de 1,86 à 2,45 m derrière l'essieu avant) | 1,8 % (1,7 kJ) | 1,4 % (0,8 kJ) |
| Bord du toit, écart à sa forme d'origine | −10 à +12 mm | −3 à +4 mm |
| Milieu du toit | −3 à +3 mm | ±1 mm |
| Le pli se forme entre | 20 et 70 ms | 75 et 120 ms |

La déformation plastique est prise au point le plus étiré de l'épaisseur. Le pli est donc visible mais prend peu d'énergie. Les ondulations du toit
sont petites ; le reflet du décor les grossit. Cause probable : l'arrière, lancé, monte et fait plier la caisse là où le bas de caisse s'arrête
(2,20 m derrière l'essieu avant), sans renfort entre lui et le longeron arrière. Mesure : `scripts/choc/pli_arriere.py`.

Ce que font deux vraies berlines contre un mur à **56 km/h**, plus fort que 12a (longueurs relevées avant et après le choc, essais NHTSA) :

| Changement de longueur (mm) | Ford Focus 2012 | Honda Accord 2013 | 12a, 50 km/h | 12b, 40 km/h |
|---|---|---|---|---|
| montant milieu à montant arrière | 0 | 0 | −28 et −34 | −17 et −18 |
| montant milieu à essieu arrière | −5 | −8 | −20 et −21 | −3 |
| face arrière à bord arrière de la porte avant | +2 à +12 (une valeur isolée de −53) | −1 à +5 | −45 à −50 | −9 à −12 |

Les points de mesure ne sont pas exactement les mêmes sur notre voiture. Sur les deux berlines, les portes arrière restent fermées et s'ouvrent encore ; les photos après le choc ne
montrent aucun pli derrière elles. **Cela ne vaut que derrière le montant milieu.** Devant, l'Accord garde aussi ses longueurs (ouverture de la porte avant à 8 mm près), mais
le rapport de la Focus note une ouverture de porte avant plus courte de 40 à 85 mm, et 218 mm perdus entre montant avant et montant milieu. Ce dernier chiffre est contredit par les autres
longueurs du même rapport : ne pas s'en servir. Pour 12b, aucun essai trouvé ne donne ces longueurs, mais le choc est plus doux que contre le mur.

**Vitres latérales.** Sur l'Accord, le pare-brise casse et les vitres latérales restent entières. (Les vitres arrière de la Focus avaient été retirées avant l'essai.) En 12a et 12b,
elles éclatent sans doute parce que la caisse plie ; leur seuil de casse est de mémoire. Leur casse, son ordre (les vitres arrière avant les vitres avant en 12a) et son instant (111 ms en 12b, après l'arrêt)
ne sont pas des cibles. Les miettes partent du quadrillage des mailles : leur alignement est un dessin.

### Ce que donne notre calcul

À utiliser pour voir si le moteur suit le calcul. Un corps rigide de moteur de jeu représente toute la voiture : le comparer aux lignes
**centre de masse**, pas à un point de la caisse, qui avance de 4 à 6 cm de plus et qui vibre.

| Valeur | Mur 50 km/h | Poteau 40 km/h | Poteau de côté 32 km/h |
|---|---|---|---|
| Vitesse au contact (m/s) | 13,889 | 11,111 | 8,889 |
| **Centre de masse** : course maximale (m) | 0,546 (2) | 0,738 | 0,431 (1) |
| Centre de masse : vitesse nulle après (ms) | 72 (2) | 106 | 96 (1) |
| Centre de masse : vitesse de rebond (m/s) | 0,58 (2) | 0,83 | 1,21 |
| Centre de masse : restitution | 0,042 (2) | 0,075 | 0,136 |
| Centre de masse : variation de vitesse (km/h) | 52,1 | 43,0 | 36,4 |
| **Caisse** (bas de caisse, au milieu) : avance maximale (m) | 0,588 (2) | 0,795 | 0,477 (1) |
| Caisse : vitesse nulle après (ms) | 75 (2) | 106 | 95 (1) |
| Caisse : durée de l'impulsion, CFC 18, seuil 5 % du pic (ms) | 89 | 123 | 133 (1) |
| Caisse : décélération moyenne sur cette durée (g) | 16,7 | 10,2 | 7,9 (1) |
| Caisse : décélération maximale CFC 60 (g) | 26,7 à 40 ms (2) | 21,1 à 103 ms | 17,8 à 56 ms (1) |
| Force maximale CFC 60 (kN) | 460 | 471 (3) | 154 (1) |
| Longueur perdue à la fin (m) | 0,500 (2) | 0,226 | |
| Recul du tablier, maximal (m) | 0,062 | 0,083 | |
| Tangage maximal (degrés) | 0,5 | −2,9 | −0,9 |

1. **Pas une cible** : notre flanc est trop souple, le poteau entre trop loin, trop longtemps et avec trop peu de force. Le pic de 17,8 g est à la bonne hauteur (17,5 g mesurés)
   mais 22 ms trop tard. Les anciennes lignes « largeur perdue 0,416 m » et
   « intrusion de la porte 0,346 m » ont été retirées ; prendre la Jetta.
2. **Pas une cible** : pic calculé 26,7 g contre 38 g mesurés, restitution 0,042 contre 0,12. Prendre la mesure. La voiture s'arrête aussi trop tard
   (75 ms contre 61 à 66 ms sur la Yaris). Aucune mesure de la course n'a été trouvée ; elle est sans doute trop longue, puisque l'avant reste plus enfoncé que sur les deux vraies berlines.
3. **Pas une cible** : grossi par le moteur rigide, deux à trois fois la force lue sur les petites voitures à la même profondeur.

Le poteau de face n'a pas d'essai qui le valide : toute sa colonne montre notre calcul, sans plus.

Tolérances conseillées pour juger si le moteur suit notre calcul (elles ne font pas des valeurs marquées 1, 2 ou 3 des cibles) : 15 % sur les courses et la durée, 10 % sur la variation de vitesse,
25 % sur la décélération et la force maximales, 0,3 m/s sur le rebond. Elles couvrent l'effet de la maille mesuré plus bas (+6,5 % sur
l'avance contre le mur). Le rebond d'un capteur de caisse (0,72, 1,15 et 1,46 m/s au plus) est une pointe de vibration : la même
caisse recule en moyenne à 0,52, 0,48 et 1,07 m/s entre 150 et 250 ms.

Pour un moteur de jeu qui n'a pas d'éléments finis, trois règles suffisent à retrouver l'allure :

1. **Force selon la course du centre de masse.** Moyenne sur l'obstacle, en kN, par tranche de 10 cm (la dernière est incomplète : elle finit à 0,546, 0,738 et 0,431 m) :

   | Tranche (cm) | 0-10 | 10-20 | 20-30 | 30-40 | 40-50 | 50-60 | 60-70 | 70-80 |
   |---|---|---|---|---|---|---|---|---|
   | Mur (trop souple) | 25 | 170 | 267 | 291 | 365 | 254 |  |  |
   | Poteau de face (non validé) | 8 | 33 | 42 | 70 | 143 | 273 | 150 | 189 |
   | Poteau de côté (trop souple) | 53 | 120 | 146 | 128 | 106 |  |  |  |

   Vérifié sur une masse unique de 1 250 kg poussée par ces seules forces : arrêt après 0,535, 0,728 et 0,445 m, en 68, 104 et 98 ms, à 3 % et 5 ms près de la
   course et de l'arrêt du centre de masse (72, 106 et 96 ms). Ne pas comparer cette masse à l'avance de la caisse : elle semblerait
   s'arrêter 7 à 9 % trop tôt. Le petit manque de face vient surtout des roues qui tournent (3 % d'énergie en plus, absente d'une masse seule).
   `csv/12_force_par_tranche.csv` donne la table par course du centre de masse et par avance de la caisse.

   Force constante équivalente (½ m V² / course du centre de masse) : 221 kN contre le mur, 105 kN sur le poteau de face, 115 kN sur le poteau de côté.
   Pour coller à la Jetta, multiplier la ligne « poteau de côté » par environ 1,45. De face, le poteau rencontre trois à six fois moins de
   résistance que le mur tant qu'il n'a pas touché le moteur (50 cm).
2. **Presque pas de rebond.** Restitution 0,11 à 0,14 contre un mur (lue sur la Yaris, déduite des vitesses chez Locey), jusqu'à 0,22 sur une berline, 0,17 sur le poteau de côté : le rebond ne rend que 1 à 5 % de l'énergie
   de départ. Prendre 0,12 contre le mur (notre calcul, 0,042, rebondit trop peu), 0,08 sur le poteau de face (calculé, pas de mesure), 0,14 à 0,17 de côté. Un rebond de balle est faux.
3. **La déformation reste devant.** Sur les deux vraies berlines vérifiées, tout ce qui est derrière le montant milieu garde ses longueurs à 8 mm près. Dans notre calcul, 88 % (mur) et 75 % (poteau) de l'énergie
   absorbée par les tôles l'est devant l'essieu avant, et 4 % à plus de 0,9 m derrière lui (part estimée avec la courbe lente des aciers) ; notre caisse plie quand même un peu à l'arrière, à tort. Face avant à la fin **dans notre calcul** (contre le mur, 6 à 16 cm de trop : prendre les relevés de la Focus et de l'Accord), six points de gauche à droite (C1 à C6, comme dans les relevés d'accident) : mur 0,49 ; 0,53 ; 0,56 ; 0,57 ; 0,53 ; 0,49 m ; poteau 0,16 ; 0,42 ; 0,69 ; 0,69 ; 0,42 ; 0,16 m. Le tablier, lui, ne recule que de 6 à 8 cm.

## Fichiers

- `csv/<clip>.csv` : 60 lignes par seconde, `t_s` = numéro d'image / 60. Il manque les pics entre deux images : pour les
  maxima, prendre le fichier fin.
- `csv/<clip>_fin.csv` : une ligne tous les 0,1 ms.
- `csv/<clip>_carte_ecrasement.csv` et `images/<clip>_carte_ecrasement.png` : enfoncement final de chaque case de 2,5 cm.
  **Celle de 12c ne vaut que pour la forme du creux** : sa profondeur est trop grande, d'un quart telle quelle, de 40 à 50 % à énergie égale (colonne
  `usage` et bandeau sur l'image). Pour la profondeur, prendre la Jetta.
- `csv/12_force_par_tranche.csv` : la table de force de la règle 1. La colonne `usage` dit où elle s'écarte des vraies voitures.
- `scenes/<clip>_maillage_{000ms,020ms,040ms,060ms,080ms,120ms,fin}.glb` : peau déformée, un matériau par aspect, prête à
  charger (y vers le haut, mètres). **Mêmes sommets, dans le même ordre, aux sept instants** : on peut passer d'une forme à l'autre sommet par
  sommet. Seuls des triangles disparaissent (vitres brisées et quelques joints noirs) ; leurs sommets restent.
  **Deux origines à ne pas confondre.** Dans les `.glb`, les `.npz` et les scènes, x = 0 est la face du mur ou du poteau (12a, 12b), et l'origine est l'axe du poteau (12c). Dans le JSON
  (`centre_de_masse_m`, `lest_kg`) et les cartes d'écrasement, x part de l'essieu avant. Au contact, l'essieu avant est à x = −0,861 m et le centre de masse à (−2,047 ; 0,449 ; 0,005)
  dans les fichiers de 12a et 12b ; x = 0,933 m et (−0,254 ; 0,449 ; −0,992) en 12c. L'avant de la voiture regarde vers +x ; dans le moteur, l'avant d'un véhicule est −z.
- `scenes/<clip>_deformation.npz` : tous les noeuds (structure comprise) aux mêmes instants, déformation plastique,
  épaisseur, nom de la pièce de chaque maille.
- `scenes/<clip>.sescene`, `<clip>_fin.sescene`, `<clip>.json` : scène au contact, scène finale, réglages. Le bloc `a_savoir` du JSON liste les écarts avec
  les vraies voitures et ce qu'il ne faut pas reproduire. Le
  poteau y est un vrai cylindre de 254 mm (`@cylindre`), le vignettage est coupé.
- `images/<clip>.png` (vignette de la vidéo), `images/<clip>_photo.png` (trois quarts, 140 ms), `images/<clip>_structure.png`
  (structure nue avant et après).
- `csv/12_essai_tube.csv` : force d'écrasement d'un tube carré, preuve du solveur.

Colonnes du CSV : `vitesse_caisse_m_s`, `avance_caisse_depuis_contact_m`, `deceleration_brute_m_s2`,
`deceleration_cfc60_m_s2`, `force_obstacle_brute_N`, `force_obstacle_cfc60_N`, `impulsion_obstacle_N_s`, vitesse et
décélération du moteur, `vitesse_centre_de_masse_m_s`, tangage et lacet en degrés, `recul_tablier_m` (ou `intrusion_porte_m` en latéral), les énergies en
joules (cinétique, plastique, élastique, sablier, contact et frottement, soudures et suspensions, frottement sur
l'obstacle et le sol, travail de la pesanteur, perte par ajout de masse, total), `masse_ajoutee_kg` et `avance_centre_de_masse_depuis_contact_m`.
Le filtre CFC 60 regarde aussi l'avenir : avant le contact et dans les millisecondes voisines il donne de petites valeurs dans le CSV (−0,2 à +0,5 g et −1,5 à +2,2 kN avant le contact, jusqu'à −0,6 g juste après) ; la vidéo affiche zéro tant que rien n'a touché.
Les CSV donnent notre calcul, pas des cibles : voir le début de cette fiche.

## La voiture

Cotes de `docs/reference-corps-voiture/README.md` (dépôt du moteur, branche `docs/roadmap-3-reference-physique`) : 1 250 kg, 54 % à l'avant, empattement 2,58 m, voie 1,47 m, roue
0,32 m. Longueur 4,44 m, largeur 1,75 m, hauteur 1,44 m. C'est une berline moyenne inventée, pas un modèle vendu.

- 71 pièces, 148 795 noeuds, 144 472 mailles (dont 6 496 rigides), 6 981 soudures. Tôles et verre : 292 kg. Maille de 10 mm sur les longerons avant, 15 à 20 mm ailleurs.
- Masse 1 250 kg, 54,0 % à l'avant, centre de masse à 1,187 m derrière l'essieu avant et 0,449 m du sol. Inerties : roulis 372, lacet 1 740, tangage 1 536 kg·m².
- `images/<clip>_structure.png` montre la structure nue, avant et après.

- Longerons avant en acier HSLA 350 de 1,5 mm (absorbeur, avec empreintes de pliage), 1,9 puis 2,3 mm ; poutre de pare-chocs
  DP600 de 1,7 mm ; bas de caisse, arceau et pied milieu DP600 de 1,5 à 1,6 mm ; tablier et plancher DC04 de 0,8 à
  1,0 mm ; peau extérieure DC04 de 0,75 mm ; boucliers en polypropylène de 3 mm. Deux renforts dépassent 2 mm (pied de longeron
  avant 2,3 mm, coude du longeron arrière et coupelles 2,2 mm) : ils représentent des tôles doublées.
- Moteur et boîte : un bloc rigide de 185 kg sur trois silentblocs qui cassent. Roues : quatre solides de 36 kg sur
  ressort et amortisseur, pneu en ressort de 200 kN/m.
- Le reste de la masse (sièges, portes, planche de bord, batterie, réservoir…) est réparti sur les pièces qui le portent
  (`lest_kg` dans le JSON).

| Acier | Courbe (MPa, e = déformation plastique) | Effet de la vitesse | Source |
|---|---|---|---|
| DC04 | 184,5 puis 490,4 e^0,205 | 1 + 0,029 ln(v / 0,005) | Materials 2021, PMC8510489 (extrait) ; vitesse : rapport AISI/DOE TRP 0038 |
| HSLA 350 | 352 + 461 e^0,56 | 1 + 0,022 ln(v / 0,005) | rapport AISI/DOE TRP 0038 (2003), tableaux 1, 3, 4, A3, A4, ajusté |
| DP600 | 397 + 1000 e^0,60 | 1 + 0,012 ln(v / 0,005) | même rapport, ajusté |

Verre : 70 GPa. Pare-brise feuilleté 5 mm, fissuré à 60 MPa, il garde ensuite 10 % de sa résistance. Vitres trempées 3,5 mm, brisées
à 150 MPa ; dès que trois mailles ont cédé, toute la vitre tombe en miettes, comme en vrai. Vitres latérales et lunette tenues
par un joint souple de 10 MPa. (Seuils : ordres de grandeur courants, de mémoire, à vérifier.)

## Méthode

- Coques à quatre noeuds de Belytschko, Lin et Tsay, un point dans le plan et cinq dans l'épaisseur, repère qui suit
  l'élément, plasticité en contrainte plane avec écrouissage et vitesse de déformation. **Quadrilatères et non
  triangles** : c'est le choix des calculs de crash réels, un triangle à un point est trop raide en flexion et en
  membrane, et le quadrilatère permet de mesurer l'énergie de sablier demandée. Les charnières plastiques naissent
  des cinq points dans l'épaisseur, elles ne sont pas placées à la main.
- Pas de temps fixe de 1,04 µs. Les rares mailles trop petites reçoivent de la masse pour rester sous la condition de Courant
  (sécurité 0,85) : 1,25 kg dès le départ (0,1 %, donc 1 251,25 kg simulés), 1,47 kg au plus en fin de choc.
- Contacts par pénalité noeud contre facette avec frottement de Coulomb (0,2 tôle sur tôle, 0,3 sur l'obstacle, 0,6 sur
  le sol) : autocontact de toutes les tôles, moteur, roues, mur, poteau, sol.
- Environ 7 000 points de soudure et de collage, réciproques (ils rendent aux noeuds de la facette le couple du
  bras de levier) et sous une limite de stabilité démontrée.
- t = 0 au premier contact ; le calcul part 5 ms avant. L'approche (0,2 s) est une translation à vitesse constante.
- 0,255 s simulée, soit 245 000 pas, en 3 min 30 par choc sur RTX 5070 Ti libre. Tout le sujet (essais, trois chocs, convergence, images, dont 6 min d'images refaites) : environ 55 min, en partie pendant qu'un autre programme occupait la carte.

## Preuves

### Le solveur, sur des cas connus

| Essai | Attendu | Calculé | Écart | Source |
|---|---|---|---|---|
| poutre : flèche statique | 0,2200 mm | 0,2229 mm | +1,3 % | formule q L^4 / (8 E I) |
| poutre : fréquence propre | 41,78 Hz | 41,97 Hz | +0,5 % | formule d'Euler-Bernoulli, 1er mode |
| poutre vrillée, charge dans le plan | 54,24 µm | 55,75 µm | +2,8 % | MacNeal et Harder 1985 (de mémoire, à vérifier) |
| poutre vrillée, charge hors du plan | 17,54 µm | 18,11 µm | +3,3 % | MacNeal et Harder 1985 (de mémoire, à vérifier) |
| rotule plastique : force limite | entre 135,0 et 155,9 N | 146,5 N | +8,5 % et −6,0 % | F = Mp / L, Mp = s0 b t²/4 : borne basse en contrainte plane, borne haute (1,155 fois) en déformation plane |
| rotation d'un tour : énergie totale | 1,50 J | 1,50 J | +0,1 % | conservation |
| rotation d'un tour : moment cinétique | 0,0270 N.m.s | 0,0270 N.m.s | −0,0 % | conservation ; direction à 0,000 degré |
| suspension libre 100 ms : énergie maximale | 42,84 J | 42,84 J | +0,0 % | conservation (elle ne doit jamais dépasser le départ) |
| tube carré parfait, maille 8,0 mm | 36,94 kN | 33,86 kN | −8,3 % | Abramowicz et Jones 1984, cité par Malawat 2019 éq. 50 ; 1600 éléments ; énergie d'écrasement 7,38 kJ ; sablier 9,4 % ; contact 0,7 % |
| tube carré parfait, maille 5,0 mm | 36,94 kN | 29,84 kN | −19,2 % | Abramowicz et Jones 1984, cité par Malawat 2019 éq. 50 ; 4096 éléments ; énergie d'écrasement 6,52 kJ ; sablier 7,0 % ; contact 0,2 % |
| tube carré parfait, maille 3,3 mm | 36,94 kN | 27,21 kN | −26,3 % | Abramowicz et Jones 1984, cité par Malawat 2019 éq. 50 ; 9216 éléments ; énergie d'écrasement 6,19 kJ ; sablier 5,1 % ; contact 0,4 % |
| tube carré, acier sensible à la vitesse, maille 5,0 mm | 74,03 kN | 57,47 kN | −22,4 % | Abramowicz et Jones 1984, cité par Malawat 2019 éq. 50 ; 4096 éléments ; énergie d'écrasement 12,35 kJ ; sablier 5,9 % ; contact 0,2 % |
| tube réel Q235 40 x 1,2, maille 2,5 mm | 16,11 kN | 14,91 kN | −7,5 % | essais de Zhang et Zhang (16,01 ; 16,72 ; 15,60 kN), tableau A.3 d'Anand et al. 2024 ; 4096 éléments ; courbe 218,5 + 412 e^0,534 MPa, striction à 0,254 ; sablier 5,6 % ; contact 0,1 % |
| tube réel Q235 40 x 1,2, maille 1,7 mm | 16,11 kN | 14,46 kN | −10,3 % | essais de Zhang et Zhang (16,01 ; 16,72 ; 15,60 kN), tableau A.3 d'Anand et al. 2024 ; 9216 éléments ; courbe 218,5 + 412 e^0,534 MPa, striction à 0,254 ; sablier 4,1 % ; contact 0,4 % |

La lame de la rotule est sept fois plus large qu'épaisse : la vraie valeur est entre les deux bornes, l'essai ne dit donc rien de plus fin
que 8 %. Cinq points dans l'épaisseur donnent un moment plastique plus faible d'environ 5,5 % que la valeur exacte (somme des poids de Gauss par la distance : 0,945 au lieu de 1).

La formule d'Abramowicz et Jones **surestime** elle-même les essais : 8,3 % en moyenne sur les tubes carrés de la base d'Anand,
Alderliesten et Castro (Int. J. Impact Engineering 188, 2024, tableau 2, ouvert). Face au **vrai tube Q235 écrasé au
banc**, notre écart est de −7,5 % à −10,3 % avec des mailles fines (2,5 et 1,7 mm). **La maille compte beaucoup** : la force baisse
quand on l'affine, et elle n'a pas fini de baisser à 3,3 mm. Le même tube de 80 mm dans l'acier et les épaisseurs du longeron de la voiture :

| Tube HSLA 350, 80 mm de côté | Maille 10 mm (celle de la voiture) | Maille 5 mm | La maille de 10 mm est trop forte de |
|---|---|---|---|
| 1,5 mm d'épaisseur | 60,5 kN | 44,9 kN | 35 % |
| 1,9 mm d'épaisseur | 86,0 kN | 67,4 kN | 28 % |

Un longeron de 10 mm de maille est donc nettement trop résistant (de l'ordre de 40 % face à 3,3 mm, où le contrôle a trouvé 42,6 kN pour 1,5 mm),
et les deux longerons prennent 58 % de l'énergie absorbée par les tôles contre le mur (part estimée). L'effet sur la voiture entière est mesuré plus bas (« Convergence »).

### Bilans de chaque choc

| Part de l'énergie de départ, à la fin | Mur | Poteau | Poteau de côté |
|---|---|---|---|
| Énergie de départ (kJ) | 124,3 | 79,5 | 49,5 |
| Tôles déformées (plastique) | 84,1 % | 80,2 % | 78,5 % |
| Sablier (raideur artificielle) | 7,8 % | 5,6 % | 5,0 % |
| Contact et frottement entre tôles | 3,3 % | 1,9 % | 1,1 % |
| Soudures et suspensions | 2,5 % | 9,7 % | 1,6 % |
| Frottement sur l'obstacle et le sol | 1,7 % | 2,2 % | 8,6 % |
| Élastique au moment de l'arrêt | 2,0 % | 3,0 % | 5,3 % |
| **Écart maximal de l'énergie totale** | **0,12 %** | **0,21 %** | **0,06 %** |

Quantité de mouvement : départ + impulsions de l'obstacle, du sol et de la pesanteur, moins l'arrivée calculée noeud par noeud. C'est la seule preuve de ce paragraphe. Reste : mur 0,5 kg m/s pour 17 379 au départ ; poteau 0,1 kg m/s pour 13 903 au départ ; poteau de côté 0,0 kg m/s pour 11 122 au départ.

Partage des impulsions sur 0,255 s. La vitesse du centre de masse du CSV est elle-même tirée de ces impulsions : obstacle + sol = m Δv **par construction**,
l'égalité ne prouve rien. (À part, la course du centre de masse refaite avec les positions de tous les noeuds retombe sur le CSV à 0,1 mm près.)

| | Mur | Poteau | Poteau de côté |
|---|---|---|---|
| Impulsion de l'obstacle (N·s) | 18 631 | 14 577 | 12 417 |
| Poussée du sol sur les pneus, le long de la marche (N·s) | +670 | +491 | −12 |
| m Δv du centre de masse (N·s) | 17 962 | 14 086 | 12 429 |

De face, l'obstacle reçoit 3,5 à 3,7 % de plus que m Δv : les roues tournent encore et poussent la voiture vers l'avant.

L'énergie de départ compte la rotation des quatre roues (3,6 kJ à 50 km/h, 2,3 kJ à 40 km/h, presque rien de côté). Sans les roues, ½ m V² vaut 120,6, 77,2 et 49,4 kJ :
c'est la valeur à prendre pour un corps rigide sans roues. La vidéo affiche la valeur du CSV, roues comprises. Sur le poteau, la force devient un peu négative
(−10 kN) à la fin : la tôle serre le poteau et retient la voiture qui recule. La vidéo l'écrit à côté du chiffre.

L'énergie de sablier regroupe les raideurs artificielles qui empêchent les modes parasites. Elle vaut 5,0 à 7,8 % de
l'énergie de départ ; l'usage est de rester sous 10 %.

### Face aux essais réels

| Grandeur | Mesuré sur de vraies voitures | Calculé | Écart | Source |
|---|---|---|---|---|
| **Mur**, durée de l'impulsion (CFC 18, seuil 5 % du pic des deux côtés) | 94,1 ms (petites), 98,3 ms (moyennes), à 48 km/h | 88,7 ms à 50 km/h | −10 % | Locey 2012, voitures NHTSA |
| Mur, variation de vitesse | 54,2 km/h (moyennes), à 48 km/h ; environ 56,5 à 50 km/h | 52,6 km/h (caisse) | −7 % à vitesse égale | Locey 2012 |
| Mur, pic CFC 60 | 37,9 g (moyennes), à 48 km/h | 26,7 g | **−30 %** | Locey 2012 |
| Mur, pic CFC 60 | 45 à 55 g (Yaris, 56 km/h) | 26,7 g à 50 km/h | **deux fois trop faible** | CCSA 2016, lu sur les courbes |
| Mur, vitesse nulle | 61 à 66 ms (Yaris, 56 km/h) | 75 ms | **+18 %** | CCSA 2016, lu sur les courbes |
| Mur, force maximale | 425 et 535 kN (Yaris, 56 km/h) | 460 kN | dans la plage | CCSA 2016, lu sur les courbes |
| Mur, restitution | 0,12 (déduite de Δv / vitesse d'arrivée − 1, Locey), 0,11 à 0,14 (Yaris), 0,16 et 0,22 (Focus, Accord) | 0,042 (centre de masse) | **trois à cinq fois trop faible** | Locey 2012, CCSA 2016, NCAP-KAR-11-006 et 13-021 |
| Mur, enfoncement final de la face avant | 0,34 à 0,47 m et 0,33 à 0,49 m (Focus, Accord, plus lourdes, 56 km/h) | 0,49 à 0,57 m à 50 km/h | **6 à 16 cm de trop**, avec moins d'énergie | NCAP-KAR-11-006 et 13-021 |
| Mur, montant milieu à montant arrière | 0 et 0 mm (Focus, Accord, 56 km/h) | −28 et −34 mm | **la caisse plie, à tort** | NCAP-KAR-11-006 et 13-021 |
| Mur, montant milieu à essieu arrière | −5 et −8 mm (Focus, Accord, 56 km/h) | −20 et −21 mm | **trois fois trop** | NCAP-KAR-11-006 et 13-021 |
| **Poteau de face**, écrasement à 39 kJ | 0,515 m (Geo Metro 820 kg, reste après le choc) | 0,53 m (en route, après 39 kJ) | +3 %, pas la même grandeur | FHWA-RD-01-047, essai 98F012 |
| Poteau de face, écrasement à 42,5 kJ | Festiva au centre : 0,49 et 0,52 m (capteurs) ou 0,36 et 0,37 m (film, reste) ; Festiva décalée : 0,50 à 0,55 m | 0,53 m (en route) | +2 à +8 % ou **+45 %** au centre selon la mesure : non tranché | FHWA-RD-99-026, tableau 6 |
| Poteau de face, écrasement | 0,75 à 0,85 m pour 99 kJ (VW Rabbit de 1979, rouillée, vidée de ses fluides) | 0,80 m pour 77 kJ | même écrasement avec 22 % d'énergie en moins | FHWA-RD-99-026, tableau 6 |
| Poteau de face, force maximale | 150 à 245 kN (Festiva, Metro), 393 kN (Rabbit) | 471 kN | **+20 %** sur la Rabbit, **le double** sur la Metro | FHWA-RD-01-047 et 99-026 |
| **Poteau de côté**, pic au bas de caisse opposé | 17,5 g à 33,7 ms | 17,8 g à 56 ms | +2 %, 22 ms plus tard | NHTSA CC5803 |
| Poteau de côté, rebond / arrivée, au même capteur | 5,1 / 30,2 km/h = 0,169 | 0,164 | −3 % | NHTSA CC5803 |
| Poteau de côté, enfoncement du bas de caisse | 305 mm | 391 mm | **+28 %** | NHTSA CC5803 |
| Poteau de côté, à mi-porte (0,59 m) | 330 mm | 413 mm | **+25 %** | NHTSA CC5803 |
| Poteau de côté, bas de vitre (0,90 m) | 293 mm | 356 mm | **+22 %** | NHTSA CC5803 |
| Poteau de côté, haut de vitre (1,35 m sur la Jetta, 1,20 m ici) | 101 mm | 202 mm | **+100 %** | NHTSA CC5803 |

Deux réserves sur les poteaux de la FHWA : leur face avant fait 305 mm au lieu de 254 mm ici (un poteau plus étroit entre plus facilement ; le rapport n'a toutefois pas vu de vraie
différence sur la Festiva entre 220 et 305 mm), et les voitures sont plus légères et plus vieilles que la nôtre. Ces essais donnent un ordre de grandeur, ils ne valident pas le clip 12b.

Ce que disent ces écarts, sans les cacher :

- **Mur : la durée et la variation de vitesse sont proches (−10 % et −7 %), le pic est trop bas de 30 à 50 % et le rebond trois fois trop faible.** Le moteur s'arrête à 47 ms ;
  après lui il reste 0,29 m de vide jusqu'à la planche de bord, sans boîtier, batterie ni accessoires pour se tasser. Le reste de la voiture ne reçoit alors que 26 g au plus, au moment où
  une vraie voiture prend 35 à 55 g. Rien n'a été retouché pour rattraper le chiffre : la cible est la mesure, pas notre pic.
- **Poteau de face : écrasement plausible, pic de force trop haut**, parce que notre moteur est un bloc rigide qui tape un poteau rigide.
- **Poteau de côté : flanc trop souple.** L'essai NHTSA CC5803 (Volkswagen Jetta 2012, 1 518 kg, 31,3 km/h, 75°, poteau de 254 mm) enfonce la porte de 330 mm avec 57 kJ ; la
  nôtre s'enfonce de 413 mm avec 49 kJ, ce qui ferait 40 à 50 % de trop à énergie égale. Il manque les sièges, la mousse des portes et les renforts d'une voiture récente.
  La cible est la Jetta.

### Convergence

Choc contre le mur refait avec un pas de temps deux fois plus petit (0,52 µs ; plus aucune masse à ajouter, rien d'autre ne change) :

| Valeur | Pas 1,04 µs | Pas 0,52 µs | Écart |
|---|---|---|---|
| Écrasement maximal (m) | 0,588 | 0,582 | −1,0 % |
| Vitesse nulle après (ms) | 75,0 | 76,6 | +2,1 % |
| Durée de l'impulsion (ms) | 88,7 | 88,3 | −0,5 % |
| Pic CFC 60 (g) | 26,7 | 27,1 | +1,6 % |
| Force maximale (kN) | 460 | 459 | −0,2 % |
| Vitesse de rebond, pointe du capteur (m/s) | 0,72 | 0,60 | −16,9 % |
| Variation de vitesse (m/s) | 14,61 | 14,48 | −0,8 % |
| Part plastique (%) | 84,1 | 85,0 | +1,0 % |
| Sablier (%) | 7,8 | 7,8 | +0,6 % |
| Écart d'énergie maximal (%) | 0,12 | 0,17 |  |

Pour le pas de temps, les grandeurs utiles (écrasement, arrêt, durée, pics, force) bougent de moins de 3 %. Le rebond, petit reste de deux grands nombres,
bouge de 0,12 m/s : c'est lui qui est le moins sûr. Le calcul fin s'arrête à 100 ms après le contact, l'autre à 250 ms.

Même choc avec des mailles de **5 mm au lieu de 10 mm sur l'avant des longerons** (12 000 mailles de plus par longeron, le reste de la voiture inchangé), tous deux au pas de 0,52 µs :

| Valeur | Longerons à 10 mm | Longerons à 5 mm | Écart |
|---|---|---|---|
| Avance maximale de la caisse (m) | 0,582 | 0,620 | **+6,5 %** |
| Course maximale du centre de masse (m) | 0,540 | 0,568 | **+5,2 %** |
| Force moyenne sur les 40 premiers centimètres (kN) | 192 | 165 | **−14 %** |
| Force maximale (kN) | 459 | 503 | +9,5 % |
| Pic CFC 60 (g) | 27,1 à 46 ms | 32,7 à 67 ms | **+21 %** |
| Vitesse nulle après (ms) | 76,6 | 76,8 | +0,3 % |
| Durée de l'impulsion (ms) | 88,3 | 93,9 | +6 % |
| Rebond du centre de masse (m/s) | 0,42 | 0,75 | +78 % |
| Recul du tablier, maximal (m) | 0,063 | 0,080 | +26 % |
| Contact (part de l'énergie) | +1,8 % | −3,2 % | |
| Écart d'énergie maximal (%) | 0,17 | 0,17 | |

L'avant livré est donc **trop fort d'environ 14 % à cause de la maille**, et l'écrasement trop court d'environ 6 %. Le pic et le rebond sont les moins sûrs : avec la maille fine ils
se rapprochent des mesures (38 g et 0,12) sans les atteindre. Réserve : dans l'essai fin le contact entre tôles rend 4 kJ au lieu d'en perdre 2 ; ces 6 kJ peuvent expliquer
jusqu'à 25 mm des 38 mm d'avance en plus. Les vidéos et les CSV livrés gardent la maille de 10 mm. Les mailles de 15 à 20 mm du reste de la caisse n'ont pas été affinées.

## Limites

- **Voiture inventée.** Cotes et masses de la berline du projet, formes et épaisseurs plausibles, pas les plans d'un constructeur. Aucun mannequin,
  aucun siège, aucun airbag. Les volants, sièges, jantes, rétroviseurs et phares de l'image sont un décor qui suit la caisse, sans contact. En 12c, le
  rétroviseur droit passe devant le poteau sans le toucher (6 cm au plus près) ; son pied noir est dessiné.
- **Voir les écarts ci-dessus** : pic contre le mur 30 à 50 % trop bas, rebond contre le mur trois fois trop faible, avant trop enfoncé, porte 25 % trop enfoncée (le bord du toit, deux fois) alors que le choc est moins fort.
- **Arrière de la caisse trop souple** : pli de 3 cm derrière la porte arrière et bord du toit ondulé d'environ 1 cm en 12a, absents des vraies voitures. Voir « À ne pas reproduire ».
- **Longerons en mailles de 10 mm** : trop résistants, avant trop fort d'environ 14 %, écrasement contre le mur trop court d'environ 6 % (mesuré, voir « Convergence »).
- **La tôle plie mais ne se déchire pas, les soudures ne lâchent pas** (sauf si leur tôle ou leur vitre disparaît). Une vraie voiture perd des morceaux.
- **Moteur et roues sont rigides.** Le pic de force sur le poteau de face (moteur contre poteau) en est grossi. Les pneus sont des ressorts, ils ne
  s'écrasent pas et ne se dégonflent pas.
- **Verre simplifié** : seuils de mémoire ; toute la vitre éclate quand trois mailles ont cédé ; la position des miettes sort du calcul, leur rotation et leur
  forme (carrés de 7 mm) sont décoratives. Pour le pare-brise, le calcul dit quelles mailles ont cédé et quand ;
  le tracé fin des fissures, leur largeur et le voile blanc autour sont un dessin posé sur ces mailles. Le reflet du pare-brise est flou et réduit au quart,
  pour laisser voir l'habitacle.
- **Solveur un peu tendre à maille fine** : tubes 7 à 10 % sous la mesure ; à maille grosse, c'est l'inverse. Sablier de 5 à 8 %.
- **Cadrage** : au début de 12a, l'arrière de la voiture est coupé par le bord gauche de l'image et la voiture cache la mire pendant l'approche. Prendre
  la règle de 1 m de la porte, puis la mire dès qu'elle est dégagée. En 12b, le V est caché par la vue de côté (voir « Ce qu'on voit »).
- **Dessin simplifié** : le bord des phares est crénelé (il suit les mailles de la peau), la calandre est faite de bandes noires plates. Ne pas les prendre pour modèle.
- **Approche imposée** : translation à vitesse constante avant le contact, sans freinage ni direction. En latéral les pneus glissent avec un frottement de 0,3.
- **Mur et poteau parfaitement rigides**, sans dégât. Le poteau de face à 40 km/h n'est pas une épreuve officielle.
- À 60 images/s, le pic tombe entre deux images : pour les maxima, `_fin.csv`.
- Seuils du verre, poutre de MacNeal et Harder et filtre SAE J211 (formule des coefficients) : de mémoire, à vérifier. Euro NCAP : lu en extraits seulement.

## Refaire

`sh scripts/choc/tout.sh` depuis la racine (30 à 40 min de carte graphique et 30 min de processeur pour le
pare-brise de 12c, plus l'attente du verrou). Chaque programme
donne sa ligne de commande en tête de fichier : `coques.py` (solveur), `essais.py` (preuves), `peau.py` (carrosserie), `berline.py`
(voiture), `choc.py` (calcul), `analyse.py` (CSV, cartes, maillages), `rendu.py` (Blender), `montage.py` (vidéo),
`scenes.py` (scènes du moteur), `verif.py` (relecture indépendante), `pli_arriere.py` (mesure du pli arrière). `convergence.sh` refait l'essai de maille (4 min de carte
graphique) ; `essais.py tube_longeron` refait les tubes de 80 mm.

## Sources

- Abramowicz et Jones 1984, équations reprises dans Malawat et al., International Journal of Technology 10(5), 2019,
  p. 1042-1055, https://ijtech.eng.ui.ac.id/download/article/2297 (ouvert).
- Anand, Alderliesten, Castro, « Crashworthiness in preliminary design », International Journal of Impact Engineering 188,
  2024, 104946, https://repository.tudelft.nl/file/File_b558bd2a-5504-4166-b797-23a1f535a6fc (ouvert, tableaux 2, A.3 et B).
- Locey et al., « Observations from the NHTSA fleet », Annals of Advances in Automotive Medicine 56, 2012, p. 299-311,
  PMC3503406 (ouvert) : statistiques d'impulsion contre un mur rigide (pics, durées, variations de vitesse) ; durée en CFC 18, seuil à 5 % du pic. Ne donne ni restitution ni décélération moyenne.
- NHTSA, essais NCAP contre un mur à 56,26 km/h (ouverts : longueurs avant et après, relevé C1 à C6, variation de vitesse, ouvertures de porte, photos) : Ford Focus 2012, rapport NCAP-KAR-11-006,
  https://nrd-static.nhtsa.dot.gov/reports/vehdb/v00000/v07400/v07478R001.pdf ; Honda Accord 2013, rapport NCAP-KAR-13-021,
  https://nrd-static.nhtsa.dot.gov/reports/vehdb/v00000/v08000/v08035R001.pdf.
- CCSA / George Mason University, validation du modèle Toyota Yaris 2010, 2016,
  https://www.ccsa.gmu.edu/wp-content/uploads/2016/11/2010-toyota-yaris-coarse-validation-v1.pdf (ouvert, lu sur les courbes).
- FHWA-RD-99-026 (1998), tableau 6 (Rabbit, Festiva), et FHWA-RD-01-047 (Geo Metro, essai 98F012) : essais de voitures contre un poteau rigide
  instrumenté, face avant de 305 mm (ouverts).
- AISI/DOE TRP 0038, avril 2003, https://www1.eere.energy.gov/manufacturing/resources/steel/pdfs/report_trp_0038.pdf
  (ouvert) : aciers à grande vitesse de déformation.
- Cowper-Symonds, acier doux D = 40,4 et q = 5 : PMC6981980 (ouvert).
- NHTSA, essai de conformité FMVSS 214 poteau CC5803 du 2 août 2012 (Volkswagen Jetta S 2012),
  https://static.nhtsa.gov/odi/ctr/2012/TRTR-642357-2012-001.pdf (ouvert) : masse, enfoncements à cinq hauteurs, accélérations.
- Euro NCAP, choc frontal pleine largeur à 50 km/h et choc latéral poteau : pages et protocoles vus en extraits de recherche.
- MacNeal et Harder 1985 (poutre vrillée), Belytschko, Lin et Tsay 1984 (coque), SAE J211 (filtres) : de mémoire, à vérifier.
