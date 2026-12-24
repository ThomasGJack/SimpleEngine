# 11 Lumière dans une pièce

Une pièce de 4,50 × 3,60 m, haute de 2,50 m, une seule fenêtre au sud, caméra fixe. De jour avec une tache de soleil,
puis de nuit avec une lampe et avec deux. Sur la table : une feuille A4 blanche (réflectance 0,80), une charte grise
(0,18), une boule chromée de 16 cm et un cube en terre cuite. Au fond, une mire de 1 m.
Images calculées par Cycles (Blender 5.2.3), en vraies unités : lux, cd/m², lumens. Unités SI, Y vers le haut.
Sert à la phase 121 du moteur (`piece_fenetre` et `salle_lampes`).

| Fichier | Contenu |
|---|---|
| `images/11a_jour_ciel_uniforme` | 13 h, soleil de 80 000 lux, ciel uniforme de 12 783 cd/m². **La comparaison stricte de jour** |
| `images/11a_jour_ciel_physique` | 13 h, soleil et ciel physiques de Blender (équinoxe, latitude 46°) |
| `images/11b_nuit_lampe1` | plafonnier 60 × 60 cm, 3 000 lm, 4 000 K |
| `images/11b_nuit_deux_lampes` | le même et une applique 40 × 20 cm, 800 lm, 2 700 K. **La comparaison stricte de nuit** |
| `videos/11a_journee_soleil.mp4` | le soleil de 7 h à 17 h en 10 s, la tache traverse la pièce |
| `videos/11b_nuit_lampes.mp4` | la lampe 1 puis la lampe 2 s'allument et varient |

Chaque photo existe en `.exr` (linéaire, cd/m², sans débruiteur : c'est elle qui fait foi), en `_photo.png` (même courbe
que le moteur) et en `_srgb.png` (courbe sRGB seule).

## Valeurs à retrouver dans le moteur

Ouvrir la scène `.sescene` du même nom, capturer en 1920 × 1080, comparer à `_photo.png`. L'exposition est déjà réglée
dans la scène, fixe.

**Tous les effets d'affichage doivent être coupés** : halo, étalonnage, vignettage, grain, aberration chromatique, profondeur
de champ et flou de mouvement. Les cinq scènes les coupent une par une, car la qualité « high » allume le vignettage et
« ultra » y ajoute le flou de mouvement. Le mode référence du moteur (`reference_post`) ne coupe pas le vignettage. Laissé à
0,3 / 0,5, il assombrit de 24 % le milieu du bord gauche et donne à lui seul un FLIP de 0,107 à 0,146.

**Trois scènes seulement servent de cible** : `11a_jour_ciel_uniforme`, `11b_nuit_lampe1` et `11b_nuit_deux_lampes`. Tout le
tableau parle d'elles, sauf les bords de la tache : pure géométrie, ils valent aussi pour `11a_journee`. Cette scène et
`11a_jour_ciel_physique` emploient le soleil, le ciel et la brume du moteur : elles ne peuvent pas égaler l'image de Blender
(soleil −2,6 % à 13 h, voile de brume jusqu'à +16 % dans une zone). Leurs images et leurs éclairements servent à comparer
l'allure, jamais à régler la lumière.

| Test | Résultat attendu | Tolérance conseillée |
|---|---|---|
| Image entière contre `_photo.png` (FLIP), trois scènes cibles | au mieux 0,02 environ : le grain de la photo | 0,05 (but de la phase 121), voir ci-dessous |
| Grille 32 × 18 de luminances, `csv/11_zones_32x18.csv`, trois scènes cibles, 32 rebonds | valeurs du CSV | 5 % en médiane, 10 % au pire, sans les zones blanches (voir ci-dessous) |
| Éclairement direct aux 37 points, `csv/11_direct_geometrie.csv` | géométrie pure, sans rebond | 1 % ; 0,03 lux là où il y a moins de 1 lux ; assise (36) à part : bord d'ombre, 1 mm y change 4 % |
| Feuille, jour uniforme : éclairement / luminance | 1 756 lux / 429 cd/m² | 5 % |
| Feuille, nuit, une lampe puis deux | 189,7 puis 211,7 lux ; 36,7 puis 41,3 cd/m² | 3 % |
| Tapis dans la tache, jour uniforme | 56 894 lux, dont 53 781 de soleil direct | 2 % |
| Coin de plafond nord-ouest, jour uniforme | 1 021 lux, 0 en direct | 5 % |
| Sol sous la table, nuit, une lampe | 31,9 lux, 0 en direct | 5 % |
| Part du direct sur la feuille | 14,6 % le jour, ciel uniforme ; 64,4 % la nuit, deux lampes | 1 point |
| Rebonds nécessaires (médiane des 36 points, jour uniforme) | 1 : 38 % ; 2 : 65 % ; 4 : 87 % ; 8 : 98 % ; 16 : 99,9 % | 1 point |
| Rebonds nécessaires (nuit, deux lampes) | 1 : 63 % ; 2 : 78 % ; 4 : 91 % ; 8 : 98,6 % ; 16 : 100 % | 1 point |
| Bords de la tache au sol, toute la journée (équinoxe) | de z = 0,78 à z = −0,16 m ; −0,15 m sur le tapis, haut de 1,2 cm | 2 cm |

**FLIP de 0,05 : une épreuve sévère.** Une lumière fausse de 2 % donne déjà 0,041 à 0,050, de 3 % 0,053 à 0,066, de 5 % 0,075
à 0,094. Tenir 0,05 demande donc une lumière juste à 2 % près environ, bien plus que les 5 % de la grille. Le deuxième
traceur, qui a la matière exacte, est lui-même à 0,042 le jour et 0,040 la nuit. Pour régler la lumière, comparer d'abord les
576 zones, où le grain ne compte plus ; garder le FLIP pour la fin.

**Lire les zones dans une capture.** Le CSV est en cd/m², la capture est un PNG de 8 bits passé par la courbe. Pour chaque pixel :
défaire le codage sRGB puis la courbe ACES, multiplier par 2 000 le jour ou 100 la nuit, prendre la luminance, et seulement après
faire la moyenne de la zone. Laisser de côté les zones où un pixel a un canal à 250 ou plus : la fenêtre et la tache le jour (46
zones), les panneaux la nuit (11 zones avec une lampe, 13 avec deux). Le blanc y est écrasé : lue ainsi, notre propre photo s'y
écarte du CSV jusqu'à 5 % le jour et 77 % la nuit. Dans les autres zones, elle le retrouve à 1,8 % près le jour, 0,03 % la nuit.

**Rebonds.** De jour, sous le ciel uniforme, le direct ne donne que 16 % de la lumière d'un point ordinaire (médiane des 36
points). Avec 2 rebonds, ce point reçoit 65 % de sa lumière (de 35 à 99 % selon l'endroit) ; avec 8, 98 %, mais 93,9 % sous
la fenêtre, le pire. L'image entière, où comptent le dehors et la tache, a 84 % de sa luminance à 2 rebonds et 99 % à 8. Dans
le moteur, le tracé de chemins (« ultra » et référence) en compte 32 : rien à changer. En « high » avec le ray tracing,
chaque pixel suit ses rayons jusqu'au premier rebond et des sondes donnent les suivants (`docs/lumiere.md` du moteur) : aucun
nombre de rebonds à régler, c'est la grille de zones qui dira s'il manque de la lumière.

## Trois points trouvés dans le moteur, à connaître

- **« clear » n'est pas un ciel sans nuage.** Cette météo compte 15 % de nuages (`Weather::cloud_cover`), et aucune n'en a
  moins. Le soleil y perd 4,4 % à toute heure (79 748 lux de face au lieu de 83 381 à 13 h), la lumière diffuse du ciel
  devient plus grise (+14 % de rouge, −4 % de bleu) ; dans la pièce, un point perd 3 % de sa lumière (de 2 à 4 %). Les nuages
  dessinés, eux, sont presque invisibles : 0,1 % du ciel. Remède, écrit dans les deux scènes à ciel physique : un `LivingSky`
  sur l'entité de l'`Environment`, avec `cover` à 0 pour `cumulus`, `stratus`, `cirrus` et `rain`. Écrire les quatre : un
  champ absent reprend sa valeur par défaut (cumulus 0,25, cirrus 0,2).
- **Deux échelles.** Le soleil et le ciel comptent 1 unité = 29 412 cd/m² (`LUX_PER_UNIT`), les lampes 1 unité = 100 cd/m²
  (`CANDELA_PER_UNIT`). Une lampe allumée en plein jour est donc 294 fois trop forte face au soleil. Les scènes livrées ne
  mélangent jamais les deux.
- **Exposition automatique.** Elle ne monte que de 1 EV (`min_ev` = −1). Dans cette pièce il en faudrait 5,2 (ciel
  uniforme) ou 5,6 (ciel physique) le jour, 1,6 puis 1,2 la nuit : de jour, l'image serait presque noire. Les scènes
  fixent donc l'exposition : +3,878 EV le jour, 0 la nuit.

## Fichiers

- `csv/11_points.csv` : 37 points nommés, position, normale, pixel si le point se voit ; éclairement, luminance vers la
  caméra, trois canaux et erreur type, pour 0, 1, 2, 4, 8, 16, 32 et 64 rebonds, par scène et par source seule.
  `fenetre_image_px` : côté du plus grand carré de pixels où lire ce point dans l'image, 5 partout, 3 pour le point 9 au soleil.
- `csv/11_zones_32x18.csv` : luminance et couleur moyennes des 576 zones de l'image, par scène et par nombre de rebonds.
- `csv/11a_journee.csv`, `csv/11b_nuit_lampes.csv` : 600 lignes à 60 Hz, éclairement de tous les points. Dans le premier, tout
  n'est pas mesuré à chaque image : le soleil direct est calculé à chacune, les rebonds sont mesurés toutes les 3 images (3
  minutes solaires) et à chaque image de 0 à 30, 440 à 475 et 570 à 599, le ciel toutes les 15 images. Le reste est relié par
  une courbe douce, avec une moyenne 1-2-3-2-1 sur 5 images contre le bruit. Colonnes `rebonds_mesures` et `ciel_mesure` : 1 =
  mesuré, 0 = interpolé. Bruit d'une mesure : 0,4 % à 13 h, 1 % à 16 h 30 (écart type ; au pire 2,5 % sur la feuille, 6 % sous
  la fenêtre). Erreur de la courbe : 0,25 % en écart type, 2,9 % au pire (sous la fenêtre), en cachant une mesure sur deux.
  `tache_sol_*_m` : centre et bords de la vraie tache au sol, vides aux images sans soleil direct dans la pièce (0 à 5 et 595
  à 599).
- `csv/11_direct_geometrie.csv` : lumière directe aux 37 points, par la géométrie seule.
- `csv/11_ciel_par_heure.csv` : soleil et ciel de Blender, du moteur et de la formule de Nurick, heure par heure. Moteur sans
  nuage, comme dans les scènes ; `*_clear_15pct_nuages_*` : avec « clear » seul ; `*_brume_*` : ciel du moteur avec sa brume.
- `csv/11_etalonnage.csv`, `csv/11_albedos.csv`, `csv/11_modeles_de_matiere.csv` : preuves et différences de modèle.
- `images/11a_rebonds_jour.png`, `11b_rebonds_nuit.png` : les six nombres de rebonds côte à côte, et un `.exr` pour chacun
  (960 × 540, plus de grain : servez-vous plutôt des zones).
- `images/*_traceur_matiere_moteur.exr` : les deux scènes strictes par le deuxième traceur, formules exactes de `brdf.wgsl`.
- `images/11_points_de_mesure.png` : les points numérotés.
- `scenes/11a_*.sescene`, `11b_*.sescene`, `scenes/11_piece.json` : la même scène, au millimètre, faite de `@cube`, de
  `@sphere` et de panneaux. Écrites d'après les composants du moteur, vérifiées par un script, jamais ouvertes dedans.

## Paramètres

- Pièce : 4,50 (x) × 2,50 (y) × 3,60 m (z), origine au centre du sol, +X est, +Z sud. Fenêtre sans vitre : x de −0,70 à
  0,70, y de 0,90 à 2,10, mur de 20 cm, cadre et montant de 5 cm.
- Caméra : (−2,02 ; 1,62 ; −1,58) vers (0,85 ; 0,80 ; 0,70), champ vertical 62°.
- Soleil : jour 80, latitude 46°, 13 h solaires, 42,2° de haut, disque de 0,5°. Ciel uniforme : 80 000 lux de face, teinte
  (1 ; 0,97 ; 0,92). Ciel physique : 85 641 lux de face. Le fond uniforme est le `clear_color` du moteur, (0,32 ; 0,45 ;
  0,62) unité.
- Nuages : aucun, ni dans Blender, ni dans les scènes. `11a_jour_ciel_uniforme` n'a pas d'`Environment` : ni nuage, ni brume,
  et son soleil est exactement celui de l'image, 80 000 lux. `11a_jour_ciel_physique` et `11a_journee` demandent « clear » et
  un ciel vivant à couverture nulle. Le moteur y calcule lui-même le soleil et ignore tout `DirectionalLight` : 83 381 lux à
  13 h.
- Lampes : panneaux qui n'éclairent que d'un côté, L = Φ / (π A) : 2 652,6 et 3 183,1 cd/m². La nuit, la fenêtre est fermée par
  un volet, et la face d'une lampe éteinte est noire, comme dans le moteur.
- Matières : couleur linéaire, rugosité et métal, liste complète dans `11_piece.json`. Couleur de base de la feuille 0,7957
  et de la charte 0,1625, calculées pour renvoyer 0,80 et 0,18 sous un éclairage diffus avec le modèle du moteur.
- Rendu : 32 rebonds, aucun écrêtage, aucun seuil, filtre de pixel d'un pixel de côté. Par pixel : 8 192 échantillons pour le
  soleil, 4 096 pour le ciel uniforme, 2 048 pour le ciel physique, 1 024 et 1 536 pour les lampes ; sur la table,
  jusqu'à 204 800.
- Affichage : 2 000 cd/m² le jour et 100 cd/m² la nuit deviennent 1, puis courbe ACES de Narkowicz et codage sRGB
  (`_photo.png`), ou codage sRGB seul, écrêté à 1 (`_srgb.png`).

## Points de mesure

Éclairement en lux / luminance vers la caméra en cd/m², 32 rebonds.

| N° | Point | Jour, ciel uniforme | Jour, ciel physique | Nuit, une lampe | Nuit, deux lampes |
|---|---|---|---|---|---|
| 1 | `feuille_centre` | 1 756 / 429 | 1 349 / 331 | 189,7 / 36,7 | 211,7 / 41,3 |
| 2 | `charte_grise_centre` | 1 655 / 95,9 | 1 309 / 75,5 | 208,2 / 10,0 | 231,9 / 11,2 |
| 3 | `cube_terre_cuite_dessus` | 1 711 / 152,5 | 1 349 / 125,3 | 175,9 / 16,1 | 197,9 / 18,4 |
| 4 | `plateau_libre` | 1 809 / 244,4 | 1 351 / 187,1 | 146,7 / 19,7 | 166,7 / 22,6 |
| 5 | `sous_la_table_sol` | 1 164 / 113,5 | 712 / 73,4 | 31,9 / 3,7 | 43,2 / 5,0 |
| 6 | `sous_le_plateau` | 566 / 78,8 | 406 / 57,2 | 26,9 / 3,9 | 33,4 / 4,9 |
| 7 | `sol_tache_photo` | 56 119 / 4 753 | 59 299 / 5 115 | 193,3 / 19,2 | 232,2 / 23,5 |
| 8 | `tapis_tache_photo` | 56 894 / 4 625 | 59 705 / 4 836 | 207,2 / 19,8 | 243,8 / 22,4 |
| 9 | `tapis_ombre_montant_photo` | 2 959 / 274,2 | 2 121 / 198,0 | 210,8 / 21,0 | 251,8 / 23,9 |
| 10 | `tapis_tache_midi` | 3 119 / 251,9 | 1 873 / 164,7 | 175,2 / 16,0 | 204,0 / 18,3 |
| 11 | `sol_ouest` | 2 322 / 279,8 | 1 413 / 154,9 | 110,7 / 11,2 | 132,1 / 13,5 |
| 12 | `sol_est` | 1 905 / 189,6 | 1 326 / 134,5 | 155,1 / 15,9 | 194,4 / 19,8 |
| 13 | `sol_sous_fenetre` | 2 124 / 209,9 | 1 666 / 171,0 | 148,2 / 15,1 | 184,0 / 18,7 |
| 14 | `sol_coin_nord_ouest` | 1 305 / 128,8 | 796 / 80,8 | 61,5 / 6,5 | 75,3 / 8,0 |
| 15 | `sol_coin_sud_est` | 953 / 110,7 | 807 / 94,9 | 96,1 / 11,4 | 119,0 / 14,0 |
| 16 | `plafond_centre` | 2 561 / 567 | 2 160 / 472 | 65,3 / 17,1 | 89,0 / 22,2 |
| 17 | `plafond_pres_fenetre` | 5 047 / 1 145 | 4 310 / 978 | 57,1 / 15,6 | 86,9 / 22,2 |
| 18 | `plafond_coin_nord_ouest` | 1 021 / 275,5 | 799 / 215,8 | 34,1 / 9,3 | 46,8 / 12,6 |
| 19 | `plafond_coin_nord_est` | 1 016 / 325 | 860 / 271,0 | 37,2 / 11,3 | 47,1 / 14,4 |
| 20 | `mur_nord_centre` | 2 137 / 466 | 1 718 / 371 | 129,1 / 25,0 | 154,3 / 29,7 |
| 21 | `mur_nord_haut_est` | 1 548 / 373 | 1 274 / 307 | 64,3 / 15,6 | 85,7 / 20,8 |
| 22 | `mur_nord_bas_ouest` | 1 764 / 431 | 1 040 / 264,1 | 66,1 / 17,9 | 77,7 / 21,0 |
| 23 | `mur_ouest_centre` | 2 225 / 425 | 1 637 / 321 | 87,0 / 19,4 | 110,9 / 24,3 |
| 24 | `mur_ouest_pres_fenetre` | 1 518 / 365 | 1 285 / 310 | 72,0 / 17,5 | 97,3 / 23,7 |
| 25 | `mur_est_centre` | 2 566 / 360 | 1 997 / 279,7 | 145,5 / 21,5 | 171,4 / 24,8 |
| 26 | `mur_est_haut` | 1 988 / 283,1 | 1 653 / 233,4 | 106,4 / 15,3 | 141,8 / 19,8 |
| 27 | `mur_est_pres_fenetre` | 1 656 / 254,4 | 1 460 / 222,1 | 109,0 / 17,0 | 158,3 / 23,2 |
| 28 | `mur_sud_ouest_de_fenetre` | 1 679 / 393 | 1 383 / 323 | 71,7 / 16,8 | 87,2 / 20,4 |
| 29 | `mur_sud_est_de_fenetre` | 1 834 / 483 | 1 626 / 431 | 121,6 / 33,8 | 298,4 / 64,6 |
| 30 | `mur_sud_sous_fenetre` | 370 / 79,7 | 333 / 71,9 | 15,3 / 3,4 | 18,3 / 4,1 |
| 31 | `tablette_fenetre` | 69 115 / 14 281 | 63 698 / 12 632 | 131,5 / 34,4 | 160,9 / 41,5 |
| 32 | `etagere_dessus` | 1 129 / 287,6 | 943 / 240,5 | 100,5 / 25,2 | 115,9 / 29,1 |
| 33 | `etagere_interieur` | 1 393 / 373 | 962 / 256,5 | 111,3 / 28,9 | 122,3 / 31,8 |
| 34 | `mire_bande_blanche_0_1dm` | 1 664 / 426 | 1 095 / 283,5 | 101,2 / 27,2 | 115,8 / 31,0 |
| 35 | `mire_bande_blanche_8_9dm` | 2 561 / 629 | 2 015 / 496 | 150,3 / 39,3 | 169,1 / 44,0 |
| 36 | `chaise_assise` | 1 548 / 83,1 | 1 009 / 55,2 | 74,4 / 3,8 | 86,3 / 4,4 |
| 37 | `dehors_sol_soleil` | 94 138 / 4 303 | 66 360 / 2 471 | 0,0 / 0,0 | 0,0 / 0,0 |

Point 9, dans l'ombre du montant : l'ombre pleine n'a que 4 cm de large, avec 2,4 cm de pénombre de chaque côté. Le point est
dans l'ombre pleine, et sa valeur ne change pas à 1 cm près. Mais cette ombre ne fait que 4 à 5 pixels de haut dans l'image :
une moyenne de 5 × 5 pixels y lit 16 à 25 % de trop. Prendre 3 × 3 pixels au plus (écart 1 %).

## Méthode

1. `piece.py` décrit la pièce une seule fois. Cycles, le traceur de contrôle et les `.sescene` lisent cette liste.
2. Chaque source (soleil, ciel uniforme, ciel physique, lampe 1, lampe 2) est rendue seule, puis additionnée : la lumière est
   linéaire. La couleur du soleil se change après coup, canal par canal.
3. Points : un petit luxmètre (une surface mate de réflectance connue) et un rayon tiré depuis la caméra, sans filtre d'image.
4. La matière de Cycles est montée pour renvoyer la lumière comme `brdf.wgsl` : diffus à relief (Oren-Nayar qui garde
   l'énergie), reflet GGX à rebonds multiples, et le diffus privé de ce que le reflet a déjà pris.
5. Vidéo du jour : lumière directe et reflets de la boule calculés à chaque image ; rebonds calculés tous les quarts d'heure
   solaire, lissés sur chaque surface, puis reliés par une courbe douce. Le CSV vient de mesures faites à part, sans lissage, et
   plus serrées (toutes les 3 minutes solaires) : les chiffres affichés dans la vidéo sont ceux du CSV.
6. Vidéo de nuit : somme des deux photos, pondérée par le flux de chaque lampe. Rien d'autre ne bouge, donc aucun scintillement.

Commandes, dans l'ordre, depuis la racine (ligne exacte en tête de chaque fichier de `scripts/11_lumiere/`) : `brdf_moteur.py`,
`piece.py`, `verifier_scenes.py`, `etalonnage.py` (Blender), `ciel.py` (Blender), `ciel_photometrie.py`, `taches.py`, `tout.sh`
(Cycles puis `traceur.py`, 43 min de RTX 5070 Ti), `exploiter.py`, `direct_geometrique.py`, `modeles.py`, `video_nuit.py`,
`video_jour.py`, `scintillement.py`, `verifier_csv.py`. Vidéo du jour seule : `refaire_video_jour.sh`.

## Preuves

| Essai | Attendu | Obtenu | Écart | Source |
|---|---|---|---|---|
| Lampe ponctuelle 800 lm à 0,5, 1, 2 et 4 m | 254,65 à 3,979 lux | 254,66 à 3,979 | +0,004 % | E = Φ / (4π d²) |
| Soleil 80 000 lux, surface mate 0,5, 0 à 80° | 12 732 à 2 211 cd/m² | les mêmes | 0,003 % | L = ρ E cos θ / π |
| Enceinte fermée, réflectance 0,8, 64 rebonds | 500,00 cd/m² | 500,23 | +0,05 % | Lₑ / (1 − ρ), bilan d'énergie |
| Enceinte fermée, réflectance 0,8, 4 rebonds | 368,93 cd/m² | 368,96 | +0,01 % | somme géométrique |
| Ciel uniforme par une fenêtre de 1,4 × 1,2 m, 7 points | 559 à 2 309 lux | 559 à 2 312 | −0,02 à +0,10 % | E = π L F, facteur de forme |
| Plafonnier et applique à 0,5, 1,5 et 2,4 m | 44 à 2 594 lux | les mêmes | 0,003 % | E = π L F, L = Φ / (π A) |
| Direct aux 37 points : soleil | géométrie seule | Cycles, 0 rebond | 0,001 % | `direct_geometrique.py` |
| Direct aux 37 points : ciel uniforme | géométrie seule | Cycles, 0 rebond | 0,08 % ; au pire 0,45 % | idem |
| Direct aux 37 points : lampes 1 et 2 | géométrie seule | Cycles, 0 rebond | 0,01 et 0,03 % ; au pire 0,43 % | idem |
| Réflectance des matières, 0 à 80° | `brdf.wgsl` | matière de Cycles | −0,7 à +0,4 % | `11_albedos.csv` |
| Pièce entière, jour, 36 points | traceur, matière exacte | Cycles | traceur +0,8 % ; au pire +1,2 % | deuxième calcul indépendant |
| Pièce entière, nuit, deux lampes, 36 points | traceur, matière exacte | Cycles | traceur +0,6 % ; au pire +1,2 % | idem |
| Image du jour, 576 zones | traceur, matière exacte | Cycles | traceur +1,1 % ; au pire +2,2 % | idem |
| 32 rebonds contre 64 | égaux | égaux | 0,3 % au pire (bruit) | convergence |
| Deux tirages indépendants, feuille, jour | égaux | 872,2 et 871,8 lux (ciel) | 0,05 % | convergence |
| Bruit d'un pixel sur la feuille | sous 1 % | 0,75 ; 0,88 ; 0,44 ; 0,42 % | tenu | deux moitiés indépendantes |
| Luminance des points contre la photo, `fenetre_image_px` | égales | égales | 0,2 à 0,6 % en médiane ; au pire 3,7 % | `verifier_csv.py` |
| Caméra : point projeté contre pixel rendu | égaux | 0,001 pixel | | `etalonnage.py` |
| Vidéo du jour, image de 13 h contre la photo | égales | moyenne −0,32 % | zones 0,3 % en médiane ; au pire 3,3 % | la vidéo est lissée |
| Scintillement des vidéos décodées, hors panneaux | proche de 0 | 0,28 et 0,17 niveau sur 255 en moyenne | tenu | `scintillement.py` |

Le soleil physique, lui, s'écarte des formules publiées. À 13 h, sans nuage, il donne de face 85 641 lux dans Blender et
83 381 dans le moteur. Deux repères : 97 064 lux avec la formule calculée par Nurick [1], et 93 290 lux avec 127 500 exp(−0,210
m), loi de ciel clair publiée en 1984 [2]. Blender est donc 8 à 12 % en dessous, le moteur 11 à 14 %. Près de l'horizon c'est
l'inverse : à 10,4° de haut, 50 234 lux dans Blender pour 38 339 avec la formule de Nurick. **Ne pas régler le soleil
là-dessus** : Nurick n'a mesuré que l'éclairement global, à Johannesburg (1 715 m d'altitude) ; la part directe vient d'une
formule ajustée, pas d'une mesure. La cause de l'écart n'a pas été cherchée, et rien n'a été retouché.

## Différences de modèle

| Différence | Effet mesuré dans cette pièce |
|---|---|
| Fresnel exact (indice 1,5) au lieu de Schlick (0,04) | éclairement +2,1 % le jour, +1,0 % la nuit ; au pire +5,5 % |
| Principled ordinaire de Blender, « Diffuse Roughness » = rugosité² | −13 % le jour, −9 % la nuit ; au pire −22 % |
| Principled sans relief du diffus (Lambert) | +9,5 % le jour, +1,1 % la nuit ; au pire +40 % |
| Ciel de Blender (diffusion multiple) contre celui du moteur, 13 h | sol dehors 8 114 lux contre 9 108, et 10 960 avec la brume du moteur ; zénith 1 448 cd/m² contre 1 671, et 2 442 |
| Soleil de Blender contre celui du moteur, sans nuage | 85 641 lux contre 83 381 à 13 h (−2,6 %) ; 50 234 contre 52 582 à 7 h (+4,7 %) |
| Voile de brume du moteur dans la pièce (ciel physique seul) | +5 à 14 cd/m² sur tout ; zones +4 % en médiane, +16 % au pire |
| Boules : 256 facettes dans Cycles, 48 × 96 dans `@sphere` | non chiffré, visible au plus sur leur contour |

- Dans Blender 5.2, le Principled assombrit et sature la couleur dès que « Diffuse Roughness » dépasse 0 : 0,80 devient 0,73.
  Une référence faite avec lui serait trop sombre de 13 %. C'est pourquoi la matière a été remontée à part.
- La rugosité 1 donne à la feuille un relief : vue à contre-jour des lampes, elle rend 0,61 E / π au lieu de 0,80 E / π (0,77
  le jour). La charte rend 0,18 E / π le jour et 0,15 la nuit. La formule du moteur donne la même chose. Une vraie feuille de
  papier serait plus proche de 0,80 (de mémoire, à vérifier).
- Les scènes à ciel physique emploient le soleil et le ciel du moteur : elles ne peuvent pas tomber juste contre l'image de
  Blender, et aucun réglage de scène n'y change rien. Restent, à 13 h : le soleil (rouge −9 %, vert −1 %, bleu +4 %, soit −2 %
  de lumière en un point), la brume de « clear » (0,0004 par mètre, sans réglage) mêlée pour 14,8 % au ciel, et son voile
  devant les objets, hors mode référence. Pour mesurer les rebonds, prendre la scène à ciel uniforme, qui n'a rien de tout
  cela.
- Pour refaire les valeurs d'un point avec le soleil du moteur : canal par canal, `source_soleil_80000_lux` × soleil du moteur
  / soleil de 80 000 lux, plus `source_ciel_physique` (`11_points.csv` et `11_ciel_par_heure.csv`).

## Limites

- Images calculées, pas des photos. La pièce est inventée ; dimensions, flux et réflectances sont ordinaires mais choisis.
- Fenêtre sans vitre : une vraie vitre enlève environ 10 à 20 % de la lumière (de mémoire, à vérifier).
- Les photos de Cycles sont 0,5 à 1 % plus sombres que le modèle exact du moteur : les petits défauts de la matière montée dans
  Cycles s'ajoutent à chaque rebond. Pour un écart plus fin que 1 %, prendre les `_traceur_matiere_moteur.exr`.
- Le grain hors de la table est de 3 à 4 % par pixel le jour, 2 % la nuit (médiane des zones, 8 % au pire). Dans une zone de
  60 × 60 pixels il en reste moins de 0,15 %.
- Couleurs en trois canaux, pas en spectre. Le ciel physique est ramené en lux par un seul facteur, 634 lm/W, déduit du spectre
  solaire écrit dans le code de Blender.
- Le jour, les lampes éteintes ont une face blanche ; dans le moteur, un panneau présent mais éteint serait noir. Les scènes de
  jour les remplacent donc par des boîtes blanches.
- Vidéo du jour : ses images sont lissées. Les ombres étroites (derrière les rideaux, le radiateur, le caisson du plafonnier)
  y sont, mais de fins pointillés d'un pixel restent le long des plinthes, du radiateur, des rideaux et de l'étagère ; ils
  scintillent peu (1,2 niveau sur 255 en moyenne au pire pixel). À 13 h, contre la photo : 3,3 % d'écart dans la pire zone
  (bord est de la fenêtre), et 0,15 % des pixels à plus de 10 niveaux sur 255 (moyenne de 5 × 5, hors panneaux). Pour ces
  détails, prendre les photos.
- Même vidéo, panneau : « Tapis » est le point 8, `tapis_tache_photo` (x = 0,30, z = 0,25). Le soleil ne l'atteint que de
  11 h 26 à 13 h 29 : à 11 h 13 il affiche 1 967 lux alors que la tache est déjà sur une autre partie du tapis. Le point n'est pas
  dessiné. Le graphique cache une partie de la tache avant 11 h.
- Même vidéo : une heure dure une seconde, c'est un accéléré. Les rebonds de l'image sont calculés tous les quarts d'heure
  solaire : entre deux, un mur que la tache frôle peut s'écarter du CSV (jusqu'à 14 % à 14 h 38 et 24 % à 7 h 05 au luxmètre).
- Ce n'est pas la pièce du moteur. `piece_fenetre` est réglée à 9 h, champ de 75°, exposition d'origine ; `salle_lampes`
  montre un panneau, un tube, un projecteur et une lampe à fichier IES. Ici : autre pièce, 13 h, champ de 62°, deux panneaux.
  Un bon résultat ici vérifie le calcul de la lumière, pas ces deux scènes ; tube, projecteur et lampe IES ne sont pas
  vérifiés.
- Vidéo de nuit : les allumages en 0,3 s et les variations sont une mise en scène. La couleur des lampes ne change pas quand
  elles baissent. Les 78 premières images (1,3 s) sont noires : la lampe est encore éteinte, la vidéo n'est pas cassée. Le titre
  cache une grande partie du plafonnier ; les photos de nuit le montrent.
- Couleurs de nuit : aucune balance des blancs, ni ici, ni dans le moteur une fois l'étalonnage coupé. Le blanc est celui de
  l'écran (sRGB, 6 500 K) : sous 4 000 K la feuille paraît donc beige orangé, alors qu'un œil ou un appareil réglé la verrait
  blanche.
- Les deux vidéos commencent et finissent par 0,8 s figée (48 images) : l'image n du CSV est l'image n + 47 de la vidéo.
- Les `.sescene` n'ont pas été ouvertes dans le moteur : aucun écart FLIP n'a donc été mesuré ici. Le ciel sans nuage, la
  brume et son voile sont calculés avec ses formules, relues dans `origin/main` le 23 décembre 2026. Si « clear » ou le ciel
  vivant y change, la référence à ciel physique est à revoir : `verifier_scenes.py` le signale. L'effet du `clear_color` la
  nuit, volet fermé, est à regarder.

Sources ouvertes : [1] A. Nurick, *Clear sky solar illuminance using visual band irradiance*, Journal of Energy in Southern
Africa 25(3), 2014, p. 11 à 19, DOI 10.17159/2413-3051/2014/v25i3a2653 (direct 136 700 exp(−0,2302 m) lux) ; Blender,
`intern/sky/source/sky_multiple_scattering.cpp` (spectre du soleil et passage en XYZ) ; SimpleEngine, `brdf.wgsl`, `lamp.rs`,
`environment.rs`, `living_sky.rs`, `nature/mod.rs`, `docs/lumiere.md` (branche `origin/main`). Lu seulement en extrait de
recherche, à vérifier : [2] article de l'IES de juillet 1984, p. 333, `brikbase.org/sites/default/files/ies_027.pdf`, ajusté
sur des mesures du NBS (direct 127 500 exp(−0,210 m) lux par ciel clair). De mémoire, à vérifier : l'ajustement du corps noir
de Kim et al. (2002) pour la couleur des lampes, la courbe ACES de Narkowicz (relue dans le code du moteur), les facteurs de
forme point et rectangle (manuels d'éclairage ; contrôlés ici par le calcul).
