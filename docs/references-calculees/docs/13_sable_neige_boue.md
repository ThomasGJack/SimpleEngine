# 13 Sable, neige et boue

Un tas qui s'écroule, un pas de marcheur, une roue qui roule puis s'arrête : trois bacs identiques, trois matières, mêmes
sollicitations. Tout est calculé en 3D par la méthode des points matériels. Unités SI, Y vers le haut, 60 images/s,
g = 9,81 m/s². Sert à la phase 176 (sable, neige et boue).

## À lire avant de régler le moteur

Plusieurs valeurs de ce calcul sont loin des mesures. Le moteur ne doit pas les copier toutes.

**Ce que le moteur peut viser :**

- les valeurs publiées ou exactes, plutôt que celles du calcul : angle d'un tas de sable de 34°, pente où une couche se met à couler
  (34°), étalement d'une colonne de sable, pression de la neige tassée, coulée et affaissement de la boue, portance de la boue (tableaux
  « Essais de boue » et « Preuves ») ;
- dans les clips, avec la tolérance du tableau « Cibles des clips » : l'étalement du tas de sable et la neige qui tient debout (13a), les
  forces du sol sur le pied dans le sable et la neige avec la même jambe (13b), l'allure des mouvements ;
- ce qui est toujours vrai : masse constante, charge portée égale à la charge posée.

**Ce que le moteur ne doit pas viser :**

- **Sable** : le tas calculé s'arrête à 30° au lieu de 34°. Sous une plaque, cette loi résiste 1,4 à 4,7 fois plus que le sable mesuré par
  Bekker, à matière égale ; l'enfoncement du pied, celui de la roue et sa résistance ne sont que des ordres de grandeur. Fait plus glissant, comme des billes de verre,
  le tas finit 22 à 35 % trop bas.
- **Neige** : juste seulement une fois tassée entre 461 et 570 kg/m³. En dessous, 50 % trop dure ; au-dessus, 2 à 5 fois trop
  molle. Sous une plaque enfoncée de 5 cm, 3 fois plus dure que les neiges mesurées. Les enfoncements du pied et de la roue
  ne sont donc pas des cibles.
- **Boue** : rien dans 13a, 13b ni 13c. Le pied et la roue touchent le fond du bac, la coulée calculée est 10 à 30 % trop lente, l'affaissement
  16 à 29 % trop fort, et près d'un tiers du travail est perdu par le calcul. Le seuil et la consistance ne sont pas vérifiés à la source.

## Les vidéos

| Vidéo | Contenu | Durée du clip | Ralenti |
|---|---|---|---|
| `videos/13a_tas_qui_s_ecroule.mp4` | cylindres de 20 cm de haut et 20 cm de large, lâchés d'un coup | 1,0 s | ×4 jusqu'à 0,7 s |
| `videos/13b_pas_dans_sable_neige_boue.mp4` | un pas d'une personne de 80 kg, couche de 10 cm sur fond dur | 1,1 s | ×3 |
| `videos/13c_roue_dans_sable_neige_boue.mp4` | roue de 64 cm, 205 mm de large, 3 300 N, tirée à 1,2 m/s puis arrêtée, couche de 15 cm | 1,5 s | ×2 |

Chaque vidéo : 0,8 s figée, vitesse réelle, ralenti, 0,8 s figée. Une règle de 1 m est dans le champ. De gauche à droite :
sable, neige, boue. Dans 13c, le sable et la neige sont calculés sur la moitié droite, la moitié gauche est leur reflet ; la boue est
calculée sur toute la largeur.

## Valeurs à retrouver dans le moteur

### Cibles des clips

| Test | Sable | Neige | Boue | Tolérance conseillée |
|---|---|---|---|---|
| 13a rayon final (matière de plus de 3 mm) | 29,3 cm | 10,4 cm (tient debout) | - | 15 % |
| 13a hauteur finale | 8,5 cm | 20 cm | - | 25 % pour le sable, 5 % pour la neige |
| 13a fin de l'étalement (98 % du chemin du bord) | 0,38 s | - | - | 0,1 s, jamais comparée à une mesure |
| 13b force verticale du sol, pics et creux | 819, 580, 651 N | 770, 582, 675 N | - | 15 %, avec la même jambe |
| 13b force horizontale, freinage et propulsion | -92 et +77 N | -85 et +97 N | - | 30 %, avec la même jambe |

Pour le rayon du tas, la loi de Lube donne 32,6 cm : dans la tolérance, et préférable si le moteur peut l'atteindre. Pour 13b, la règle
la plus sûre est : force verticale = charge de la jambe - 1 000 N·s/m × vitesse d'enfoncement, quelle que soit la matière (vraie à 15 à 18 N près dans le CSV à 1 ms, écart quadratique moyen, lissé sur 17 ms). Les tolérances
de 13b laissent passer une matière plus molle, où la force suit de plus près la charge (816, 597 et 729 N ; environ -97 et +100 N à l'horizontale).

### Ce que donne ce calcul, à ne pas viser

Ordres de grandeur seulement : aucune de ces valeurs n'est confirmée par une mesure de la même matière. Elles servent à voir si le moteur est
très loin, pas à le régler.

| Test | Sable | Neige | Boue | Ce qu'on sait de l'écart |
|---|---|---|---|---|
| 13a boue, rayon ; hauteur ; fin de l'étalement | - | - | 28,2 cm ; 5,0 cm ; 0,33 s | trop étalée : un affaissement lent laisserait 7,8 cm de haut (Pashias) |
| 13b enfoncement à mi-appui (0,50 s) | 1,8 cm | 6,8 cm | - | sable trop raide : la formule de Bekker donne environ 3 cm |
| 13b enfoncement le plus grand | 3,3 cm | 7,6 cm | - | comme au-dessus ; bouge de 8 à 14 % avec la maille |
| 13b empreinte finale, profondeur | 3,2 cm | 6,2 cm | - | suit l'enfoncement |
| 13b empreinte finale, point le plus haut autour | 1,2 cm | 4,8 cm (blocs soulevés par la pointe) | - | non vérifié |
| 13b travail donné au sol par le pied | 19 J | 22 J | - | suit l'enfoncement |
| 13c enfoncement de la roue (x de 0,6 à 1,1 m) | 6,7 cm | 11,5 cm | - | sable de Bekker : 8,9 cm ; neige : non vérifié |
| 13c résistance à l'avancement | 1 140 N | 680 N | - | sable de Bekker : 925 N ; neige : non vérifié |
| 13c glissement (0 : roulement parfait) | 31 % | 7 % | - | non vérifié |
| 13c ornière finale | 4,9 cm | 9,5 cm | - | non vérifié |
| 13c bourrelet | 2,7 cm | 0,7 cm | - | non vérifié |

La même jambe : masse 5 kg, amortissement 1 000 N·s/m. Avec une autre jambe, les forces du pas changent.

**Boue de 13b et 13c : ne rien régler dessus.** Le pied et la roue touchent le fond dur du bac. En 13b, le fond porte 90 % de
l'appui ; en 13c, 28 % de la charge. L'enfoncement, les forces, le travail et la résistance dépendent donc du bac autant que de la
boue. Une couche plus épaisse n'y changerait rien : une boue de 200 Pa ne porte ni un marcheur ni cette roue. La colonne
`a_comparer` du CSV vaut 0 pour ces lignes. Pour régler la boue du moteur, prendre plutôt :

### Essais de boue

| Essai de boue | Valeur à retrouver | Tolérance conseillée |
|---|---|---|
| Boue de 38 Pa et 2,1 Pa·s, pente de 10°, épaisseur 5 cm, attendre 6 s | vitesse de surface 0,845 m/s, débit 0,0321 m² par seconde | 5 % |
| Boue de 200 Pa, 15 Pa·s^0,35, pente de 15°, épaisseur 7 cm, attendre 20 s au moins | vitesse de surface 0,754 m/s | 10 % |
| Cylindre de 10 cm de boue de 200 Pa, démoulé lentement | affaissement de 40 % de la hauteur (0,397) | 10 % |
| Semelle longue posée sur la boue | pression de rupture 5,14 × seuil | 10 % |

Ces quatre valeurs viennent d'une formule ou d'une publication, pas de ce calcul. La boue de 13a n'est pas une cible : ce calcul s'affaisse
de 16 à 29 % de trop dans l'essai du cylindre démoulé lentement.

Autres règles à vérifier dans le moteur : masse constante ; sable sur une pente : immobile à 33,5°, coule à 34,5° ; angle d'un tas
de sable : 34° à 2° près. Pour cette dernière règle, la cible est la valeur publiée : ce calcul s'arrête à 30° et la manque de 4°.
Garder un frottement interne de 34° dans le moteur. Boue de 200 Pa, hauteur d'un bord qui tient tout seul : 5 cm si la paroi est
droite, 7 cm si elle penche à 55° ou moins (seuil / (Ns × densité × g), Ns = 0,26 et 0,18). Une ornière plus profonde se referme. Un creux
court et étroit tient un peu mieux qu'un long fossé.

## Fichiers

- `csv/13a_tas.csv`, `csv/13b_pas.csv`, `csv/13c_roue.csv` : une ligne par matière et par image (60 Hz), formes, forces,
  enfoncement, masse, énergies. Forces : moyenne sur 1/60 s. 13c, sable et neige : le calcul porte sur une demi-roue, les valeurs du
  CSV sont celles de la roue entière. `a_comparer` : 0 si l'instant ne doit pas être comparé (toute la boue de 13b et
  13c ; 13c avant x = 0,6 m et après x = 1,1 m), 1 sinon. Un 1 ne fait pas de chaque colonne une cible : seul le tableau « Cibles des
  clips » le dit. 13a n'a pas cette colonne ; sa boue n'est pas une cible.
- 13a, `pente_flanc_deg` : pente moyenne du flanc après la chute (19° à la fin pour le sable). L'élan a aplati le tas : ce n'est pas l'angle
  de talus de 34°.
- 13b, `enfoncement_m` : descente du pied par rapport au même pas sur un sol dur. `profondeur_semelle_m` : point le plus bas de la semelle
  sous le niveau de départ ; négatif quand le pied est au-dessus. Les deux sont égaux pendant l'appui.
- 13b, fin du pas : à partir de 0,82 s, la jambe ne pousse plus. La boue retient encore le pied (force négative), le sable et la
  neige presque pas.
- 13c, x est l'axe de la roue, 0 au bord du quai. Avant x = 0,3 m, la roue descend du quai : ne pas comparer. L'enfoncement de
  1,65 cm au départ est l'écrasement du pneu sur le quai dur. De 0,3 à 0,6 m, elle rebondit encore. À partir de x = 0,9 m, elle freine
  (2,4 m/s²). Elle s'arrête à x = 1,20 m, à 1,33 s, 0,80 m avant la paroi du bout. Ensuite `vitesse_m_s` garde
  un reste de commande de 1 à 2 mm/s : la position, elle, ne bouge plus.
- 13c, résistance = -(`force_avant_sol_sur_roue_N` + `force_avant_bord_et_fond_durs_N`). Négative, la force pousse la roue vers
  l'avant : c'est le cas en descendant du quai, dont le bord la pousse. À l'arrêt, elle n'est pas nulle : la matière tassée devant la roue
  continue de la repousser, et c'est la commande de vitesse qui la tient.
- `csv/13b_pas_forces_1000Hz.csv`, `csv/13c_roue_forces_1000Hz.csv` : les efforts, moyenne sur chaque tranche de 1 ms (`t_s` est le
  milieu de la tranche). Le pas du calcul est plus fin, 18 à 49 µs.
- `csv/13a_tas_profils.csv` (hauteur selon le rayon), `csv/13b_pas_profils.csv` et `csv/13c_roue_profils.csv` (coupes en long
  et en travers), 60 Hz. En 13c, z = 0 est l'axe de la roue. Boue de 13b et 13c : hauteur = volume de boue au-dessus du point, sans
  les vides.
- `csv/13x_hauteur_finale_<matière>.csv` et `.png` : carte de hauteur finale. PNG 16 bits : 1 unité = 0,01 mm, un pixel par
  maille (4 mm en 13a, 5 mm en 13b, 7,5 mm en 13c), x vers la droite, z vers le bas. En 13c, la carte couvre toute la largeur et la
  roue est encore dans la matière à la fin.
- `csv/13_preuves.csv` : toutes les preuves ci-dessous et le reste, avec l'écart en pour cent, la source, et une colonne `lecture`
  qui dit ce que vaut la ligne (preuve, autre matière, fourchette, garanti par la méthode, sensibilité, bilan).
- `scenes/13a_tas.sescene`, `13b_pas.sescene`, `13c_roue.sescene` : bacs, formes de départ, caméra de la vidéo (écrites d'après
  les composants du moteur, jamais ouvertes dedans). Le sol, les bacs et le quai ont une collision fixe. Les matières, la semelle
  et les roues sont des formes à voir seulement : c'est au moteur de les remplacer par ses grains et ses corps. Exposition fixe,
  effets d'affichage coupés (halo, vignette, grain, flou). `scenes/13_chaussure_semelle.obj`, `13_chaussure_tige.obj`,
  `13_pneu.obj` : maillages allégés. `scenes/13_grains_reglages.json` : matières, sources, réglages, pose du pied, points
  mesurés de la neige tassée.

## Paramètres

| | Sable | Neige | Boue |
|---|---|---|---|
| Loi | Drucker-Prager, sans cohésion ni dilatance | Cam-Clay modifié avec cohésion | Herschel-Bulkley |
| Densité (kg/m³) | 1 700 (phase 152, `sand`) | 200 (phase 152, `snow_soft`) | 1 601 (phase 152, `mud`) |
| Résistance | frottement 34° : racine(J2) ≤ 0,6745 × p | pression de tassement 1,9 kPa, multipliée par exp(5,5 × tassement) ; pente critique 1,5 ; traction isotrope 3 kPa, qui se perd à 1 % de dilatation | seuil 200 Pa, consistance 15 Pa·s^0,35, exposant 0,35 |
| Raideur de calcul | 5 MPa (réelle : 10 à 50 MPa) | 1 MPa (publiée : 13,8 MPa) | onde à 50 m/s (réelle : 1 500 m/s environ) |
| Contact chaussure et pneu | frottement 0,6 (estimé) | 0,3 (estimé) | 0,6 + adhérence 600 Pa (estimé) |

- Sable : p est la pression moyenne, J2 mesure le cisaillement, 0,6745 = tan 34°. Ce cône donne 34° pour une couche en pente, mais
  29,3° en compression triaxiale et 42,4° en déformation plane. Un moteur qui cale son cône sur 34° en compression triaxiale prend
  0,794 : son sable sera plus résistant que celui-ci.
- Neige : 1,9 kPa, 5,5 et 1 MPa forment un seul jeu. Changer la raideur seule change les pressions : à 435 kg/m³, la même loi
  donne 107 kPa avec 1 MPa et 157 kPa avec 13,8 MPa. Pour une autre raideur, recaler la loi sur les points mesurés
  (`points_mesures` dans `scenes/13_grains_reglages.json`).
- La boue de la phase 152 (38 Pa, 2,1 Pa·s) est une coulée presque liquide. Elle sert à la preuve de Bingham. Les clips
  prennent une boue plus épaisse, qui garde une empreinte. Ordre de grandeur vérifié : une argile sensible remaniée a un seuil sous 500 Pa et
  un exposant de 0,2 à 0,5 (Issler, Cepeda, Luna et Venditti, « Back-analyses of run-out for Norwegian quick-clay landslides », NVE
  Rapport 46/2013, page 9). Les trois valeurs exactes sont attribuées à l'argile de Byneset (Grue, Issler, L'Heureux et Thakur 2017,
  « Viscometric Tests of Sensitive Clay from Byneset, Norway, and Fit to the Herschel–Bulkley Model »,
  doi 10.1007/978-3-319-56487-6_14) : titre et auteurs vérifiés, mais texte payant non ouvert : 200 Pa,
  15 Pa·s^0,35 et 0,35 restent à vérifier.
- Marcheur : 80 kg, appui de 0,63 s et inclinaison du pied tirés de dix appuis réels (CMU, sujet 16). Force verticale :
  pics à 104 % et 93 % du poids, creux à 76 % ; poussée horizontale 12,3 % en freinage, 12,7 % en propulsion. Source : Barela, de
  Freitas, Celestino, Camargo et Barela 2014, « Ground reaction forces during level ground walking with body weight unloading »,
  Brazilian Journal of Physical Therapy 18(6), 572-579, doi 10.1590/bjpt-rbf.2014.0058, texte libre PMC4311602, tableau 1, jambe droite, sans allègement. Les
  instants de ces pics sont estimés.
- Roue : rayon 0,32 m, barres de 26 mm tous les 50 mm, creux de 10 mm, tourne librement.

## Méthode

- Points matériels MLS-MPM en 3D sur carte graphique (Warp), B-splines quadratiques, 8 points par maille, pas de temps
  explicite de 18 à 49 µs. Contrainte de Cauchy suivie pas à pas (dérivée de Jaumann).
- Transfert AFLIP : à chaque pas, 99 % de la vitesse vient de la particule et 1 % de la grille. Ce 1 % agit comme une viscosité
  ajoutée. Il est compté par pas : si le pas de temps baisse, la viscosité ajoutée augmente (voir les limites). Le sable qui bouge à
  moins de 0,05 m/s repasse en APIC : sinon un talus stable coule lentement.
- Particules et maille, par matière : 13a 785 674 (4 mm), 13b 960 000 (5 mm), 13c 1 452 480 pour une demi-roue de sable ou de neige et
  2 904 960 pour la boue, calculée sur toute la largeur (7,5 mm). Une seconde de clip coûte 130 à 290 s de calcul par matière sur
  une RTX 5070 Ti : ce n'est pas du temps réel, c'est un repère.
- La pression du sable vient de la densité suivie : grains séparés, contrainte nulle. En 13b, des grains écartés (densité locale
  sous 25 %) ne se portent plus du tout : sans cette règle, quelques centaines restaient suspendus au-dessus de l'empreinte.
- Chaussure et pneu : distance signée sur grille. Les forces sont la somme des impulsions données aux noeuds touchés.
- Pied : la trajectoire en x et les angles sont ceux d'un sol dur ; l'enfoncement et le glissement sont calculés à partir de
  la force de la jambe (masse 5 kg, amortissement 1 000 N·s/m, estimés).
- Images : surface extraite de la densité, chaque point matériel de surface dessiné comme 5 à 10 petits grains, Cycles.
- Surface de la boue de 13b et 13c : tirée de tous les points du calcul (`surface_boue.py`). Les trous de moins de 2 mailles (10 mm en 13b,
  15 mm en 13c) sont bouchés au dessin, car le calcul ne sait pas ce qui se passe entre deux points aussi proches.

## Preuves

Tout est dans `csv/13_preuves.csv`. Écart = obtenu / attendu - 1.

### Même matière que la source : l'écart est l'erreur de ce calcul

| Essai | Attendu | Obtenu | Écart | Source |
|---|---|---|---|---|
| Colonne ronde de sable, étalement (R-R0)/R0, hauteur / rayon = 1, 2, 3, bord à 1 mm d'épaisseur | 1,24 ; 2,26 ; 2,77 | 1,11 ; 2,10 ; 2,88 | -11 ; -7 ; +4 % | Lube et al. 2004, cité par Staron et Hinch (arXiv physics/0501022), loi donnée pour plusieurs grains |
| Même essai, bord à 3 mm d'épaisseur | 1,24 ; 2,26 ; 2,77 | 1,05 ; 1,94 ; 2,65 | -15 ; -14 ; -4 % | idem |
| Tas du clip 13a, étalement, bord à 3 mm | 2,26 | 1,93 | -15 % | idem |
| Colonne plane de sable, étalement, rapport 1, 2, 4 | 1,20 ; 2,40 ; 4,79 | 1,18 ; 2,66 ; 4,50 | -2 ; +11 ; -6 % | loi de Lube, même article |
| Colonne ronde calculée à 23,9°, comme les billes de verre : étalement, rapport 1, 2, 3 | 1,40 ; 2,39 ; 3,16 | 1,54 ; 2,82 ; 3,92 | +10 ; +18 ; +24 % | Le Pivert-Jolivet et al. 2026 (arXiv 2611.41275) |
| Même essai, hauteur finale / R0 | 0,79 ± 0,08 | 0,51 ; 0,58 ; 0,62 | -35 ; -26 ; -22 % | idem |
| Angle de talus, frottement interne 34° (celui des clips) | 34° | 29,9° (8 mm) ; 30,0° (5 mm) | -4° : critère de 2° manqué | sable sec 34° (Wikipédia, Angle of repose) |
| Pente où une couche de sable se met à couler | 34° | entre 33,5 et 34,5° | moins de 0,5° | solution exacte |
| Même essai, accélération à 34,5 ; 35 ; 36° | 0,10 ; 0,21 ; 0,41 m/s² | 0,05 ; 0,11 ; 0,24 m/s² | -47 ; -46 ; -42 % | solution exacte |
| Plaque de 10 cm dans le sable des clips, pression à 1 ; 2 ; 4 ; 5,5 cm | 25,7 ; 30,6 ; 40,4 ; 47,8 kPa | 26,2 ; 38,4 ; 61,5 ; 78,2 kPa | +2 ; +25 ; +52 ; +64 % | capacité portante de Terzaghi, facteurs de Meyerhof (Wikipédia, Bearing capacity) |
| Même plaque, sable à 30° et 1 kPa de cohésion | 52,7 ; 55,8 ; 61,9 ; 66,5 kPa | 45,3 ; 59,1 ; 75,7 ; 87,8 kPa | -14 ; +6 ; +22 ; +32 % | idem |
| Même plaque et même sable, contre Bekker | 9,7 ; 20,7 ; 44,4 ; 63,1 kPa | 45,3 ; 59,1 ; 75,7 ; 87,8 kPa | +369 ; +185 ; +70 ; +39 % | Bekker, « sable sec » de 28 à 30° et 1 kPa (PMC12246062, tableau 4) |
| Roue de 13c dans ce même sable (maille 12 mm), enfoncement ; résistance | 8,9 cm ; 925 N | 7,8 cm ; 1 252 N | -12 ; +35 % | Bekker, roue rigide, tassement seul |
| Écoulement de Bingham (38 Pa, 2,1 Pa·s, 10°, 5 cm), vitesse de surface après 3 s | 0,829 m/s | 0,762 (maille 5 mm) ; 0,800 (2,5 mm) | -8 ; -3 % | solution au même instant (`couche_boue.py`) ; 0,845 m/s une fois établie |
| Boue des clips sur une pente de 15°, 7 cm, après 2 s | 0,428 m/s | 0,299 (5 mm) ; 0,387 (2,5 mm) | -30 ; -10 % | solution au même instant ; 0,754 m/s une fois établie, après 20 s environ |
| Cylindre de boue démoulé lentement, seuil 200 Pa, affaissement / H | 0,397 | 0,510 (4 mm) ; 0,460 (2,5 mm) | +29 ; +16 % | Pashias et al. 1996 |
| Semelle longue sur la boue, facteur de portance | 5,14 | 6,11 | +19 % | Prandtl, 2 + pi |
| Neige tassée à 435 ; 461 ; 570 kg/m³, pression (densité lue sur les particules) | 70 ; 140 ; 280 kPa | 105 ; 131 ; 284 kPa | +50 ; -6 ; +2 % | Abele et Gow 1975, repris par Johnson et al. (CRREL) |
| Même essai à 581 ; 649 kg/m³ | 700 ; 1 400 kPa | 301 ; 431 kPa | -57 ; -69 % | idem |

### Autre matière que la source : ordre de grandeur, l'écart n'est pas une erreur

| Essai | Publié | Calculé | Ce qui diffère |
|---|---|---|---|
| Colonne de sable à 34°, hauteur finale / R0, rapport 1, 2, 3 | 0,79 ± 0,08 | 0,69 ; 0,83 ; 0,92 | billes de verre à 23,9° (Le Pivert-Jolivet et al. 2026) |
| Plaque de 10 cm dans le sable des clips, à 2 ; 4 ; 5,5 cm | 20,7 ; 44,4 ; 63,1 kPa | 38,4 ; 61,5 ; 78,2 kPa | sable de 28 à 30° et 1 kPa de cohésion (Bekker, PMC12246062) |
| Roue du clip 13c dans le sable, enfoncement ; résistance | 8,9 cm ; 925 N | 6,7 cm ; 1 136 N | idem |
| Plaque de 230 mm dans la neige, à 5 ; 10 ; 15 ; 19,5 cm | 1,9 à 2,2 ; 5,7 à 6,7 ; 10,3 à 12,9 ; 15 à 20 kPa | 6,8 ; 10,3 ; 12,9 ; 15,4 kPa | trois neiges mesurées, densités inconnues (NASA/TM-20250006958, tableau 1) |

### Garanti par la méthode : contrôle du programme, pas de la physique

| Contrôle | Attendu | Obtenu |
|---|---|---|
| Masse pendant les trois clips | constante | constante |
| Impulsion verticale du pas : sable, neige, boue (charge de la jambe moins l'amortissement) | 338,7 ; 298,3 ; 272,3 N·s | 339,1 ; 298,9 ; 272,5 N·s |
| Charge portée par la roue : sable, neige, boue | 3 300 N | 3 310 ; 3 254 ; 3 211 N |

### Où va l'énergie donnée par le pied et la roue

Postes comptés un par un par `bilan_energie.py`, à maille 1,6 fois plus grosse que celle des clips ; 13c dans un bac de 2,0 m,
jusqu'à x = 1,1 m. Le bilan se referme à 0,4 % près.

| Part du travail reçu | 13b sable | 13b neige | 13b boue | 13c sable | 13c neige | 13c boue |
|---|---|---|---|---|---|---|
| Travail reçu | 20,4 J | 23,8 J | 18,2 J | 1 154 J | 916 J | 634 J |
| Pris par la matière (tassement, cisaillement) | 89 % | 93 % | 41 % | 92 % | 90 % | 25 % |
| Hauteur et élan | 1 % | 0 % | 13 % | 1 % | 0 % | 7 % |
| Frottement sur le pied ou la roue et sur le bac | 4 % | 4 % | 16 % | 4 % | 7 % | 39 % |
| Perte du calcul au contact | 2 % | 1 % | 6 % | 1 % | 1 % | 8 % |
| Perte du calcul entre grille et particules | 5 % | 3 % | 25 % | 2 % | 2 % | 21 % |

Énergie du clip 13a (cinétique + hauteur + travail interne), fin / début : sable 0,988 ; neige 1,000 ; boue 0,883. L'écart est la
perte du calcul et le frottement du fond.

Convergence, maille 1,6 fois plus grosse : 13a, rayon du sable -2,0 %, de la boue -1,3 % ; 13b, enfoncement du sable +14 %, de
la neige +8 % ; 13c, enfoncement du sable +3 %, de la neige +8 %, de
la boue -1 % (le fond du bac l'arrête). Colonne de sable (rapport 2), étalement à 10, 5 et 4 mm : 1,88 ;
2,10 ; 2,17.

## Limites

- Le tas de sable s'arrête à 30° après le retrait lent d'une paroi, pour un frottement de 34° : hors de la tolérance de 2°. La maille
  n'y est pour rien (29,9° à 8 mm, 30,0° à 5 mm). La cause probable est la forme de la loi : ce cône vaut 34° pour une couche
  en pente, mais 29,3° en compression triaxiale (voir « Paramètres »).
  Une couche en pente, elle, se met bien à couler entre 33,5 et 34,5°. Avec un frottement interne de 38 ou 42°, le tas s'arrête à
  32 ou 35° : c'est un essai de sensibilité, pas un réglage à copier, car la pente limite d'une couche passerait alors à 38 ou 42°.
- Sable plus glissant : avec l'angle des billes de verre (23,9°), le tas calculé s'étale de 10 à 24 % de trop et finit 22 à 35 %
  trop bas. L'accord des clips avec les billes sur la hauteur vient donc en partie de l'écart entre les deux matières.
- Sous 34°, la couche en pente glisse encore de 1 cm/s environ sans accélérer : défaut du calcul.
- Neige : juste entre 461 et 570 kg/m³ seulement. À 435 kg/m³ elle est 50 % trop dure, à partir de 581 kg/m³ elle est 2 à 5 fois trop
  molle. L'essai de tassement compte la densité des particules : celle qu'on déduit de la course du piston est 6 à 15 % trop forte.
- Neige sous une plaque : 3 fois plus dure que les trois neiges mesurées à 5 cm, 1,5 fois à 10 cm, dans leur fourchette à 15 et
  19,5 cm. La densité de ces neiges n'est pas connue : on ne peut pas dire si les enfoncements des clips sont trop grands ou trop
  petits.
- Neige : la colonne de 20 cm tient debout. C'est normal avec cette cohésion : son poids donne 0,4 kPa à la base, elle en supporte
  1,6 (pression de rupture en compression simple).
- Sable sous une plaque ou une roue : c'est un sable compact. Il suit la capacité portante à faible enfoncement, puis la dépasse. Avec
  la matière de la source, il reste plus raide que les mesures de Bekker, de 1,4 fois à 5,5 cm à 4,7 fois à 1 cm : la loi n'a pas de sable
  lâche qui se tasse. L'enfoncement de 6,7 cm et la résistance de 1 140 N de 13c sont des ordres de grandeur (Bekker : 8,9 cm et 925 N).
- Boue : couche de cisaillement de 2 cm mal résolue (4 mailles). Comparée au même instant, la vitesse d'une coulée épaisse est de
  10 à 30 % trop basse.
- Boue : le résultat dépend du mélange grille-particules, compté par pas de temps. Même coulée, maille 5 mm, après 2 s (exact :
  0,428 m/s) : 0,299 m/s avec le réglage des clips ; 0,240 si on divise le pas de temps par deux ; 0,076 en APIC ; 0,584 en FLIP pur.
  Réduire le pas de temps éloigne donc de la solution. Compté par unité de temps (3,3 ms), l'effet du pas tombe de 20 à 5 % ; les
  clips n'ont pas ce réglage.
- Boue : après démoulage, elle s'affaisse trop (+16 à +29 %), et l'écart baisse avec la maille.
- Boue : 29 à 31 % du travail du pied et de la roue est perdu par le calcul lui-même (tableau des énergies).
- 13b, sable : l'enfoncement de 3 cm attribué à Bekker est une estimation faite à la relecture, avec la charge de la jambe et une semelle qui
  porte à plat sur 200 à 270 cm² (2,7 à 3,5 cm). Il ne figure pas dans `13_preuves.csv`.
- Rayon et hauteur sont lus sur la grille : au départ le CSV donne 10,4 cm et 20,1 cm pour un cylindre de 10 et 20 cm.
- 13a : le tube disparaît d'un coup. La boue s'étale plus que dans un essai de cône fait lentement.
- 13b : l'amortissement de la jambe retire une partie de la charge tant que le pied s'enfonce ; la force du sol monte donc plus tard
  dans la neige et la boue.
- 13a : l'image 3D est celle du premier rendu. Les textes et la courbe ont été refaits par-dessus (`retouche.py`) ; de légères traces
  des anciens textes peuvent rester sous les panneaux. 13b et 13c ont été calculées et rendues de nouveau en entier.
- 13b : chaussure seule, sans jambe ni corps. À la fin du pas, elle avance au-dessus du bac voisin : c'est la suite normale du pas, elle n'y
  touche pas. Le cuir est bleu pour se voir sur la boue. Deux parties rigides pour le calcul ; l'image arrondit le pli. Pas d'eau,
  pas de succion d'air sous la semelle.
- 13b, boue : le creux laissé par le pied descend à 7,2 cm sous le niveau de départ, au-delà des 5 cm d'une paroi droite. Ses bords
  penchent et il ne fait que quelques centimètres de large au fond. Calculé une seconde de plus, il ne se referme pas (7,4 cm) : c'est la
  limite d'un bord penché, 7,1 cm. La vidéo s'arrête avant.
- 13c : pneu rigide dans la matière (ressort de 200 kN/m seulement sur les parties dures), vitesse imposée. Sable et neige : une moitié
  calculée, l'autre reflétée. Les crampons de 10 mm ne font qu'une maille et demie.
- 13c, boue derrière la roue : les deux côtés se referment et se rencontrent dans l'axe, en une crête mince, puis en
  un amas plus large. Les bosses de 1 à 2 cm sont à l'échelle de la maille (7,5 mm) : seules la place et la hauteur générale de l'amas
  ont un sens. Les trous plus petits que 2 mailles sont bouchés au dessin, pas par le calcul.
- 13c : la paroi du bout compte peu jusqu'à x = 1,1 m pour le sable et la neige. À maille 12 mm, entre 0,9 et 1,1 m, un bac de 1,5 m
  au lieu de 2,0 m change l'enfoncement de 1 % au plus et la résistance de 3 % au plus. Pour la boue, la résistance monte de 21 %.
  Les clips ont le bac de 2,0 m : la résistance n'a plus de pic en fin de course (sable 1 190 N au plus, neige 730 N, boue 380 N
  après x = 0,6 m).
- 13c, neige : en descendant du quai, la roue tape fort (21,5 kN à 0,33 s) et touche presque le fond (14,1 cm).
- Les bacs ont des parois sans fin dans le calcul (sauf celle que le pied franchit, 16,5 cm) : la boue chassée monte le long des plaques
  transparentes au lieu de déborder. En 13c, les plaques sont dessinées jusqu'à 0,40 m ; la boue y monte à 0,28 m au plus. Un
  peu de boue collée au pneu monte avec lui jusqu'à 0,62 m : la viscosité et l'adhérence qui la tiennent sont estimées.
- Grains dessinés, texture de la boue, bois, béton, cuir : décor.
- Le frottement de la chaussure et du pneu, l'adhérence de la boue et la tension de la boue sont estimés.
- Critères de la phase 176 non testés ici : masse sur 60 s (les clips durent 1,0 à 1,5 s), 200 000 grains en moins de 4 ms par image.
- Des petits essais de réglage ont tourné sur le processeur sans passer par le verrou commun.
- Lajeunesse et al. 2005 n'a pas été ouvert : les lois de colonne viennent de l'article de Staron et Hinch.

## Refaire

```
PY=E:/Projets/SimpleEngine-references/.venv/Scripts/python.exe   # verrou.py veut le chemin complet
.venv/Scripts/python.exe scripts/grains/marche_capture.py
.venv/Scripts/python.exe scripts/grains/chaussure.py
.venv/Scripts/python.exe scripts/grains/maillages.py
.venv/Scripts/python.exe commun/verrou.py gpu -- "$PY" scripts/grains/preuves_grains.py colonne canal talus pente_limite bingham hb affaissement neige_oedo neige_plaque sable_plaque sable_plaque_source colonne_billes hb_pas prandtl
.venv/Scripts/python.exe commun/verrou.py gpu -- "$PY" scripts/grains/bilan_energie.py 13c:sable:bac2 13c:neige:bac2 13c:boue:bac2 13b:sable 13b:neige 13b:boue 13c:sable:bekker
.venv/Scripts/python.exe scripts/grains/couche_boue.py       # coulée exacte dans le temps
.venv/Scripts/python.exe scripts/grains/loi_neige.py         # loi de la neige seule
.venv/Scripts/python.exe commun/verrou.py gpu -- "$PY" scripts/grains/clips_calcul.py 13a sable neige boue
bash scripts/grains/rendre_clip.sh 13a
bash scripts/grains/refaire_large.sh        # 13b et 13c en entier : calcul, surface de la boue, rendu, CSV, vidéos, scènes, preuves (environ 45 min de carte)
.venv/Scripts/python.exe scripts/grains/clips_calcul.py 13a sable neige boue --petit   # maille grosse, pour la convergence (idem 13b, et 13c avec --bac=1.5 ; avec le verrou)
.venv/Scripts/python.exe scripts/grains/clips_csv.py 13a 13b 13c
.venv/Scripts/python.exe scripts/grains/clips_montage.py 13a 13b 13c
.venv/Scripts/python.exe scripts/grains/retouche.py 13a                # même habillage sans les images rendues, à partir de l'ancienne vidéo
.venv/Scripts/python.exe scripts/grains/preuves_csv.py
.venv/Scripts/python.exe scripts/grains/scenes_grains.py
.venv/Scripts/python.exe scripts/grains/verifier.py          # relit scènes, CSV, vidéos et cette fiche
```
