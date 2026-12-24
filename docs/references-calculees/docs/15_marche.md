# 15 Marche, course, virage, escalier

Une personne de 1,755 m filmée de profil par une caméra fixe. Les mouvements viennent de vraies captures
(université Carnegie Mellon, 120 images/s) ; le corps, le décor et l'image sont calculés.
Unités SI, Y vers le haut, 60 images/s, g = 9,81 m/s². Sert aux phases 125 à 127 et 177 du moteur.

| Vidéo | Contenu | Captures CMU | Raccord |
|---|---|---|---|
| `videos/15a_marche.mp4` | départ, marche, arrêt ; un cycle au ralenti ×5 | 13_36, 16_15, 16_34 | oui, deux |
| `videos/15b_course.mp4` | course puis arrêt brusque ; ralenti ×5 | 16_35, 16_36, 16_57 | oui, deux |
| `videos/15c_virage.mp4` | marche, quart de tour à gauche ; ralenti ×4 | 16_17 | non |
| `videos/15d_escalier.mp4` | trois marches, demi-tour, descente ; ralenti ×4 | 14_21 | non |

Chaque vidéo : 0,8 s figée, vitesse réelle, ralenti avec le corps transparent, le squelette, le centre de masse et
la force du sol estimée, puis 0,8 s figée. Un raccord entre deux enregistrements est écrit à l'écran, marqué en
orange sur la frise et par la colonne `raccord` du CSV.

## Valeurs à retrouver dans le moteur

| Test | Résultat attendu | Tolérance conseillée |
|---|---|---|
| 15a marche établie (deux cycles, 1,95 à 3,69 s) | 1,11 m/s, 102 pas/min, foulée 1,31 m | 3 % |
| 15a appui / double appui | 63 % / 29 % du cycle ; publié 60 % / 20 à 24 % à 1,54 m/s | 5 points |
| 15a genou en vol, plus forte flexion | 64° à gauche (2,83 s), 72° à droite (3,40 s) ; publié 60 à 65° [2] | 5° si le clip est rejoué ; de 60 à 72° pour une marche calculée |
| 15a hanche, amplitude d'une marche calculée | viser 40° (valeur publiée [2]) ; la capture seule donne 46 à 47°. Le clip rejoué et la colonne `hanche_flexion` donnent 51 à 52° : c'est trop, ne pas les viser | 40 à 47° |
| 15a départ | debout, déjà en déséquilibre (0,09 m/s) ; 0,5 m/s au premier pas (0,81 s) | 0,1 s |
| 15a arrêt | de 1,1 à 0,2 m/s entre 5,0 et 6,1 s, en deux pas | 0,1 s |
| 15b course (0 à 1,55 s) | 2,75 m/s, 149 pas/min, foulée 2,26 m, appui 31 % du cycle (moyennes de deux coureurs) | 3 % ; 3 points pour l'appui |
| Clip `course` du glb (boucle) | sol à 2,70 m/s, foulée 2,11 m, 153 pas/min : un autre cycle que la vidéo ; `natural_speed` 2,74 m/s | 3 % |
| Clip `marche` du glb (boucle) | sol à 1,11 m/s, foulée 1,30 m, 103 pas/min ; `natural_speed` 1,09 m/s | 3 % |
| 15b pic de force du sol (estimé) | 2,4 à 2,7 fois le poids ; publié 2,0 à 2,9 [5] | 0,3 |
| 15b force verticale moyenne sur un pas (colonne du CSV) | 0,98 fois le poids de 0,34 à 0,74 s, pour 0,99 attendu ; 0 en vol | 3 % |
| 15b vol entre deux appuis | 0,15 à 0,16 s ; celui du second raccord (1,79 à 1,93 s) ne dure que 0,13 s, ne pas le viser | 0,02 s |
| 15b genou en vol, plus forte flexion | 104 à 106° jusqu'à 0,87 s (premier coureur), 91 et 93° à 1,28 et 1,65 s (second) ; publié 90° [8] | 5° si le clip est rejoué ; de 90 à 106° pour une course calculée |
| 15b arrêt, à partir de la fin du raccord (1,97 à 3,22 s) | de 2,64 à 0,2 m/s en 1,25 s et 1,60 m, quatre appuis (le premier posé à 1,93 s) | 5 % |
| 15c virage | bassin tourné de 91° entre 1,8 et 3,0 s, dont 81° entre 2,0 et 2,8 s ; 200°/s au plus (2,4 s) | 10 % |
| 15c vitesse | 1,0 m/s en moyenne avant 1,6 s, 0,55 m/s au plus bas (2,5 s), 0,9 m/s en moyenne après 3,2 s | 10 % |
| 15d montée du centre de masse | 0,62 m : hauteur moyenne de 4,6 à 5,8 s (palier) moins celle de 0 à 0,5 s (sol) | 3 % |
| 15d genou en vol, plus forte flexion | 107° à gauche (2,90 s), 102° à droite (2,10 s) ; pas comparé à une valeur publiée | 5° |
| 15d vitesse horizontale moyenne | 0,31 m/s en montée (1,33 à 4,12 s), 0,30 m/s en descente (6,75 à 8,89 s) | 5 % |
| 15d réception en descente | 1,57 fois le poids à 8,45 s, somme des deux pieds (double appui) | 0,3 |
| Toutes : force verticale moyenne sur un cycle régulier | poids du corps (loi de Newton, pas une mesure). Cycle irrégulier : 1 + variation de vitesse verticale / (g × durée), de 0,98 à 1,06 en 15d | 3 % |
| Toutes : pied en appui | la zone de semelle qui touche ne glisse pas (2 à 3 mm/s en moyenne ici, 7 mm au plus sur un appui) ; la cheville et les orteils bougent, le pied roule | 1 cm par appui |

Ne pas prendre comme cible :

- Le genou d'une jambe en appui (18° à la pose, 24° à la mise en charge en 15a) ni les genoux d'une personne debout
  (19 à 34° ici). Incertitude : 10° au moins, voir les limites. Seule la plus forte flexion en vol est sûre à 5°, pas le
  reste du vol.
- La cheville (`cheville_dorsiflexion`) : pas comparée à la capture, et trop pliée puisque les genoux le sont : jusqu'à 34° debout en
  15a, 40° en 15d. Le moteur s'arrête à 20° (`crates/anim/src/anatomy.rs`), et à 17° pour la hanche en arrière (ici 16 à 21°
  en 15a, 15b et 15c).
- La chute du centre de masse entre deux appuis de 15b : -8,4 à -8,9 m/s² au lieu de -9,81. Le moteur doit garder 9,81. En
  course, la force du CSV et sa colonne `cm_vy` ne s'accordent donc pas image par image, seulement sur un pas entier.
- La force d'un seul pied au double appui, et le point où elle s'applique : ni l'un ni l'autre n'est calculé.
- En 15d, la place des pieds sur les marches, et donc les colonnes `talon`, `milieu` et `avant` : les pieds y sont bien
  moins engagés que d'habitude, et la place des marches est estimée (voir les limites).
- Le contact d'une chaussure contre l'autre : elles se rentrent dedans de 12 à 26 mm par moments, dans les quatre clips.
- La vitesse à un instant donné et la force pendant un raccord : 0,88 à 1,48 s et 4,26 à 4,72 s en 15a ; 0,93 à 1,14 s et 1,76 à 1,97 s
  en 15b. En 15a, le passage de 0,5 à 1,1 m/s se fait entre deux personnes : seul le premier pas du départ est vrai.
- Le clip `repos` du glb : une pose fabriquée (genoux à 3°), pour avoir un personnage debout normal.

## Fichiers

- `csv/15x_*_etats.csv` : 60 Hz, centre de masse, vitesse, angles, appuis, force estimée, capture d'origine et son temps.
  - `genou_flexion`, `hanche_flexion` : le corps affiché. `genou_capture`, `hanche_capture` : le squelette de la capture,
    avant report ; vides pendant un raccord. `genou_capture` sous 0,001 : le genou du squelette CMU est en butée, la vraie
    valeur manque (15c à 2,67 s ; 15d à droite, 39 images entre 1,13 et 3,33 s, à gauche de 7,43 à 7,90 s).
  - `pied_G_appui`, `pied_D_appui` : le pied porte, mêmes instants que `_pas.csv` (sauf l'appui déjà commencé à t = 0, qui n'a
    pas de ligne dans `_pas.csv`). `talon`, `milieu`, `avant` : zones de
    la semelle à moins de 5 mm du sol ou de la marche (en 15d, de 7,72 à 8,59 s, le pied gauche ne porte que par le milieu).
  - `force_*` : une seule force, la somme des deux pieds. Son partage entre les pieds et son point d'application ne sont
    pas calculés. 0 en vol, avec l'impulsion du vol rendue aux appuis voisins (Méthode, 5). Vide si `force_fiable` vaut 0,
    c'est-à-dire de 0,80 à 1,55 s et de 4,18 à 4,78 s en 15a, de 0,88 à 1,18 s et de 1,70 à 2,10 s en 15b. 15c et 15d n'ont
    aucun trou.
- `csv/15x_*_articulations.csv` : 60 Hz, une ligne par os (22 os), position et quaternion dans le monde, nom du nœud dans le
  glb (`noeud_glb`). Le quaternion part de la pose de liaison du glb (bras en A, regard -Z), pas du clip `repos` : c'est la
  rotation de « matrice monde du nœud × inverseBindMatrices ».
- `csv/15x_*_pas.csv` : une ligne par pose de pied (longueur de pas et de foulée, cadence, appui, double appui, vol).
- `csv/15b_course_fin.csv` : la course à 120 Hz. `csv/15_preuves.csv` : tous les essais ci-dessous ; la colonne `nature`
  sépare la comparaison à une valeur extérieure du simple contrôle du calcul.
- `scenes/15_personnage.glb` : corps habillé, tourné vers -Z, squelette de 52 os, sept clips à 60 images/s : `repos`, `marche`,
  `course` (boucles d'un cycle, sur place), `depart_marche_arret`, `course_arret`, `virage_gauche`, `escalier`
  (déplacement porté par l'os `bassin`, départ vers -Z). `scenes/15_reglages.json` : vitesses, durées, noms d'os, escalier.
- `scenes/15a_marche.sescene` à `15d_escalier.sescene` : caméra, règle, jalon, marches et clip, comme dans les vidéos (écrites
  d'après les composants du moteur, jamais ouvertes dedans). Le sol et les marches ont une collision de la taille du cube
  dessiné : `half_extents` 0,5, que le moteur multiplie par l'échelle. Le personnage y est tourné de -90° autour de Y (+90° en
  15c) : il suit le même chemin que dans la vidéo et les CSV. Copier `15_personnage.glb` dans le dossier d'assets.
- `scenes/15d_escalier.glb` : les trois marches et le palier. `commun/humain/` : le même corps en sommets par
  image, mais tourné vers +Z, sa gauche en +X (l'inverse du glb).

Sens du personnage, à lire avant de brancher le glb sur le moteur : il regarde -Z, comme les modèles du moteur (`cohue.rs`,
`foot_ik.rs`, `allure.rs`, `joints.rs`, `active_ragdoll.rs`, relus sur `origin/main`, d6f515fe). Le squelette, la peau et les clips sont
tournés, pas seulement un nœud. Moteur non lancé : ce qui suit vient de ses formules refaites en Python.

- Clips longs : ils partent vers -Z. Dans une autre scène que les nôtres, tourner l'entité du champ `lacet_de_l_entite_deg` de
  `15_reglages.json` pour retrouver le chemin de la vidéo.
- Noms : 15 os portent les noms du moteur (`bassin`, `torse`, `tete`, `cuisse.G`...), les autres gardent `mixamorig:`. Avec 15 noms
  Mixamo, le ragdoll ne trouve ni le bassin, ni le torse, ni les pieds, et `retarget.rs` ajoute un demi-tour.
- Attention aux côtés : dans les modèles du moteur, « .G » est le côté +X, donc la droite du personnage. Sa jambe gauche est
  `cuisse.D`. Dans les CSV, G et D sont la vraie gauche et la vraie droite ; `noeud_glb` fait le lien.
- `natural_speed` donne 1,09 m/s pour `marche` (sol à 1,11) et 2,74 pour `course` (sol à 2,70).
- `read_joints` compte les angles depuis le repos des nœuds, ici la pose debout du clip `repos`. Hanches, genoux et coudes plient
  dans le bon sens. Des angles sortent quand même des limites du moteur : le pied tourne par rapport au tibia (12 à 16° dans les
  boucles, 29° en 15a, 27° en 15c, 44° en 15d, 0° permis), il se relève jusqu'à 36° en 15d (20° permis), la hanche dépasse de 5° au
  plus, l'avant-bras droit de 32° en course.
- Un virage à l'intérieur d'un clip (15c, demi-tour de 15d) est porté par le bassin, pas par l'entité. `foot_ik.rs` prend l'avant de
  l'entité : après le virage il pousserait les genoux du mauvais côté. Et il cherche les appuis à la hauteur de l'entité, pas sur les
  marches. Le couper pour ces deux clips, où les pieds sont déjà posés.

## Paramètres

- Corps : 1,755 m, 81,2 l, masse supposée 80 kg, jambe 0,923 m de la hanche au sol, semelle comprise.
- Masses et centres des segments : de Leva (1996), table des hommes.
- Escalier : hauteurs 20,4 / 19,1 / 22,3 cm, giron 24,2 cm, déduits des appuis (± 1 cm en hauteur, ± 3 cm en giron ;
  premier nez de marche : de 4,3 cm plus près du départ à 2,3 cm plus loin).
- Angles : hanche, flexion positive, cuisse par rapport au bassin ; genou, 0° jambe tendue ; cheville, dorsale
  positive, 0° pied à angle droit. `bassin_cap` : 0° vers +Z, 90° vers +X.
- Filtres (Butterworth, aller et retour) : marche 10 Hz, pieds 12 Hz ; course 15 et 20 Hz ; virage 7 et 10 Hz ;
  escalier 8 et 10 Hz. Force : 6 Hz en marche, 10 Hz en course.
- Échelle CMU : 1 unité = 2,54 / 0,45 cm. Sujets plus grands ramenés au corps : 13_36 × 0,94 et 14_21 × 0,97.

## Méthode

1. La capture donne la rotation de chaque segment et la position des hanches et des chevilles. Les rotations sont
   reportées sur le squelette Mixamo ; les genoux sont recalculés (deux os, longueurs constantes).
2. Les appuis sont détectés par la vitesse et la hauteur du talon et de l'avant du pied. Pendant un appui, la zone de
   semelle qui touche le sol ne bouge plus : le pied roule sur la vraie semelle du maillage.
3. Si la jambe est trop courte pour atteindre un appui, le bassin est abaissé (3,6 mm au plus en 15a, 1,4 mm en 15c,
   8,9 mm en 15d, 14 mm en 15b). En vol, le pied est ramené vers la hanche (8 mm au plus en 15b).
4. Raccords : fondu des rotations et des vitesses, de 0,61 et 0,46 s en 15a, de 0,21 s deux fois en 15b, à
   l'instant où les deux poses se ressemblent le plus. Le second de 15b est placé pendant un vol, là où les deux coureurs
   ont la même vitesse (2,8 à 2,9 m/s).
5. Force du sol : F = m (a + g) sur le centre de masse des 14 segments. C'est une estimation, pas une mesure. En course
   (`dynamique.force_appuis`), elle vaut 0 quand aucun pied ne touche, et l'impulsion trouvée pendant le vol est rendue par moitiés
   à l'appui d'avant et à celui d'après. Chaque appui est la somme de cinq sinus (10 Hz au plus), nulle à la pose et au
   décollage, la plus proche de m (a + g) qui ait la bonne impulsion. Un vol coupé par un raccord ou par le début du clip compte
   comme la moyenne des autres. 15a, 15c et 15d n'ont aucun vol : force inchangée, moyenne de 0,998 à 1,000 poids.
   `portee_raccord.py` mesure ce qu'un raccord change : 0,14 poids au plus hors des cellules vides (15b, 1,67 s).
6. 15b : à la fin, le sujet joint les pieds. Chaque pied est posé 1,2 cm plus à l'extérieur pour que les chaussures, plus
   larges que ses pieds, ne se croisent plus (`chaussures.py` : 13 mm au plus, une image à 1,30 s).

Commandes, dans l'ordre, depuis la racine (ligne exacte en tête de chaque fichier de `scripts/marche/`) : `corps.py`
(corps, Blender), `boucles.py`, `clips.py`, `tableaux.py`, `preuves.py`, `repos.py`, `exporter.py` (Blender),
`scenes_moteur.py`, `verifier.py`, `tranche.sh` (images, environ 35 min de RTX 5070 Ti), `montage.py`.
`sens_moteur.py` fixe le sens et les noms d'os du glb, et dit pourquoi. `pied_marche.py` mesure la part de semelle posée sur
chaque marche et la place possible du premier nez.
`retouche.py` a corrigé les étiquettes de 15a, 15c et 15d sans refaire leurs images. Les 599 images de 15b et une partie des
autres ont été calculées sur le processeur (`rendu.py --proc`, mêmes réglages) : pas de saut visible entre les deux.

## Preuves

Comparaisons à une valeur qui ne vient pas de ce calcul :

| Essai | Attendu | Obtenu | Écart | Source |
|---|---|---|---|---|
| Pic de force livrée, course à 2,75 m/s | 2,0 à 2,9 poids | 2,40 à 2,67 | dedans | [5] |
| Pic de m (a + g), avant la mise à 0 en vol, contre celui déduit des durées seules (π/2 × durée du pas / durée d'appui) | 2,55 poids | 2,56 | +1 % | poids × durée du pas = impulsion d'un appui, en demi-sinus ; sans centre de masse ni filtre |
| Pic de force, marche à 1,1 m/s | 1,0 à 1,5 poids | 1,28 | dedans | [5] |
| Appui en marche | 60 % | 63,1 % | +3,1 points | [1] [2] |
| Double appui en marche | 20 à 24 % | 28,7 % | +4,7 points | [1] |
| Appui en course | 31 % | 31,0 % | 0 point | [6] |
| Longueur de pas / cadence, marche | 0,0065 m par pas/min | 0,0064 | -2 % | [7] |
| Genou en vol, marche | 60 à 65° | 67,8° | +2,8° sur la borne haute | [2] |
| Genou en vol, course | 90° | 97° | +7° | [8] |
| Froude, marche et course | moins de 0,5 ; plus de 0,5 | 0,14 ; 0,83 | dedans | [4] |

Contrôles du calcul : ils montrent que le programme fait ce qu'il dit, pas que la force ou le mouvement sont justes.

| Essai | Attendu | Obtenu | Écart | Pourquoi ce n'est pas une preuve |
|---|---|---|---|---|
| Force verticale moyenne, marche, un cycle | 1 poids | 1,000 | moins de 0,1 % | vrai par construction : F = m (a + g) |
| Force verticale moyenne, colonne livrée de 15b, un pas (0,35 à 0,75 s) | 0,996 poids | 0,982 | -1,4 % | réglé : l'impulsion du vol est rendue aux appuis |
| Même essai, 37 fenêtres de 0,40 s en course | 0,92 à 1,05 poids selon la fenêtre | 0,973 pour 1,012 au pire (0,47 s) | -3,8 % ; -0,1 % en moyenne | idem ; une fenêtre qui coupe un vol voit la chute trop lente |
| Pic de force livrée contre le pic déduit des durées | 2,55 | 2,51 | -1 % | l'impulsion est réglée : ne juge que la forme |
| Pic retrouvé sur une force connue, en demi-sinus ; à deux bosses | 2,52 ; 2,26 | 2,39 ; 2,16 | -5 % | essai du calcul, avec un centre de masse qui oscille 20 % trop peu comme en 15b ; 0 et -1 % s'il est exact |
| Impulsion de m (a + g) et quantité de mouvement, tout le clip | égales | égales | 0,000 % | vrai par construction |
| Pas de temps doublé, pic de force livrée en course | 2,47 | 2,46 | -0,5 % | convergence |
| Articulations du glb dans sa scène contre les CSV | 0 | 0,010 mm et 0,001° au plus | | même mouvement, relu par `verifier.py` |
| Montée du centre de masse, escalier | 0,618 m | 0,624 m | +6 mm | palier déduit de la même capture |
| Glissement moyen de la semelle en appui | 0 | 1,6 à 2,8 mm/s | capture brute : 73 à 142 | pied tenu immobile par le calcul |
| Semelle sous le sol ou dans une marche | 0 | 0,0 mm aux points de la semelle ; en descente (15d, 7,7 à 8,6 s), le bord de la marche entre de 3 mm au plus entre deux points | capture brute : 17 à 24 mm | pied posé sur le sol par le calcul |

Hors tolérance, à connaître :

- Double appui 28,7 % pour 20 à 24 % publiés [1], juste dans les 5 points. Deux causes : la marche est lente (1,11 m/s
  contre 1,54 chez Murray [3]), et la détection garde le pied au sol un peu longtemps : un simple seuil de 0,5 m/s sur la
  capture brute donne 55 à 62 % d'appui au lieu de 63 %.
- Genou à la mise en charge 24° pour 15 à 18° [2] : le squelette de la capture garde les genoux trop pliés (limites).
- Pieds sur les marches, 15d, part de la semelle posée, au milieu de l'appui. Valeurs publiées pour de jeunes adultes, marches
  de 20 cm de haut et 25 cm de giron [9] ; notre personne est à deux écarts types et demi à cinq en dessous :

  | Appui | 15d | Publié, à la pose (écart type) | Dans le vide, en 15d |
  |---|---|---|---|
  | montée, marche 1 ; marche 2 | 33 % ; 38 % | 65 à 71 % (10) | talon, 19 ; 18 cm |
  | descente, marche 2 ; marche 1 | 62 % ; 44 % | 79 à 83 % (7) | avant du pied, 11 ; 16 cm |

- Amplitude de hanche 51 à 52° pour 40° [2]. La capture seule donne 46 à 47° ; le report sur notre corps ajoute 5° :
  à la fin de l'appui le genou y est plus tendu, donc la cuisse part plus en arrière (-18 à -20° au lieu de -13 à -14°).
  Ce n'est pas le bassin : il ne bascule que de -2,8 à +2,3°.
- Accélération en vol, course : -8,4 à -8,9 m/s² au lieu de -9,81 (12 %). C'est le centre de masse calculé qui retombe trop
  lentement, pas le filtre (limites).
- L'escalier est raide : 2 hauteurs + giron = 0,65 m en moyenne, pour 0,60 à 0,64 (Blondel, de mémoire, à vérifier).

Sources ouvertes : [1] D. Thompson, University of Oklahoma HSC, *Conventions for naming parts of the gait cycle* ;
[2] AAPM&R, *Biomechanics of normal gait*, tableaux 1 et 2, d'après Perry et Burnfield (2010) ; [3] Murray (1964), cité
par Thompson, page *Stride analysis* : 117 pas/min (60 à 132), pas de 79 cm ; [4] Wikipedia, *Transition from walking
to running* (Hreljac 1995, Kram 1997) ; [9] Francksen et al. (2020), *Negotiating stairs with an inconsistent riser*,
Applied Ergonomics 87, 103131, version acceptée, tableau S1 ; de Leva (1996), table relue dans les cahiers BMC de M. Duarte.
Lues seulement en résumé dans un résultat de recherche : [5] Nilsson et Thorstensson (1989) ; [6] Mann et Hagy (1980) ;
[7] Sekiya et Nagasaki (1998), Rota et al. ; [8] Grimshaw et al., *Instant Notes, Sport and Exercise Biomechanics*, E2.
Winter n'a pas pu être ouvert et n'est pas cité.

## Limites

- Force du sol : estimée depuis le mouvement, pour une masse supposée de 80 kg. Cellules vides près des raccords. Pied au sol,
  compter 0,3 poids d'incertitude, et davantage dans les 0,03 s qui suivent la pose ou précèdent le décollage.
- Force en course : en vol, m (a + g) vaut encore 0,2 poids en moyenne au lieu de 0. Le filtre n'y est pour rien : à 30 Hz au lieu
  de 10, il reste 0,18. C'est donc le centre de masse calculé (squelette de la capture, report sur notre corps, masses de table)
  qui oscille trop peu. La colonne livrée corrige la moyenne, pas cette cause : son pic est sans doute quelques pour cent trop bas
  (5 % sur une force connue). Le pic dépend aussi du filtre : 2,50 à 6 Hz, 2,64 à 12 Hz, 3,07 à 15 Hz. La moyenne n'en dépend pas.
- Genoux en appui trop pliés. Deux causes qui s'ajoutent. Debout, le sujet a vraiment les genoux relâchés (environ 13°).
  Le squelette CMU en ajoute 6 à 12° : sa jambe la plus tendue en marche garde 12 à 16°. Le report sur notre corps change
  encore cet angle. Écart moyen entre le corps et la capture, pied en appui, à gauche et à droite : 7,5 et 5,7° en 15a, 4,4 et
  4,4° en 15b, 7,9 et 6,6° en 15c, 6,0 et 2,7° en 15d ; au plus 21° hors 15d. Dans
  15d, à gauche, 28° à 7,9 s, mais la capture y est en butée à 0° : le vrai écart est inconnu, sans doute plus petit.
  Les colonnes `genou_capture` donnent la valeur d'avant report. Le bassin n'a pas été abaissé pour les égaler : la marche
  serait plus accroupie encore que la vraie.
- Genou en vol : la plus forte flexion suit la capture à 2° près pour les valeurs à retrouver, à 5° près ailleurs (la moins
  bonne : premier pas de 15a, 41° au lieu de 46°). À moins de 0,1 s d'une pose ou d'un décollage, l'écart monte à 11 à 21° selon le
  clip. Dans la descente de 15d, le genou gauche reste plus plié que celui de la capture pendant toute la fin de son vol, de 7,2 à
  7,7 s (jusqu'à 26°, capture en butée).
- Chaussures : plus larges que les pieds des sujets, elles entrent l'une dans l'autre quand les pieds se croisent. Au
  plus 12 mm en 15a (3,48 s), 13 mm en 15b (1,30 s), 20 mm en 15c (3,07 s), 26 mm en 15d (à 2,75 s dans la montée et à 4,98 s
  dans le demi-tour ; 16 mm au départ). Invisible de profil. Si le moteur calcule un contact pied contre pied, il écartera
  les pieds à ces instants : ce ne sera pas une faute du moteur.
- La flèche de force des vidéos part du milieu de la zone qui touche ; au double appui, du milieu entre les deux pieds. Elle
  saute donc à chaque pose et à chaque décollage : de 21 à 25 cm dans le ralenti de 15a, jusqu'à 27 cm en 15b, 18 cm en 15c et
  15d. En vrai, le point d'appui glisse d'un pied à l'autre. Seules la longueur et la direction de la flèche viennent du calcul,
  et elles ne sautent pas (15a, aux mêmes instants : 0,06 poids au plus en 1/120 s). Défaut de dessin, laissé tel quel.
- 15a et 15b sont faites de trois enregistrements chacune : le départ, la course et l'arrêt sont vrais, leur
  enchaînement ne l'est pas. En 15b, l'arrêt vient d'un coureur arrivé à 3,2 m/s et déjà retombé à 2,9 m/s : le fondu se
  fait à cette vitesse, en l'air. En 15a, le sujet du départ (13) n'est pas celui de la marche (16) et il partait vers un
  escalier de côté : seul son premier pas est gardé, et la prise de vitesse de 0,9 à 1,5 s vient du fondu.
- Escalier, 15d : CMU ne décrit pas celui du laboratoire. La place et la profondeur des marches sont les valeurs les moins
  sûres. Le calcul met le premier nez là où les semelles rentrent le moins dans les marches, donc plutôt loin. Il pourrait être
  jusqu'à 4,3 cm plus près du départ : au-delà, le talon posé au sol après la descente serait dans la marche.
- Pieds peu engagés sur les marches (tableau plus haut) : possible, mais peu courant. Avec le nez le plus proche, la marche 1
  porterait 48 % de la semelle en montée et 59 % en descente : plus de la moitié de l'écart avec [9] resterait. Il vient donc
  surtout de la capture ou de son report, pas de la place des marches. En montée, sur les marches 1 et 2, la cheville est
  11 à 12 cm avant le nez : un rayon tiré vers le bas depuis elle touche la marche du dessous. Prendre l'avant du pied.
- Décoratif : doigts, 20 % du mouvement du bras donné à la clavicule, moitié de la flexion du poignet, bras écartés
  de 6° pour ne pas toucher un corps plus large que le sujet, visage immobile, vêtements collés au corps (peau
  linéaire à 4 os, pas de tissu simulé).
- T-shirt : le logo d'origine est effacé et la peau cachée dessous est retirée, dans les vidéos et le glb. Le corps de
  `commun/humain/` a gardé le logo.
- Pas de flou de bougé : chaque image est nette. Le demi-tour sur le palier (15d) pivote sur un pied, comme capté : la base des
  orteils y bouge de 10 cm à l'horizontale (4,7 à 6,8 s), contre 6 cm au plus dans les autres appuis de 15d (en 15a, 15b et 15c, de 7 à 9 cm
  quand le pied roule sur la pointe).

Mouvements : « The data used in this project was obtained from mocap.cs.cmu.edu. The database was created with
funding from NSF EIA-0196217. » Corps, textures et vêtements : MakeHuman / MPFB, CC0.
