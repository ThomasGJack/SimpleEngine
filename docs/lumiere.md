# Lumière de référence

SimpleEngine calcule chaque image de deux façons :

- le **rendu temps réel**, celui du jeu, plein de raccourcis pour tenir 60 images par seconde ;
- l'**image de référence**, calculée par path tracing : des milliers de chemins de lumière par pixel, sans raccourci artistique.

La référence dit ce que la lumière doit donner. Un outil compare les deux et montre où le temps réel se trompe (phase 149). Les défauts listés plus bas se corrigent dans la phase 121.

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

Rebonds multiples (8 par défaut), textures et motifs, normales lissées, rugosité, métal, verre réfracté et teinté, surfaces à alpha, lampes ponctuelles, objets lumineux de toute forme, soleil avec son diamètre, ciel physique ou fond uniforme.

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
- Eau, herbe, particules, brouillard et foule : absents.
- Peau, tissu, cheveux, shader personnalisé, couches Alliage, styles Trait et aplats : rendus avec le matériau standard (`simplified` les compte).
- Lumière du soleil et des lampes ponctuelles à travers le verre : en ligne droite. Exact pour une vitre ; une boule de verre ne concentre pas la lumière (pas de caustique).
- Reflet d'une lampe ou du soleil vu après un rebond mat : flouté (rugosité 0,35 au moins), sans perte d'énergie. Sans cela, l'image se couvre de points blancs.
- Objets Maille : maillage simplifié utilisé pour les rayons, avec une couleur moyenne.

## Scènes d'essai

Six scènes dans `assets/scenes/lumiere/`, à ouvrir avec `load_scene` : `piece_fermee`, `miroir`, `metal_rugueux`, `verre`, `rue_mouillee_nuit`, `exterieur_soleil`. Une septième, `piece_noire`, est la pièce fermée sans sa lampe, en plein soleil dehors : tout ce qui s'y voit est une fuite de lumière.

### Écarts mesurés

RTX 5070 Ti, 960 × 540, 2048 échantillons par pixel. Écart perceptuel moyen par préréglage, et luminosité en « high ».

| Scène | low | medium | high | ultra | Luminosité |
|---|---|---|---|---|---|
| `piece_fermee` | 0,781 | 0,941 | 0,934 | 0,926 | ×0,09 |
| `miroir` | 0,238 | 0,203 | 0,225 | 0,231 | ×0,81 |
| `metal_rugueux` | 0,196 | 0,196 | 0,220 | 0,215 | ×0,85 |
| `verre` | 0,282 | 0,227 | 0,254 | 0,263 | ×0,85 |
| `rue_mouillee_nuit` | 0,431 | 0,407 | 0,382 | 0,375 | ×0,66 |
| `exterieur_soleil` | 0,431 | 0,234 | 0,225 | 0,227 | ×1,05 |
| `piece_noire` (512 échantillons) | 0,951 | 0,264 | 0,242 | 0,264 | ×9,6 |

Les préréglages légers ne sont pas toujours plus faux : l'occlusion et les reflets des préréglages « high » et « ultra » portent eux-mêmes des défauts (n° 2 à 4). Aucune scène ne passe encore sous 0,05, l'objectif de la phase 121. La référence de `piece_noire` est entièrement noire : tout son écart est une fuite, énorme en « low » (défaut n° 9).

Pour refaire le tableau :

```
SE_SHOT_DIR=captures SE_PRESETS=low,medium,high,ultra SE_SAMPLES=2048 SE_HEIGHT=540 cargo test --release -p client --test lumiere_reference -- --ignored --nocapture measure_all_scenes
```

`SE_SCENE` limite à une scène. `SE_OVERRIDE='{"ssao": {"enabled": false}}'` coupe un effet, pour savoir de quoi vient un écart.

## Défauts du temps réel et leurs causes

Classés par importance. « Vérifié » : l'effet a été coupé, ou la valeur lue sur les deux images.

| # | Défaut | Où le voir | Cause | Vérification |
|---|---|---|---|---|
| 1 | Un objet lumineux n'éclaire rien autour de lui | Pièce fermée environ dix fois trop sombre, façades de la rue | Lueur ne connaît pas l'émission des matériaux : son cache de surface ne garde que la couleur et la lumière reçue du soleil et des lampes (`lueur/lueur.wgsl`) | Aucune émission dans les shaders de Lueur ; seul le halo (bloom) apparaît autour du panneau |
| 2 | Reflets faux dans les miroirs : objets en double, décalés ou à la mauvaise taille | Miroir | Le reflet tracé n'est mélangé qu'à 25 % quand on regarde une surface de face (`mix(fresnel, 1, 0.25)` dans `post/lighting.wgsl`, avec un F0 fixe de 0,04). Le reste vient de la sonde de réflexion, prise depuis un seul point | Couper les reflets tracés change l'écart de 0,002 seulement ; couper la sonde le réduit |
| 3 | Reflet identique sur tous les matériaux, sans la teinte du métal | Métal rugueux, vitres | Le G-buffer ne garde ni F0 ni couleur : au-dessous de 0,6 de rugosité, tout reçoit au moins 25 % de reflet non teinté | Lecture du code |
| 4 | Ombres trop noires au pied des objets | Sous les boules : 0,3 fois la référence | L'occlusion ambiante multiplie toute l'image, lumière directe comprise, et s'ajoute à Lueur qui compte déjà cette ombre | Sans occlusion : 0,75 fois la référence, et l'écart de la scène passe de 0,233 à 0,184 |
| 5 | Ombres sans bleu dehors, sol trop jaune | Extérieur au soleil : le bleu de l'ombre vaut 0,47 fois la référence | Lueur prend la couleur du brouillard pour tout le ciel, au lieu du ciel lui-même | Valeurs lues sur les deux images |
| 6 | Ombre opaque sous le verre | Boule de verre : 0,15 fois la référence | La carte d'ombre et les rayons d'ombre traitent le verre comme un mur | Valeurs lues sur les deux images |
| 7 | Verre sans réfraction : l'objet derrière reste droit | Boule de verre | Le verre est dessiné par transparence simple | Visible sur les images |
| 8 | Reflets qui montrent un ciel inventé et des objets sans lampes | Vitres de la maison, sol mouillé | Un rayon de reflet qui sort de l'écran est éclairé par un ciel approché (`sky()` de `hybrid.wgsl`), sans lampes ponctuelles ni objets lumineux | Lecture du code |
| 9 | Fuite de lumière : une pièce fermée et éteinte n'est pas noire | Pièce noire | Avec Lueur, la part fixe de `ambient` ajoutée partout (5 %). Sans Lueur, la lumière traverse aussi les murs : `ambient` compte pour 15 % et les sondes de GI prennent la lumière du dehors | Avec Lueur et `ambient` à zéro : noir parfait. Sans Lueur et `ambient` à zéro : la pièce reste très claire |
| 10 | Ombres des lampes à bord net, un peu décollées | Miroir, métal rugueux | Lampe sans taille, carte d'ombre par face de cube avec un décalage fixe | Lecture du code |
| 11 | Lampe coupée à sa portée | Lampes à faible `range` | Fenêtre d'extinction voulue, pour ne calculer que les lampes proches | Formule ; moins de 1 % jusqu'au quart de la portée |
| 12 | Foule, massifs et Maille : matériau plus simple | Hors des scènes d'essai | Ces rendus ont leur propre éclairage au lieu de `brdf.wgsl` | Lecture du code |
| 13 | Un métal reflète sa propre couleur | Un cube d'or seul dans la scène, en « medium » et plus : bleu à 0,25 au lieu de 0,40 | Sans position choisie, la sonde de réflexion se pose au milieu de la scène (`renderer/lights.rs`), donc parfois dans un objet, dont elle photographie l'intérieur | Un petit objet lointain, qui déplace le milieu de la scène, rend la bonne valeur (0,394). Test ignoré `metals_show_their_true_colour_in_high_quality` |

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

**L'objectif de 10 % n'est pas tenu partout** : 10,1 % en moyenne sur les six vues, deux sous 10 %, une à 10,0 %, et 11,7 % au pire. Il manque du contraste entre le sommet éclairé des cumulus (trop sombre de 10 à 20 %) et leur flanc (trop clair). Les constantes ont été ajustées par moindres carrés, zone par zone : aucun réglage ne fait mieux. La lumière qui a beaucoup rebondi est estimée par six rayons autour du point. La résoudre dans un volume (diffusion sur une grille de 96 × 32 × 96 cellules de 160 m, échanges entre nuages voisins compris, constantes réajustées) a été essayé sur les formes précédentes, plus hautes et étroites : 10,6 % en moyenne au lieu de 10,8 %, avec 14,0 % sur la pire vue au lieu de 13,4 %. Ce gain ne paie pas les passes de calcul en plus, l'essai n'est donc pas retenu.

Refaire la mesure : `cargo test -p se_render --test nuages -- --ignored measure_every_view --nocapture` (`SE_ONLY`, `SE_SAMPLES`, `SE_STEPS`, `SE_SHOT_DIR`).

## Coût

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

Le path tracing calcule maintenant ce qu'il ignorait : lampes, objets lumineux, verre et textures. L'optimisation à résultat identique est la phase 151.
