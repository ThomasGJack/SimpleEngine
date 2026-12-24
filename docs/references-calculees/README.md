# Références calculées : lumière, choc, grains, tissu, marche, feu, moteur

Sept sujets préparés par le mainteneur le 24 décembre 2026 pour la feuille de route 3 : 19 vidéos à 60 images par seconde, 115 tableaux CSV, des scènes, des sons, et une fiche par sujet. Tout est calculé, rien n'est filmé, sauf les mouvements de marche et de course, qui viennent de vraies captures (université Carnegie Mellon).

**À lire d'abord :** [`LIRE_EN_PREMIER_CONSIGNES.md`](LIRE_EN_PREMIER_CONSIGNES.md), puis la fiche du sujet, puis seulement ses CSV.

## Règles d'emploi

1. Ordre de confiance : la valeur publiée ou mesurée citée dans la fiche, puis le CSV, puis la vidéo.
2. Un CSV contient tout le calcul, y compris ce qu'il rate. Ce que la fiche marque « ne pas viser » n'est jamais une cible, même affiché à l'écran.
3. Aucun paramètre physique ne change pour cacher un écart : l'écart s'écrit.
4. Tissu, feu et grains sont chaotiques : on compare des moyennes, jamais image par image.
5. Les scènes `.sescene` n'ont jamais été ouvertes dans le moteur. Une scène qui diffère de sa fiche se corrige avant tout réglage.

## Sujets et phases

| Sujet | Fiche | Phase | Ce qui sert de cible |
|---|---|---|---|
| 11 Pièce, jour et nuit | [`11_lumiere.md`](docs/11_lumiere.md) | 186 | trois images calculées par lancer de chemins, vérifiées par un second traceur |
| 12 Choc de voiture | [`12_choc.md`](docs/12_choc.md) | 187 | essais de vraies voitures (Euro NCAP, NHTSA). La voiture calculée est trop molle |
| 13 Sable, neige, boue | [`13_sable_neige_boue.md`](docs/13_sable_neige_boue.md) | 188 | angle de talus, coulées et affaissements publiés, forces du pied |
| 14 Drapeau, vêtement | [`14_tissu.md`](docs/14_tissu.md) | 189 | place et mouvement du tissu. Ce sont des calculs : aucune mesure en face |
| 15 Marche, course, virage, escalier | [`15_marche.md`](docs/15_marche.md) | 190 | mouvements captés et valeurs publiées |
| 16 Feu de bois | [`16_feu.md`](docs/16_feu.md) | 191 | lois publiées de Heskestad et de McCaffrey |
| 17 Moteur 4 cylindres | [`17_moteur.md`](docs/17_moteur.md) | 182 et 183 | régimes, accélérations, passages de rapport |

## Ce qui est ici, ce qui est ailleurs

Ce dossier garde les fiches telles quelles, les CSV qui servent aux critères des phases et les réglages JSON. Les fiches citent aussi des fichiers absents d'ici : vidéos, images EXR, sons, scènes, maillages, scripts et autres CSV, soit environ 950 Mo. Ils sont dans la bibliothèque du projet, dossier `references/SimpleEngine-references/`, avec la même arborescence. Les 1,1 Go d'anciennes versions et de contrôles (`verif/`), que les consignes interdisent pour régler, restent dans le zip du mainteneur ; seuls les historiques de corrections ont été copiés.

## Relecture du 24 décembre 2026

- Les 19 vidéos ont été regardées sur huit images chacune. Les sons n'ont pas été écoutés.
- Valeurs relues dans les CSV et conformes aux fiches : 0 à 100 km/h (8,05 s), régimes des passages (6 385, 6 338 et 6 319 tr/min) et des coups de gaz (3 540, 4 215 et 5 890), hauteur et portée moyennes des drapeaux à 7 et 14 m/s, cadence, foulée et appuis de la marche et de la course, lois du feu à 60 et 300 kW.
- Le pic du choc contre le mur est de 23 g dans `12a_choc_mur.csv`, qui n'a qu'une ligne par image, contre 26,7 g dans la fiche. Aucun des deux n'est une cible.
- Les défauts du moteur cités dans les fiches viennent d'une lecture du code. Trois ont été revus dans la version 0.2.1 : air coupé pour un vêtement quand le vent est nul, vent lu en un seul point par tissu, et hauteur des flammes prise à 90 % de la chaleur. Les autres restent à confirmer.
- Aucune vidéo de liquide dans ce lot : la phase 185 attend toujours la sienne.
