# 14 Tissu : drapeau dans le vent, vêtement en course

Tissu calculé par éléments finis, air calculé autour de lui, les deux couplés dans les deux sens. Unités SI, Y vers le
haut, 60 images/s, g = 9,81 m/s², air 1,225 kg/m³. Aucun mouvement de tissu n'est dessiné à la main.

| Vidéo | Contenu | Durée |
|---|---|---|
| `videos/14a_drapeau_vent.mp4` | trois drapeaux de 1,5 × 1 m côte à côte, vent de 3, 7 et 14 m/s, mât gradué tous les 10 cm ; 8 s en vitesse réelle, puis 1,25 s au ralenti ×4 | 16,2 s |
| `videos/14b_vetement_course.mp4` | t-shirt ample et short sur un coureur à 2,70 m/s, de profil et de trois quarts dos, toise de 2 m, carreaux de 10 cm ; vitesse réelle, puis 2 foulées au ralenti ×4 | 13,4 s |

Les CSV font foi. Le mouvement d'un tissu dans l'air est chaotique : **comparer des moyennes, des fréquences et des
amplitudes, jamais une image du moteur à la même image d'ici**.

## 14a : valeurs à retrouver dans le moteur

| À retrouver | 3 m/s | 7 m/s | 14 m/s | Tolérance conseillée |
|---|---|---|---|---|
| Hauteur moyenne du bout (tendu : 0,50 m) | voir plus bas | 0,43 m | 0,48 m | de 0,35 à 0,48 m à 7 m/s ; 0,05 m à 14 m/s |
| Portée moyenne du bout (tendu : 1,50 m) | voir plus bas | 1,40 m | 1,41 m | 0,05 m |
| Débattement du bout de côté (1), avec les rafales du clip | 0,67 m | 0,60 m | 0,73 m | 30 % |

(1) Écart crête à crête du milieu du bord libre sur 1 s, en moyenne. Le bout est ce même point. Ce sont surtout les rafales
qui le font : en vent lisse de 14 m/s, le même calcul donne 0,33 à 0,38 m. À ne comparer que sous le vent du tableau plus
bas ; les scènes livrées ont `gusts` = 1, qui donne moins de vent de côté.

**Ces valeurs sont des résultats de calcul : aucune n'a de mesure en face.** Seul repère publié, pour le débattement : des
drapeaux de papier de 10 à 20 cm battent de 0,56 à 0,70 fois leur longueur, et de moins en moins quand ils s'allègent
(Raynaud et Mulleners 2026) ; ici 0,40 à 0,49 fois, pour un drapeau cinq à dix fois plus léger devant l'air.

**Ne pas étalonner sur ces lignes**, données pour lire la vidéo et les CSV :

| Calculé, mais douteux | 3 m/s | 7 m/s | 14 m/s | Pourquoi |
|---|---|---|---|---|
| Traînée moyenne calculée (écart type à 240 Hz) | 1,35 N (0,24) | 4,78 N (1,4) | 19,3 N (5,5) | **trop forte** ; le vrai est plutôt entre 0,5 et 1,1 N, 2,7 et 4,0 N, 11 et 16 N (2) |
| Tension moyenne au mât calculée, poids compris | 1,69 N | 4,95 N | 19,5 N | trop forte pour la même raison |
| Hauteur et portée moyennes du bout à 3 m/s | 0,18 m ; 1,27 m | | | c'est l'air qui porte le drapeau : trop d'air le tient **trop haut** ; le vrai pend sans doute plus, à 0,04 m ou moins (4) |
| Allongement le plus grand, à 240 Hz (0,5 / 0,7 / 1,3 % à 60 Hz) | 0,7 % | 0,7 % | 1,9 % | suit la tension, trop forte ; hors d'atteinte de `WindCloth` (constat, point 3) |
| Centre du spectre des vagues, au-dessus de 0,25 U/L (3) | 1,3 Hz | 3,7 Hz | 6,5 Hz | indicatif ; publié pour la vague principale : 0,8 à 1,2 Hz, 1,9 à 2,8 Hz, 3,7 à 5,6 Hz |

(2) En vent lisse de 14 m/s, le Cx baisse avec la maille d'air : 0,099 à 3 cm, 0,087 à 2,5 cm, 0,083 à 2 cm. Prolongé
jusqu'à une maille nulle, il tombe entre 0,050 et 0,070, soit 60 à 84 % de la valeur à 2 cm. Haut de la fourchette : 84 %
de la traînée calculée ; bas : la formule de l'Eurocode (Cx 0,061). C'est une estimation, pas une mesure, et les lois
tirées du mouvement du bout donnent encore moins (preuves). La traînée affichée dans la vidéo et celle des CSV sont les
valeurs calculées.
(3) Aux trois quarts de la longueur, pas au bout. Publié : St = f L / U de 0,4 à 0,6 (Virot 2013 ; Raynaud et Mulleners
2026). La coupure à 0,25 U/L ôte les déplacements lents de tout le drapeau sous les rafales : sans elle, la raie la plus
haute tombe à St 0,05 à 7 et à 14 m/s, et 58 % de l'énergie est sous la coupure à 14 m/s. Le nombre dépend donc de cette
coupure, et de l'endroit : à 14 m/s il va de 6,2 Hz à 1 m du mât à 8,5 Hz au bout.
(4) Estimation à la main, pas un calcul : l'affaissement du bout est pris proportionnel à (poids - portance) / traînée, la
portance baissant comme la traînée. Avec les traînées « plutôt vraies » du tableau, le bout descend à 0,04 m ou moins à
3 m/s, entre 0,35 et 0,41 m à 7 m/s, entre 0,46 et 0,48 m à 14 m/s ; les tolérances de hauteur en viennent.

**Vent réellement obtenu sur les 8 s** (moyennes 2,95, 6,88 et 13,99 m/s ; écart type en % de 3, 7 et 14 m/s ; x dans le vent,
y vers le haut, z de côté) :

| | 3 m/s | 7 m/s | 14 m/s |
|---|---|---|---|
| x / y / z | 5,9 / 12,1 / 16,1 % | 9,4 / 14,3 / 14,5 % | 10,0 / 17,3 / 18,6 % |

L'intensité visée était de 20,9 %, mais les rafales plus lentes que 8 s, qui portent le plus d'énergie dans le sens du vent,
ont été coupées. Comparer le vent du moteur à ces nombres, pas à 20,9 %. Avec `gusts` = 1 et `roughness` = 0,05, ses rafales
donnent sur 8 s (médiane, formule de `crates/wind/src/gust.rs` refaite à part) 6,7 / 6,0 / 7,6 %, 10,0 / 7,9 / 11,5 % et
11,0 / 9,5 / 14,4 % : autant dans le vent, moins de côté (la moitié à 3 m/s, un cinquième de moins à 7 et 14 m/s) et presque
moitié moins en hauteur. `gusts` = 1,3 à 7 et 14 m/s, et 2 à 3 m/s, rend le vent de côté du clip. Le moteur a aussi des
rafales plus longues, qui changent la moyenne de 8 s : huit fois sur dix, de -17 à +13 % à 3 m/s et de -14 à +7 % à
14 m/s. **Y mesurer sur deux minutes au moins.**

Ce qu'on doit voir : à 3 m/s le drapeau pend en biais, son coin haut retombe et se plie ; à 7 m/s il est presque
horizontal ; à 14 m/s il est tendu, avec des vagues courtes qui grossissent vers le bord libre, et ce bord claque.

Poids du drapeau : 1,78 N (0,181 kg, ourlets et gaine compris).

## 14b : valeurs à retrouver dans le moteur

Homme de 1,755 m, course sur place face à un vent de 2,699 m/s, foulée (deux pas) de 0,783 s. Moyennes sur 5 foulées,
refaites depuis les CSV par `14b_mesures.py`, sauf deux lignes qui demandent tous les sommets et ne sont dans aucun fichier
livré : le retard et le va-et-vient par rapport à la taille, et l'écart d'une foulée à la suivante. Aucune mesure publiée
n'est en face de ces valeurs : ce sont des résultats de calcul.

| Mesure | Valeur | Tolérance conseillée |
|---|---|---|
| Ourlet du dos, hauteur moyenne (min, max) | 88,6 cm (81,8 à 94,1) | 2 cm |
| Ourlet du dos, montée et descente à chaque foulée | 12,1 cm, à 2,55 Hz (deux fois par foulée) | 2 cm |
| Ourlet du dos par rapport à la peau de la taille | 11 ms de retard, 3,0 cm de va-et-vient vertical | 10 ms, 1,5 cm |
| Ourlet de devant, hauteur moyenne ; montée et descente | 85,4 cm ; 11,9 cm | 2 cm |
| Écart moyen au corps : t-shirt, dos du t-shirt, short | 2,1 cm ; 3,3 cm ; 1,1 cm | 1 cm |
| Écart au corps du bas du dos | 7,1 cm | 2 cm |
| Ventre | au contact pendant toute la foulée (5) | contact |
| Vitesse moyenne du t-shirt (repère du coureur) | 0,65 m/s, de 0,14 à 1,01 | 15 % |
| Vitesse la plus grande d'un point du tissu | 2,7 m/s en moyenne, 6,6 m/s au plus | 2 à 8 m/s |
| Allongement du t-shirt : 99 % du tissu sous ; plus grand | 15 % ; 31 % en moyenne, 43 % au plus (dessous de bras) | 5 points sur les deux premières ; les 43 % ne sont pas une cible |
| Passage à travers le corps | aucun | 2 mm |
| D'une foulée à la suivante, même instant | 7 mm d'écart (moyenne quadratique du t-shirt) | 5 à 15 mm |

(5) Les 3 mm entre tissu et peau (0,3 cm dans les CSV) sont l'épaisseur de contact imposée au calcul, pas un résultat.

**Pas des cibles** : la force de l'air sur les vêtements (1,4 N), qui change encore de 9 % avec la maille ; le mouvement
des manches et des bras, où la maille d'air est grossière ; l'allongement du short, dont la raideur a été abaissée (99 %
du tissu sous 10,2 %, mais 25 % en moyenne et 41 % au plus en un point, en biais, à l'entrejambe).

Ce qu'on doit voir : le devant plaqué sur le torse et le ventre, le dos décollé de quelques centimètres, l'ourlet qui suit
la taille avec un léger retard, retombe au creux de l'appui et remonte pendant le vol, le short tiré par la cuisse qui
avance.

## Constat sur le moteur

Lu sans rien lancer, dans `origin/main` au 23 décembre 2026 (commit d6f515fe, version 0.2.0). **La force de l'air existe
déjà : ne pas en ajouter une seconde.** `crates/cloth` pousse chaque sommet avec
`½ ρ |u| (1,2 × part de face + f × part de côté)`, où u
est l'air moins la vitesse du tissu et f = 0,05, deux faces comprises (`friction`) ; il y ajoute un battement approché
(0,6 U/L, 15 % du vent) à la place des tourbillons. Drapeaux, rideaux et voiles sont le composant `WindCloth`, les
vêtements le composant `Cloth`.

Ce qui manque ou s'écarte de la référence :

1. **Un coureur qui avance par temps calme ne sent pas d'air.** Dans `cloth_view.rs`, `!field.is_calm()` coupe toute la
   force quand le vent du monde est nul, alors que la vitesse propre du vêtement suffirait à le pousser. Un vent de 0,01
   m/s rend l'air. C'est le premier manque à combler pour 14b.
2. Le vent est lu en un seul point par tissu (premier point attaché, ou milieu du drapeau) : pas d'abri du corps, donc le
   dos du t-shirt reçoit le même vent que la poitrine, et les petites rafales le long d'un drapeau n'existent pas.
3. `WindCloth` a une raideur fixe de 400 N/m, soit environ 1 070 pour une bande tirée (15 000 ici), et une flexion
   d'environ 9e-5 N·m, treize fois celle de ce polyester : il s'allongera plus et fera des plis plus larges. Ni l'une ni
   l'autre ne se règle depuis la scène : l'allongement calculé en 14a est hors d'atteinte sans toucher au code.
4. Le corps est réduit à neuf capsules : ne pas juger l'écart au corps à mieux que 1 ou 2 cm.
5. Un personnage ne porte qu'un composant `Cloth`, donc un seul vêtement réglé à la main. Le second doit être déclaré
   pièce souple (`soft`) dans le catalogue, qui ne règle pas la flexion et ne se met en route qu'au-dessus de 1 m/s de
   vent : jamais, donc, sur un coureur qui avance dans un vent de 0,01 m/s.
6. `Cloth` n'a ni frottement sur la peau (0,4 ici), ni contact du tissu avec lui-même ou avec l'autre vêtement : le
   t-shirt et le short peuvent se traverser. Ses 3 cm du haut (`pin_height`) suivent le squelette ; ici tout est libre.
7. Le battement ajouté a pour les vêtements une longueur fixe de 0,6 m : à 2,7 m/s il bat de côté à 2,7 Hz, tout près des
   2,55 Hz de la foulée. Ne pas prendre l'un pour l'autre en mesurant l'ourlet.

**Rejouer 14a** : `scenes/14a_drapeau_3ms`, `_7ms` et `_14ms.sescene`, une par vent, car le vent du moteur est commun à
toute la scène. `Environment.wind` est le vent **à 10 m** ; à h m du sol il vaut `wind × ln((h + z0)/z0) / ln((10 +
z0)/z0)`. Au drapeau (milieu à 5,1 m, z0 = 0,05 m) il en reste 87 % : les scènes demandent 3,43, 8,01 et 16,02 m/s pour en
avoir 3, 7 et 14.

**Rejouer 14b** : soit le coureur reste sur place et l'air vient à lui (`scenes/14b_vetement.sescene` : 3,34 m/s à 10 m,
rugosité 0,0001 m, `gusts` = 0, ce qui donne 2,67 à 2,78 m/s de la taille aux épaules), soit il avance à 2,70 m/s et le
vent est de 0,01 m/s. **Jamais les deux** : il sentirait le double.

Réglages proches, avec ce qu'ils perdent (détail dans les JSON) :

| | Composant | Perte admise |
|---|---|---|
| Drapeau | `WindCloth` : size [1.5, 1.0], pins side, density 0,1207 | traction et flexion fixes, point 3 |
| T-shirt | `Cloth` : solver classique, density 0,17, stretch 62, bend 0,0002, friction 0,05 | traction juste en moyenne des deux sens (75 % en colonnes, 150 % en rangées), cisaillement 1,6 fois trop raide |
| Short | `Cloth` : solver classique, density 0,12, stretch 550, bend 0,00026, friction 0,05 | traction juste, cisaillement 12 fois trop raide |

`Cloth` n'a qu'une raideur s, qui sert à la traction et au cisaillement, et refuse plus de 1 000 N/m. D'après son énergie
(`crates/cloth/src/energy.rs`), une bande tirée aux bords libres y résiste avec 8/3 s, et le cisaillement avec s : les
valeurs du tableau, reprises dans `scenes/14b_vetement.json`, en viennent.
`bend` est donné pour des mailles de 2 cm ; il varie comme l'inverse de leur taille.

## Fichiers

| Fichier | Contenu |
|---|---|
| `csv/14a_drapeau.csv` | 60 Hz, une ligne par drapeau et par image : vent, forces de l'air et du mât, bout, énergies, allongement |
| `csv/14a_drapeau_240hz.csv` | la même chose à 240 Hz |
| `csv/14a_drapeau_points.csv` | 60 Hz, grille de 7 × 5 points tous les 25 cm (les coins des carreaux) : position et vitesse |
| `csv/14b_vetement.csv`, `csv/14b_vetement_120hz.csv` | écart au corps, vitesses, allongement, forces de l'air, énergies |
| `csv/14b_vetement_points.csv` | 60 Hz, 18 points repères : ourlets, manches, dos, ventre, short ; position, vitesse, écart au corps |
| `csv/14_preuves.csv` | nombres des essais de preuve, y compris les convergences ; manquent le spectre du vent, les trois tirages du tissu T2 et le compte des arêtes qui percent |
| `scenes/14a_drapeau_3ms.sescene`, `_7ms`, `_14ms` | décor et cadrage de la vidéo, un vent et un drapeau (`WindCloth`) par scène |
| `scenes/14b_vetement.sescene` | décor, caméra de profil et vent relatif ; le coureur est à ajouter |
| `scenes/14a_drapeau.json`, `scenes/14b_vetement.json` | étoffes, réglages du calcul, turbulence obtenue, valeurs pour `WindCloth` et `Cloth` |
| `scenes/14a_drapeau_repos.obj`, `scenes/14b_vetement_repos.obj` | maillages au repos, `vt` = patron à plat en mètres |
| `scenes/14b_vetement_cycle.npz` | une foulée complète du vêtement, tous les sommets, 60 images/s |

Repère 14a : x dans le vent, y vers le haut, z de côté, origine au bas de la gaine (coin bas côté mât), pour chacun des
trois drapeaux. Repère 14b : celui du corps partagé, x vers la gauche du coureur, y vers le haut (0 = sol), z vers l'avant ;
le coureur reste sur place, ajouter 2,699 × t à z pour le faire avancer.
Les images figées du début et de la fin des vidéos ne sont pas dans les CSV.

## Étoffes

| | Masse (g/m²) | Traction chaîne / trame (N/m) | Cisaillement (N/m) | Flexion chaîne / trame (N·m) |
|---|---|---|---|---|
| Drapeau, polyester tissé | 110 | 15 000 / 15 000 | 56 | 8,0e-6 / 6,0e-6 |
| T-shirt, jersey de coton | 170 | 250 / 125 | 39 | 4,4e-6 / 2,6e-6 |
| Short, toile de polyester | 120 | 1 500 / 1 500 (abaissée, voir limites) | 45 | 5,0e-6 / 4,0e-6 |

Origine : traction du polyester d'après un tissu de 158 g/m² mesuré au Kawabata (PMC6316920, 2,29 % sous 500 gf/cm),
ramenée à la masse ; traction du jersey d'après l'ordre de grandeur du tricot de t-shirt « Gray Interlock » de Wang, O'Brien
et Ramamoorthi (2011) ; cisaillement et flexion pris dans les plages mesurées par Alam, Majumdar et Ghosh (2019, 15 toiles)
et du brevet US 5 427 156 (tricots), dont seuls des extraits ont été lus.
T-shirt : tour 1,20 m, longueur 0,71 m, manches montées de 23,5 cm, 0,94 m² et 168 g. Short : 42 cm, élastique de 74 cm au
repos, 69 g. Quatre pièces chacun, coupées à plat puis cousues par programme.

## Méthode

- **Tissu** : éléments finis triangulaires, membrane orthotrope en grandes déformations (Saint-Venant Kirchhoff), flexion
  par l'angle entre triangles, amortissement proportionnel à la vitesse de déformation, pas de temps explicites de 12 à
  15 µs en double précision. Contacts sommet-triangle et arête-arête entre nappes, frottement de Coulomb (0,3 entre
  nappes, 0,4 sur la peau). En 14b, un triangle écrasé sous le quart de son aire de repos fléchit comme s'il avait encore
  ce quart : sans ce plancher, sa flexion devient trop raide pour le pas de temps et le tissu s'y emballe (preuves).
- **Air** : Navier-Stokes par Boltzmann sur réseau (D3Q19 régularisé, sous-maille de Smagorinsky), maille de 2 cm. Chaque
  triangle est un marqueur de frontière immergée : l'air y prend la vitesse du tissu ; la force qu'il faut pour cela est la
  force de l'air sur ce triangle, et l'air reçoit l'opposé. Portance, traînée, sillage, air entraîné et abri d'un pli par
  un autre en sortent ensemble, sans coefficient réglé. Le frottement le long du drapeau, trop fin pour la maille, suit la
  loi de plaque turbulente Cf = 0,0592 Re^-0,2 (de mémoire, à vérifier).
- **Vent (14a)** : turbulence synthétique à divergence nulle, spectre de von Kármán. Intensité 20,9 % et échelle 48 m :
  Eurocode vent EN 1991-1-4, terrain de catégorie II, à 6 m de haut ; sur 8 s il en reste moins, voir le tableau du vent
  obtenu. Le même tirage sert aux trois vents.
- **14a** : 5 551 sommets (maille 16,7 mm), 5,9 millions de mailles d'air à 14 m/s, 4 à 7 s de mise en route non montrées.
- **Couplage** : la force de l'air sur le drapeau est tenue pendant un pas d'air (83 à 347 µs) ; sur le vêtement elle suit
  la vitesse du tissu à chaque sous-pas, sinon la maille y vibrait. L'effet sur le drapeau est nul à 2 % près (preuves).
- **14b** : 22 998 sommets (maille 8,5 mm), 11,0 millions de mailles d'air, peau rentrée de 0,6 maille pour l'air
  (preuves). Corps de `commun/humain`, course captée CMU 16_36, interpolée entre ses images à 120 Hz. Vent relatif =
  vitesse de course, le sol défile à la même vitesse. Le short puis le t-shirt sont tirés par leurs coutures autour du
  corps immobile, fusionnés, puis laissés au repos 2 s avec leur poids. La course part de cette pose ; les deux premières
  foulées après la transition ne sont pas enregistrées.
- **Images** : Cycles, une image calculée par image de vidéo ; au ralenti, toutes les images à 240 Hz (rien n'est
  interpolé).

Tout se relance depuis `scripts/14_tissu/` ; la commande est en tête de chaque fichier.

## Preuves

Lancées par `preuves.py` (tissu seul), `vent.py`, `preuve_air.py` et `14b_mannequin.py` (air), `mesures_drapeau.py`,
`14b_controle.py`, `14b_comparer.py` et `14b_accroc.py`. En gras, les écarts à connaître avant de se servir des valeurs.

| Essai | Attendu | Obtenu | Écart |
|---|---|---|---|
| Forces contre dérivée numérique de l'énergie | égales | | 6e-11 |
| Traction du drapeau, 100 et 490 N/m | 0,675 % et 3,188 % (module imposé) | 0,675 % et 3,188 % | < 1e-9 % |
| Traction du jersey, 5 et 20 N/m, deux sens | 2,19 / 8,04 % et 4,25 / 14,69 % | idem | 0,002 % |
| Chaînette, bande de 60 et 120 mailles | flèche 0,29234 m, tension 0,82215 N | 0,29251 m, 0,82196 N | +0,06 %, -0,02 % |
| Pendule de tissu, 25 et 50 mailles | 0,59939 Hz (chaîne pesante) | 0,59908 et 0,59975 Hz | -0,05 %, +0,06 % |
| Bande en porte-à-faux (flexion) | 41,5° (Peirce), 41,49° (elastica) | 41,18° puis 41,41° en affinant | -0,2 % |
| Drapé de Cusick, tissu P7 | 34,3 % (Gürarda et Çeven 2017) | 34,0 % (mailles 6 mm), 35,0 % (4 mm) | -0,3 et +0,7 point |
| Drapé de Cusick, tissu T2 | 31,1 % (même source) | 34,0 % (31,9 à 38,3 selon le tirage) | +2,9 points |
| **Drapé de Cusick, tissu P6, très souple** | 25,6 % (même source) | 57,5 % (6 mm), 40,3 % (4 mm), 19,0 % (3 mm) | **non convergé**, -6,6 points à 3 mm |
| Spectre du vent, 0,12 à 12,8 Hz | von Kármán | rapport 0,92 à 1,04 | 8 % au plus |
| Drapeau à Reynolds 200, air et tissu couplés | St 0,261 à 0,265 (Arranz et al. 2022 et ses références) | 0,255 (32 mailles), 0,263 (48 mailles) | -3 %, puis +0,1 % |
| Plaque dans le lit du vent, frottement | Cx 0,01088 (loi imposée) | 0,0098 à 0,0102 | -6 à -10 % |
| **Plaque carrée face au vent** | Cx 1,17 (de mémoire, à vérifier) | 1,51 (domaine 5 m), 1,43 (8 m), 1,39 (maille 3 cm) | **+19 à +29 %** |
| **Traînée du drapeau, vent lisse de 14 m/s** | Cx 0,061 (Eurocode, tableau 7.15) | 0,099 (maille 3 cm), 0,087 (2,5 cm), 0,083 (2 cm) | **+37 %** à 2 cm |
| **Traînée du drapeau, vent turbulent** | Cx 0,061 (même formule, faite pour la charge du mât) | 0,164 / 0,106 / 0,107 à 3 / 7 / 14 m/s | **+169 / +75 / +76 %** |
| Même traînée, petits drapeaux en soufflerie | Cx par face, de 4,3 à 13,4 m/s : 0,92 à 0,26 (étoffes lisses), 1,10 à 0,36 (rugueuses) ; ce sont les extrêmes de 42 drapeaux de 10 à 20 cm (Wilk et Skuta 2009, Cx donnés sur les deux faces, doublés ici) ; 0 à 0,55 (Raynaud et Mulleners 2026) | 0,11 à 0,16 | sous la première, dans la seconde, qui est trop large pour prouver quoi que ce soit |
| **Traînée tirée de la vitesse du bout**, vent lisse de 14 m/s : loi de Thoma, m v² / (ρ L U²) (Raynaud et Mulleners 2026, éq. 3.12) | 0,012 à 0,014 | 0,083 à 0,099 | **6 à 8 fois plus** |
| **Traînée tirée de la fréquence et du débattement du bout** : π²/2 · St² · m / (ρ L) (Moretti, même source, éq. 3.13) | 0,020 à 0,051 | 0,083 à 0,099 | **1,6 à 4 fois plus** |
| Fréquence du drapeau aux trois quarts de la longueur, St = f L / U, vent lisse de 14 m/s | 0,40 à 0,55 (Raynaud et Mulleners 2026) ; 0,4 à 0,6 (Virot 2013, cité par eux) | 0,43 / 0,50 / 0,58 aux mailles 3 / 2,5 / 2 cm ; 0,49 en refaisant celle de 2 cm | dans la plage, mais sous condition : raies sous St 0,25 ôtées |
| **La même au bout du drapeau, là où la source la mesure** | même plage | 1,51 / 1,53 / 1,62 ; 1,12 en refaisant | **hors plage, 2 à 3 fois trop vite** |
| Même drapeau, air repris à chaque sous-pas (couplage de 14b) au lieu d'une force tenue 83 µs (14a) | mêmes valeurs | traînée 15,11 contre 15,01 N ; fréquence moyenne 9,4 contre 9,3 Hz ; énergie cinétique 0,458 contre 0,465 J | +0,7 ; +2 ; -1,6 % |
| **Même fréquence, vent turbulent**, trois quarts de la longueur | même plage | 0,67 / 0,80 / 0,34 à 3 / 7 / 14 m/s | hors plage |
| Équilibre vertical du drapeau (mât, air, poids) | 0 | 0,0085 N au plus pour 1,78 N | 0,5 % |
| Bilan d'énergie du drapeau sur 8 s | constant | 0,011 / 0,04 / 0,24 J pour 0,60 / 6,1 / 35,8 J apportés par l'air | 1,9 / 0,7 / 0,7 % |
| Impulsion échangée entre tissu et air (couplage de 14b) | égale et opposée | | 5e-5 au plus par pas |
| Vêtement : poids contre appui du corps et air, 5 foulées | 2,327 N | 2,327 N | 0,0002 N |
| Bilan d'énergie du vêtement sur 5 foulées | constant | écart de 0,04 J ; le corps donne 4,9 J, dont 4,0 J passent dans l'air et 0,93 J sont dissipés dans le tissu | 0,8 % de ce que donne le corps, 4 % de ce que dissipe le tissu |
| Passage à travers le corps (471 images, sommets, milieux d'arêtes, centres : 136 863 points) | 2 mm au plus (consigne) | aucun point dedans | tenu |
| Arêtes du t-shirt qui percent le short, et l'inverse | 0 | 0 sur 40 images contrôlées | |
| Arêtes qui percent leur propre vêtement | 0 | 0 sur 68 433, sur les mêmes images | |
| **Flexion d'un triangle écrasé** : couture sous l'aisselle droite, reprise sans l'air de 2,04 à 2,06 s, sans puis avec le plancher | stable si la plus grande valeur propre du pas explicite reste sous 4 | point le plus rapide 85 puis 4,1 m/s ; énergie créée 0,073 puis 0,00002 J ; arêtes croisées 8 puis 0 ; valeur propre 222,5 puis 0,4 | **emballement** sans plancher ; rien avec |
| Tout le calcul sans puis avec ce plancher, 5 foulées | mêmes moyennes | ourlet du dos 88,6 et 88,6 cm ; montée 12,3 et 12,1 cm ; écart du dos 3,2 et 3,3 cm, du bas du dos 6,8 et 7,1 cm ; force de l'air 1,41 et 1,43 N | moins de 5 % |
| Convergence du vêtement : maille 12 puis 8,5 mm, air 2,5 puis 2 cm | mêmes valeurs | ourlet du dos 88,8 et 88,6 cm ; montée 11,7 et 12,1 cm ; écart du dos 3,5 et 3,3 cm ; traînée du tissu 1,56 et 1,43 N | 0 ; 3 ; 5 ; 9 % |
| **Grossissement d'un corps par la maille d'air** : sphère à Reynolds 100, 10 puis 20 mailles au diamètre | Cx 1,09 (valeur classique, de mémoire) | 1,29 puis 1,19 ; avec la peau rentrée de 0,6 maille : 1,091 puis 1,088 | **+19 puis +9 %** ; corrigé : 0,2 % |
| **Traînée du corps nu immobile à 2,70 m/s**, Cx sur sa silhouette de 0,53 m² | homme nu debout : Cx 0,9 à 1,2, soit 0,47 à 0,63 m² (Hoerner 1965, relevé par Schickhofer et Hanson 2021, tableau A.6) | 0,62 / 0,58 / 0,56 m² aux mailles 2,5 / 2 / 1,5 cm ; 0,54 en soufflerie large ; 0,51 (Cx 0,96) en soufflerie large et peau rentrée | dans la plage |
| **Traînée du corps nu en course** | 0,68 à 0,71 m² (Pecchiari et al. 2023, prolongé à 2,70 m/s, voir limites) ; Cx 0,8 à 0,91 en course dans les mesures plus anciennes (même tableau A.6) | 0,62 m² (Cx 1,17) ; 0,71 sans les deux corrections de l'air | -10 à -13 % sur la première ; **+29 %** au moins sur les secondes |
| Traînée du coureur habillé | même mesure, sur des coureurs aux membres nus ; aucune trouvée en habits amples | 0,71 m² ; 0,82 sans les deux corrections de l'air | +1 à +4 % |
| **Effet des deux corrections de l'air sur le vêtement** : même calcul (maille 8,5 mm, air 2 cm) sans puis avec, 5 foulées | mêmes valeurs | force de l'air sur le tissu 1,71 puis 1,43 N ; ourlet du dos 88,9 et 88,6 cm ; montée 12,7 et 12,1 cm ; écart du dos 3,3 et 3,3 cm, du bas du dos 6,7 et 7,1 cm | force **+20 %** sans elles |

Les mesures de Raynaud et Mulleners portent sur des drapeaux de papier de 10 à 20 cm : rapport de masse ρ L / m de 1,4 à
2,8 (15,2 ici : un drapeau cinq à dix fois plus léger devant l'air qui l'entoure) et Reynolds de 0,3 à 1,5 × 10⁵ (3 à 14 ×
10⁵ ici). La comparaison des fréquences et des traînées n'est donc **pas une validation** : elle situe un ordre de
grandeur. La seule validation du couplage est le drapeau à Reynolds 200. Les deux lois tirées du bout sont celles qui
rendaient le mieux leurs mesures (écart moyen de Cx 0,039 et 0,023) ; elles ne comptent pas le frottement le long du
drapeau, 0,010 à 0,012 ici.

Sources ouvertes pour ces comparaisons : Raynaud et Mulleners 2026, arXiv 2602.06237 ; Wilk et Skuta, TASK Quarterly
13 (1-2), p. 5-14, 2009 ; Gürarda et Çeven, Uludağ University Journal of The Faculty of Engineering 22 (1), 2017 ;
Schickhofer et Hanson, Journal of Biomechanics 122, 110457, 2021 (arXiv 2104.11976) ; Pecchiari, Legramandi, Gibertini et
Cavagna, Proc. R. Soc. B 290, 20231763, 2023 (PMC10716652) ; D'Angelo et al., Experiments in Fluids 67, 76, 2026. Virot 2013
et Hoerner 1965 sont cités par ces articles et n'ont pas été ouverts.

## Limites

- **Chaos** : la forme d'une image donnée dépend du tirage du vent et de la maille. Seules les moyennes sont des
  références, et elles viennent d'un seul tirage de 8 s. Sur quatre blocs de 2 s, l'erreur type de la traînée moyenne va
  de 1 à 6 % ; les rafales plus longues que 8 s n'y sont pas.
- **Traînée du drapeau trop forte** : +37 % sur l'Eurocode en vent lisse, +75 à +169 % en vent turbulent, 1,6 à 8 fois ce
  que donnent les lois tirées du mouvement du bout. Elle baisse encore quand la maille d'air s'affine. Aucun coefficient
  n'a été retouché pour s'en rapprocher. Elle est sortie du tableau des valeurs à retrouver, avec ce qui en
  dépend le plus : la tension au mât, l'allongement, la hauteur et la portée du bout à 3 m/s.
- **Bord libre** : il claque à 14 ou 15 Hz sous 14 m/s (St 1,1 à 1,6), environ trois fois plus vite que la vague
  principale et que la plage publiée. Aucune mesure n'a été trouvée pour un drapeau de cette taille et de cette masse.
- **Grossissement par la maille d'air (14b)** : le calcul de l'air étale chaque surface sur les mailles voisines et
  grossit les corps d'environ 0,6 maille par côté, soit 12 mm. Il est compensé en rentrant de 0,6 maille la peau que l'air
  voit (valeur trouvée sur la sphère à Reynolds 100, pas réglée sur le coureur). C'est juste en moyenne, pas pour le
  détail des manches et des bras, qui ne font que quatre mailles.
- **Comparer à un coureur mesuré** : Pecchiari et al. (2023) ont mesuré huit hommes de 1,77 m en moyenne, de 3 à 5 m/s,
  membres nus, avec un masque et un appareil dans le dos. Leurs deux formules, un peu prolongées, donnent 0,68 à 0,71 m²
  à 2,70 m/s pour 1,755 m ; leur part propre aux petites vitesses est très incertaine (0,216 ± 0,219). L'accord avec les
  0,71 m² du calcul situe un ordre de grandeur, il ne valide pas le t-shirt. Les 0,22 m² de D'Angelo et al. (2026) sont
  des sprinteurs à 8 m/s en combinaison serrée : ce n'est pas la bonne cible.
- **Vidéo 14a** : caméra basse en grand angle, le mât de gauche paraît penché alors qu'il est droit, et le haut du
  premier mât passe sous le titre. L'écart « bout » affiché est `bout_z_m` : positif vers la caméra, négatif à l'opposé.
  La traînée affichée, au ralenti aussi, est une moyenne sur 1/60 s : quatre lignes de `14a_drapeau_240hz.csv`.
- **Fente sombre à l'arrière de l'épaule (14b)** : c'est un pli pincé dans l'ombre, pas une couture ouverte. Toutes les
  coutures sont fusionnées, les seuls bords libres sont l'encolure, la ceinture et les cinq ourlets.
- **Plaque face au vent** +19 à +29 % : le même grossissement en explique à peu près la moitié (1 m paraît 1,04 à 1,06 m),
  le domaine une partie du reste.
- **Étoffes** : jersey, cisaillement et flexions choisis dans des plages publiées, pas mesurés sur un vrai coupon ; aucun
  frottement interne (hystérésis) ; amortissements réglés pour la stabilité, estimés. Tissus supposés étanches à l'air,
  alors qu'un jersey laisse passer un peu d'air.
- **Short** : raideur en traction abaissée de 16 000 à 1 500 N/m pour garder un pas de temps utilisable. 99 % des
  triangles s'allongent de moins de 2 % dans le sens des fils, mais quelques-uns atteignent 22 % à l'entrejambe, et 41 %
  en biais (25 % en moyenne sur la foulée pour le pire triangle) : une vraie toile n'y céderait presque pas, elle
  glisserait ou remonterait.
- **Drapé d'un tissu très souple** (P6, flexion d'environ 0,9e-6 N·m) : non convergé, ne pas s'en servir comme référence.
  Les étoffes des deux vidéos sont trois à neuf fois plus raides.
- **Plis plus petits que la maille** absents : 1,7 cm pour le drapeau, 0,85 cm pour le vêtement. Pas d'épaisseur de
  couture ni de col côtelé. Le grain des étoffes et les coutures à l'image sont des textures, décoratives.
- **Corps** : là où le bras touche le flanc et où les cuisses se touchent, la peau du corps partagé se traverse elle-même.
  Elle a été reculée de 20 mm au plus (5,5 mm en moyenne, sur 2,7 % de la peau) pour que le tissu ait la place d'exister.
  Calcul, contrôle et image se servent tous de cette même peau. Le corps ne sent pas le vêtement.
- **Course** : une seule foulée captée, répétée en boucle ; les bras sont écartés de 6° de plus que dans la capture et la
  mise en route du corps (0,5 à 2,25 s) est fabriquée, elle n'est pas montrée. Doigts, visage et cheveux sont décoratifs.
  Le report de la capture sur ce corps recalcule les genoux (voir `docs/15`) : la hanche s'écarte de la capture de -6,2 à
  +1,0° (1,6 à 2,4° en moyenne quadratique) et le genou de -12,9 à +1,1° (3,3 à 4,3°), d'après `csv/15b_course_etats.csv`.
  Sans effet sur le t-shirt ; sur l'ourlet du short, 1 cm d'ordinaire et 3 cm au plus.
- **Scènes** : écrites d'après les composants du moteur et contrôlées par `verifier_scenes.py` contre son API, jamais
  ouvertes dedans. L'exposition y est fixe à 0 EV, sans l'avoir vue : la régler une fois à l'œil, puis ne plus y toucher.
- Le mât et le sol n'arrêtent pas l'air du drapeau ; le mât est un cylindre de décor.
- Le budget conseillé de 35 min de carte graphique a été dépassé (convergences, reprises de calcul et images refaites).
