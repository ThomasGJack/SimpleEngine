# 17 Son de moteur

Un 4 cylindres essence de 2,0 L calculé en entier : combustion, soupapes, ondes dans l'admission et l'échappement,
boîte et voiture. Le son sort de ce calcul, aucun enregistrement n'a servi. Unités SI, 60 images/s, g = 9,81 m/s².
Sert à la phase 183 et au son moteur (`crates/audio/src/motor/`).

| Vidéo | Contenu | Durée du clip |
|---|---|---|
| `videos/17a_demarrage_ralenti_coups_de_gaz.mp4` | démarreur, ralenti, trois coups de gaz, régime tenu vers 3 200 tr/min, arrêt | 26,0 s |
| `videos/17b_acceleration_frein_moteur.mp4` | départ, 1re, 2e, 3e, 4e à fond avec les passages, puis pied levé | 24,4 s |

On voit : le moteur en coupe avec ses quatre pistons, seize soupapes et deux arbres à cames, le gaz des cylindres
coloré par sa température calculée, une règle de 0,5 m, le compte-tours, le rapport, la vitesse, le papillon, la
charge, la fréquence de l'ordre 2 (« injection coupée » s'affiche à côté quand rien n'explose), la pression des quatre
cylindres sur un cycle, la pression le long des conduits du cylindre 1 (repère de 1 m, laine des silencieux en beige),
et le spectrogramme avec les ordres 2, 4 et 6. Chaque vidéo : 0,8 s figée, vitesse réelle avec le son, 0,8 s figée,
8 s de ralenti muet (×30 au ralenti moteur, ×160 en 3e à fond), 0,8 s figée.
La vidéo a trois pistes de son : échappement (par défaut), compartiment moteur, habitacle.

## Valeurs à retrouver dans le moteur

À savoir d'abord : **1 287 kg résistent à l'accélération, pas 1 250** (roues qui tournent). Voir « Masse qui résiste à
l'accélération », avec la formule.

**Cibles.** Elles tiennent à la cinématique, à la masse et au couple. Celles de 1re, 2e et 3e recoupent la vidéo de référence du
mainteneur (`docs/reference-corps-voiture/README.md`, branche `origin/docs/roadmap-3-reference-physique` du moteur).

| Test | Résultat attendu | Tolérance conseillée |
|---|---|---|
| Combustions par seconde, moteur allumé, tout régime | régime / 30 (28,3 Hz à 850, 100 à 3 000, 200 à 6 000) | 0,5 % ; 0,4 Hz si on lit `check_engine_sound`, dont le pas est de 0,73 Hz |
| Ralenti (17a, 3,5 à 6,4 s) | 861 ± 7 tr/min | 20 tr/min |
| Démarreur, moyenne, colonne `demarreur` = 1 (0,25 à 0,93 s) | 214 tr/min ; 209 avant l'injection (0,25 à 0,73 s) | rester entre 150 et 250 tr/min, plage de la vidéo du mainteneur |
| Coups de gaz (17a), avec la pédale du CSV | pics à 3 540, 4 215 et 5 890 tr/min | 5 % |
| Retour sous 950 tr/min après le pic | 1,85, 2,03 et 2,48 s | 0,5 s |
| Plus forte accélération, embrayage fermé, 1re, 2e, 3e | 0,526, 0,318 et 0,204 g | 5 % |
| Accélération moyenne à fond : 1re de 3 400 à 6 100 tr/min, 2e de 4 000 à 6 100, 3e de 4 500 à 6 100, 4e de 4 500 à 4 940 | 0,49, 0,31, 0,19 et 0,11 g | 5 % |
| Passages de rapport | 57, 97 et 141 km/h, 0,47 s sans couple | 3 % ; 0,05 s |
| Régime avant et après le passage | 6 385 à 3 724 (l'embrayage patine encore ; les roues seules donnent 3 603 à 56,5 km/h), 6 338 à 4 251, 6 319 à 4 495 tr/min | 5 % |
| 32 km/h en 1re, embrayage fermé | 3 572 tr/min | 2 % |
| 0 à 100 km/h, depuis le premier mouvement (1,47 s dans 17b) | 8,0 s | 0,3 s |
| Échappement, même régime, pied levé contre pleine charge | nettement plus bas pied levé | le sens seulement |

**Repères de ce calcul, à ne pas viser.** Aucune mesure ne les valide, ou une valeur de référence les contredit.

| Valeur | Ici | Pourquoi |
|---|---|---|
| Échappement à 1 m, régime tenu, pleine charge | 80 dB(A) à 2 000 tr/min, 85 à 3 500, 92 à 5 000, 95 à 6 000 ; 55 au ralenti | ligne d'échappement inventée ; à l'arrêt, 0,6 à 6,7 dB sous des voitures réelles ; dans 17b, 3 à 9 dB(A) de moins au même régime |
| Échappement, pied levé contre pleine charge | 7 à 13 dB(A) de moins de 1 000 à 6 500 tr/min ; ordre 2 : 4 à 8 dB de moins | seul le sens est connu |
| Niveau de chaque ordre, irrégularité, clarté, montée du niveau avec le régime | tableau suivant | dépendent des longueurs choisies ; cycles trop réguliers |
| Compartiment et habitacle | tous les niveaux | bruit de bloc calé sur une loi générale, habitacle estimé |
| Bascule du bloc | 0,05° au ralenti ; 2,3°, 2,4° et 3,2° aux coups de gaz | supports choisis à la main. La vidéo du mainteneur montre 0,1 à 0,2° au ralenti et 2,6 à 2,9° plein gaz : viser cela |
| Démarreur, détail | de 112 à 341 tr/min une fois lancé, pic à 1 680 après la prise | démarreur et mise en route réglés à la main |
| Creux après le retour, jusqu'à 0,2 s après le coup de pédale suivant | 794, 729 et 716 tr/min (à 9,42, 12,65 et 16,65 s) | régulateur de ralenti écrit à la main |
| Frein moteur en 4e, de 154 à 137 km/h | -0,11 g, -48 Nm | air pied levé estimé ; plausible, sans mesure |
| Gaz à la sortie de l'échappement | 920 K à 4 500 tr/min, 990 K à 6 000 | paraît chaud ; la vidéo du mainteneur affiche environ 200 °C |

Pour situer un son du moteur, `scenes/17_moteur.json` donne, pour neuf régimes et trois micros, les mêmes mesures que
`check_engine_sound` : raie d'allumage, irrégularité, niveau et clarté. Seule la raie d'allumage est une cible. Trois écarts à
connaître : `level_db` compte à partir de la pleine échelle, `niveau_dB` à partir de 20 µPa ; `check_engine_sound` entend
échappement, admission et mécanique ensemble ; `load` vaut 0 au ralenti, 1 à pleine charge, et à charge partielle 0,36, 0,29,
0,29 et 0,34 (part du couple maximal à 2 000, 3 500, 5 000 et 6 000 tr/min). Extrait, échappement :

| Régime, charge | Niveau dB(A) | Ordre 2 | Ordre 4 | Ordre 6 | Irrégularité | Clarté |
|---|---|---|---|---|---|---|
| 850, ralenti | 55 | 92 dB | 76 dB | 61 dB | -30 dB | 29 Hz |
| 2 000, pleine | 80 | 102 | 91 | 74 | -31 | 72 |
| 3 500, pleine | 85 | 97 | 91 | 85 | -20 | 151 |
| 5 000, pleine | 92 | 101 | 96 | 81 | -20 | 218 |
| 6 000, pleine | 95 | 97 | 98 | 85 | -15 | 405 |
| 2 000, partielle | 69 | 93 | 76 | 63 | -29 | 68 |

Ce que le son apprend : l'ordre 2 domine jusque vers 5 500 tr/min, puis l'ordre 4 le rejoint. À pleine charge, le niveau
monte avec le régime jusqu'à 6 000 tr/min. À charge partielle, l'échappement perd 10 à 16 dB(A). Pied levé, l'injection est
coupée et le papillon fermé : l'échappement baisse, mais l'ordre 2 reste net, car les cylindres presque vides aspirent l'échappement à chaque ouverture.
Dans 17b, de 4 500 à 4 800 tr/min en 4e, on passe de 85-88 dB(A) à fond à 78 pied levé.

## Masse qui résiste à l'accélération

**La voiture pèse 1 250 kg, mais 1 287 kg résistent à l'accélération**, car il faut aussi faire tourner les quatre roues.
Embrayage fermé, il faut en plus lancer le moteur. Avec 1 250 kg à la place de 1 287, une voiture accélère 2,5 à 3 % trop fort.

| Embrayage | Point mort ou débrayé | 1re | 2e | 3e | 4e | 5e |
|---|---|---|---|---|---|---|
| Masse M à mettre dans F = M a | **1 287 kg** | 1 543 | 1 372 | 1 328 | 1 310 | 1 303 |

Formule qui a servi, à reprendre dans le moteur (SI, embrayage fermé) :

```
R = rapport de boîte × 3,846 / 0,32
M = 1 250 + 4 × 0,95 / 0,32² + 0,144 × R² + 1,7        soit 1 287 + 0,144 × R² + 1,7
a = [ (C − 1,2) × R × 0,931 − 0,5 × 1,204 × 0,62 × v² − 0,012 × 1 250 × 9,81 ] / M
```

- 0,95 kg·m² : une roue. 0,144 : volant, vilebrequin, pistons et arbre d'entrée (0,154 kg·m²) fois le rendement 0,931.
  1,7 kg : arbre de sortie. Le poids et le roulement gardent 1 250 kg.
- C est la colonne `couple_moteur_Nm`. Les frottements du moteur et l'alternateur (580 W) en sont **déjà retirés**.
  1,2 Nm : frottement de l'arbre d'entrée de la boîte. Pied levé, C est négatif : diviser par 0,931 au lieu de multiplier.
- Refaite avec le CSV de 17b, la formule rend l'accélération à 0,2 % près de la 1re à la 4e, et le frein moteur aussi.

**Dans la voiture réaliste de SimpleEngine** (`crates/vehicle/src/real/`), les roues et le moteur tournent déjà : ne pas y mettre
1 287 kg, les roues seraient comptées deux fois. Régler `wheel_inertia` = 0,95 (1,1 par défaut), `engine_inertia` = 0,144,
`driveline_efficiency` = 0,931, `rolling_resistance` = 0,012, `drag_area` = 0,61 (l'air y vaut 1,225 kg/m³, ici 1,204).
Attention, `mass` y est sans le carburant : `mass` + 0,745 × `fuel_capacity` doit faire 1 250. Noms lus dans le code de
`origin/main`, réglages non essayés dans le moteur. Tout est dans `scenes/17_moteur.json`, partie `voiture`, `reglages_RealCarParams`. Il faut aussi :

- `front_drive` = 0 (propulsion ; 1 par défaut), `gear_1` à `gear_5` = 3,50, 2,00, 1,37, 1,00 et 0,82, `gear_6` = 0
  (0,68 par défaut), `final_drive` = 3,846, `shift_time` = 0,47, `clutch_torque` = 300, `idle_rpm` = 850, `redline_rpm` = 6 500.
- `torque_nm` = 202 à `torque_rpm` = 4 500, `power_kw` = 117 à `power_rpm` = 6 000. La courbe du moteur de jeu passe par ces deux
  points, mais donne 10 à 15 % de moins que `17_pleine_charge.csv` de 2 000 à 3 000 tr/min.
- `engine_brake` = 74 (45 par défaut) pour retrouver -0,11 g pied levé : ce modèle n'applique pas le rendement au frein moteur.
- **Départ à fond** : ce modèle tient le moteur à `idle_rpm` + 0,9 × (`torque_rpm` - `idle_rpm`), soit 4 135 tr/min, tant que l'embrayage
  patine, donc jusqu'à 37 km/h en 1re, avec 0,61 g si les pneus tiennent. Ne pas y lire 3 572 tr/min à 32 km/h ni la pointe de 1re :
  comparer embrayage fermé. Ne pas changer la masse ou le couple pour rattraper cela.

Loi de `sim.rs` refaite à la main avec ces réglages, sans pneus ni tangage : 0,51, 0,31 et 0,20 g au plus embrayage fermé, 0 à 100 km/h
en 8,1 s, frein moteur -0,11 g.

## Rapport de pont

Trois lectures de la vidéo du mainteneur (régime, rapport, vitesse), notées dans SimpleEngine, donnent 3,82 en 1re
(3 550 tr/min à 32 km/h), 3,84 en 2e (3 250 à 51) et 3,88 en 3e (2 600 à 59). La moyenne vaut 3,85 ; pris ici : 50/13 = **3,846**. C'est
cohérent : les écarts (1 %) viennent de l'arrondi des vitesses au km/h. Les accélérations 0,52, 0,31 et 0,20 g demandent
environ 207, 197 et 187 Nm : c'est un bon 2,0 L atmosphérique. En 1re, 0,52 g demande une adhérence voisine de 1
aux roues arrière : un pneu ordinaire est à sa limite.

## Fichiers

- `csv/17a_*.csv` et `csv/17b_*.csv` (60 Hz) : régime, rapport, vitesse, accélération, pédale, papillon, pression
  d'admission, remplissage, couple, puissance, couple d'embrayage, bascule du bloc, dB(A) des trois micros, ordres 0,5 à
  10 de l'échappement. `17x_ordres_compartiment.csv` et `17x_ordres_habitacle.csv` : les autres micros.
  `frequence_ordre_2_Hz` vaut régime / 30 ; `frequence_allumage_Hz` est la même, mais à 0 quand l'injection est coupée.
  Niveaux en dB(A) : pondération A, réponse rapide (moyenne exponentielle de 125 ms). Couple et puissance : moyennes dans le
  temps sur un cycle ; quand le régime change vite (démarreur, départ), leur rapport n'est donc pas exactement la vitesse.
  Cases vides : les ordres quand la fenêtre de 4 tours, centrée sur l'instant, sort du clip ou que le moteur est sous
  300 tr/min ; le remplissage, pris sur un cycle complet, sous 500 tr/min.
- `csv/17x_ralenti.csv` : les 480 images du ralenti, avec pression, température, levées et débits des quatre cylindres. L'angle et
  la pression y sont décalés de 0,25° de vilebrequin au plus.
- `csv/17_spectres_<micro>.csv`, `17_tiers_octave.csv`, `17_ordres_stabilises.csv` : 850, 2 000, 3 500, 5 000 et
  6 000 tr/min, à pleine charge et à charge partielle.
- `csv/17_cycle_pression_angle.csv` : pression, température, volume, levées, débits et chaleur sur 720°, moyenne et un
  cycle réel. `csv/17_pleine_charge.csv` : couple, puissance, PME, consommation de 1 000 à 6 500 tr/min, avec le niveau
  de l'échappement et son ordre 2 à pleine charge et pied levé. Même micro que les WAV (sol, jet et part de bloc compris).
  Ici le couple vient du travail (puissance / vitesse de rotation) et les dB(A) sont des moyennes sur 0,7 s ou plus.
- `csv/17_preuves_*.csv` (Sod, tube ouvert, chambre, silencieux garni), `csv/17_convergence.csv`, `images/17_preuves.png` : les essais ci-dessous.
- `sons/17x_<micro>.wav` et `sons/17_<régime>_<charge>_<micro>.wav` : mono, 48 kHz, 24 bits. Pleine échelle : 20 Pa à
  l'échappement et au compartiment, 5 Pa dans l'habitacle. Le premier échantillon est à t = 0.
- `sons/17x_conduits.wav` : 12 voies à 48 kHz, écart à 101 325 Pa. Voies 1 à 4 : cylindres (pleine échelle 12 MPa).
  Voies 5 à 12 (0,3 MPa) : sortie de la soupape 1, jonction, avant et après catalyseur, avant silencieux, sortie,
  collecteur et conduit 1 d'admission.
- `scenes/17_moteur.json` : tous les réglages, la voiture et sa masse à accélérer (partie `voiture`), les conduits, un
  `EngineSound` de départ et les mesures. Lire d'abord ses parties `cibles` et `reperes_a_ne_pas_viser`, les mêmes que les deux
  tableaux plus haut.

## Paramètres

- Moteur : 86 × 86 mm, bielle 145,5 mm, compression 10,3, ordre 1-3-4-2, 16 soupapes (33 et 28,5 mm, levées 9,5 et
  9,0 mm), admission ouverte de 350 à 594°, échappement de 128 à 372° (0 = point mort haut de combustion).
- Échappement : quatre tubes de 0,40 et 0,385 m (38 mm), deux de 0,42 m (43 mm), un de 54 mm, catalyseur, puis un tube de
  51 mm jusqu'à l'air libre. Ce tube est percé (26 % de trous de 2,5 mm) et entouré de laine de verre dans le résonateur
  (0,40 m, 4,9 L) et dans le silencieux (0,50 m, 18,4 L). Laine : 4 896 Pa·s/m² à 20 °C (Lee). 4,4 m de la soupape à l'air.
- Admission : bouche de 58 mm, boîte à air, papillon de 60 mm, collecteur, quatre conduits de 0,40 m (40 mm).
- Voiture : 1 250 kg (**1 287 kg à accélérer**, voir plus haut), roue 0,32 m et 0,95 kg·m² chacune, boîte 3,50 / 2,00 / 1,37 /
  1,00 / 0,82, SCx 0,62 m², air 1,204 kg/m³, roulement 0,012, rendement de la boîte 0,97 et du pont 0,96.
- Inerties : volant et vilebrequin 0,145 kg·m² (0,147 avec les pistons), arbre d'entrée 0,007, arbre de sortie 0,012.
- Pertes : alternateur 580 W pris sur le moteur, 1,2 Nm sur l'arbre d'entrée. Embrayage : 300 Nm au plus, 178 au départ.
- Passages à 6 200 tr/min. Coupure d'injection pied levé au-dessus de 1 600 tr/min, reprise à 1 300.

## Méthode

1. **Cylindres** : volume bielle-manivelle, combustion de Wiebe, pertes de chaleur de Hohenberg, débit des soupapes par
   leur levée, avec retour possible. Avance, durée et énergie varient à chaque cycle (tirage à graine fixe).
2. **Conduits** : équations d'Euler 1D avec frottement et chaleur, volumes finis (MUSCL-Hancock, flux HLLC), maille
   10 mm, pas 5,2 µs. Les ondes raides, les réflexions et l'écoulement moyen y sont ensemble. Une correction d'ordre 5
   sur les ondes faibles évite de les user. Aux bouts ouverts : résistance et inertie du rayonnement d'un tube.
   Les ondes perdent aux parois comme la racine de la fréquence (Kirchhoff). Dans les silencieux, le gaz passe par les
   trous du tube et circule dans la laine, qui le freine et le tient à la température du tube.
3. **Mécanique** : vilebrequin, volant, embrayage qui glisse, boîte, voiture, bloc sur ses supports, au même pas.
4. **Échappement et admission** : la pression à 1 m vient du débit calculé à la sortie, avec le sol ; s'y ajoute le bruit
   du jet (loi en U^8) et celui du papillon.
5. **Bloc, soupapes, pistons, chaîne, pignons** : des chocs placés aux angles calculés, puis filtrés par des modes de
   structure. **Habitacle** : supports, plancher et tablier par des courbes d'affaiblissement estimées.

Commandes, dans l'ordre, dans `scripts/17_moteur/` : `essais.py`, `clips.py chaud 17a 17b`, `son.py 17a 17b`,
`regimes.py balayage | leve | stabilises | bilans | arret | convergence`, `csvs.py`, `rendu_moteur.py` (Blender),
`video.py vues`, `video.py 17a`, `video.py 17b`, `figures.py`, `scene.py`, `verifier.py`. Environ 20 minutes de calcul et 35
de rendu.

## Preuves

| Essai | Attendu | Obtenu | Écart | Source |
|---|---|---|---|---|
| Fréquence d'allumage dans le son, 9 régimes × 3 micros | régime / 30 | raie de l'ordre 2 | 0,07 % au plus | définition |
| La même dans les clips, 97 fenêtres de 0,3 s | régime du CSV / 30 | médiane 0,05 % | 0,33 % au plus en 17a, 0,9 % en 17b | définition |
| Tube à choc de Sod, palier | p 0,30313 ; u 0,92745 | 0,30320 ; 0,92768 | 0,02 % | solution exacte (Sod, 1978) |
| Tube de 1 m fermé-ouvert, 6 modes | 84,5 à 929,6 Hz | 84,5 à 930,3 Hz | 0,002 à 0,08 % | (2n-1)c / 4(L + 0,613 a) |
| Chambre d'expansion, 40 à 2 000 Hz | formule | courbe | 0,33 dB en moyenne, 0,09 sous 1 kHz, 1,2 au pic | formule de la perte de transmission |
| Silencieux garni, tube percé dans la laine, 63 à 1 000 Hz | mesure au banc, 7 à 27 dB | 7 à 26 dB | 1,3 dB en moyenne, 2,5 au plus ; -6,8 dB à 2 000 Hz | Lee, 2005, fig. 7.18 (5) |
| Deux volumes joints par un tube | 807,9 Hz | 808,1 Hz | 0,03 % | formule masse-ressort |
| Réservoir qui se vide, compression sans pertes | formules | valeurs | 2·10⁻⁶ % ; 0,004 % | gaz parfait |
| Masse, moteur entier à 3 500 tr/min | air + essence 35,33 g | sorti + stocké 35,24 g | 0,26 % | bilan |
| Énergie, voiture, du départ au lever de pied | travail du moteur 1 661 kJ | vitesse 1 152, rotation des roues 34, air 208, boîte et pont 109, roulement 72, embrayage 54, volant 19, arbre d'entrée 11, pistons et arbres 3 : 1 661 kJ | 0,01 % (2,1 % si on oublie les roues) | bilan refait avec le CSV et les paramètres ci-dessus |
| Accélération embrayage fermé, 1re à 4e, puis pied levé | formule de la masse qui résiste | accélération du CSV | 0,2 % au plus (2,3 à 3,0 % si on oublie les roues) | F = M a |
| Travail des gaz moins travail au vilebrequin, 1 000 à 6 500 tr/min | loi de frottement et alternateur, 1,20 à 2,97 bar | PMI - PME, 1,18 à 2,92 bar | 2 % au plus | bilan |
| Convergence : maille et pas divisés par deux | même résultat | couple 0,08 %, 0,5 dB(A), ordres 2, 4 et 6 à 0,9 dB près | | |
| Couple au plus fort régime de couple | 188 Nm à 4 500 | 202 Nm à 4 500 | +7 % | Honda K20Z2, 86 × 86 mm, 9,8:1 (1) |
| Puissance | 114 kW à 6 000 | 117,2 kW à 6 000 | +3 % | Honda K20Z2 (1) |
| PME la plus haute | 13 bar environ | 12,7 bar | -2 % | auto atmosphérique (2) |
| Consommation au mieux | 250 g/kWh | 263 g/kWh | +5 % | GM Saturn, 4 cylindres (3) |
| Accélérations maximales 1re, 2e, 3e | 0,52, 0,31, 0,20 g | 0,526, 0,318, 0,204 g | 1 à 3 % | vidéo du mainteneur ; vérifie la cohérence, pas la justesse (voir Limites) |
| Bruit à l'arrêt, micro à 0,5 m : 3 750 tr/min tenus, puis relâchés, plus haut niveau | voitures neuves en Suisse : 81,3 dB(A) en moyenne en 2005, 75,2 en 2018 ; Kia 2,0 L atmosphérique : 77 | 74,6 dB(A), au relâchement, à 1 800 tr/min (71,4 au plus pendant le palier) | -0,6 à -6,7 dB | essai : règlement ONU 51, annexe 3 (4) ; valeurs (6), (7) |
| Échappement seul au passage à 7,5 m | sous la limite de la voiture entière, 74 dB(A) (8) | 68 dB(A) (70 en 2e, 66 en 3e) | respecté | estimé avec `17_pleine_charge.csv` |
| Échappement, pleine charge contre pied levé | monte nettement avec la charge, au contraire du bloc (9) | +7 à +13 dB(A) au même régime | même sens | |

Sources : (1) en.wikipedia.org/wiki/Honda_K_engine ; (2) en.wikipedia.org/wiki/Mean_effective_pressure ;
(3) en.wikipedia.org/wiki/Brake-specific_fuel_consumption ; (4) règlement ONU 51, annexe 3, 3.2.5.3 : on garde le plus haut
niveau du palier et du relâchement ; (5) mae.osu.edu, thèse de I. Lee, mesure relevée sur la figure ; (6) étude du Touring
Club Suisse pour l'office fédéral de l'environnement, 31 décembre 2023, tableau 2 : 232 324 voitures en 2005, dont 85 %
entre 76 et 85 dB(A) ; (7) kia.com/at, tableau des bruits par moteur, colonne « Nahfeldpegel » (niveau proche), Sportage 2.0 MPI à 3 750 tr/min ; (8) directive
70/157, lue par extrait de recherche ; (9) J. Lilly, JGL Acoustics, exposé lu par extrait de recherche.
De mémoire, à vérifier : Hohenberg (1979), Chen-Flynn, Lighthill, loi du
bruit de bloc en 50 log N, courbes d'affaiblissement de l'habitacle, conduction de la laine, plage de pression d'admission pied levé.

Son : aucun écrêtage (crête la plus haute -3,5 dBFS), pas de continu (moins de 0,002 écart-type), pas de clic, début et fin
à zéro. Dans les vidéos décodées, le clip commence à l'échantillon 38 400, soit l'image 48 exactement, sur les trois pistes.

## Limites

- **Je n'ai pas écouté le son.** Il est jugé par ses spectres, ses ordres, ses niveaux et sa forme d'onde. Une écoute
  humaine reste à faire avant de s'y fier pour le timbre.
- Le niveau du bruit de bloc est **calé** sur une loi générale (50 log N - 91,5 dB(A) à 1 m) ; ses modes sont tirés au
  sort. Les chemins vers l'habitacle sont estimés. Seuls l'échappement et l'admission viennent du calcul de gaz.
- **Cycles trop réguliers.** Le son de l'échappement se répète presque à l'identique d'un cycle au suivant : ressemblance de
  0,996 à 2 000 et 3 500 tr/min à pleine charge, 0,95 à 5 000, 0,81 à 6 000, 0,99 à charge partielle. Un vrai moteur varie
  sans doute plus. C'est le premier point à juger à l'écoute.
- **La ligne d'échappement est inventée**, et le niveau en dépend. Volume : 11,7 fois la cylindrée, pour un usage de 10 à 12
  (lu par extrait de recherche). Diamètre courant, essayé à 49, 51 et 54 mm : même classement. Contrainte suivie : rester sous
  la limite de bruit au passage. L'écart entre pleine charge et pied levé n'a pas été réglé.
- **Montée avec le régime** : +7 dB(A) entre 3 000 et 4 500 tr/min à pleine charge, et seulement +2,7 entre 2 500 et 3 500.
  Un V6 de 4,3 L mesuré à 0,5 m monte d'environ 10 dB entre 3 000 et 4 500 (Selamet et coll., J. Sound Vib. 275, 2004 ;
  chiffres relevés par le contrôle, article non relu ici). Cette pente dépend de la ligne choisie : ne pas en faire une cible.
- L'écart de 10 dB entre pleine charge et à vide, donné par le contrôle d'après Lilly, n'a pas été retrouvé dans l'extrait lu.
- Au banc (`17_pleine_charge.csv`), la ligne est à sa température de régime tenu : le gaz sort vers 920 K à 4 500 tr/min.
  Dans 17b, elle n'a pas le temps de chauffer (720 K), et l'échappement donne moins au même régime : environ 8 dB(A) en 1re, 7 en 2e,
  4 à 6 en 3e, 3 à 5 en 4e.
- Le calcul des silencieux est à une dimension : au-dessus de 1 000 Hz, il filtre trop peu (-6,8 dB à 2 000 Hz contre Lee).
  Il est vérifié à froid et sans débit. À 6 000 tr/min tenus, le gaz sort à 990 K, ce qui paraît chaud : la vidéo du
  mainteneur affiche environ 200 °C à la sortie, à un régime non précisé.
- **Réglages posés à la main** : embrayage limité à 178 Nm au départ, ce qui fixe la pointe à 0,54 g en 1re. Le micro
  d'échappement reçoit aussi une part fixe du bruit de bloc et d'admission (0,25 × 0,35), calé par `CALAGE_MECA` = 4,2 : elle
  compte pour moitié à 3 200 tr/min à vide et pour 0,3 à 0,8 dB à fond. Bruit de jet : coefficients libres 0,01, 0,05 et 0,015.
- **Supports du bloc** choisis à la main, sans source : inertie 7 kg·m², raideur 4 000 Nm/rad qui augmente avec l'angle, amortissement
  14 %. La bascule en dépend directement.
- Les accélérations de 1re, 2e et 3e viennent d'un couple, d'une masse et d'un pont choisis à partir de la même fiche :
  l'accord avec 0,52, 0,31 et 0,20 g vérifie la cohérence, pas la justesse.
- L'inertie d'une roue (0,95 kg·m²), les rendements, l'alternateur et le frottement de l'arbre d'entrée sont **estimés**, sans
  source ouverte. Avec les 1,1 kg·m² de SimpleEngine, la masse à accélérer passerait de 1 287 à 1 293 kg (0,5 %).
- **Mots des vidéos.** « Ordre 2 » est le nombre d'explosions par seconde (régime / 30). « Papillon » est l'ouverture de l'entrée
  d'air. « Charge » est le remplissage des cylindres, colonne `remplissage` : il passe 100 % (110 % au plus) car les
  ondes d'admission poussent de l'air en plus. Ce n'est ni une erreur, ni la charge de 0 à 1 du moteur de jeu.
- Le spectrogramme des vidéos commence à 25 Hz. Sous 810 tr/min, l'ordre 2, qui est le plus fort, touche ce bord et son nom ne
  s'affiche plus : on ne voit alors que « ordre 4 » et « ordre 6 ». Les CSV donnent sa vraie valeur. Certains textes sont petits.
- Pas de bruit de pneus, de vent ni de fond : avant le démarrage, le niveau affiché est 0 dB(A) ; après l'arrêt, il finit à 15.
- Les ordres 1, 3 et les demi-ordres, 17 dB ou plus sous l'ordre 2 à pleine charge, dépendent des longueurs choisies.
- La courbe de couple a un creux à 3 500 tr/min (183 Nm) dû à l'accord des conduits. Le couple dépasse de 7 % le Honda.
- Moteur chaud dès le départ, sans démarrage à froid. Pneus sans glissement. Pas de gaz imbrûlés qui claquent.
- Le conducteur et le calculateur (ralenti, coupure, avance, air pied levé) sont des règles écrites, pas une mesure.
- Rapport des chaleurs massiques constant dans chaque conduit.
- L'image du moteur est dessinée d'après ces cotes, sans carter ni culasse complets ; les tubes sont montrés droits.
  Le flou d'image mélange des vues prises tous les 3° de vilebrequin.
