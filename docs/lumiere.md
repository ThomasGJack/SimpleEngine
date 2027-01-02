# Lumière de référence

SimpleEngine calcule chaque image de deux façons :

- le **rendu temps réel**, celui du jeu, plein de raccourcis pour tenir 60 images par seconde ;
- l'**image de référence**, calculée par path tracing : des milliers de chemins de lumière par pixel, sans raccourci artistique.

La référence dit ce que la lumière doit donner. Un outil compare les deux et montre où le temps réel se trompe (phase 149). La phase 121 a corrigé les défauts trouvés ; ils sont listés plus bas avec ce qu'il en reste.

## Une seule échelle de lumière (phase 186)

À la vraie échelle, une unité du rendu vaut 100 cd/m² pour le soleil, le ciel, les lampes et les surfaces lumineuses. Le réglage est `light_scale` : `"real"` ou `"classic"`, dans `render.toml` pour tout le projet, ou dans les `RenderSettings` d'une scène, qui passent avant. Les projets neufs sont à la vraie échelle.

Limite : la nuit, dehors, la lune et le ciel gardent une lumière de jeu, plus forte que la vraie.

### Mesurer la lumière d'un point

| Où | Comment |
|---|---|
| Éditeur | **Affichage > Luxmètre**, puis un clic dans la vue 3D |
| MCP | `light_measure` avec `id` (dessus d'un objet) ou `at` et `normal` |
| Luau | `light.measure(nom, position)`, puis `light.read(nom)` un peu plus tard |

La réponse donne `lux`, `direct_lux`, `bounce_lux`, l'incertitude, la luminance vue de la caméra et un repère courant. Le calcul demande une carte avec ray tracing ; il ne coûte rien quand personne ne mesure.

### La pièce de référence

`piece_reference_jour`, `piece_reference_nuit` et `piece_reference_nuit_deux_lampes` reprennent une pièce calculée par un autre logiciel ([fiche](references-calculees/docs/11_lumiere.md)). Le banc : `cargo run --release -p client --example banc_piece`.

Mesuré le 26 décembre 2026 (rendu logiciel du conteneur, mêmes calculs que sur une carte) :

| Essai | Attendu | Mesuré |
|---|---|---|
| Lumière directe aux 37 points, jour | géométrie, 1 % | 0,5 % au pire |
| Lumière directe aux 37 points, nuit | géométrie, 1 % (0,03 lux sous 1 lux) | 0,8 % au pire, 0,007 lux sous 1 lux |
| Feuille sur la table, jour | 1 756 lux, 429 cd/m² | 1 775 lux, 433 cd/m² |
| Feuille, nuit, une lampe puis deux | 189,7 puis 211,7 lux | 190,2 puis 212,2 lux |
| Part reçue après 1, 2, 4 et 8 rebonds, jour | 38, 65, 87 et 98 % | 38,4, 64,5, 86,8 et 97,9 % |
| Bords de la tache de soleil | 0,78 et −0,15 m (sur le tapis) | 0,775 et −0,150 m |
| 576 zones en « ultra » 1080p, jour (RTX 5070 Ti) | 5 % en médiane, 10 % au pire | 0,9 et 3,3 % |
| 576 zones en « ultra » 1080p, nuit (RTX 5070 Ti) | 5 % en médiane, 10 % au pire | 0,9 et 2,8 % |
| Image entière en « ultra » 1080p, jour, face à la photo (RTX 5070 Ti) | FLIP de 0,05 | 0,049 |
| Image entière en « ultra » 1080p, nuit, face à la photo (RTX 5070 Ti) | FLIP de 0,05 | 0,036 |
| Une image en « haute » 1080p, caméra en mouvement (RTX 5070 Ti) | 16,7 ms | 9,5 ms de jour, 13,2 ms de nuit |

Ces images sont prises après 240 images immobiles. L'écart de jour dépend de cette attente : en « haute », il vaut 0,058 après 60 images, 0,050 après 240 et 0,047 après 600. L'objectif n'est donc tenu qu'une fois la vue posée quelques secondes, avec une marge mince. De nuit, l'image s'assombrit un peu avec l'attente (de 0,2 à 1 % entre 60 et 600 images), sans que la cause soit trouvée. Le coût des tirages ajoutés à l'arrêt n'est pas mesuré.

La lumière directe se juge avec 16 millions de tirages par point (`--most 1048576`) : à un million, un coin de ciel aperçu entre le dossier et l'assise d'une chaise donnait encore 4 % d'erreur.

## Comparer une scène

Il faut un GPU avec ray tracing matériel (`get_render_capabilities` le dit).

Par MCP, en une phrase (« vérifie que la lumière de ma scène est juste ») :

| Outil | Rôle |
|---|---|
| `compare_with_reference` | Rend la même vue des deux façons, à la même exposition. Renvoie l'image temps réel, la référence, la carte des écarts et un JSON (écart moyen, luminosité, zones les plus fausses, objets absents) |
| `screenshot_path_traced` | Image de référence seule |

En Rust : `OffscreenRenderer::compare_with_reference`, `render_reference` et `compare_images`.

Lecture du résultat :

- `difference` : écart perceptuel moyen, de 0 (identique) à 1. Sous 0,05, l'image est très proche ; au-dessus de 0,15, elle est nettement différente ;
- `luminance_ratio` : luminosité moyenne du temps réel divisée par celle de la référence ;
- `regions` : les zones les plus fausses, avec le sens (« trop clair », « trop sombre », « autre couleur ou forme »).

La mesure suit la méthode FLIP publiée par Andersson et al. (2020), réécrite en Rust d'après l'article (`crates/render/src/compare.rs`) : elle filtre les deux images comme l'œil les voit, puis compare couleurs et contours.

## Ce que calcule la référence

Rebonds multiples (32 par défaut : après huit, une pièce claire manquait encore de lumière), textures et motifs, normales lissées, rugosité, métal, verre réfracté et teinté, surfaces à alpha, lampes ponctuelles, objets lumineux de toute forme, soleil avec son diamètre, ciel physique ou fond uniforme.

Les formules de matériau sont **les mêmes** que celles du temps réel : un seul fichier, `crates/render/src/three/brdf.wgsl`, inclus par les deux.

- Reflet : microfacettes GGX, ombrage de Smith corrélé, Fresnel de Schlick.
- Rebonds entre microfacettes : l'énergie perdue par le modèle simple est rendue (méthode de Kulla et Conty), à l'aide d'une table de 32 × 32 valeurs calculée d'avance et vérifiée par un test.
- Diffus : reçoit seulement ce que le reflet n'a pas renvoyé.
- Lampes : 1/d² exact au-delà de 5 cm. La portée (`range`) éteint doucement la lampe dans le temps réel ; la référence l'ignore.

### Preuves

`crates/render/tests/lumiere.rs`, contre des valeurs connues par la formule :

| Essai | Attendu | Mesuré |
|---|---|---|
| Sphère blanche dans une lumière uniforme, mate et métallique, rugosité 0,05 à 1 | 1 | 0,9995 à 1,0003 |
| Sphère de verre dans une lumière uniforme | 1 | 0,9994 |
| Lampe de 0,5 à 20 m, référence | constant × 1/d² | écart de 0,04 % au plus |
| Lampe de 0,5 à 20 m, temps réel | constant × 1/d² | aucun écart mesurable sur 8 bits |
| Sphère lumineuse, trois tailles et distances | π L (r/d)² | mêmes rapports à 0,1 % près |
| Lumière directe seule, huit matériaux, deux rendus | même luminosité | 0,994 |

### Limites de la référence

- Personnages animés par un squelette ou des formes : absents (`skipped` les compte).
- Herbe, particules, brouillard et foule : absents. L'eau et les cuves y sont depuis la phase 212 ; leur trouble absorbe la lumière sans la diffuser.
- Peau, tissu, cheveux, shader personnalisé, couches Alliage, styles Trait et aplats : rendus avec le matériau standard (`simplified` les compte).
- Lumière concentrée par le verre, l'eau et le métal poli : voir la section suivante et ses limites. Une vitre plate garde le calcul en ligne droite, exact pour la lumière qui la traverse.
- Reflet d'une lampe ou du soleil vu après un rebond mat : flouté (rugosité 0,35 au moins), sans perte d'énergie. Sans cela, l'image se couvre de points blancs.
- Objets Maille : maillage simplifié utilisé pour les rayons, avec une couleur moyenne.

## Verre, eau et métal poli (phase 212)

Une piscine au soleil, un verre plein ou une bague concentrent la lumière sans aucun réglage, en « haute » et en « ultra ». Dans les réglages de rendu, `ray_tracing.caustics` les coupe et `ray_tracing.caustic_photons` règle leur finesse. `get_ray_tracing` dit s'ils servent à l'image en cours.

**Le calcul.** Des photons partent du soleil et des lampes, seulement vers les surfaces qui concentrent et que l'on peut voir. Ils se plient selon Snell, se partagent selon Fresnel, s'affaiblissent dans l'eau et le verre teinté, et se posent sur les surfaces mates. Chacun a sa longueur d'onde : l'indice du verre change avec elle (loi de Cauchy, d'après l'indice et la dispersion des verres courants), ce qui donne l'arc-en-ciel du prisme. L'image de référence les range dans une grille du monde ; le temps réel les compte par pixel, en fait la moyenne d'une image à l'autre et les lisse. Pour l'eau, en temps réel, chaque photon part blanc et seul, et le lissage du fond couvre l'écart entre deux photons (environ un centimètre dans une piscine de 8 m) : le grain reste le même dans une grande image. Rien ne part si aucune de ces surfaces n'est visible.

**Le coût suit ce qui se voit.** Une vitre plate ne lance rien, même faite d'un cube aplati. D'un éclat de vitre, seule la tranche compte : de loin, il ne lance rien non plus. Un objet reçoit au plus deux photons par pixel de sa tache, donc bien moins à 4 m que de près. L'heure du jour qui avance ne relance plus le lissage : une scène immobile s'en passe après une demi-seconde.

**Le soleil renvoyé par une vitre.** Une façade au soleil éclaire le trottoir d'en face. En haute et en « ultra », chaque point cherche l'image du soleil dans les 16 plus grandes vitres plates à l'écran : deux rayons de plus, seulement là où une vitre le renvoie. Ni photon ni grain. Un essai le compare à la loi de Fresnel.

**Sous l'eau**, le ciel tient dans un cercle de 48,6° et le reste de la surface est un miroir. La luminance d'un rayon est divisée par n² en quittant l'eau : un objet éclairé sous l'eau paraît 1,8 fois plus sombre qu'à sec, sauf la part que le dessous de la surface lui rend (un objet blanc reste presque blanc). L'eau suit une seule absorption par couleur, à l'aller du soleil comme au retour vers l'œil.

**Les rebonds dans un bassin**, en haute, suivent la couleur moyenne de ses parois et de son fond, sa forme et l'absorption de son eau.

**Sans ray tracing**, l'eau dessine elle-même un réseau de lumière qui suit ses vagues, sans changer la lumière moyenne du fond. Verre et métal ne concentrent alors rien. Dans les deux cas, une eau trouble laisse voir des rayons.

Mesuré par `crates/client/tests/caustiques.rs` et par le tableau de fidélité, dans l'image de référence (rendu logiciel, 27 décembre 2026) :

| Essai | Attendu | Mesuré |
|---|---|---|
| Cercle de ciel sous l'eau, demi-angle | 48,61° | 48,60° |
| Vitre à 45° du soleil, éclairement du sol devant elle, en parts du soleil seul (28 décembre) | 1,0967 | 1,0961 |
| Loupe, distance focale, écran avant puis après le foyer | 0,9681 m | 0,9682 et 0,9654 m |
| Prisme, distance du rouge au bleu sur un mur à 2 m | 3,893 cm | 3,905 cm |
| Fond d'une eau trouble, soleil à 40° | 0,5306 | 0,5355 |
| Fond sous un ciel uniforme, part de la lumière qui arrive | 0,934 | 0,934 |
| Fond d'une piscine calme, vu de dessus | 0,0891 | 0,0889 |
| Fond d'une piscine agitée, vu de dessus | 0,0891 | 0,0887 |

Écart du temps réel à la référence, en 320 × 180, caméra immobile :

| Scène | Haute | Ultra |
|---|---|---|
| Piscine grise vue du fond | 0,071 | 0,053 |
| Verre plein | 0,018 | 0,021 |
| Bague | 0,025 | 0,013 |
| Prisme | 0,022 | 0,014 |

Mesuré le 27 décembre 2026 sur le PC fixe (RTX 5070 Ti, 1920 × 1080, commit 6504dddc8) :

| Écart à la référence (4 096 tirages) | Haute, immobile | Haute, en mouvement | Ultra, immobile | Ultra, en mouvement |
|---|---|---|---|---|
| Piscine carrelée vue du fond (`piscine`) | 0,089 | 0,092 | 0,057 | 0,064 |
| Verres et métal poli au soleil (`verres_soleil`) | 0,030 | 0,029 | 0,018 | 0,035 |

| Coût | Résultat | But |
|---|---|---|
| Une piscine et dix verres, en haute | 0,64 à 0,65 ms par image | moins de 1 ms |
| Les mêmes, dos tourné | 0 ms | rien |
| Éclairage ultra d'une rue sans eau, sans puis avec la phase (ce4c059e5) | 6,41 et 6,41 ms | pas de perte |

**Limites.**

- En qualités basse et moyenne, sans photons, le fond d'une cuve est trop clair : 0,94 du sol sec dans le bleu sous 15 cm d'eau en basse, pour 0,77 en référence.
- Vu de sous l'eau, une bande claire suit la ligne d'eau sur les murs, plus large en haute ; la référence n'y montre qu'un trait fin.
- En mouvement, du grain reste sur les murs, surtout au bord de l'image qui vient d'y entrer. Les lignes de lumière du fond sont un peu plus floues que dans la référence.
- La lumière concentrée se voit sur les surfaces mates. Les reflets du temps réel ne la montrent pas.
- Concentrent : l'eau, les cuves, le verre et le métal poli de moins de 1,5 m de rayon, sur des modèles immobiles ou déplacés d'un bloc. Pas les personnages, les objets déformés, ni les parois trop fines pour dévier la lumière.
- Lampes : 8 au plus en référence et en ultra, 2 en haute. Au-delà, aucune ne concentre.
- Le soleil renvoyé par une vitre plate sur le sol devant elle (10 % à 45°) se voit pour une vitre faite d'un cube aplati, pas pour un modèle déjà plat. En haute, la peau, les cheveux et les foules ne le reçoivent pas, un point ne suit que la vitre qui l'éclaire le plus, et un autre verre placé entre les deux ne l'affaiblit pas. Devant beaucoup de vitres de même taille (vingt bacs, 80 parois), le reflet est presque éteint : 1 à 2 niveaux sur 255 au lieu de 13.
- La tranche d'une vitre plate dévie la lumière dans l'image de référence : une ligne sombre et fine au bord de son ombre, que le temps réel ne montre pas.
- Un verre posé dans l'eau, ou un liquide dans un verre, n'emboîte pas les deux indices ; dans une cuve, seul le liquide du dessus plie la lumière.
- Les vagues sont une hauteur : une vague qui se brise ne concentre pas comme la vraie.
- Une mer réelle (phase 196) n'envoie pas de photons : la lumière qui danse sur son fond est dessinée, comme sans ray tracing.
- Une étendue d'eau hors de l'image n'envoie rien : le soleil qu'elle renvoie sur un mur disparaît quand on lui tourne le dos.
- Lumière du ciel sous l'eau, en haute : calculée pour l'étendue la plus proche, rivières exclues.
- Reflet sous la surface, en haute : ce qu'il montre hors de l'image n'a que l'éclairage des sondes ; le reste reprend celui de l'image précédente.
- L'absorption est une seule valeur par couleur : dans plus de 5 m d'une eau pure, le rouge restant est un peu trop fort. Le voile bleu de l'eau n'est pas dans l'image de référence.
- Repli sans ray tracing : le dessin apparaît aussi à l'ombre.

## Lampes et unités

Composant `PointLight`, outil MCP `light_add` :

| `kind` | Lampe | Réglages propres |
|---|---|---|
| `point` | Ampoule sans direction | `ies` pour un luminaire mesuré |
| `spot` | Projecteur, phare, lampe torche | `angle` (demi-angle du cône), `blend` (douceur du bord) |
| `panel` | Dalle, écran, enseigne plate | `size` [largeur, hauteur] |
| `tube` | Néon | `size` [longueur, diamètre] |

L'avant d'une lampe est son axe −Z ; un tube suit son axe X. `visible` montre la surface lumineuse d'un panneau ou d'un tube.

- `lumens` : le flux écrit sur l'emballage. Une ampoule de salon donne environ 800 lm, un phare 1 000 à 1 500 lm, un tube de 1,2 m 2 500 lm. Sans `lumens`, `intensity` garde le réglage libre d'avant (1 = 100 candelas). Une `intensity` de 0 éteint la lampe dans tous les cas.
- `lux` sur le soleil : 100 000 en plein midi, 400 au lever du jour.
- `ies` : fichier photométrique du fabricant, posé dans les assets (exemple : `assets/lights/applique.ies`). Le flux vient du fichier si `lumens` est absent.

Mesuré par `crates/render/tests/lampes.rs` : projecteur à 1,9 % de la référence, panneau et tube à 4 % sur un sol mat, profil IES à 0,1 %, lumens et lux à 1 %.

## Scènes d'essai

Onze scènes dans `assets/scenes/lumiere/`, à ouvrir avec `load_scene` : `piece_fermee`, `miroir`, `metal_rugueux`, `verre`, `rue_mouillee_nuit`, `exterieur_soleil`, `salle_lampes` (une lampe de chaque type), `piece_fenetre` (une pièce que seul le soleil entré par la fenêtre éclaire). `piece_noire` est la pièce fermée sans sa lampe, en plein soleil dehors : tout ce qui s'y voit est une fuite de lumière. `piscine` (vue du fond, au soleil) et `verres_soleil` (boule et cylindre de verre, métal poli) jugent la lumière concentrée.

### Route éclairée par ses propres phares

Lumière renvoyée au conducteur, dans la géométrie normalisée à 30 m (lampe à 0,65 m, œil à 1,2 m), en mcd/m²/lx. Essai : `a_dry_road_sends_headlights_back_to_the_driver` (`crates/render/tests/lumiere.rs`).

| Matière | Avant | Maintenant | Mesures publiées, à sec |
|---|---|---|---|
| Goudron très sombre (couleur 0,05) | 2,0 | 6,4 | environ 10 |
| Béton clair (couleur 0,3) | 3,6 | 32,6 | jusqu'à 40 |
| Peinture mate, sans billes de verre | 5 | 84 | 300 à 400 avec billes |

Sources : rapport technique RS101 de Road Sensors, et « Reflective properties of selected road surfaces for an automobile headlamp ». Limites : les billes de verre des marquages et la route mouillée n'ont pas de modèle à part ; sous un panneau ou un tube, le relief est calculé pour le centre de la lampe.

### Pièce éclairée par sa fenêtre

Le cas le plus dur pour Lueur : le soleil n'entre que par une tache au sol, tout le reste est du rebond. Avec les seules sondes, espacées d'environ un mètre, les murs se couvraient de taches de la taille d'une maille, et la lumière de toute la pièce battait d'une image à l'autre.

En « haut » et avec le ray tracing matériel (`ray_tracing.bounce_light`, actif par défaut), chaque pixel suit maintenant ses propres rayons jusqu'au premier rebond ; les sondes ne donnent que les rebonds suivants. Tout est calculé pendant le jeu.

1. `hybrid.wgsl` (`bounced`) : deux rayons par texel à mi-résolution, éclairés par le soleil, les lampes, les objets lumineux et le cache de Lueur au point touché.
2. `denoise.wgsl` : moyenne sur 32 images, puis quatre passes de lissage le long de la surface. Une cinquième, très large, ne touche que les pixels tout juste découverts.
3. `post/lighting.wgsl` : cette lumière remplace celle des sondes. Le shader de la surface y a mis une approximation sans à-coup (`lueur_ambient`), et le rapport des deux corrige l'image sans connaître la matière.

| 640 × 360, « haut » | Avant | Maintenant |
|---|---|---|
| Écart à la référence, caméra immobile | 0,127 | 0,109 |
| Écart à la référence, caméra en mouvement | 0,138 | 0,112 |
| Grain entre deux passages | 0,078 | 0,028 |

La référence (1 024 rayons par pixel) garde du grain, qui compte dans les deux colonnes. En lumière, six endroits de la pièce d'essai sont entre 0,82 et 1,05 fois la référence et varient de moins de 3 % : `bounced_light_matches_the_reference_and_stays_steady` (`crates/render/tests/lueur.rs`).

Limites : en « moyen » ou sans ray tracing matériel, les sondes restent seules et les taches aussi ; l'herbe, les massifs et la foule gardent les sondes ; un fin liseré clair reste sur les arêtes du plafond.

Coût sur RTX 5070 Ti, 1920 × 1080, « haut », image entière sans puis avec ces rebonds : pièce 2,90 → 4,26 ms, rue mouillée de nuit 5,30 → 7,00 ms, extérieur 3,26 → 4,14 ms. Écarts à la référence sur cette carte : 0,131 → 0,106 (pièce, 1 024 rayons et 32 rebonds) ; 0,207 → 0,132 et 0,105 → 0,065 (rue et extérieur, 64 rayons et 4 rebonds).

### Écarts mesurés

Écart moyen à la référence (0 : identique), image de 90 lignes, 256 rayons par pixel en ultra et 64 en haute. Sur une image aussi petite, une lampe plus fine qu'un pixel pèse lourd : les mêmes scènes en 270 lignes sont données à part.

| Scène | Haute | Ultra | Ultra, 270 lignes |
|---|---|---|---|
| Pièce noire | 0,000 | 0,000 | |
| Pièce fermée | 0,191 | 0,048 | |
| Miroir | 0,117 | 0,042 | |
| Métal rugueux | 0,115 | 0,046 | |
| Verre | 0,133 | 0,032 | |
| Extérieur | 0,107 | 0,053 | 0,039 |
| Salle des lampes | 0,150 | 0,086 | 0,075 |
| Rue mouillée de nuit | 0,223 | 0,117 | |

Mêmes scènes sur RTX 5070 Ti, 540 lignes, référence de 1 024 rayons par pixel (haute) ou 4 096 (ultra) et 32 rebonds (23 décembre 2026) :

| Scène | Haute | Ultra, 8 rebonds | Ultra, 32 rebonds |
|---|---|---|---|
| Pièce noire | 0,001 | 0,000 | 0,000 |
| Pièce fermée | 0,141 | 0,071 | 0,058 |
| Pièce à la fenêtre | 0,107 | 0,186 | 0,092 |
| Miroir | 0,048 | 0,029 | 0,029 |
| Métal rugueux | 0,071 | 0,038 | 0,037 |
| Verre | 0,138 | 0,031 | 0,031 |
| Extérieur | 0,064 | 0,037 | 0,037 |
| Salle des lampes | 0,111 | 0,121 | 0,111 |
| Rue mouillée de nuit | 0,145 | 0,067 | 0,067 |

Ultra perdait 13 % de la lumière de la pièce à la fenêtre : murs clairs, tout y est du rebond, et 8 rebonds ne suffisent pas. Il en suit maintenant 32, sans coût mesurable sur cette carte (11,6 ms de lumière en moyenne sur dix scènes dans les deux cas) : la roulette russe et le cache arrêtent presque tous les chemins avant.

Deux pertes de lumière corrigées ensuite. Écarts en conteneur, 90 lignes, 512 rayons par pixel :

| Scène | Avant | Maintenant | Cause |
|---|---|---|---|
| Rue mouillée de nuit | 0,111 | 0,093 | Un tirage était borné à 64 : une lampe reflétée sur la route perdait son halo (15 % de lumière en moins à cet endroit). Borne à 250, la limite du format |
| Salle des lampes | 0,085 | 0,072 | Le débruitage à trous n'était pas symétrique : un point clair recevait de ses voisins sans leur donner, et 3 % de la lumière disparaissait |
| Pièce fermée | 0,062 | 0,049 | Les deux |

Les mêmes corrections sur RTX 5070 Ti, 1920 × 1080, référence de 4 096 rayons et 32 rebonds, au même coût :

| Scène | Immobile | En mouvement |
|---|---|---|
| Pièce fermée | 0,059 → 0,040 | 0,052 → 0,049 |
| Pièce à la fenêtre | 0,092 → 0,069 | 0,082 → 0,074 |
| Salle des lampes | 0,111 → 0,055 | 0,070 → 0,060 |
| Rue mouillée de nuit | 0,061 → 0,042 | 0,116 → 0,115 |

La salle des lampes et la pièce à la fenêtre restaient au-dessus de l'objectif de 0,05. Trois causes trouvées ensuite, en comparant à une référence de 8 192 rayons par pixel, et corrigées :

| Cause | Correction | Effet (conteneur) |
|---|---|---|
| La moyenne des images est rangée sur 16 bits et arrondie toujours dans le même sens : l'image s'assombrissait quand rien ne bougeait | Arrondi au hasard, juste en moyenne (`round_fairly`) | Salle des lampes après 128 images : 0,072 → 0,057 |
| Une case du cache de lumière oublie d'où elle est regardée. Le soleil renvoyé par le sol dépend de l'angle : un mur était jusqu'à 15 % trop clair, un autre 10 % trop sombre | Cache lu à partir du deuxième rebond | Pièce à la fenêtre stabilisée : 0,070 → 0,058 |
| Le lissage s'arrêtait dès le deuxième passage et laissait des taches larges | Tolérance de quatre fois le grain, au lieu de deux | Pièce à la fenêtre après 32 images : 0,071 → 0,066 ; en mouvement : 0,082 → 0,079 |

La référence a aussi son grain : deux images de référence de la même pièce, à 2 048 et 8 192 rayons par pixel, s'écartent déjà de 0,028.

Résultat sur RTX 5070 Ti, 1920 × 1080, référence de 4 096 rayons et 32 rebonds (24 décembre 2026, version 0.2.1 → avec ces corrections) :

| Scène | Immobile, 32 images | Immobile, 128 images | En mouvement | Image (ms) |
|---|---|---|---|---|
| Pièce fermée | 0,040 → 0,038 | 0,048 → 0,035 | 0,049 → 0,042 | 19,3 → 22,8 |
| Pièce à la fenêtre | 0,069 → 0,055 | 0,062 → 0,048 | 0,074 → 0,064 | 15,8 → 17,1 |
| Salle des lampes | 0,055 → 0,053 | 0,070 → 0,052 | 0,060 → 0,057 | 26,6 → 31,3 |
| Rue mouillée de nuit | 0,042 → 0,039 | 0,042 → 0,036 | 0,115 → 0,113 | 27,9 → 30,6 |

La salle des lampes reste au-dessus de 0,05, comme la pièce à la fenêtre pendant la première demi-seconde. Le grain entre deux passages monte un peu dans les trois pièces (0,046 → 0,050 dans la salle des lampes). Calculer aussi la lumière directe au point exact à chaque rebond donnait 0,046 au lieu de 0,048 dans la pièce à la fenêtre après 128 images, pour jusqu'à 7 % de temps en plus : écarté.

Pour refaire le tableau :

```
SE_SHOT_DIR=captures SE_PRESETS=low,medium,high,ultra SE_SAMPLES=2048 SE_HEIGHT=540 cargo test --release -p client --test lumiere_reference -- --ignored --nocapture measure_all_scenes
```

`SE_SCENE` limite à une scène. `SE_OVERRIDE='{"ssao": {"enabled": false}}'` coupe un effet, pour savoir de quoi vient un écart.

## Défauts trouvés par la phase 149 et corrections

| # | Défaut | Cause | Correction (phase 121) | Reste |
|---|---|---|---|---|
| 1 | Un objet lumineux n'éclairait rien autour de lui | Lueur ne connaissait pas l'émission des matériaux | Émission par objet, lue au point touché par chaque rayon | |
| 2 | Reflets en double, décalés ou à la mauvaise taille | Reflet mélangé à 25 %, par-dessus celui de la sonde | Le reflet vient des rayons ou de la sonde, jamais des deux | |
| 3 | Reflet sans la teinte du métal | Matériau absent du G-buffer | Part réfléchie par la surface gardée pour chaque pixel | |
| 4 | Ombres trop noires au pied des objets | L'occlusion assombrissait aussi la lumière directe | Elle ne touche que la lumière indirecte | |
| 5 | Ombres sans bleu dehors | Lueur prenait la couleur du brouillard pour tout le ciel | Vrai ciel, vu par les rayons | |
| 6 | Ombre opaque sous le verre | Verre traité comme un mur | La lumière traverse et prend la teinte du verre, avec ou sans ray tracing | Pas de caustique ; sans ray tracing, la lumière des lampes (pas celle du soleil) traverse le verre sans teinte |
| 7 | Verre sans réfraction | Transparence simple | Réfraction exacte en « ultra » | Dans les autres préréglages, le fond prend la bonne teinte, mais n'est pas dévié |
| 8 | Ciel inventé et objets sans lampes dans les reflets | Éclairage approché au point touché | Ciel, lampes, objets lumineux et Lueur au point touché | Objets animés absents des reflets par rayons |
| 9 | Une pièce fermée et éteinte n'était pas noire | Part fixe de `ambient`, sondes à travers les murs | Plus de part fixe ; une sonde sait à quelle distance est le mur | Le préréglage bas garde une ambiance uniforme. Sans Lueur, une fuite huit fois plus faible qu'avant reste possible |
| 10 | Ombres des lampes à bord net | Lampe sans taille | Panneaux et tubes ont une taille ; ombre douce en « ultra » | Dans les autres préréglages, leur ombre part du centre de la lampe |
| 11 | Lampe coupée à sa portée | Voulu, pour le coût | Une lampe en lumens reçoit une portée où elle ne donne plus que 1 lux | Portée courte choisie à la main |
| 12 | Foule, massifs et Maille : matériau plus simple | Éclairages séparés | La foule suit le même éclairage que les objets | Massifs et Maille gardent un matériau simplifié |
| 13 | Un métal reflétait sa propre couleur | Sonde de réflexion posée dans un objet | La sonde cherche seule une place libre | |
| 14 | Un sol en plein soleil était noir dans le chrome | Les faces d'une sonde sont des images en miroir : chaque surface y était éclairée par derrière | Sens des triangles retourné dans les sondes ; une surface mate à l'ombre ne reflète plus une sonde au soleil | Une seule sonde d'office par scène |
| 15 | Le sol près d'un mur reflétait la fenêtre d'à côté | La sonde était lue comme si tout était très loin | La sonde connaît la distance de ce qu'elle montre ; le reflet tombe au bon endroit | Ce que la sonde ne voit pas garde l'ancien reflet, ramené à la clarté d'ici |

### Reflets en mouvement

En « haut », les surfaces lisses (rugosité sous 0,4 : carrosserie, vitre, chrome) sont tracées à pleine résolution, le reste à demi-résolution. Un reflet ne se déplace pas comme la surface qui le montre : sur un toit il reste avec le décor, sur une aile bombée il glisse. À chaque pixel, `denoise.wgsl` cherche l'endroit de la surface qui montrait le même point à l'image précédente, à partir des positions, des normales voisines (la courbure) et de la vitesse de l'objet. L'historique est ensuite ramené parmi les reflets voisins de l'image actuelle, car l'ombre de la voiture se déplace avec elle.

Le verre transparent a son propre reflet (`raytrace/glass.rs`, entrée `cs_glass` de `hybrid.wgsl`) : la vitre la plus proche de chaque pixel est dessinée à part, puis un seul rayon part de chaque pixel de verre. Un reflet de verre est net, il n'a pas besoin de débruitage. Limites : le verre dépoli (rugosité au-dessus de 0,4), les vitres lointaines vues à travers une autre et les scènes sans aucune ombre (ni soleil ni lampe) gardent l'image d'ambiance. Le temps passé apparaît sous « reflets des vitres » quand la scène n'a pas de liquide.

| Boule chromée à 90 km/h entre des poteaux | Écart à l'image calculée d'un coup | Grain |
|---|---|---|
| Suivi par la seule distance du point reflété | 6,1 / 255 | 1,67 |
| Suivi avec la courbure | 7,7 / 255 | 1,14 |
| Image calculée d'un coup | 0 | 1,26 |

Depuis, les rayons d'un pixel suivent une suite régulière d'une image à l'autre et le lissage va jusqu'à l'inclinaison que la rugosité étale : l'écart est de 5,9 et le grain de 0,73, contre 0,67 pour l'image calculée d'un coup.

L'écart restant est un léger étalement des détails sombres au bord de la boule. Les textures en plus prennent environ 180 Mo en 1080p. La rotation de l'objet entre deux images n'est pas prise en compte. Essais : `a_glossy_object_on_the_move_keeps_a_clean_reflection` et `a_simplified_far_hill_does_not_shadow_itself` (`crates/render/tests/rayons.rs`).

## Nuages (phase 159)

La référence des nuages suit chaque rayon de goutte en goutte jusqu'à la sortie (`crates/render/src/three/clouds/reference.wgsl`). L'écran, lui, marche dans le nuage et estime la lumière qui a rebondi. Mesures en « ultra » (144 pas), 256 rayons par pixel, par zones de 3° où l'on voit un nuage :

| Vue | Écart par zone | dont hasard de la référence | Écart du modèle | Lumière totale | Écart perceptuel |
|---|---|---|---|---|---|
| Cumulus, soleil dans le dos | 12,3 % | 3,8 % | 11,7 % | -0,2 % | 0,127 |
| Cumulus, soleil de côté | 11,6 % | 3,8 % | 11,0 % | +4,4 % | 0,117 |
| Cumulus à contre-jour | 8,7 % | 3,2 % | 8,1 % | -1,0 % | 0,117 |
| Autre ciel, soleil dans le dos | 10,9 % | 4,3 % | 10,0 % | -1,6 % | 0,140 |
| Autre ciel, à contre-jour | 11,7 % | 3,8 % | 11,1 % | -0,5 % | 0,143 |
| Sous une couche grise | 9,7 % | 4,6 % | 8,5 % | -0,2 % | 0,126 |

En « medium » (72 pas), l'écart du modèle est de 8,5 à 12,1 %, et la lumière totale juste à 4,1 % près.

### Rebonds : la lumière mesurée pendant le jeu

En jeu, la Voûte ne s'arrête plus à cette estimation. À chaque image, quelques rayons traversent les nuages de goutte en goutte, comme dans la référence, et leur écart avec le modèle est cumulé dans une carte de toutes les directions (128 × 128, 1,6° par point), ancrée à l'air qui dérive. Chaque nuage est corrigé du rapport lu dans la carte. Une image isolée (capture) ne l'a pas : elle garde l'estimation.

Un rayon peut rebondir cent fois, et une carte graphique attend toujours le plus long. Chaque trajet avance donc d'un petit nombre de pas par image, puis reprend à l'image suivante là où il en était ; le découper ne change pas le résultat, car le tirage de chaque pas ne dépend pas des précédents. La carte est aussi découpée en carrés de 8 × 8 points, mesurés à tour de rôle. À moins de 12° du soleil, là où l'éclat change le plus vite, les trajets avancent quatre fois plus.

Réglage : `bounces` de l'effet `sky`, travail de chaque image (0 à 64 ; 0 en « bas » et « moyen », 16 en « haut », 32 en « ultra »). La précision finale est la même, seule l'attente change : sans à-coup, la moitié de la correction est là après une demi-minute environ à 60 images par seconde en « haut », et le reste en 2 à 3 minutes. Comptez deux fois moins en « ultra ».

Coût sur RTX 5070 Ti, 1920 × 1080, autres réglages en « moyen », 2026-12-24, commit be7552b60. Aucune image au-dessus de 16,7 ms jusqu'à 16 ; trois sur 3 345 à 32 sous l'averse.

| `bounces` | Averse | Ciel (GPU) | Orage au loin | Ciel (GPU) |
|---|---|---|---|---|
| 0 | 282 images/s | 2,23 ms | 426 images/s | 1,50 ms |
| 8 | 172 images/s | 4,36 ms | 293 images/s | 2,50 ms |
| 16 | 159 images/s | 4,85 ms | 299 images/s | 2,42 ms |
| 32 | 124 images/s | 6,64 ms | 239 images/s | 3,21 ms |

La différence se voit peu à l'œil : « moyen » garde donc l'estimation seule. Une image de 38 à 41 ms revenait quelques secondes après l'ouverture quand les rebonds étaient actifs : à chaque image, le moteur ajoutait des fils pour compiler les shaders en attente, jusqu'à prendre tous les cœurs. Corrigé, et mesuré sur le PC fixe (RTX 5070 Ti, « haut ») : 19 à 31 ms. Le reste ne vient pas des nuages (30 à 33 ms en « moyen ») : voir « Ouverture d'un jeu 3D » dans `docs/decisions.md`.

Mêmes vues une fois la correction installée (environ 1 000 rayons par point), et 256 rayons par pixel pour la référence :

| Vue | Écart par zone | dont hasard de la référence | Écart du modèle | Lumière totale |
|---|---|---|---|---|
| Cumulus, soleil dans le dos | 7,5 % | 3,8 % | 6,5 % | -4,5 % |
| Cumulus, soleil de côté | 7,0 % | 3,8 % | 5,9 % | -2,5 % |
| Cumulus à contre-jour | 7,0 % | 3,3 % | 6,2 % | -4,4 % |
| Autre ciel, soleil dans le dos | 7,5 % | 4,0 % | 6,4 % | -5,0 % |
| Autre ciel, à contre-jour | 8,6 % | 3,8 % | 7,7 % | -4,9 % |
| Sous une couche grise | 5,9 % | 4,6 % | 3,6 % | -1,9 % |

**L'objectif de 10 % est tenu sur les six vues** : 6,1 % en moyenne, 7,7 % au pire. Avant que la correction soit installée, l'écart est celui de l'estimation seule. Il reste un léger manque de lumière, de 2 à 5 %, dont la cause n'est pas connue.

Le soleil est dans le champ de la vue la plus difficile. Son disque, absent de la référence, n'est plus compté ; l'estimation seule y donne alors 11,3 %. L'ombre du soleil est suivie exactement par les rayons : estimée en douze pas, elle manquait des nuages sur le trajet et rendait quatre petites zones deux fois trop claires près de lui.

Refaire la mesure : comme ci-dessous, avec `SE_IMAGES=2400`.

### Ce que vaut l'estimation seule

**Sans les rebonds, l'objectif de 10 % n'est pas tenu partout** : 10,1 % en moyenne sur les six vues, deux sous 10 %, une à 10,0 %, et 11,7 % au pire. Il manque du contraste entre le sommet éclairé des cumulus (trop sombre de 10 à 20 %) et leur flanc (trop clair). Les constantes ont été ajustées par moindres carrés, zone par zone : aucun réglage ne fait mieux. La lumière qui a beaucoup rebondi est estimée par six rayons autour du point. La résoudre dans un volume (diffusion sur une grille de 96 × 32 × 96 cellules de 160 m, échanges entre nuages voisins compris, constantes réajustées) a été essayé sur les formes précédentes, plus hautes et étroites : 10,6 % en moyenne au lieu de 10,8 %, avec 14,0 % sur la pire vue au lieu de 13,4 %. Ce gain ne paie pas les passes de calcul en plus, l'essai n'est donc pas retenu. Autre essai : 74 termes candidats (atténuations, distances aux bords, cônes autour du soleil et du ciel, angles) rendus un par un, puis combinés par moindres carrés. Tous ensemble, ils laissent encore 10,3 % sur la vue à contre-jour ; onze termes donnent de 6,1 à 11,1 %, avec des poids négatifs qui n'ont pas de sens physique. Des pas quatre fois plus fins ne gagnent rien non plus. Le modèle actuel est donc gardé.

Refaire la mesure : `cargo test -p se_render --test nuages -- --ignored measure_every_view --nocapture` (`SE_ONLY`, `SE_SAMPLES`, `SE_STEPS`, `SE_SHOT_DIR`).

## Coût du ciel (phase 106, Voûte)

Radeon 780M du portable, 1920 × 1080, 2026-12-22, commit ea7c86eb, `measure_every_sky` : temps GPU médian du ciel sur 40 images qui se suivent. L'écart est la différence moyenne, sur 255, avec la même image au calcul complet et trois fois plus fin.

| Ciel | Avant | Tout refait en 16 images (moyen, haut) | Tout refait en 4 images (ultra) | Moitié, en 4 images (bas) | Écart avant → moyen |
|---|---|---|---|---|---|
| Simple | 43,8 ms | 6,6 ms (÷6,7) | 14,0 ms | 6,1 ms | 0,00 → 0,34 |
| Simple, regard qui tourne | 44,4 ms | 6,5 ms (÷6,8) | 13,9 ms | 6,8 ms | 0,00 → 1,08 |
| Cumulus | 254,6 ms | 36,8 ms (÷6,9) | 93,8 ms | 35,5 ms | 3,22 → 2,82 |
| Cumulus, regard qui tourne | 248,1 ms | 36,3 ms (÷6,8) | 89,6 ms | 34,9 ms | 2,85 → 2,46 |
| Cumulus, soir qui tombe | 248,4 ms | 36,7 ms (÷6,8) | 93,7 ms | 35,2 ms | 11,55 → 10,99 |
| Cumulus à contre-jour | 268,1 ms | 39,8 ms (÷6,7) | 101,0 ms | 40,4 ms | 4,09 → 3,81 |
| Orage | 131,7 ms | 21,5 ms (÷6,1) | 48,6 ms | 20,2 ms | 2,71 → 2,47 |
| Avion au-dessus | 234,8 ms | 56,3 ms (÷4,2) | 85,9 ms | 55,2 ms | 1,62 → 1,52 |
| Vers la pluie | 137,6 ms | 24,3 ms (÷5,7) | 50,7 ms | 23,5 ms | 2,25 → 2,12 |

Les rapports sont fiables, les durées sont celles du banc : le ciel y remplit presque toute l'image et chaque image est relue. Elles dépassent de loin les 7 ms relevées en jeu avant la phase 159, écart inexpliqué. Le coût en jeu sur cette carte reste à mesurer.

Ciel reflété par l'eau, sans carte graphique (lavapipe, 480 × 270, caméra qui tourne, 2026-12-22) : temps du ciel et de l'eau, et écart moyen de l'eau à la même image rendue quatre fois plus grande (lac calme : ciel de cette image calculé en 600 pas au lieu de 40).

| Lac | Avant | Moyen, haut | Bas | Écart avant → moyen |
|---|---|---|---|---|
| Calme, cumulus | 295 ms | 89 ms (÷3,3) | 82 ms | 2,77 → 2,24 |
| Agité, cumulus | 331 ms | 115 ms (÷2,9) | 100 ms | 4,30 → 3,88 |
| Calme, ciel simple | 78 ms | 48 ms (÷1,6) | 41 ms | 0,82 → 0,56 |

Les rapports sur une vraie carte graphique restent à mesurer.

Une image où tout change d'un coup (éclair, téléportation, saut de l'heure) est recalculée en entier et coûte comme avant. Refaire la mesure : `cargo test -p se_render --release --test voute -- --ignored measure_every_sky --nocapture` (`SE_SIZE=1080`, `SE_ONLY`, `SE_COUNT`, `SE_SHOT_DIR`).

## Lumière précalculée d'un décor fixe

Écart à la référence, pièce d'essai avec une fenêtre, conteneur (rendu logiciel), test `a_baked_room_is_closer_to_the_reference` (2 janvier 2027). 0 : identique.

| Qualité | Sans | Avec | Luminance sans | Luminance avec |
|---|---|---|---|---|
| Basse | 0,832 | 0,137 | × 2,23 | × 0,98 |
| Moyenne | 0,407 | 0,153 | × 1,45 | × 0,95 |

Le fichier pèse 184 Ko. Le calcul suit 24 rebonds par défaut : avec 5, le mur du fond d'une pièce claire perdait la moitié de sa lumière ; avec 8, un quart.

PC fixe (RTX 5070 Ti, 1920 × 1080, 2 janvier 2027). Temps de calcul de la carte graphique par image, et écart à la référence, sans puis avec. Moyenne : commit `8c6a4095`, reflets au bon endroit compris (sans : un passage, avec : deux). Basse : commit `5a3e3467`, avant le travail sur les reflets, trois passages :

| Scène | Moyenne, temps | Moyenne, écart | Basse, temps | Basse, écart |
|---|---|---|---|---|
| Pièce avec fenêtre | 1,34 → 0,86 ms | 0,125 → 0,141 | 0,58 → 0,62 ms | 0,641 → 0,127 |
| Pièce fermée | 1,24 → 0,69 ms | 0,182 → 0,107 | 0,39 → 0,43 ms | 0,793 → 0,077 |
| Salle aux lampes | 1,92 → 1,25 ms | 0,173 → 0,099 | 0,81 → 0,85 ms | 0,451 → 0,090 |
| Extérieur au soleil | 1,48 → 0,97 ms | 0,112 → 0,071 | 0,61 → 0,68 ms | 0,255 → 0,073 |
| Pièce meublée, de jour | 1,48 → 0,73 ms | 0,307 → 0,173 | 0,43 → 0,49 ms | 0,864 → 0,153 |

En qualité moyenne, 35 à 51 % de temps en moins. L'écart baisse dans quatre scènes ; il monte un peu dans la pièce avec fenêtre, où il reste plus bas qu'avant ce travail (0,164). En basse, 0,04 à 0,07 ms de plus. Le calcul préalable prend 21 s au plus.

Sans lumière précalculée, les reflets au bon endroit se paient : d'un essai à l'autre, 0,03 à 0,16 ms de plus par image qu'avant, pour un écart plus bas dans quatre scènes (pièce fermée : 0,178 → 0,182).

## Coût

### Phase 151 : ultra optimisé

RTX 5070 Ti, 1920 × 1080, ultra, `banc_ecart_lumiere`, 4096 tirages par image de référence, moyenne de deux passages (24 décembre 2026, commit `e567e7564`). « Sans » et « avec » sont le même programme, les cinq techniques de la phase coupées puis actives. Écart moyen à la référence, image fixe puis caméra en mouvement (0 : identique).

| Scène | Lumière sans | Lumière avec | Gain | Écart fixe | Écart en mouvement |
|---|---|---|---|---|---|
| Pièce fermée | 56,4 ms | 14,0 ms | ÷4,0 | 0,037 → 0,038 | 0,043 → 0,042 |
| Salle des lampes | 66,2 ms | 19,4 ms | ÷3,4 | 0,052 → 0,053 | 0,061 → 0,057 |
| Pièce avec fenêtre | 29,6 ms | 10,0 ms | ÷3,0 | 0,053 → 0,057 | 0,065 → 0,065 |
| Pièce noire | 19,8 ms | 7,8 ms | ÷2,6 | 0 → 0 | 0 → 0 |
| Miroir | 14,0 ms | 7,9 ms | ÷1,8 | 0,016 → 0,017 | 0,034 → 0,037 |
| Rue mouillée de nuit | 30,2 ms | 18,1 ms | ÷1,7 | 0,038 → 0,039 | 0,105 → 0,113 |
| Verre | 20,4 ms | 12,8 ms | ÷1,6 | 0,030 → 0,031 | 0,061 → 0,061 |
| Métal rugueux | 14,3 ms | 9,0 ms | ÷1,6 | 0,034 → 0,035 | 0,057 → 0,061 |
| Extérieur | 10,5 ms | 7,4 ms | ÷1,4 | 0,038 → 0,039 | 0,057 → 0,059 |

Les deux passages donnent les mêmes écarts et des temps à 2 % près, sauf le métal rugueux (9,6 puis 8,4 ms).

**Le critère de la phase n'est pas rempli.** Il manque :

- **Le temps :** cinq scènes sur neuf restent sous ÷2 (extérieur, verre, métal rugueux, rue, miroir). Presque tout le temps restant y est dans les rayons : 16,1 ms sur 18,1 dans la rue, 10,8 sur 12,8 dans le verre, 5,9 sur 7,4 dehors.
- **L'écart :** il monte de 0,001 à 0,004 à l'arrêt, et de 0,002 à 0,008 en mouvement dans quatre scènes (surtout la rue).

Le critère compare à la fin de la phase 121. Mesurée le 22 décembre, elle demandait 46,8 ms (salle des lampes), 35,0 (pièce fermée), 26,5 (rue), 20,4 (verre), 13,7 (pièce noire), 13,3 (métal), 13,1 (miroir) et 7,6 (extérieur) : le gain est alors plus faible, de ÷1,03 dehors à ÷2,5 dans la pièce fermée. Les corrections de justesse faites depuis (cache lu à partir du deuxième rebond, moyenne qui ne dérive plus, lissage plus large) ont allongé l'image de 9 à 18 % ; le reste de la différence n'a pas été cherché. Les écarts de ces deux dates ne se comparent pas : les images de référence ont été refaites.

Suite, le 24 décembre au soir. Mêmes conditions, moyenne de deux passages. « Avant » est `1ee87c40d` (lot 18), « après » `4db075efe` : pixels à éclairer rangés dans une liste, une image sur quatre en mouvement aussi, nouveau lissage des murs. « Coupées » est « après » sans les cinq techniques (un seul passage).

| Scène | Coupées | Avant | Après | Écart fixe (avant → après) | Écart en mouvement | Fin de la phase 121 |
|---|---|---|---|---|---|---|
| Salle des lampes | 61,8 ms | 16,5 ms | 11,7 ms | 0,056 → 0,042 | 0,057 → 0,047 | 46,8 ms |
| Pièce fermée | 49,7 ms | 12,2 ms | 9,2 ms | 0,039 → 0,029 | 0,042 → 0,037 | 35,0 ms |
| Rue mouillée de nuit | 27,9 ms | 15,4 ms | 10,4 ms | 0,040 → 0,037 | 0,075 → 0,073 | 26,5 ms |
| Pièce avec fenêtre | 27,1 ms | 7,9 ms | 7,4 ms | 0,056 → 0,043 | 0,065 → 0,054 | non mesurée |
| Verre | 17,7 ms | 10,4 ms | 10,4 ms | 0,030 → 0,030 | 0,062 → 0,062 | 20,4 ms |
| Métal rugueux | 12,7 ms | 7,4 ms | 6,3 ms | 0,035 → 0,035 | 0,044 → 0,044 | 13,3 ms |
| Miroir | 12,0 ms | 6,7 ms | 5,3 ms | 0,017 → 0,017 | 0,030 → 0,031 | 13,1 ms |
| Extérieur | 8,3 ms | 6,1 ms | 4,8 ms | 0,038 → 0,037 | 0,057 → 0,056 | 7,6 ms |

Dernière étape, le même soir : deux pixels par exécution dans la liste (`6b82f8353`), écarts identiques. L'extérieur est la scène la plus juste.

| Scène | Lumière avant | Lumière après | Par rapport à la fin de la phase 121 |
|---|---|---|---|
| Salle des lampes | 11,5 ms | 10,8 ms | ÷4,3 |
| Pièce fermée | 9,2 ms | 8,6 ms | ÷4,1 |
| Miroir | 5,3 ms | 4,1 ms | ÷3,2 |
| Rue mouillée de nuit | 10,4 ms | 9,8 ms | ÷2,7 |
| Métal rugueux | 6,3 ms | 5,0 ms | ÷2,7 |
| Verre | 10,5 ms | 8,9 ms | ÷2,3 |
| Extérieur | 4,8 ms | 3,8 ms | ÷2,0 |
| Pièce avec fenêtre | 7,5 ms | 5,7 ms | non mesurée alors |
| Boule chromée de près | 11,8 ms | 8,6 ms | non mesurée alors |

- **Temps :** le but de ÷2 est tenu dans les sept scènes mesurées aux deux dates. La pièce noire n'a pas été remesurée.
- **Écart :** à l'arrêt, les huit scènes passent sous 0,05. Les techniques coûtent encore de 0,001 à 0,005 à l'arrêt, et jusqu'à 0,007 en mouvement (rue).
- **Arêtes :** les points clairs isolés passent de 138 à 2 à l'arrêt et de 129 à 14 en mouvement (vue de la boule chromée). Il en reste surtout au bord droit de l'écran quand la caméra bouge.
- **Boule chromée :** son grain mesuré baisse d'un tiers (0,145 → 0,093), mais elle reste bien plus granuleuse que la référence. Suite dans le conteneur (240 × 135, `--start game`, boule seule, écart moyen à une médiane 3 × 3 sur 255) : 7,2 → 4,4 après 60 images à l'arrêt, 2,5 → 1,4 en marchant lentement. Sur la RTX en 1080p, même mesure : 2,23 → 1,39 à l'arrêt et 1,39 → 1,02 en mouvement, sans coût mesurable (7,07 et 7,08 ms de lumière en moyenne sur huit scènes). Des carrés se voyaient alors dans le reflet, près de l'angle des murs ; le décalage de la lecture les efface, vérifié sur la RTX (grain 1,33 à l'arrêt et 1,03 en mouvement ; 7,11 ms de lumière contre 7,03 en moyenne, soit 0,2 ms de plus dans la rue mouillée). Il reste une petite marche sombre et floue près de cet angle. Un panoramique très rapide montre encore du grain : la boule vient d'entrer dans l'image.

```
cargo run --release -p client --example banc_ecart_lumiere -- --scenes verre --size 1920x1080 --references references
```

### Phase 149

RTX 5070 Ti, 1920 × 1080, médiane de trois passages. « Avant » est la fin du lot 3 ; « après » contient la phase 149 et le début du lot 4, dont l'effet n'est pas séparé.

| Exemple | Mode | Avant | Après | Écart |
|---|---|---|---|---|
| `rayons` | haut sans ray tracing | 1,63 ms | 1,76 ms | +8 % |
| `rayons` | haut avec ray tracing | 1,71 ms | 1,77 ms | +4 % |
| `rayons` | ultra avec ray tracing | 2,44 ms | 2,52 ms | +3 % |
| `rayons` | path tracing temps réel | 2,21 ms | 3,35 ms | +52 % |
| `myriade`, 1000 lampes | low | 1,22 ms | 1,23 ms | 0 % |
| `myriade`, 1000 lampes | medium | 2,48 ms | 2,51 ms | +1 % |
| `myriade`, 1000 lampes | high | 3,59 ms | 3,90 ms | +9 % |
| `myriade`, 1000 lampes | ultra | 5,17 ms | 5,41 ms | +5 % |

Le path tracing calcule maintenant ce qu'il ignorait : lampes, objets lumineux, verre et textures.

### Maison électrique : ampoules, premier lancement, image figée (24 décembre 2026)

RTX 5070 Ti, 1920 × 1080, scène de la branche `feat/demo-maison-electrique`.

| Mesure | Avant | Après |
|---|---|---|
| Tout premier lancement en ultra, jusqu'à la première image | 88,4 s | 2,0 s (la lumière ultra prend le relais vers 35 s) |
| Image figée après l'ouverture, high et ultra | environ 6,5 s | aucune (pire image : 10 ms en high, 27 ms en ultra) |

Une lampe placée dans une boule opaque éclaire maintenant la pièce en ultra et dans l'image de référence, comme elle le faisait déjà en haute qualité. Salon, 480 × 270, nouvelle référence de 256 rayons : lumière moyenne 0,128 en ultra pour 0,127, contre 0,025 avant.

`get_ray_tracing` dit si l'éclairage ultra est posé (`path_lighting`) ou encore en préparation (`fallbacks`), et s'il utilise déjà le programme taillé pour la scène (`path_fitted`, phase 173).

### Fin des phases 121 et 151 (25 décembre 2026)

RTX 5070 Ti, 1920 × 1080, ultra, `--start game --settle 60 --samples 4096 --bounces 32`, commit `50c73d293`. « Fin de la 121 » est le programme `b4695e869` : la lumière de la fin de la phase 121 avec le banc d'aujourd'hui, mesuré le même soir. Écart moyen à l'image de référence, 0 : identique.

**L'image de référence a changé entre les deux dates.** Depuis la fin de la phase 121, une surface mate renvoie la lumière rasante vers sa source, comme dans la réalité : dehors, le sol passe de 178 à 148 niveaux de vert sur 255, les murs montent, le ciel reste le même (136, 173 et 193 dans les deux images). D'autres corrections (ampoule qui éteignait sa lampe, vitres fines) ont changé les autres scènes. L'ancien programme est donc donné deux fois : face à la référence de son époque, et face à celle d'aujourd'hui.

| Scène | Lumière, fin de la 121 | Lumière, aujourd'hui | Gain | Arrêt : 121, sa référence | Arrêt : 121, référence actuelle | Arrêt : aujourd'hui | Mouvement : 121, sa référence | Mouvement : 121, référence actuelle | Mouvement : aujourd'hui |
|---|---|---|---|---|---|---|---|---|---|
| Salle des lampes | 37,5 ms | 7,9 ms | ÷4,8 | 0,113 | 0,136 | 0,045 | 0,077 | 0,110 | 0,048 |
| Pièce fermée | 28,3 ms | 6,2 ms | ÷4,6 | 0,064 | 0,087 | 0,030 | 0,060 | 0,081 | 0,041 |
| Pièce noire | 11,6 ms | 3,5 ms | ÷3,4 | 0 | 0 | 0 | 0 | 0 | 0 |
| Métal rugueux | 11,2 ms | 3,9 ms | ÷2,9 | 0,035 | 0,067 | 0,032 | 0,056 | 0,086 | 0,044 |
| Miroir | 11,0 ms | 4,3 ms | ÷2,6 | 0,029 | 0,045 | 0,019 | 0,035 | 0,057 | 0,023 |
| Pièce avec fenêtre | 13,0 ms | 5,3 ms | ÷2,5 | 0,177 | 0,198 | 0,045 | 0,167 | 0,187 | 0,057 |
| Extérieur | 6,7 ms | 2,9 ms | ÷2,3 | 0,030 | 0,171 | 0,033 | 0,040 | 0,174 | 0,044 |
| Rue mouillée de nuit | 22,0 ms | 10,3 ms | ÷2,1 | 0,069 | 0,096 | 0,038 | 0,110 | 0,139 | 0,063 |
| Verre | 15,4 ms | 7,6 ms | ÷2,0 | 0,029 | 0,075 | 0,027 | 0,058 | 0,104 | 0,037 |

- **Écart à l'arrêt :** les neuf scènes sont sous 0,05.
- **Temps :** divisé par 2 au moins partout. Le verre y est de peu (2,03).
- **Écart depuis la fin de la 121 :** face à la même référence, il baisse dans toutes les scènes éclairées. Face à la référence de chaque époque, il baisse aussi, sauf dehors : 0,003 de plus à l'arrêt et 0,004 en mouvement.
- **Ville de nuit** en « moyen », 1080p : 82 images par seconde en moyenne, la plus lente en 17,4 ms. Les phares, les néons et la lampe torche y font de l'ombre (images avec et sans).
- Une mesure isolée du miroir donnait 7,2 ms ; le second passage redonne 4,3, retenu ici.

**Bord des objets reflétés** (26 décembre 2026) : en mouvement, il était en marches d'escalier. Il est maintenant adouci, sans coût mesurable. Même carte, 1080p, seize rayons pour la référence (temps seulement) :

| Scène | Avant (`50c73d293`) | Après (`7d7004c4a`) |
|---|---|---|
| Verre | 7,48 et 7,49 ms | 7,51 et 7,54 ms |
| Miroir | 4,12 et 4,12 ms | 4,11 et 4,14 ms |
| Rue mouillée de nuit | 10,24 ms | 10,22 ms |

Le premier lancement d'un nouveau programme met environ 60 s à préparer les shaders de l'ultra, avant comme après. Sur ce PC, le cache de shaders du pilote est plein (1 Gio) et l'attente revient parfois aux lancements suivants. Un jeu ne l'attend pas : il s'affiche en « haut » jusque-là.

### Lumière ultra moins chère (phase 173, 27 décembre 2026)

RTX 5070 Ti, 1920 × 1080, ultra, `--start game --settle 60 --bounces 32 --samples 4096`. « Avant » est la fin de la phase 151. Chaque scène est mesurée dans un programme lancé à neuf : dans un programme qui en rejoue plusieurs, la même rue a donné de 6,7 à 9,9 ms. Les images de référence des deux versions sont identiques au pixel près dans la rue et dans la salle des lampes.

| Scène | Lumière, avant | Lumière, après | Gain | Arrêt : avant, après | Mouvement : avant, après |
|---|---|---|---|---|---|
| Rue mouillée de nuit | 10,24 ms | 6,47 ms | ÷1,58 | 0,0404, 0,0393 | 0,0648, 0,0649 |
| Verre | 7,59 ms | 4,38 ms | ÷1,73 | 0,027, 0,023 | 0,036, 0,030 |
| Extérieur | 2,87 ms | 1,70 ms | ÷1,69 | 0,033, 0,029 | 0,044, 0,040 |
| Salle des lampes | 7,84 ms | 5,18 ms | ÷1,51 | 0,0454, 0,0392 | 0,0484, 0,0474 |
| Pièce fermée | 6,06 ms | 4,08 ms | ÷1,48 | 0,0295, 0,0271 | 0,0407, 0,0401 |
| Pièce avec fenêtre | | 2,81 ms | | 0,045, 0,038 | 0,057, 0,050 |
| Métal rugueux | | 2,52 ms | | 0,032, 0,023 | 0,044, 0,033 |
| Miroir | | 2,42 ms | | 0,019, 0,016 | 0,023, 0,021 |

- **Rue en mouvement :** 0,06485 contre 0,06482, une égalité : deux lancements de la même version diffèrent jusqu'à 0,00003.
- **Programme taillé pour la scène :** le plus gros du gain de temps.
- **Lumière plus juste :** arrondi juste d'une vue immobile, lumière directe d'un métal mat comptée une seule fois, mémoire des rebonds par direction (phase 186).
- **Cadence des tirages :** à l'arrêt, éclairer à chaque image les pixels qui ont encore du grain assombrissait de 1 % les murs de la salle des lampes ; la règle est retirée. En mouvement, un pixel ne passe à une image sur huit que si son grain est deux fois plus faible qu'avant.
- **Piège du 1080p :** ces écarts n'apparaissaient pas à 320 × 180, en rendu logiciel. Un écart de moins de 5 % se juge sur la carte graphique, à la taille du jeu.

**Défaut connu de la référence : pas d'étoiles.** L'image de référence de `rue_mouillee_nuit` ne dessine pas les étoiles que le jeu montre. L'écart du ciel de nuit y est donc surestimé, de la même façon pour toutes les versions. À corriger dans `reference/sky.wgsl`.

### Lampes utiles (1er janvier 2027)

Dans une ville de nuit de mille lampes, un endroit n'en reçoit que quelques-unes. L'image directe le savait déjà : les grappes de Myriade laissent 8 à 9 lampes par pixel. Les rayons de rebond et de reflet de la qualité haute, non : au bout de chaque rayon, huit lampes étaient tirées parmi toutes. Neuf points sur dix n'en trouvaient aucune d'utile, et le dixième comptait pour les autres : d'où du grain, et des taches claires sur les façades.

- **Une grille du monde**, de 8 192 cases au plus, garde la liste des lampes dont la portée et le faisceau touchent chaque case (`lamp_grid.rs`, `lamps_near` dans `lamp_grid.wgsl`). Le rayon tire dans cette liste. Elle n'est refaite que si une lampe change : 0,05 ms de processeur pour 40 lampes, 0,42 ms pour 1 000.
- **L'ombre de la lampe la plus forte** est suivie à chaque image ; un seul rayon est tiré parmi les autres.

Écart à une image de 8 échantillons et 4 rayons par pixel, ville de mille lampes, qualité haute, 320 × 180, 24 images (niveaux de 0 à 255, rendu logiciel) :

| Caméra | Avant, moyen | Après, moyen | Avant, quadratique | Après, quadratique |
|---|---|---|---|---|
| En mouvement | 7,70 | 3,19 | 11,55 | 5,60 |
| Immobile | 5,38 | 1,76 | 8,68 | 3,24 |

La lumière moyenne ne change pas : l'ancien calcul, avec huit échantillons, tombe à moins de 1 % de cette image.

Le marché de nuit (144 lampes), comparé à l'image de référence à 240 × 135 avec 96 tirages, ne bouge pas : 0,221 au lieu de 0,224 immobile, 0,218 au lieu de 0,216 en mouvement. Le gain d'image vient avec le nombre de lampes.

L'ultra choisissait déjà ses lampes avec un arbre ; seuls ses rayons d'ombre changent.

Trouver une lampe utile, c'est aussi lancer un rayon d'ombre de plus : avec deux rayons de rebond, la nuit coûtait 5 à 6 % de plus. Au-delà de huit lampes, un seul suffit et rend ce coût (RTX 5070 Ti, 1920 × 1080, haute, ms par image, 2 janvier 2027) :

| Scène | Avant | Deux rayons | Un rayon, retenu |
|---|---|---|---|
| Ville de mille lampes | 5,98 | 6,35 | 5,86 |
| Marché de nuit | 3,74 | 3,92 | 3,70 |
| Parking de Dernier Virage | 28,10 | 27,71 | 27,33 |

Au marché, l'écart à l'image de référence reste de 0,145 immobile, et passe de 0,145 à 0,146 en mouvement.

Un second essai, le même jour, confirme le sens : ville de mille lampes 6,16 → 6,06 ms, marché 3,74 → 3,71 ms, parking 28,99 → 27,30 ms, avec une image du parking qui s'écarte de 0,10 à 0,17 niveau sur 255. La ville RP (33,4 et 35,2 ms) varie trop d'un passage à l'autre pour conclure.

### Corps animés au soleil (27 décembre 2026)

Les rayons de l'éclairage « ultra » ne contiennent ni les squelettes, ni les formes, ni les foules. Au moment de poser la lumière sur l'image (`fs_compose` de `raytrace/light.wgsl`), la part du soleil est retirée là où la carte d'ombre des seuls objets animés le cache. Ce retrait se fait après le débruitage : l'ombre n'a ni grain, ni retard.

Test `ultra_animated_bodies_cast_their_shadow` : l'ombre d'un corps animé vaut celle du même corps sans squelette, que les rayons voient (1,01 fois à l'arrêt, 1,00 pour une foule).

Une vue ne passe pour immobile que si rien ne change non plus dans ce que les rayons ignorent (`settled_whole`) : poses, foules, fumée, particules, eau, panneaux, plantes au vent. Sinon la moyenne des images laissait des silhouettes fantômes.

Près du sol, la distance seule ne distingue pas un sabot de l'herbe : à 15 m, l'écart accepté entre le rayon et l'image dessinée est de 32 cm, nécessaire aux niveaux de détail. L'image dessinée dit donc, pixel par pixel, si les rayons connaissent la surface (dernier bit de la part de reflet, `seen_by_rays` de `pbr.wgsl`). Sinon, le pixel reste tel quel. Test `ultra_keeps_animated_bodies_close_to_the_ground`.

Coût, RTX 5070 Ti, 1080p, « ultra », 100 cerfs proches (`banc_animaux_image`, deux passages alternés de 300 images) : 7,45 ms de carte avant, 7,52 après, soit +0,08 ms. La même prairie vide ne change pas (4,83 et 4,84 ms). Côté processeur, l'écart (+0,11 ms) est plus petit que celui de deux passages de la même version.

Le marquage des surfaces ajoute 0,05 ms à la même scène (7,52 puis 7,57 ms, deux passages alternés) et 0,03 ms à la prairie vide. Sur les images des cerfs, les sabots et les museaux sont revenus, près comme loin.

Au contour d'un corps, la gigue de l'anticrénelage montre le sol une image sur deux. La part de soleil du sol était oubliée dans l'autre, et son ombre n'était presque plus retirée : un liseré clair d'un pixel. Elle est maintenant gardée (`kept_state` de `raytrace/light.wgsl`). Test `ultra_animated_shadow_touches_the_feet` : 51 pixels clairs avant, 1 après.

Sur la RTX 5070 Ti (1080p, 100 cerfs), le liseré a disparu des cerfs proches regardés, et les ombres au loin ne sont plus hachées : même cause, sur des ombres de quelques pixels. Temps d'une image : 7,56 ms, contre 7,54 avant. Images fixes seulement. Il reste, comme avant, de petites taches claires sous le ventre de certains cerfs lointains et des bois fins en pointillés au loin.

Limites : un corps animé n'arrête pas la lumière des lampes en « ultra », ni celle du ciel au ras du sol ; son ombre manque dans les reflets et derrière une vitre.

### Rebonds calculés pour rien (28 décembre 2026)

Quand les rayons couvrent toute la scène, l'éclairage ordinaire est coupé (`path_skip_covered`). Les rebonds par pixel de la qualité haute (`bounce_light`), ajoutés plus tard, ne l'étaient pas : ils se calculaient en pleine résolution, puis la lumière « ultra » les recouvrait. Le chronomètre les comptait dans l'anticrénelage (0,95 ms en ultra, 0,13 en haut). Ils sont coupés aussi, et cette passe a maintenant son nom dans le profil : « rayons : reflets, occlusion et rebonds ». L'image est identique au pixel près.

RTX 5070 Ti, 1080p, « ultra », scène « casse » avant le choc, trois passages alternés :

| | Lot 32, avant | Soleil corrigé | Rebonds coupés aussi |
|---|---|---|---|
| Carte graphique | 5,83 ms | 4,84 ms | 4,00 ms |
| dont rayons | 2,43 ms | 1,53 ms | 1,52 ms |
| dont ligne « TAA » | 0,95 ms | 0,94 ms | 0,11 ms |
| Image complète | 7,63 ms | 6,36 ms | 5,37 ms |

La même scène prenait 6,11 ms le 25 décembre.

### Vue fixe sous un soleil qui avance (28 décembre 2026)

En solo, le soleil avance à chaque tick, 20 fois par seconde. Entre deux pas, plusieurs images sont identiques. L'ultra les prenait pour une vue posée : davantage de tirages (règle de l'arrêt du 25 décembre), cinq passes de lissage au lieu de trois, et un anticrénelage qui repartait de zéro à chaque pas.

- **Scène immobile :** elle ne l'est qu'après 24 images sans aucun changement (`CALM_FRAMES`, `raytrace/light.rs`). Une vue coupée repart tout de suite.
- **Seuls le soleil et le ciel changent** (`posed`) : l'anticrénelage garde la moyenne de 16 images, bornée par les pixels voisins pour qu'un éclair se voie aussitôt, et le bord des objets reflétés n'est plus adouci.

Essai `ultra_stays_steady_under_a_moving_sun`, 320 × 180, conteneur (niveaux sur 255) :

| | Avant | Après |
|---|---|---|
| Écart d'une image à la suivante | 0,094 | 0,022 |
| Écart à l'image posée, contours | 1,99 | 1,38 |
| Écart à l'image posée, surfaces unies | 0,24 | 0,37 |
| Temps des rayons (rendu logiciel) | 22,5 ms | 16,0 ms |

Les surfaces unies gardent un peu plus de grain, faute de tirages : 0,13 niveau, invisible à l'œil.

### Miroirs et vitres en mouvement (25 décembre 2026)

Écart à la référence, ultra, 480 × 270, 512 rayons par pixel (conteneur) :

| Scène | Arrêt | En mouvement, avant | En mouvement, après |
|---|---|---|---|
| Miroir | 0,022 | 0,039 | 0,033 |
| Verre | 0,030 | 0,072 | 0,051 |
| Métal rugueux | 0,043 | 0,057 | 0,057 |
| Rue mouillée de nuit | 0,058 | 0,112 | 0,102 |

L'écart à l'arrêt ne change pas. Le test `ultra_mirrors_and_glass_leave_no_trail` compte les pixels faux après une marche de côté : 520 avant, 16 après.

### Reflets et halos en mouvement (24 décembre 2026)

Écart à la référence, caméra en mouvement, ultra, 480 × 270, 512 rayons par pixel (conteneur) :

| Scène | Avant | Après |
|---|---|---|
| Rue mouillée de nuit | 0,160 | 0,108 |
| Métal rugueux | 0,072 | 0,055 |
| Miroir | 0,042 | 0,037 |
| Extérieur | 0,072 | 0,070 |
| Verre | 0,070 | 0,072 |

Dans la rue, une bonne part de l'écart venait de l'anticrénelage, qui retirait de la lumière aux lampes. Essai : `ultra_reflections_stay_sharp_when_the_camera_walks`.
