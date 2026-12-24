# 16 Feu et fumée

Un petit feu de sept bûches entre des pierres, calculé en entier : écoulement, combustion, suie, chaleur rayonnée et
lumière. Débit de chaleur imposé : 60 kW. Unités SI, Y vers le haut, 60 images/s, g = 9,81 m/s².
Sert aux phases 123 et 154.

## À viser, à ne pas viser

Un seul feu de référence pour toutes les lois : **60 kW, 0,40 m de diamètre (le cercle des pieds de bûches), posé au sol**, air à 20 °C.

**À viser dans le moteur : les lois publiées, tirées de mesures.**

- Hauteur des flammes sans vent : loi de Heskestad, 0,80 m, à 15 % près.
- Température sur l'axe, en moyenne : loi de McCaffrey, 873 °C à 0,3 m et 591 °C à 0,6 m (de −30 à +40 %), puis 401, 272 et 194 °C à 0,9, 1,2 et 1,5 m,
  à 20 % près. Dans la flamme (0,3 et 0,6 m), la loi vient d'un thermocouple qui lit trop bas : 1 000 K pour un gaz à 1 300 K. Le gaz du moteur peut donc être plus chaud que la loi.
- Vitesse sur l'axe : loi de McCaffrey, environ 4 m/s de 0,3 à 1,5 m, à 15 % près.
- Battement : loi 1,5 / racine(D), 2,4 par seconde, à 25 % près.
- Feu de 300 kW sur 0,8 m : la colonne « Loi publiée » de son tableau. Hauteur à 15 %, température de −30 à +40 % jusqu'à 1,5 m et à 20 % au-dessus, vitesse à 15 %, battement à 25 %.
- Pour l'œil : l'allure des trois vidéos (langues qui se détachent, fumée éclairée par le feu, flamme couchée par le vent).

**À ne pas viser : ce que le calcul rate, ou ce qui lui a été donné.**

- **Les températures du calcul au-dessus de 0,7 m** : 24 % de trop par rapport à la loi à 0,7 m, de 38 à 56 % entre 0,8 et 1,9 m. Le calcul n'est pas convergé, il change encore quand la maille diminue.
- **La lumière du feu et la suie** : la formation de suie est réglée à la main et dépend de la maille. À prendre à un facteur 3 près.
- **Le rayonnement reçu** : la part rayonnée (32 % de la chaleur) est imposée. Ce flux est un contrôle de cohérence.
- **Le débit de chaleur** (60 kW) est imposé, et le **battement du calcul** change trop d'un signal à l'autre pour servir.
- **L'inclinaison sous le vent** : calculée, sans loi publiée valable pour ce feu. C'est un ordre de grandeur.
- **Les hauteurs de flamme sous le vent, la plage de la pointe (5 % et 95 % des images) et les températures de la fumée de 16c** : calcul seul, non validé.
- **La lumière des vidéos** (exposition, ciel, lampe d'appoint sur la fumée de 16c) est un choix de prise de vue.

## Les vidéos

| Vidéo | Contenu | Durée du clip | Grille |
|---|---|---|---|
| `videos/16a_feu_sans_vent.mp4` | feu sans vent, au crépuscule, mire de 1 m | 10,0 s | 256 × 320 × 256, 6,25 mm (21 millions de cellules) |
| `videos/16b_feu_vent.mp4` | même feu, vent de 2 m/s à 1 m de haut avec bouffées, mire de 1 m | 8,0 s | 384 × 256 × 256, 6,25 mm (25 millions) |
| `videos/16c_panache.mp4` | la fumée du même feu, visible jusqu'à 9 m, vent de 0,4 m/s demandé à 1 m (0,34 en moyenne sur le clip), mire de 2 m | 8,0 s | 320 × 560 × 224, 20 mm (40 millions) |

On voit : la flamme et ses langues qui se détachent, la fumée éclairée par le feu, le sol, les pierres, le tronc et les
sapins éclairés par la lumière calculée de la flamme, les braises qui rougissent, quelques étincelles. Chaque vidéo : 0,8 s figée, vitesse
réelle, 0,8 s figée. Le panneau donne la chaleur dégagée, la pointe des flammes et le rayonnement reçu à 1 m ; en plus, l'axe à
60 cm (16a), le vent et les deux inclinaisons (16b), le vent et la fumée à 4 m (16c).

![Preuves](../images/16_preuves.png)

## Valeurs à retrouver dans le moteur

Hauteurs comptées depuis le sol. Le feu de référence est celui du début de la fiche.

<!-- tableau cibles -->
| Grandeur | Viser, sans vent | Tolérance | Calcul 16a (sans vent) | Calcul 16b (vent) |
|---|---|---|---|---|
| Hauteur où la flamme est présente la moitié du temps | 0,80 m au-dessus du sol (Heskestad) | 15 % | 0,79 m | 0,53 m |
| Hauteur que la pointe dépasse la moitié du temps | 0,80 m | 15 % | 0,82 m | 0,53 m |
| Pointe des flammes, 5 % et 95 % des images | rien : calcul seul, **ne pas viser** | — | 0,70 et 0,97 m | 0,48 et 0,62 m |
| Température sur l'axe à 0,3 m | 873 °C (McCaffrey, au thermocouple) | −30 à +40 % | 946 °C | hors de la flamme |
| Température sur l'axe à 0,6 m | 591 °C (McCaffrey, au thermocouple) | −30 à +40 % | 628 °C | hors de la flamme |
| Température sur l'axe à 0,9 ; 1,2 ; 1,5 m | 401 ; 272 ; 194 °C (McCaffrey) | 20 % | 583 ; 409 ; 279 °C : trop chaud de 48 ; 54 ; 49 %, **ne pas viser** | hors de la flamme |
| Vitesse sur l'axe à 0,3 ; 0,6 ; 0,9 ; 1,2 ; 1,5 m | 3,7 ; 4,3 ; 4,3 ; 4,1 ; 3,8 m/s (McCaffrey) | 15 % | 3,4 ; 4,2 ; 4,7 ; 4,6 ; 4,2 m/s | hors de la flamme |
| Battement | 2,4 par seconde (loi) | 25 % | 0,8 à 3,9 selon le signal et la méthode, **ne pas viser** | 0,9 à 2,8, **ne pas viser** |
<!-- fin -->

Deux règles pour la hauteur, à ne pas mélanger. « Présente la moitié du temps » : hauteur où la flamme se trouve sur une image sur
deux. « Pointe » : point le plus haut de chaque image, puis sa médiane. La loi de Heskestad donne la hauteur moyenne des flammes. Une flamme est
dite visible quand elle émet plus de 1 % de la lumière du point le plus brillant du profil moyen. Avec un seuil de 0,2 à 10 %, la hauteur de 16a va de 0,84 à 0,70 m et celle de 16b de 0,55 à 0,51 m.
Sous le vent, aucune loi ne sert de cible : la colonne 16b est le calcul seul, un ordre de grandeur.

**Mesurer la hauteur dans le moteur.** Les nombres qu'il rend n'ont pas la même définition que la loi. `flame_height` (outil `fire_measure`) est la hauteur sous laquelle
90 % de la chaleur est dégagée : dans 16a elle vaut 0,62 m quand la flamme visible fait 0,79 m, et sur le disque nu 1,01 m contre 0,86 m. `flame_tip` est le gaz le plus haut
à plus de 500 K au-dessus de l'air, à cet instant. Les deux partent de la source, pas du sol. Ne pas régler le moteur pour que `flame_height` vaille 0,80 m : juger d'abord sur la température et
la vitesse de l'axe. Avec le critère « axe moyen à 500 K », la loi de McCaffrey donne 0,69 m pour ce feu, pas 0,80 m.

Si on fait partir le feu à 0,25 m du sol au lieu du sol, la loi de McCaffrey monte et l'écart du calcul change : +8 % en moyenne entre 0,8 et 1,6 m
(de −2 à +12 %), mais −15 % entre 0,3 et 0,8 m. Ce choix ne règle donc pas l'écart, il le déplace. Il n'est utilisé nulle part ailleurs.

### Inclinaison sous le vent (16b) : calcul seul, pas une cible

Il y a deux angles, et ils ne disent pas la même chose. Sous ce vent, 7 % de la chaleur seulement est dégagée au-dessus des bûches : le bas de la
flamme est abrité, seul le haut se couche.

<!-- tableau vent -->
| Angle depuis la verticale, vent moyen de 2,0 m/s à 1 m | 16b (maille 6,25 mm) | Même feu, maille 12,5 mm | À comparer avec |
|---|---|---|---|
| **De la base à la pointe** : pied du foyer → milieu de la lumière à la hauteur de la pointe | 14 ± 6° ; 18° sur l'image moyenne | 12 ± 4° ; 16° | `lean` du moteur, qui donne 26° à 2 m/s |
| **Au-dessus des bûches** : pente entre le centre de la chaleur à la tête des bûches et celui de la chaleur au-dessus | 45 ± 10° | 50 ± 9° | rien dans le moteur : pente locale, ± 10° selon l'image et 6° selon la maille |
| De la base à la pointe, **disque nu** de 0,40 m, sans bûches ni pierres | pas calculé | 53 ± 8° ; 45° | `lean` du moteur (le cas le plus proche de `SmokeFire`) |
<!-- fin -->

Le vent est de 2 m/s à 1 m de haut. À hauteur de flamme il est plus faible : 1,5 m/s à 0,3 m, 1,7 à 0,45 m, 1,8 à 0,6 m. `SmokeFire`
prend un vent égal à toute hauteur : 2 m/s dans la scène 16b, comme à 1 m. Pour un vent juste à hauteur de flamme, lui donner 1,5 à 1,8 m/s.

Le `lean` du moteur (crates/heat/src/fire.rs) ne connaît pas les bûches et tombe entre les deux cas. Pour un feu nu, le calcul couche la flamme presque deux fois plus
que lui. Un seul essai, à grosse maille : c'est une piste, pas une cible.

### Fumée (16c) : calcul seul, pas une cible

La fumée penche et quitte l'axe : lire le point le plus chaud du plan (`t_max_…`), pas les colonnes `t_axe_…`, qui sont hors de la fumée dès 3 m.

<!-- tableau fumee -->
| Hauteur | 2 m | 3 m | 4 m | 6 m | 8 m |
|---|---|---|---|---|---|
| Écart de température au point le plus chaud du plan | 172 K | 80,3 K | 47,2 K | 22,0 K | 12,5 K |
| McCaffrey, moyenne sur l'axe, feu posé au sol | 108 K | 54,8 K | 33,9 K | 17,3 K | 10,7 K |
<!-- fin -->

Un maximum dépasse toujours une moyenne sur l'axe : les deux lignes se comparent en ordre de grandeur seulement. Elles se rapprochent en montant : 17 % d'écart à 8 m.

### Rayonnement reçu : imposé, pas une cible

La part rayonnée est fixée à 32 % de la chaleur (18 % pour le gaz naturel, 30 % pour le propane). Le flux à distance en découle presque
directement : c'est un contrôle de cohérence, pas une preuve de physique. Le moteur prend 30 % (`RADIANT_SHARE`), soit 6 % de moins.

<!-- tableau rayonnement -->
| Flux reçu par une plaque tournée vers le feu, à 0,5 m du sol | 16a | 16b | Point source (32 % de 60 kW) |
|---|---|---|---|
| à 1 m | 1,41 kW/m² | 1,38 kW/m² | 1,53 kW/m² |
| à 2 m | 0,374 kW/m² | 0,372 kW/m² | 0,382 kW/m² |
| à 1 m, si les bûches arrêtaient tout (16a) | 0,81 kW/m² (sans écran 1,41) |  |  |
| à 1 m, si les bûches arrêtaient tout (16b) |  | 0,60 kW/m² (sans écran 1,38) |  |
| à 1 m, si les bûches arrêtaient tout (16a, maille 12,5 mm) | 0,73 kW/m² (sans écran 1,39) |  |  |
| à 1 m, si les bûches arrêtaient tout (16b, maille 12,5 mm) |  | 0,62 kW/m² (sans écran 1,38) |  |
<!-- fin -->

Les bûches et les pierres ne font pas d'écran dans ces chiffres. Les 32 % sont mesurés à l'extérieur de feux de végétaux, donc une fois les écrans comptés :
la chaleur totale envoyée est bonne, sa répartition par direction ne l'est pas. Si les bûches arrêtaient tout ce qui les touche sans rien rendre, la plaque
recevrait environ la moitié. Le vrai flux est entre les deux.

### Suie et lumière : réglées, facteur 3

La vitesse de formation de la suie a été réglée pour tomber dans la plage mesurée sur des feux de végétaux. Le rapport NIST (5) donne deux séries de moyennes,
qui ne s'accordent pas :

| Rapport NIST TN 2314, suie en g par kg de végétal | Herbe (*little bluestem*) | Fibre de bois (*excelsior*) | Sapin de Douglas |
|---|---|---|---|
| Résumé et conclusions | 4,6 | 1,1 | 2,4 |
| Tableau 7 et paragraphe 3.4, moyenne (plage) | 5,03 (0 à 21) | 3,45 (0 à 15) | 4,12 (1,7 à 11) |

Les passages lus n'expliquent pas l'écart. Les 3,5 et 2,5 g/kg de 16a et 16b sont entre les moyennes de la première série ; contre la seconde, 16a égale la plus basse et 16b est au-dessous
des trois, dans les plages. Le réglage date de l'ancien temps de mélange (2,2 g/kg alors) et n'a pas été repris.

La suie dépend de la maille avec le même réglage : 1,7 fois plus à 12,5 mm qu'à 6,25 mm pour 16a, un peu moins pour 16b ; la lumière de 16b change d'un facteur 2,4.
**Ne pas prendre la lumière du feu à mieux qu'un facteur 3.** Sa couleur calculée est entre 1 500 et 1 650 K.

<!-- tableau lumiere -->
| Calcul | Suie sortie (g par kg de gaz) | Lumière émise (lm) | Lumière sortie malgré la suie (lm) | Couleur du corps noir le plus proche |
|---|---|---|---|---|
| 16a | 3,5 | 2 360 | 1 630 ± 16 % | 1 570 K |
| 16b | 2,5 | 2 290 | 1 290 ± 32 % | 1 610 K |
| 16c | 3,2 | 790 | 550 ± 12 % | 1 510 K |
| 16a, maille 12,5 mm | 6,0 | 2 100 | pas mesurée | 1 600 K |
| 16b, maille 12,5 mm | 2,0 | 960 | pas mesurée | 1 630 K |
| disque nu, maille 12,5 mm | 9,3 | 9 360 | pas mesurée | 1 610 K |
<!-- fin -->

16c a une maille de 20 mm : son feu est trois fois moins lumineux que celui de 16a. C'est un effet de la maille, pas de la physique.

## Feu de 300 kW sur 0,8 m (essai de la phase 123)

<!-- tableau v300 -->
| Grandeur | Maille 20 mm | Maille 40 mm | Loi publiée |
|---|---|---|---|
| **Hauteur avec le critère du moteur** : axe moyen lu à 0,3 m puis tous les 0,5 m, dernier point au-dessus de 500 K, plus 0,25 m | 1,55 m | 2,05 m | la loi de McCaffrey passée dans ce critère donne 1,55 m |
| Axe moyen à 500 K, lu finement | 1,41 m (-5 %) | 2,06 m (+39 %) | 1,485 m (Heskestad) |
| Axe au-dessus de 500 K la moitié du temps | 1,24 m | 1,94 m | 1,485 m |
| Hauteur sous laquelle 95 % ; 99 % de la chaleur est dégagée | 2,04 ; 2,60 m | 2,24 ; 2,95 m | pas la même grandeur que la loi |
| Écart de température à 0,6 ; 1 ; 1,5 ; 2 ; 3 ; 4 m | 909 ; 683 ; 469 ; 325 ; 140 ; 82 K | 1 089 ; 973 ; 749 ; 525 ; 219 ; 118 K | 853 ; 652 ; 435 ; 315 ; 160 ; 99 K (McCaffrey) |
| Vitesse aux mêmes hauteurs | 4,8 ; 5,2 ; 4,9 ; 4,7 ; 4,0 ; 3,8 m/s | 5,6 ; 6,8 ; 6,9 ; 6,3 ; 4,9 ; 4,1 m/s | 5,3 ; 5,9 ; 5,9 ; 5,8 ; 5,1 ; 4,6 m/s |
| Battement, selon le signal et la méthode | 0,89 à 2,42 par seconde | 1,64 à 2,28 | 1,68 (loi) |
<!-- fin -->

- **« 1,48 m mesuré » n'est pas une mesure** : c'est le résultat de la formule de Heskestad, 0,235 × 300^0,4 − 1,02 × 0,8 = 1,485 m.
- **Le critère du moteur est trop grossier.** Il lit l'axe tous les 0,5 m : il ne peut rendre que 1,05, 1,55 ou 2,05 m. À 1,3 m la loi donne 502 K, juste
  au-dessus du seuil : 2 K de moins et il rendrait 1,05 m. Conseil : lire l'axe tous les 5 à 10 cm.
- Une hauteur de flamme juste ne valide pas la température. À 40 mm l'axe est trop chaud de 72 % à 1,5 m. À 20 mm il est proche de la loi, mais la moyenne bouge encore :
  515 K sur la première moitié de l'essai, 428 K sur la seconde. Se fier à la loi, pas au calcul.
- Sur les deux brûleurs, une maille plus grosse donne une flamme plus chaude et plus haute. La maille de 10 cm de l'essai du moteur (`crates/render/tests/fumee.rs`, qualité basse) peut donc expliquer une partie de son écart.
  Ce n'est qu'une **piste**, à vérifier dans le moteur en changeant seulement la maille : le calcul d'ici n'est pas convergé et ne peut pas servir d'arbitre.

## Preuves

<!-- tableau preuves -->
| Essai | Attendu | Obtenu | Écart | Source |
|---|---|---|---|---|
| Brûleur de 30 cm, 45 kW, maille 6,25 mm : écart de température sur l'axe, 0,1 à 1,5 m | 853 à 144 K | 964 K à 0,2 m, 161 K à 1,5 m | +3 à +35 % (19 % en moyenne) | McCaffrey (1) |
| Même brûleur : vitesse sur l'axe, 0,2 à 1,5 m | 3,0 à 4,1 m/s | 3,0 à 4,3 m/s | -4 à +6 % (2 % en moyenne) | (1) |
| Feu de 300 kW, maille 20 mm : écart de température, 0,2 à 4 m | 853 à 100 K | 909 K à 0,6 m, 82 K à 4 m | -18 à +9 % (8 % en moyenne) | (1) |
| Même feu : vitesse, 0,6 à 4 m | 4,6 à 6,0 m/s | 3,8 à 5,2 m/s | -21 à -10 % (18 % en moyenne) | (1) |
| Feu de bois, 60 kW (16a) : écart de température, 0,3 à 1,9 m | 853 à 117 K | 926 à 161 K | -7 à +56 % (37 % en moyenne) | (1), feu posé au sol |
| Hauteur de flamme, feu de bois (16a), présence ; pointe médiane | 0,80 m | 0,79 ; 0,82 m | -1 % ; +2 % | Heskestad (2) |
| Même chaleur sur un disque nu, maille 12,5 mm, présence ; pointe médiane | 0,80 m | 0,86 ; 1,02 m | +8 % ; +27 % | (2) |
| Hauteur de flamme, 45 kW, 0,34 m, axe moyen à 500 K ; 95 % de la chaleur | 0,73 m | 0,77 ; 0,96 m | +5 % ; +31 % | (2) |
| Hauteur de flamme, 300 kW, 0,80 m, axe moyen à 500 K ; 95 % de la chaleur | 1,48 m | 1,41 ; 2,04 m | -5 % ; +37 % | (2) |
| Battement, 45 kW, chaleur de la moitié haute de la flamme : pic ; passages | 2,58 Hz | 2,2 ; 2,2 | -15 % ; -16 % | 1,5 / racine(D) (3) |
| Air entraîné, 45 kW, masse qui monte à 1,4 m du brûleur | 0,52 kg/s | 0,42 kg/s | -20 % | (1), profil supposé en cloche intégré jusqu'à l'infini |
| Bilan de masse, tous les calculs | entré = sorti + stocké |  | 0,10 % au plus | bilan |
| Bilan de chaleur, tous les calculs | gagné = sorti + stocké |  | 0,11 % au plus | bilan |
<!-- fin -->

Les écarts sur l'axe vont du pire au pire sur toutes les hauteurs de l'intervalle, lus dans `*_profils_moyens.csv`. Le bilan de chaleur se refait avec les seules
colonnes d'un CSV : moyennes de `chaleur_kw` + `chaleur_entree_gaz_kw` = `rayonne_impose_kw` + `chaleur_sortie_kw` + variation de `chaleur_stockee_kj` par seconde. `chaleur_entree_gaz_kw`
(1,9 kW, le gaz arrive à 650 K) manquait dans la première version : sans elle, l'écart était de 3,2 % de la chaleur dégagée (4,7 % de ce qui reste une fois le rayonnement retiré). Avec elle, il est de 0,02 % au plus sur les trois clips.

- **Température mesurée et température du gaz.** McCaffrey a lu ses températures avec un thermocouple de 1 mm, sans correction. Son rapport estime que
  l'instrument lit environ 20 % trop bas dans la flamme (1 000 K pour un gaz à 1 300 K). Comparer strictement seulement au-dessus de la flamme ; plus bas, un calcul trop
  chaud de 20 % n'est pas forcément faux.
- **Hauteur de flamme des brûleurs.** Elle vient de l'axe à 500 K et de la chaleur dégagée. La lumière de la suie n'y a pas de sens : aucun réglage n'a été fait pour ces gaz.
  Les hauteurs « visibles » de la première version sont retirées.
- **La constante de mélange est empruntée.** FDS a choisi la sienne (0,4) pour retrouver les hauteurs de Heskestad. Retrouver une hauteur proche de cette loi
  n'est donc pas une preuve indépendante.
- **Battement.** Seul le brûleur de 45 kW sert de preuve : tous ses signaux sauf un donnent 2,2 à 2,5 par seconde. Pour le feu de bois et le feu de 300 kW, la fréquence change du simple au
  double ou plus selon le signal et la méthode : aucune conclusion.
- **Inclinaison.** La loi de l'American Gas Association, telle que la cite (4), s'écrit cos θ = 1 / racine(u*), avec u* = u / (g m D / ρ)^(1/3). Ici D = 0,40 m et
  m = 27,6 g/m²/s (3,46 g/s sur ce disque). Le résultat dépend de deux choix, la masse volumique ρ du gaz et la hauteur où l'on prend le vent u :

<!-- tableau aga -->
| Masse volumique du gaz prise dans la loi | vent 2,0 m/s | vent 1,8 m/s | vent 1,5 m/s |
|---|---|---|---|
| gaz de bois à 650 K : 0,48 kg/m³ | 57° | 54° | 50° |
| air à 20 °C : 1,20 kg/m³ | 62° | 60° | 57° |
| vapeur de gaz naturel liquéfié (celle du rapport) : 1,85 kg/m³ | 64° | 62° | 59° |
<!-- fin -->

  Les 53 à 57° de la première version étaient ceux du gaz de bois à 650 K, vent de 1,7 à 2 m/s. La loi est faite pour de grandes nappes de gaz, sans bûches : ce feu est hors
  de son domaine, elle ne sert pas de preuve. Le `lean` du moteur a la même forme avec une autre vitesse de référence, tirée de la chaleur : il donne 26°.

### Finesse de la maille

<!-- tableau finesse -->
| Cas | Maille | Durée moyennée | Hauteur : axe à 500 K ; 95 % de la chaleur | Écart de température | Loi |
|---|---|---|---|---|---|
| 45 kW | 25 mm | 7,0 s | 1,06 ; 1,11 m | 1 074 ± 32 K à 0,6 m (+111 %) | 0,73 m ; 509 K |
| 45 kW | 12,5 mm | 7,0 s | 0,98 ; 1,00 m | 885 ± 30 K à 0,6 m (+74 %) | 0,73 m ; 509 K |
| 45 kW | 6,25 mm | 7,0 s | 0,77 ; 0,96 m | 683 ± 55 K à 0,6 m (+34 %) | 0,73 m ; 509 K |
| 300 kW | 40 mm | 15,0 s | 2,06 ; 2,24 m | 749 ± 47 K à 1,5 m (+72 %) | 1,48 m ; 435 K |
| 300 kW | 20 mm | 15,0 s | 1,41 ; 2,04 m | 469 ± 30 K à 1,5 m (+8 %) | 1,48 m ; 435 K |
| bûches, 60 kW | 12,5 mm | 10,0 s | 1,13 ; 0,74 m | 443 ± 8 K à 1,2 m (+76 %) | 0,80 m ; 252 K |
| bûches, 60 kW | 6,25 mm | 10,0 s | 1,01 ; 0,70 m | 389 ± 12 K à 1,2 m (+54 %) | 0,80 m ; 252 K |
| disque nu, 60 kW | 12,5 mm | 7,0 s | 0,91 ; 1,18 m | 340 ± 24 K à 1,2 m (+35 %) | 0,80 m ; 252 K |
<!-- fin -->

« ± » : bruit de la moyenne, tiré des moyennes seconde par seconde.

**Non convergé.** Sur les brûleurs, la température baisse fortement à chaque fois que la maille diminue. À 45 kW, le calcul le plus fin reste au-dessus de la loi. À 300 kW, il passe
au-dessous vers 2,3 m. Rien ne dit que la maille suivante serait plus proche : on ne sait pas où le calcul s'arrêterait. Pour le feu de bois, la hauteur de flamme bouge de 4 %
entre 12,5 et 6,25 mm et l'inclinaison au-dessus des bûches de 6°.

Le disque nu (`sol60_g2`) sort lui aussi trop chaud, d'environ 30 % au-dessus de 0,6 m. Les bûches ne sont donc pas la seule cause de l'écart de 16a : le calcul chauffe trop par lui-même.

### Correction du temps de mélange

Le temps de mélange d'une maille est celui de FDS 6 : 0,4 × maille / racine(2/3 k), avec k l'énergie de la turbulence de sous-maille (6). Dans la première version, le code avait
racine(2 k) : le gaz se mélangeait et brûlait 1,73 fois trop vite dans les mailles limitées par la turbulence. **Tous les calculs livrés ici, les trois clips compris, ont la bonne formule.**
Même cas, même maille, avant et après :

<!-- tableau melange -->
| Cas | Hauteur : axe à 500 K | 95 % de la chaleur | Flamme visible la moitié du temps | Écart de température (loi) | Suie sortie (g/kg) | Lumière émise |
|---|---|---|---|---|---|---|
| 45 kW, 12,5 mm | 0,97 → 0,98 m | 0,95 → 1,00 m |  | 923 ± 38 → 885 ± 30 K à 0,6 m (509) |  |  |
| 45 kW, 6,25 mm | 0,66 → 0,77 m | 0,82 → 0,96 m |  | 586 ± 29 → 683 ± 55 K à 0,6 m (509) |  |  |
| 300 kW, 40 mm | 2,13 → 2,06 m | 2,12 → 2,24 m |  | 789 ± 53 → 749 ± 47 K à 1,5 m (435) |  |  |
| 300 kW, 20 mm (pas de temps aussi changé : CFL 1,1 → 1,3) | 1,68 → 1,41 m | 1,97 → 2,04 m |  | 585 ± 14 → 469 ± 30 K à 1,5 m (435) |  |  |
| 16a à 12,5 mm | 1,10 → 1,13 m | 0,68 → 0,74 m | 0,74 → 0,76 m | 583 ± 3 → 590 ± 4 K à 0,9 m (381) | 5,3 → 6,0 | 4 240 → 2 100 lm |
| **16a**, 6,25 mm | 1,01 → 1,01 m | 0,66 → 0,70 m | 0,77 → 0,79 m | 577 ± 8 → 563 ± 14 K à 0,9 m (381) | 2,2 → 3,5 | 4 500 → 2 360 lm |
| 16b à 12,5 mm |  | 0,45 → 0,46 m | 0,50 → 0,51 m |  | 2,1 → 2,0 | 2 340 → 960 lm |
| **16b**, 6,25 mm |  | 0,46 → 0,47 m | 0,53 → 0,53 m |  | 2,2 → 2,5 | 4 260 → 2 290 lm |
| **16c**, 20 mm |  | 0,71 → 0,77 m | 0,69 → 0,72 m |  | 4,3 → 3,2 | 2 200 → 790 lm |
<!-- fin -->

- La chaleur se dégage un peu plus haut dans tous les cas. La lumière du feu de bois est divisée par 2 environ, par 3 pour 16c.
- Température : pas d'effet clair. Elle monte à 45 kW, baisse à 300 kW, et ne bouge pas plus que le bruit pour 16a. L'écart le plus grand à la loi passe de 19 à 35 % à 45 kW et de 36 à 18 % à
  300 kW. Aucun des deux ne prouve la formule.
- 16a et 16b : hauteur de flamme +3 % au plus, inclinaisons à moins de 2° près. Les conclusions de cette fiche ne dépendent donc pas de la correction, sauf pour la lumière.

Sources ouvertes : (1) McCaffrey, NBSIR 79-1910 (1979) ; (2) formule de Heskestad citée par arXiv 2008.12209 ; (3) Cetegen et Ahmed, 1993,
lu en extrait de recherche ; (4) loi de l'American Gas Association, citée par un rapport de la FERC ; (5) NIST TN 2314 (part
rayonnée de feux de végétaux, suie de 0,11 à 0,46 %, 8,7 m²/g) ; (6) FDS, guide technique, chapitre de la combustion. EPA AP-42, section 1.9, lu en extrait : 17,3 g de fumée
par kg de bois.
De mémoire, à vérifier : formule chimique du gaz de bois, chaleurs massiques des gaz, 13,1 MJ par kg d'oxygène (Huggett), hauteurs mesurées couramment
à 10 ou 15 % de la formule de Heskestad.

## Fichiers

- `csv/16a_feu_sans_vent.csv`, `16b_feu_vent.csv`, `16c_panache.csv` (60 Hz, une ligne par image). Colonnes principales :
  - `chaleur_kw`, `flamme_pointe_m`, `hauteur_99_chaleur_m` (99 % de la chaleur est dégagée dessous) ;
  - `inclinaison_base_pointe_deg` et `inclinaison_dessus_buches_deg` : les deux angles définis plus haut ;
  - `t_axe_…_k`, `vy_axe_…_m_s` : axe vertical du foyer, hauteur dans le nom (0,3 à 1,5 m ; 1 à 9 m pour 16c) ;
  - `flux_1m_…`, `flux_2m_w_m2` : plaques tournées vers le feu, à 0,5 m du sol ; `rayonne_impose_kw` : 32 % de la chaleur ;
  - `flux_1m_ecran_buches_w_m2` : le même flux si les bûches arrêtaient tout ; `couleur_k` : corps noir le plus proche de la lumière sortie ;
  - `panache_debit_plan_1_4_m_kg_s`, `gaz_brule_part_plan_1_4_m`, `suie_debit_plan_1_4_m_mg_s` : ce qui traverse le plan à cette hauteur (3 et 10 m pour 16c). En 16b,
    84 % du gaz brûlé sort par les côtés avant 1,4 m : pour toute la suie, prendre `suie_sortie_tous_bords_mg_s` ;
  - `lumiere_sortie_lm`, `suie_presente_mg`, `chaleur_entree_gaz_kw`, `chaleur_sortie_kw`, `chaleur_stockee_kj`, `vent_1m_m_s` (vent imposé à l'entrée) ;
  - 16c : `t_max_2_0_k` à `t_max_8_0_k`, point le plus chaud du plan.
- `*_profils_moyens.csv` : moyennes sur l'axe, par hauteur, avec écart-type, chaleur par mètre, loi de McCaffrey, et intermittence pour les feux de bois.
- `*_profils_travers.csv` : température et vitesse en travers (axe X), à plusieurs hauteurs.
- `csv/16_validation_*.csv` : `v45` (brûleur de McCaffrey, 45 kW), `v300` (300 kW sur 0,8 m), `16a_g2` et `16b_g2` (les clips à 12,5 mm), `sol60` (60 kW de gaz de bois sur un
  disque nu), `sol60v` (le même dans le vent de 16b). `_g2` : maille doublée ; `_g4` : quadruplée. Sur les brûleurs, pas de colonne de suie, de lumière ni de flamme visible.
- `images/16a_feu_sans_vent.jpg`, `16b_feu_vent.jpg`, `16c_panache.jpg` : une vignette par vidéo. `images/16_preuves.png` : courbes contre les lois.
- `scenes/16_buches.glb`, `16_pierres.glb`, `16_foyer.json` : le foyer, maillages et cotes. `16a_…`, `16b_…`, `16c_….sescene` : le
  même feu avec `SmokeFire`, la caméra et la mire ; `.json` : les réglages du calcul. Ces scènes n'ont pas été ouvertes dans le moteur.
  Copier les deux `.glb` dans le dossier d'assets : le moteur y cherche ses modèles.

Ce que les scènes ne reprennent pas : le tronc, les sapins, les braises, les étincelles et la lampe d'appoint de 16c. Le feu du moteur y part de 5 cm de haut (le lit de braises) : ajouter 5 cm à ses
hauteurs pour les compter depuis le sol. Son `soot` de 0,015 est la valeur du moteur pour le bois, soit 19 mg/s de suie (il compte 46,4 MJ par kg brûlé) ; le calcul en sort 12 en 16a, 8 en 16b et 11 en 16c.
En qualité haute, d'après son code, sa maille est de 2,5 cm en 16a, 2,7 cm en 16b et 10 cm en 16c.

Dans les scènes, tout effet qui change l'image selon son contenu est coupé (exposition automatique, halo, vignettage, grain, flou, étalonnage) et l'exposition est
fixe : +7,45 IL pour 16a et 16b, +10,55 pour 16c, pour que la luminance blanche de la vidéo vaille 1. Le moteur donne son vent à 10 m : les scènes portent 2,99 m/s (16b) et
0,60 m/s (16c), qui font 2 et 0,4 m/s à 1 m avec une rugosité de 1 cm.

## Paramètres

- Foyer : 7 bûches de 40 à 47 cm, rayon 26 à 35 mm, en pyramide (haut à 0,48 m), pieds sur un cercle de 0,17 m de rayon ; 11 pierres
  autour, à 0,37 m ; lit de braises de 0,15 m de rayon et 4,5 cm de haut.
- Gaz de bois : CH1,7 O0,74, 17,3 MJ/kg, 1,32 kg d'oxygène par kg, sorti à 650 K ; débit constant de 3,46 g/s, soit 60 kW. Il sort
  surtout des faces tournées vers le centre (0,31 m² actifs, 11 g/m²/s).
- Part rayonnée : 0,32 pour le bois, 0,18 pour le gaz naturel, 0,30 pour le propane. Air à 20 °C, 1,204 kg/m³.
- Suie, vitesse de formation (réglée) : 1,2 × 10⁷ pour 16a, 16b, `sol60` et `v45` ; 2,2 × 10⁷ pour 16c ; 2,0 × 10⁷ pour `v300`.
- Vent 16b : 2 m/s à 1 m, profil logarithmique (rugosité 1 cm), bouffées de 18 % en écart-type, tourbillons de 0,8 m.
  Vent 16c : 0,4 m/s, bouffées de 25 %, tourbillons de 1,5 m ; 0,335 m/s en moyenne sur les 8 s du clip.
- Fumée : suie calculée ; goudrons imposés, 3 g/kg de gaz (bois sec) en 16a et 16b, 17,3 g/kg en 16c (bois qui fume).
- Photo de 16a et 16b : luminance rendue blanche 180 cd/m² (260 dans la première version, dont le feu était deux fois plus lumineux ; le sol et le tronc gardent la même clarté à l'écran),
  balance 4 500 K, ciel de 6 lux. 16b est éclaircie (valeurs affichées à la puissance 0,8) pour voir le décor : ne pas comparer ses niveaux de gris à ceux de 16a.
- Photo de 16c : 21 cd/m², balance 4 600 K, ciel de 6 lux (42 cd/m² et 12 lux dans la première version). **Une lampe d'appoint éclaire la fumée** par la gauche, pour la détacher du ciel : 30 000 cd,
  5 000 K, placée à (−14 ; 0,5 ; −3) m, visant (1,5 ; 6,8 ; 0), pleine à moins de 12° de son axe, nulle à 19°. Elle n'éclaire que la fumée, pas le décor. La quantité de fumée est celle du calcul.

## Méthode

1. **Écoulement** (`solveur.py`, NVIDIA Warp) : faible nombre de Mach, la masse volumique suit la température. Grille décalée, Runge-Kutta
   d'ordre 3, flux d'ordre 5 limités, tout en forme conservative. Turbulence de sous-maille de Vreman (c = 0,025). Pression par
   gradient conjugué préconditionné par multigrille : divergence restante de 1 % au plus.
2. **Combustion** : deux grandeurs transportées, le gaz de bois total et le gaz pas encore brûlé. Il brûle à la vitesse du
   mélange avec l'air, avec le temps de mélange de FDS 6. La température vient du bilan de chaleur : elle n'est jamais imposée.
3. **Suie** : elle se forme dans le gaz riche et chaud, puis brûle dans l'air chaud. C'est elle qui brille.
4. **Lumière** (`rendu.py`) : lancer de rayons sur la grille entière. Émission = corps noir à la température calculée × absorption de
   la suie. Aucune couleur choisie. La fumée diffuse la lumière de la flamme et du ciel, avec ses ombres. Pose de 1/120 s.
5. **Décor** (`scene_blender.py`, Cycles) : une image par source de lumière, pour 10 à 24 sources placées dans la flamme, plus le ciel et les braises.
   À chaque image, `composer.py` les additionne avec la puissance et la couleur calculées à cet instant.
6. **Braises** (`surfaces.py`) : bilan de chaleur d'une couche de charbon, oxydée selon l'air qui arrive. Couleur : corps noir.

Commandes : `bash scripts/16_feu/tout.sh` refait tout (environ 55 minutes de RTX 5070 Ti) ; `tout.sh clips` refait seulement les trois vidéos (41 minutes).
`mesures.py monter 16a` refait les panneaux et la vidéo à partir des images sans habillage, gardées sans perte dans `travail/16_feu/nu/`. `fiche.py` réécrit les tableaux de cette fiche à partir
des mesures, elles aussi gardées dans `travail/16_feu/` : `mesures.py`, `figures.py`, `scenes.py`, `fiche.py` et `verifier.py` marchent sans carte graphique. L'exposition se change dans
`composer.py`, puis `composer.py nu`, tant que les couches de rendu (`travail/16_feu/16?/couches`, 6 Go) sont là.
`verifier.py` relit les CSV, les vidéos et les scènes sans le reste du programme.

## Limites

- **Axe trop chaud, non convergé** : voir « À viser, à ne pas viser ».
- **Débit de gaz imposé.** Les bûches ne brûlent pas toutes seules : le gaz sort à débit constant, avec une répartition choisie (faces
  intérieures, par plaques). Les bûches ne s'usent pas et ne tombent pas. La chaleur affichée bouge un peu, car le mélange change.
- **Part rayonnée constante** (0,32) : elle ne dépend ni de la suie ni du vent. La suie calculée rayonne seule 5 à 8 kW sur les 19 kW attendus ; le reste
  viendrait du gaz chaud, non séparé ici.
- **16c est grossière près du feu** (20 mm) : seule la fumée au-dessus de 1 m compte. Elle porte 6 à 8 g de suie par kg entre 1 et 6 m de haut, plus que
  les 1 à 5 mesurés en moyenne. À 10 m, la moitié de la fumée est déjà sortie par les côtés du calcul.
- **Haut du panache dans 16c** : on suit la fumée jusqu'à 9 m, de plus en plus pâle. Elle est plus claire que le ciel de 20 % vers 6 m, 18 % à 8 m, 15 % à 8,8 m et 13 % à 9,3 m
  (médianes, `mesures.py contraste`), grâce à la lampe d'appoint. Sans lampe elle serait sombre sur le ciel, comme dans la première version (2,5 % à 8,8 m).
- **Fumée blanche** : quantité imposée, diluée comme le gaz brûlé, visible sous 300 °C. Pas de gouttes d'eau, pas de cendres.
- **Décoratif** : nombre d'étincelles (9 par seconde), dessin fin des braises, sol, herbe, arbres. Les étincelles suivent l'écoulement calculé.
- **Photo** : exposition, balance des blancs, lampe d'appoint de 16c, halo (3 %) et courbe choisis. Pas de tremblement d'air chaud devant le décor.
- **Vent** : bouffées faites d'ondes planes imposées à l'entrée, pas un vent mesuré. En 16b, les bords du calcul sont à
  0,7 m en amont, 1,7 m en aval, 0,8 m sur les côtés et 1,6 m de haut. La valeur affichée est le vent imposé à l'entrée.
- Pas de passage au ralenti : les trois vidéos sont à vitesse réelle, et le CSV a une ligne par image.
- Aucune vidéo réelle n'a servi de comparaison : le calcul est comparé aux lois publiées seulement.
