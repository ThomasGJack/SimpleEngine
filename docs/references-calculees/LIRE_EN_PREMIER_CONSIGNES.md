# Consignes : régler SimpleEngine sur ces références

Pour la personne ou l'IA qui règle le moteur. Le dossier contient sept simulations : 19 vidéos à 60 images/s,
leurs CSV, des scènes `.sescene`, des réglages JSON, une fiche par sujet et tout le code.

## Règles

1. Lire la fiche du sujet dans `docs/` **en entier, avant** d'ouvrir ses CSV. Elle dit quoi viser et avec quelle tolérance.
2. Ordre de confiance : valeur publiée ou mesurée citée dans la fiche, puis CSV, puis vidéo. La vidéo sert à juger l'allure.
3. Ne jamais viser une valeur de la colonne « Ne pas viser » ci-dessous, même si elle est dans un CSV ou affichée à l'écran.
4. Ne pas changer un paramètre physique pour cacher un écart. Écrire l'écart.
5. Ne pas comparer image par image ce qui est chaotique (tissu, feu, grains) : comparer des moyennes.
6. Unités SI, Y vers le haut, g = 9,81 m/s². Les images figées de 0,8 s au début et à la fin des vidéos ne sont pas dans les CSV.
7. Les scènes n'ont **jamais été ouvertes dans le moteur**. Elles ont seulement été comparées au code de `origin/main` (d6f515fe).
   Si une scène ne s'ouvre pas ou diffère de sa fiche, le signaler avant de régler quoi que ce soit.
8. Ne pas régler avec `verif/` : ce dossier garde d'anciennes valeurs, certaines fausses. `CONSIGNES.md` est la règle de fabrication
   des simulations, pas une consigne de réglage.

## Méthode, pour chaque sujet

1. Lire la fiche, relever les cibles et leurs tolérances.
2. Ouvrir la scène du sujet. Le moteur (17) n'a pas de `.sescene`, seulement `scenes/17_moteur.json` : lire d'abord sa partie `a_lire_d_abord`.
3. Mesurer dans le moteur la même grandeur, avec la même définition que la fiche.
4. Régler, mesurer à nouveau, noter la valeur obtenue, la cible et l'écart.
5. Regarder la vidéo à la fin, pour l'allure.

## Ordre conseillé

1. Lumière : elle sert à finir la roadmap 2 (phase 121, FLIP sous 0,05).
2. Les autres sujets, quand leur phase arrive : feu (123 et 154), marche (125 à 127 et 177), grains (176), moteur (183), puis choc et tissu.

## Sujet par sujet

| Sujet | Viser | Ne pas viser |
|---|---|---|
| 11 Lumière | `11a_jour_ciel_uniforme`, `11b_nuit_lampe1`, `11b_nuit_deux_lampes`, comparées aux `_photo.png` en 1920 × 1080 | scènes à ciel physique et `11a_journee` : allure, et bords de la tache de soleil |
| 12 Choc | la partie « Mesuré sur de vraies voitures » de la fiche | vidéos, CSV et maillages de notre voiture, trop molle (26,7 g contre 38 g) ; pli arrière ; vitres latérales éclatées |
| 13 Sable, neige, boue | tas de sable à 34° (± 2°) ; forces du pied de 13b pour sable et neige ; essais de boue sur pente | tas à 30° ; boue de 13a, 13b et 13c ; enfoncements du pied et de la roue ; frottement monté à 38 ou 42° pour rattraper le tas |
| 14 Tissu | drapeau à 7 et 14 m/s : hauteur et portée moyennes du bout ; vêtement : hauteur et mouvement des ourlets | traînée, tension et fréquences du drapeau ; hauteur et portée à 3 m/s ; force de l'air sur le vêtement |
| 15 Marche | vitesse, cadence, foulée, durée des appuis | force d'un seul pied au double appui ; place des pieds sur les marches ; pic de force en réglage fin |
| 16 Feu | lois publiées, colonnes `mccaffrey_ecart_t_k` et `mccaffrey_vy_m_s` des profils moyens ; hauteur 0,80 m (± 15 %) | températures calculées au-dessus de 0,7 m ; température instantanée affichée ; lumière, suie, rayonnement, inclinaison |
| 17 Moteur | régime, accélérations, passages, 0 à 100 km/h en 8,0 s (± 0,3 s) | niveau et timbre du son |

## À régler ou vérifier dans le moteur

- **Avant toute comparaison de la pièce** : couper halo, étalonnage, vignettage, grain, aberration chromatique, profondeur de champ
  et flou de mouvement. `reference_post` ne coupe pas le vignettage, qui donne à lui seul un FLIP de 0,107 à 0,146.
- Un vêtement ne reçoit pas d'air si le vent du monde est nul, même quand le personnage court.
- Les scènes 14a ont `gusts` = 1 : le vent de côté y est plus faible que dans la vidéo. Voir la fiche avant de juger le débattement.
- `flame_height` a une autre définition que la loi de hauteur des flammes : ne pas l'utiliser pour cette comparaison.
- Des mouvements dépassent les limites d'articulation du moteur. Couper `foot_ik` pour le virage et l'escalier.
- `14b_vetement.sescene` ne contient ni le coureur ni le vêtement : ils sont à ajouter.

## Contenu

| Dossier | Contenu |
|---|---|
| `README.md` | présentation courte et défauts d'image connus |
| `docs/` | les sept fiches |
| `videos/`, `images/`, `sons/` | ce qui se regarde et s'écoute |
| `csv/` | les valeurs |
| `scenes/` | scènes, réglages JSON, maillages |
| `scripts/`, `commun/` | le code |
| `sources/` | mouvements captés (CMU) et scènes d'origine |
| `verif/` | contrôles et anciennes versions |

Absents du zip : `travail/` (31 Go de fichiers intermédiaires) et `.venv/` (Python installé ; versions dans `requirements.txt`).
Les vidéos, CSV et scènes n'en ont pas besoin. Certains scripts, oui : sans `travail/`, refaire une vidéo demande de tout recalculer.
