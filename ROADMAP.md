# ROADMAP — SimpleEngine

La ligne directrice du moteur : rendre chaque système de base plus stable, plus optimisé, plus fonctionnel et plus réaliste, et laisser tout le monde créer son jeu en le décrivant. Elle remplace l'ancienne feuille de route depuis le 21 décembre 2026, sur décision du mainteneur.

**Phases terminées** (entre 0 et 104) : [`docs/roadmap-archive.md`](docs/roadmap-archive.md).

**Une phase = une tâche.** Une phase est cochée `[x]` quand son critère est rempli, testé et commité ; elle reste ici jusqu'à la fin de sa vague, puis rejoint l'archive. Les numéros ne changent jamais. **Prochain numéro libre : 192**.

Légende : **Livrables** = ce qui doit exister. **Validé si** = test concret à réussir.

## Règles

**Règle : tout en Rust.** Une brique existante n'est reprise que si elle est en Rust, très bonne, et modifiable pour SE. Exceptions : Luau (C++, scripts), la DLL Steam et Tracy (en option). `rapier` est gardé, et modifié si une phase en a besoin.

**Règle : juste d'abord, rapide ensuite.** Exigence du mainteneur pour la lumière, la physique et les ragdolls, dans toutes les phases du moteur :

1. **Calcul réel.** On part des lois physiques (équation du rendu, conservation de l'énergie, unités réelles, mécanique des corps rigides), pas d'un effet réglé à l'œil.
2. **Référence.** Le résultat est comparé à une référence : image calculée par le path tracer (phase 149) ou valeur connue par la formule (phase 150). Aucun reflet faux, aucune fuite de lumière, aucun tremblement d'objet au repos n'est accepté sur les captures.
3. **Optimisation à fond, résultat identique.** Une fois le rendu juste, on l'accélère par l'algorithmique (réemploi d'échantillons, caches, calcul réservé à ce qui se voit). Une optimisation qui sort du seuil d'écart est refusée, même si elle est plus rapide.
4. **Petites machines.** Les préréglages bas peuvent simplifier le calcul ; l'écart avec la référence est alors mesuré et affiché dans la documentation.

**Règle : tout se crée par le MCP.** Exigence du mainteneur : chaque nouveauté des phases 110 et suivantes se crée, se règle, se teste et s'annule par le MCP de SE dès sa sortie, avec des réglages par défaut qui marchent sans rien connaître au sujet. Une phase n'est cochée que si l'IA a refait son critère par MCP, à partir d'une phrase simple, et l'a vérifié par capture ou par mesure.

## Ordre

On avance par vagues, pas par numéro. Les phases déjà ouvertes passent d'abord, puis la vague 1, qui est la base des suivantes.

| Vague | Phases |
|---|---|
| En cours — finir l'existant | 65, 74, 75, 76, 105, 107, 108, 109 |
| 1 — socle | 110, 111, 114, 115, 120, 135, 149, 150, 152 |
| 2 — création | 116, 125, 128, 131, 133, 136, 137, 145, 146, 148, 157, 171, 172 |
| 3 — réalisme | 118, 119, 121, 123, 124, 127, 129, 130, 138, 141, 153, 154, 155, 156, 158, 159, 160, 161, 162, 163, 166, 167, 168, 169 |
| 4 — échelle et plateformes | 112, 113, 117, 122, 126, 132, 134, 139, 140, 142, 143, 144, 147, 151, 164, 165, 170 |
| 5 — nouvelle génération | 173, 174, 175, 176, 177 |
| Feuille de route 3 (pas commencée) | 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 188, 189, 190, 191 |

## Bloc P — Premier jeu

### [x] Phase 65 — Jeu de démo public
Une ville RP où l'on joue à plusieurs : marcher, conduire, acheter, au milieu des piétons, de la circulation et des avions. Serveur : `assets/ville_rp.seserver` ; crate `se_living_city`.
- **Validé si :** le jeu se télécharge sur se.simplegames.fr et rejoint un serveur public ouvert. *(Critère modifié par le mainteneur le 21 décembre 2026 : publication sur le site, sans Steam.)*
- **État (2026-12-23) :** fait. Ville RP se télécharge sur se.simplegames.fr et rejoint le serveur public. L'archive prise sur le site a tenu 10 min avec deux joueurs, sans déconnexion ; marche, conduite, chat et carte vérifiés à deux sur la même archive (même empreinte), achats sur la version du jour juste avant. Une heure de ville simulée passe sans blocage (`crates/server/tests/ville_rp.rs`).

## Bloc R — Technologies maison : rendu nouvelle génération

*(Ajouté le 20 décembre 2026, validé par le mainteneur : nos propres technologies, avec nos noms, libres et forkables sous la licence du moteur. Aucun code ni nom repris d'Epic. Dans le code, les identifiants restent en anglais ; le nom de marque sert dans les docs, l'éditeur et le MCP.)*

### [x] Phase 74 — Alliage (matériaux en couches)
- **Livrables :** matériaux par couches empilées (base, vernis, rouille, poussière, neige, peinture écaillée, mouillé), masques et mélanges, éditeur de couches, couches créées par l'IA depuis un texte ; compatible avec les matériaux de la phase 23.
- **Validé si :** l'IA crée « voiture rouge vernie, rouillée sur le bas, couverte de poussière » via MCP et la vérifie par capture.

### [x] Phase 75 — Vitrail (transparence sans tri)
- **Livrables :** transparence indépendante de l'ordre (OIT) par voxels, repli « weighted blended » sur petit PC, verre, eau, fumée et feuillage translucide qui se croisent sans erreur.
- **Validé si :** 1000 objets transparents qui se croisent s'affichent sans erreur d'ordre, à 60 FPS en « moyen ».
- **État (2026-12-21) :** fait, avec des listes de fragments par pixel plutôt que des voxels, et un repli weighted blended. Aucune erreur d'ordre sur 1000 transparents (test). En « moyen » à 1080p, 1000 transparents tournent à 167 FPS (6,0 ms) en images continues sur RTX 5070 Ti, avec le rendu du lot 2 (`--example vitrail`) ; 64-66 FPS en images isolées (`--capture`). Critère validé par Thomas sur cette machine. Radeon 780M (iGPU), mesurée avant le lot 2 et en images isolées seulement : 4 FPS en « moyen », 17 FPS en « bas » ; à remesurer.

### [x] Phase 76 — Trait (rendu stylisé)
- **Livrables :** contours, cel-shading, hachures, aquarelle, encre, réglables par objet et mélangeables avec le PBR dans une même scène ; regroupe les styles toon / PS1 / peint de la phase 23 ; styles créés par l'IA depuis un texte.
- **Validé si :** une même scène rendue en 4 styles réglés par MCP, et une scène qui mélange PBR et objets stylisés.

## Bloc U — Technologies maison : plateformes et outils

### [x] Phase 84 — Immersion (VR / XR)
- **Livrables :** OpenXR (Steam Frame et autres casques), rendu stéréo, suivi tête et mains, manettes branchées sur les actions `se_input`, saisie à la main, options de confort (téléportation, vignette).
- **Validé si :** un joueur en casque et un joueur PC se voient et échangent un objet sur le même serveur.
- **État :** parties 1 et 2 faites. `se_xr` : stéréo, mains, manettes sur `se_input`, saisie, confort, réseau. `se_openxr` : runtime OpenXR et images dans le casque, testé avec Monado (runtime libre, casque simulé) ; client `--vr`, `--vr-simulated`, projet `vr = true`. Critère validé **avec un casque simulé** ; phase cochée à la demande du mainteneur le 21 décembre 2026. **Pas encore essayé sur un vrai casque.** Essai prévu plus tard sur Meta Quest 3 (marche à suivre : [`docs/wiki/Realite-virtuelle.md`](docs/wiki/Realite-virtuelle.md)) : affichage et confort, cadence (72 à 120 images par seconde), touches et vibrations des manettes, runtimes SteamVR et Meta sous Windows, échange d'objet entre un joueur en casque et un joueur PC. Suites possibles : interface du jeu dans le casque, rendu des deux yeux en une passe, suivi des doigts.

## Bloc Y — Suites : fiabilité et finitions

*(Ajouté le 21 décembre 2026 à la demande du mainteneur : les défauts et idées repérés en route, qui n'avaient pas encore de phase. Sources : audit de fiabilité de `main` et diagnostics de la PR 142.)*

### [x] Phase 105 — Captures et occlusion fidèles
- **Livrables :** une capture isolée (`screenshot`, images de référence) repart d'un historique vierge (TAA, adaptation d'exposition, Lueur) au lieu de garder celui de la capture précédente (la remise à zéro du numéro d'image a ramené l'écart de 520 à environ 200 pixels sur un vrai GPU ; l'état restant est à identifier) ; cause de l'écart d'image de l'occlusion Hi-Z (phase 93) trouvée et corrigée : 53 pixels changent sur la RTX 5070 Ti alors qu'elle ne doit cacher que des objets invisibles ; fusion HLOD du début sans ralentissement en qualité haute (environ 10 s à 14 FPS avec 200 000 objets : la structure de rayons est refaite à chaque carré fusionné) ; défauts visibles de la ville corrigés : bandes sombres floues au pied des immeubles, bords verticaux en dents de scie, ligne horizontale sur la route, petits objets fusionnés trop colorés au loin ; le temps d'envoi des commandes (`queue.submit`) compté dans le profil de rendu, qui l'ignore aujourd'hui ; la réponse de `set_render_effect` ne reprend plus le message d'une commande précédente (« entité 4 créée »).
- **Validé si :** sur un vrai GPU, deux captures de suite de la même scène sont identiques (seuil du test `scene3d` ramené de 300 à 0 pixel) ; la même image est rendue avec et sans occlusion (le test `tamis_ombres` la réactive) ; `set_render_effect` ne décrit que son propre effet ; la ville de 200 000 objets reste au-dessus de 30 FPS en qualité haute pendant la fusion du début, et une capture de la rue ne montre plus aucun des défauts listés.
- **État :** mesuré le 2026-12-22 sur le PC fixe (RTX 5070 Ti, 1080p, qualité haute). Fusion de la ville de 200 000 objets en 1,3 s : médiane 16 ms, pire image de 21 à 29 ms sur 6 passages, donc toujours au-dessus de 30 FPS (pire image de 100 ms et 9 s de fusion au départ).

### [x] Phase 106 — Voûte (ciel moins cher)
- **Livrables :** atmosphère par tables précalculées (transmittance, diffusion multiple, vue du ciel), nuages en résolution réduite avec reprojection temporelle, ciel rendu en demi-résolution ; réglages dans les préréglages de qualité.
- **Validé si :** le ciel avec nuages coûte au moins deux fois moins qu'avant (environ 7 ms sur Radeon 780M avant la phase), sans traînée visible quand la caméra tourne ou que l'heure change.
- **État :** mesuré le 2026-12-22 sur la Radeon 780M, en 1080p : ciel 4,2 à 6,9 fois moins cher en qualité moyenne et haute, 2,7 fois au moins en ultra (`docs/lumiere.md`, « Coût du ciel »). Aucune traînée quand la caméra tourne, que le soir tombe ou qu'un éclair passe (`crates/render/tests/voute.rs`). La lumière de l'air tient dans une seule table au lieu de trois. Reste à relever : la durée en jeu sur cette carte.

### [x] Phase 107 — Socle : fin de l'audit de fiabilité
- **Livrables :** la CI de `main` n'est plus annulée par la fusion suivante (`cancel-in-progress` réservé aux PR) ; argent et quantités calculés sans dépassement d'entier (`checked_add`, `overflow-checks` pour le serveur distribué) ; tests unitaires des règles d'inventaire, d'artisanat et d'économie de `se_gameplay`, et de l'éditeur ; fuzzing des décodeurs réseau et des chargeurs `.sescene` et `.semod` ; symboles de debug allégés en développement (la compilation des tests remplit 60 Go) ; jeton MCP comparé en temps constant ; édition à plusieurs : le test `three_editors_converge_on_the_same_scene` (`se_collab`) échoue parfois, un éditeur perd une entité après des annulations simultanées, cause à trouver et à corriger ; dépendances signalées par `cargo audit` (abandonnées ou non sûres) remplacées ou justifiées ; essai à la main sous Windows de la confirmation de fermeture, de la restauration de l'autosave et de l'arrêt du serveur.
- **Validé si :** un gain d'argent qui dépasserait la limite est refusé avec un message clair ; une heure de fuzzing par cible sans plantage ; deux fusions rapprochées donnent chacune un résultat de CI sur `main` ; les trois essais Windows sont réussis ; le test de collaboration à trois éditeurs passe 200 fois de suite.
- **État :** faite. Gain au-delà de la limite refusé avec un message ; une heure de fuzzing pour chacune des quatre cibles, sans plantage ; les trois essais réussis sous Windows ; 200 passages de suite du test à trois éditeurs. La règle « une CI par fusion dans `main` » est en place dans `ci.yml` ; elle se constatera aux deux prochaines fusions rapprochées. La chasse aux bugs qui a suivi a laissé des tests d'entrées absurdes (scènes, réseau, scripts, outils MCP, 32 formats de fichiers, édition à plusieurs).

## Bloc Z — Premiers pas : la version 0.2 pour débutants

*(Ajouté le 21 décembre 2026 : la v0.2 vise les débutants. Aujourd'hui, créer un projet ou ouvrir un exemple demande un terminal.)*

### [x] Phase 108 — Nouveau projet et modèles de jeu
- **Livrables :** assistant « Nouveau projet » dans l'éditeur et le hub (nom, dossier, modèle), modèles 2D, 3D et multijoueur jouables dès la création ; liste des projets récents ; bouton « Ouvrir un exemple » ; un `.seproj` à double-cliquer pour chaque exemple ; création de projet par MCP.
- **Validé si :** sans terminal, depuis une installation neuve, un débutant crée un projet à partir de chacun des trois modèles, le lance et le modifie en moins de 5 minutes.

### [ ] Phase 109 — Tutoriels et aide aux débutants
- **Livrables :** tutoriel interactif dans l'éditeur (premier objet, premier script, premier build) ; tutoriels du wiki réécrits sans terminal, un par modèle de jeu ; page « Créer son jeu de zéro » ; page « Ça ne marche pas » (carte graphique non prise en charge, pilote, antivirus, SmartScreen) ; nouveaux exemples commentés (3D, multijoueur, véhicules ou survie).
- **Validé si :** une personne qui n'a jamais codé termine le tutoriel et obtient un petit jeu compilé, sans aide extérieure.

## Bloc AA — Cœur

*(Un objet attachable à un autre, un serveur qui survit à un plantage, plusieurs cœurs, de très grands mondes.)*

### [x] Phase 110 — Objets attachés
- **Vague :** 1
- **Livrables :** lien parent / enfant dans l'ECS, les scènes, les prefabs, l'éditeur, Luau, MCP et la réplication ; transform local et transform monde ; supprimer un parent traite ses enfants, annulable.
- **Validé si :** une voiture avec 4 roues, 2 phares et un passager se déplace, se sauvegarde et se réplique d'un bloc.

### [x] Phase 111 — Cœur increvable
- **Vague :** 1
- **Livrables :** un système qui panique est isolé, signalé et désactivé sans arrêter le serveur ; conversion automatique des anciens fichiers (`.sescene`, `.seprefab`…) vers la version courante ; enregistrement des entrées et empreinte de l'état pour rejouer un bug.
- **Validé si :** une panique provoquée n'arrête pas le serveur ; une partie rejouée donne la même empreinte à chaque tick ; une scène d'une version antérieure s'ouvre.

### [x] Phase 112 — Tick multicœur
- **Vague :** 4
- **Livrables :** systèmes sans conflit exécutés en parallèle, commandes appliquées dans un ordre fixe, même résultat avec 1 ou N fils.
- **Validé si :** `banc_cpu` à 1 M d'objets va au moins 2 fois plus vite sur 8 cœurs, état identique au bit près.

### [x] Phase 113 — Très grands mondes
- **Vague :** 4
- **Livrables :** origine qui suit le joueur (rendu, physique, audio), positions précises loin du centre, compatible avec le découpage en tuiles et le réseau.
- **À ne pas oublier (relevé en phase 115) :** le navigateur (Toile) lit maintenant les fichiers de terrain, comme le client de bureau.
- **Validé si :** à 100 km du centre, ni tremblement d'image ni écart de physique par rapport au centre.

### [x] Phase 148 — Tout Rust
- **Vague :** 2
- **Livrables :** `zstd` (C) et le chiffrement `ring` / `aws-lc` (C, assembleur) remplacés par des équivalents Rust s'ils sont aussi rapides et aussi sûrs, sinon le blocage est documenté ; liste des briques non Rust autorisées, vérifiée en CI.
- **Validé si :** la CI refuse une nouvelle brique non Rust hors liste ; débit réseau et temps de chargement à 10 % près des mesures d'avant la phase.

## Bloc AB — Physique

*(Aujourd'hui, le déplacement réseau des joueurs ne teste aucune collision, les véhicules ne connaissent que le sol, le terrain est absent du monde physique et chaque ragdoll a le sien.)*

### [x] Phase 114 — Un seul monde physique
- **Vague :** 1
- **Livrables :** terrain, Relief, bâtiments, joueurs, véhicules, ragdolls et tirs dans le même monde `rapier3d` ; groupes de collision ; une seule API de rayons et de balayages pour tout le moteur.
- **Validé si :** une caisse posée sur le terrain est poussée par une voiture, bloque un joueur et arrête une balle.

### [x] Phase 150 — Physique de référence
- **Vague :** 1 (après la phase 114)
- **Livrables :** banc de scènes au résultat connu par la formule (chute libre, pendule, plan incliné, rebond, choc entre deux masses, pile de caisses, corps articulé), lancé par les tests et par MCP ; mesure de l'énergie, de la quantité de mouvement, de la pénétration et du tremblement ; masses, frottements et rebonds tirés de la bibliothèque de matériaux (phase 152) ; réglages du solveur choisis d'après ces mesures.
- **Validé si :** chute, pendule et rebond à 1 % près de la formule ; une caisse glisse à l'angle prévu à 1° près ; quantité de mouvement conservée à 0,1 % près dans un choc sans frottement ; une pile de 10 caisses reste immobile 60 s ; pénétration au repos sous 5 mm.

### [x] Phase 152 — Matériaux réels
- **Vague :** 1 (sert aux phases 116, 119, 121, 130, 149 et 150)
- **Livrables :** une seule bibliothèque de matériaux pour la lumière, la physique, le son et la destruction, à la place des réglages séparés d'aujourd'hui :
  - **tableau périodique complet** : les 118 éléments, avec masse atomique, densité, état, points de fusion et d'ébullition, conductivités et indice optique quand ils ont été mesurés ;
  - **matériaux courants** : métaux et alliages, pierres, bétons, bois, verres, céramiques, plastiques, caoutchoucs, tissus, papiers, cuirs, sols, glace et neige, tissus vivants ;
  - **par matériau** : densité, rigidité (module de Young, coefficient de Poisson), limite élastique, résistance à la traction, à la compression et à la rupture, dureté avec son échelle, frottement par couple de matériaux, rebond, chaleur, absorption du son, indice optique complexe par couleur, transparence ;
  - **par finition** (poli, brossé, brut, rouillé, mouillé) : rugosité et aspect, car ils dépendent de la surface et non de la matière ;
  - chaque valeur porte son unité, sa température, sa source et sa marge ; une valeur jamais mesurée reste marquée « inconnue », jamais inventée ;
  - fichiers texte lisibles, extensibles par un jeu ou un mod ; choix dans l'éditeur, par Luau et par MCP (« mets cette caisse en chêne »).
- **Sources :** données libres seulement, par exemple [refractiveindex.info](https://refractiveindex.info/about) (CC0) pour l'optique et [mendeleev](https://pypi.org/project/mendeleev) (MIT) pour les éléments, recoupées avec des publications. Pas de copie de MatWeb (redistribution interdite) ni des compilations sous droits du NIST. Licence de chaque source vérifiée avant import.
- **Validé si :** les 118 éléments et au moins 300 matériaux sont présents, chaque valeur avec unité et source (vérifié en CI) ; 50 valeurs tirées au hasard sont confirmées par une seconde source ; choisir « acier », « chêne » ou « verre » règle d'un coup le poids, le frottement, le rebond, le son et l'aspect ; l'or, le cuivre et l'aluminium ont leur vraie couleur, calculée depuis leur indice optique, sans couleur réglée à la main.

### [x] Phase 115 — Personnage solide
- **Vague :** 1
- **Livrables :** contrôleur de personnage 2D et 3D (murs, pentes, marches, saut, accroupi, plateformes mobiles), décidé au serveur et prédit chez le client avec les mêmes règles, client web compris.
- **Validé si :** 200 bots dans une ville à 150 ms de latence : aucun ne traverse un mur et aucune correction n'est visible.

### [x] Phase 116 — Articulations, formes et contacts
- **Vague :** 2
- **Livrables :** charnières, glissières, ressorts, cordes ; formes convexes, maillages et formes composées ; frottement et rebond par couple de matériaux (phase 152) ; détection continue en 3D ; événements de contact et de zone.
- **Validé si :** une porte, un pont de corde et une grue fonctionnent ; un projectile à 300 m/s ne traverse pas un mur de 10 cm.

### [x] Phase 117 — Physique multicœur
- **Vague :** 4
- **Livrables :** solveur parallèle déterministe de `rapier`, régions endormies, budget par tick.
- **Validé si :** 20 000 corps dont 5 000 actifs sous 10 ms par tick sur le PC fixe, résultat identique avec 1 ou N fils.

### [x] Phase 118 — Véhicules réalistes
- **Vague :** 3
- **Livrables :** voitures et camions simulés pièce par pièce dans le monde physique commun (phase 114) : **pneus** (gomme tendre ou dure, température, usure, pression, carcasse, adhérence selon le sol sec, mouillé, neige ou terre, éclatement), **suspension** (ressort, amortisseur en compression et en détente, barre antiroulis, géométrie des roues), **freins** (disques et tambours, température, perte d'efficacité à chaud, répartition, ABS), moteur thermique ou électrique avec sa courbe de couple, embrayage, boîte, différentiels, antipatinage, direction, aérodynamique, masse du carburant ; chocs entre véhicules et avec le décor, dégâts qui changent la conduite ; le modèle actuel reste disponible (« arcade »), et tout réglage intermédiaire aussi.
- **Validé si :** deux voitures se percutent de la même façon sur deux clients ; freinage et virage suivent des courbes de référence à 10 % près ; de 100 km/h à l'arrêt, une voiture à l'adhérence de 1 s'arrête en environ 39 m sur le sec, et bien plus loin sur la neige ; dix freinages de suite chauffent les disques et allongent la distance ; 100 voitures simulées tiennent dans le tick de 50 ms.
- **État (2026-12-22) :** fait. Berline à 100 km/h : arrêt en 40,1 m sur le sec (loi : 39,3 m), 48,9 m mouillé, 151,6 m sur neige ; dix freinages de suite : 40 puis 51 m, disques à 517 °C. Choc frontal de deux voitures en réseau : même position à 1,5 cm près sur les deux écrans. 100 voitures conduites par l'IA : 8 ms par tick (médiane, compilation de développement). Réglages, essais et réparations par MCP. Suites : chaleur commune (154), remorques et engins (166), deux-roues, bateaux et avions (167 à 169).

### [x] Phase 119 — Destruction, corps mous et eau
- **Vague :** 3
- **Livrables :** *(l'effondrement des bâtiments est en phase 160)* murs et vitres cassables selon la résistance réelle du matériau (phase 152), objets déformables, flottaison pour tout objet, débris limités par un budget.
- **Validé si :** un mur se brise en 200 morceaux sur 10 clients en restant sous 20 Ko/s par joueur.
- **Reste pour d'autres phases :** ombre du verre (121).

### [x] Phase 153 — Liquides et gaz réels
- **Vague :** 3 (après les phases 119, 121 et 152)
- **Livrables :** au moins 60 liquides et 20 gaz dans la bibliothèque de la phase 152 (eau douce, eau de mer, huiles, essence, alcool, lait, sang, miel, mercure, lave…) : densité, viscosité, tension de surface, points de gel et d'ébullition, indice optique, absorption et diffusion par couleur ; reflet et réfraction calculés par les équations de Fresnel, couleur selon l'épaisseur traversée (loi de Beer-Lambert) ; flottaison, traînée et écoulement tirés de la densité et de la viscosité ; surfaces mouillées.
- **Validé si :** le reflet de l'eau suit Fresnel à 1 % près à tous les angles ; la glace flotte avec environ 90 % de son volume sous l'eau et l'acier coule, sans réglage à la main ; l'huile reste au-dessus de l'eau ; le miel coule nettement moins vite que l'eau, dans le rapport de leurs viscosités ; l'eau profonde est bleutée et un verre d'eau reste clair avec les mêmes valeurs.
- **Reste pour d'autres phases :** destruction et corps mous dans l'eau (119), ombres et caustiques dans le liquide (121), lave incandescente (154), poussée et pression des gaz (156), vagues qui portent, mélange et éclaboussures (161).

### [x] Phase 154 — Chaleur et feu
- **Vague :** 3 (après les phases 119 et 152)
- **Livrables :** température par objet et par zone ; échanges par conduction, convection et rayonnement, tirés des valeurs réelles des matériaux (chaleur massique, conductivité, points de fusion et d'ébullition, température d'inflammation, pouvoir calorifique, ajoutés à la bibliothèque de la phase 152) ; fusion, ébullition, gel ; feu qui se propage selon la matière, l'humidité, le vent et l'oxygène disponible, consomme son combustible, affaiblit les structures et s'éteint (eau, mousse, manque d'air) ; métal chauffé qui rougit selon sa température (corps noir) ; décidé au serveur, calculé seulement là où la température change ; fumée et flammes affichées par la phase 123.
- **Validé si :** une barre d'acier chauffée à un bout suit la solution connue de l'équation de la chaleur à 5 % près ; un litre d'eau chauffé à 1 kW passe de 20 à 100 °C dans le temps calculé, à 5 % près ; un feu passe d'une table en bois à un rideau, pas à un mur en béton, et l'eau l'éteint ; 10 clients voient le même incendie, sous 20 Ko/s par joueur.
- **Reste pour d'autres phases :** lumière du métal chaud sur les objets voisins (121) ; poussée des gaz chauds et explosion d'une cuve fermée (156) ; métal fondu qui s'étale (161).

### [x] Phase 155 — Électricité
- **Vague :** 3 (après les phases 152 et 154)
- **Livrables :** circuits en jeu (piles, générateurs, câbles, interrupteurs, lampes, moteurs, batteries, fusibles) calculés par les lois d'Ohm et de Kirchhoff ; résistance réelle des matériaux ; échauffement des câbles, court-circuit et départ de feu (phase 154) ; courant dans l'eau et dans les objets conducteurs, électrocution, foudre, aimants et électroaimants ; pose des câbles dans l'éditeur, en jeu, par Luau et par MCP.
- **Validé si :** tensions et courants de 10 circuits de référence justes à 1 % près ; un câble trop fin chauffe puis fait sauter le fusible ; une ville de 10 000 appareils se met à jour en moins de 2 ms par tick sur le PC fixe ; une coupure éteint le quartier de la même façon chez tous les clients.
- **État :** validé le 2026-12-22, par MCP compris (`crates/electric/tests/criterion.rs`, `crates/client/tests/electric155.rs`, `crates/server/tests/electric_net.rs`). Sur le PC fixe, 10 000 appareils : 0,09 ms par tick en régime établi, 0,79 ms avec un quartier coupé ou rallumé toutes les 0,5 s.
- **Reste pour d'autres phases :** le tout premier tick d'une ville de 10 000 appareils prend 65 ms, le temps de monter le réseau.

### [x] Phase 156 — Gaz, pression et pneumatique
- **Vague :** 3 (après les phases 153 et 154)
- **Livrables :** pression, température et composition du gaz par volume fermé (pièce, réservoir, pneu, cabine), par la loi des gaz parfaits, corrigée aux fortes pressions ; écoulement par les ouvertures, tuyaux, vannes et pompes ; vérins pneumatiques et hydrauliques, compresseurs, pneus qui se gonflent et crèvent (utilisés par la phase 118) ; fuite de gaz, explosion et onde de choc ; réservoir qui éclate selon la résistance de sa matière ; pression de l'eau avec la profondeur, pression de l'air avec l'altitude, décompression ; portance des ballons.
- **Validé si :** un réservoir chauffé voit sa pression monter comme prévu par la formule, à 2 % près ; un vérin de 5 cm de diamètre à 6 bars pousse avec environ 1 180 N ; deux pièces reliées s'équilibrent sans perte de gaz (moins de 0,1 %) ; un ballon d'hélium monte, le même rempli d'air ne monte pas ; un pneu crevé change la tenue de route.
- **État :** validé le 2026-12-22 par MCP seul (`crates/client/tests/gaz156.rs`, `voitures_realistes_mcp.rs`).
- **Reste pour d'autres phases :** eau qui entre par les trous (161).

### [x] Phase 158 — Vent réel
- **Vague :** 3 (après les phases 114 et 152)
- **Livrables :** aujourd'hui, le vent est une seule valeur pour toute la carte et ne change que l'image (herbe, arbres, eau, nuages, pluie) ; il devient un champ calculé au serveur, identique pour tous : force et direction selon le lieu et l'altitude, rafales, turbulence, abri derrière un mur ou une colline, accélération entre les immeubles, courants d'air par les ouvertures ; il pousse les objets, véhicules, projectiles, voiles, drapeaux, vêtements, cheveux, fumée et particules par la loi de la traînée ; il attise et oriente le feu (phase 154) ; il s'entend (sifflement, feuillage) ; ventilateurs, souffle d'hélicoptère et tornades posés comme sources locales ; lisible et réglable dans l'éditeur, par Luau et par MCP (`set_wind` étendu).
- **Validé si :** un panneau de 1 m² face à un vent de 20 m/s reçoit environ 290 N, à 5 % près ; une caisse légère s'envole en tempête et une caisse lourde ne bouge pas, sans réglage à la main ; derrière un mur, le vent mesuré baisse d'au moins moitié ; herbe, drapeau, fumée et particules penchent du même côté au même moment ; deux clients voient la même rafale ; moins de 0,5 ms par tick pour une ville de 1 km sur le PC fixe.
- **État :** validé le 2026-12-22 par MCP, cheveux, vêtements et personnages compris ; sur le PC fixe, 0,09 ms par tick pour une ville de 1 km (pire tick 0,30 ms).
- **Reste pour d'autres phases :** vagues levées par le vent (161).

### [x] Phase 160 — Effondrement et fracture réels
- **Vague :** 3 (après les phases 119 et 152)
- **Livrables :** fracture propre à chaque matière (verre en éclats, bois en échardes, béton en blocs avec ses armatures, métal qui plie avant de rompre) ; bâtiments calculés comme des structures : chaque mur, poteau et poutre porte une charge, et la rupture d'un élément reporte l'effort sur ses voisins jusqu'à l'effondrement ; effet des explosions (phase 156), du feu (phase 154) et des véhicules ; débris qui restent, se déblaient et modifient la navigation ; pièces de la phase 29 compatibles ; état sauvegardé et répliqué.
- **Validé si :** une poutre chargée casse à la charge prévue par la formule, à 10 % près ; retirer deux poteaux d'un immeuble de 5 étages fait tomber la partie qu'ils portaient, pas le reste ; l'effondrement est le même chez 10 clients, sous 20 Ko/s par joueur, et reste après un redémarrage du serveur.
- **État (2026-12-22) :** fait. Pin et béton : la poutre tient à 90 % de la charge calculée et casse à 110 %, par MCP aussi. Immeuble de cinq étages : seule la partie des deux poteaux retirés tombe. Dix clients : 17,8 Ko/s au plus fort, moins de 10 cm d'écart sur 2 720 morceaux ; après un redémarrage, le tas est à moins de 2 cm de sa place.

### [x] Phase 161 — Fluides simulés
- **Vague :** 3 (après les phases 153 et 160)
- **Livrables :** eau qui coule, remplit, déborde et inonde, calculée sur une grille de hauteur d'eau pour les grandes étendues et par particules pour les petits volumes (seau, tuyau percé, éclaboussures) ; barrages, vannes, pompes, pluie qui ruisselle, évaporation ; vagues qui se brisent sur le rivage, sillage des bateaux, courants qui emportent objets et joueurs ; érosion et dépôt du terrain (phases 26 et 83) ; autres liquides selon leur viscosité (lave, boue, pétrole) ; quantité d'eau décidée au serveur, détails calculés chez le client ; calcul arrêté là où l'eau est immobile.
- **Validé si :** aucune perte d'eau (moins de 0,1 % sur une heure) ; dans 1 m d'eau, une onde avance à environ 3,1 m/s, à 5 % près ; un barrage rompu inonde une ville de 1 km en suivant les rues, de la même façon chez tous les clients ; 60 FPS en « moyen » et moins de 5 ms par tick sur le PC fixe.
- **État :** terminé le 2026-12-22 et rejoué par MCP. Aucune goutte perdue (calcul en nombres entiers), onde de 1 m d'eau à la bonne vitesse. Barrage rompu dans une ville de 1 km sur le PC fixe (RTX 5070 Ti, 1920 × 1080) : 3,9 à 5,2 ms par image en « moyen » (objectif 16,6), 15,6 à 20,3 ms en « ultra », 1,3 ms par tick en moyenne et 3,1 au plus sur dix minutes (objectif 5), 15,4 Ko/s par joueur, 3 cm d'écart au plus entre six joueurs une fois la ville inondée. Au chargement de la scène, une image dure environ 0,2 s et un tick 11 ms.
- **Reste pour d'autres phases :** un mur cassable cède encore selon les chocs, pas selon la poussée de l'eau retenue (160) ; végétation, navigation et véhicules lisent le terrain d'origine là où l'eau l'a creusé ; gerbe d'un objet dans un lac `Water` ou une cuve.

## Bloc AC — Rendu et lumière

*(Solidité face au pilote, lumières de base manquantes, image indépendante de la logique. Les phases 73 à 76, 91, 92 et 106 restent à leur place.)*

### [x] Phase 120 — Rendu solide
- **Vague :** 1
- **Livrables :** reprise après une perte du GPU (périphérique et ressources recréés), pipelines préparés avant la partie, `renderer.rs` découpé en modules, images de référence vérifiées sur les deux PC.
- **Validé si :** une perte de GPU forcée en pleine partie : le jeu revient en moins de 5 s ; aucune saccade de compilation de shader dans la ville de démo.
- **État :** mesuré le 2026-12-22 sur le PC fixe (RTX 5070 Ti). Après une perte de GPU forcée en jeu, l'image revient en 0,8 à 1,2 s. Ville de démo jouée 60 s en réseau : aucun shader compilé en cours de partie, 73 images par seconde. Images de référence vérifiées sur le PC fixe seulement ; le portable reste à faire quand il sera disponible.

### [x] Phase 149 — Lumière de référence
- **Vague :** 1
- **Livrables :** le path tracer (phases 24 et 104) devient l'image de vérité : textures, normales, rugosité, transparence, lampes ponctuelles, matériaux émissifs et ciel, que son mode temps réel ignore en partie aujourd'hui (couleur de base seule, pas de lampes ponctuelles) ; mêmes formules de matériau dans le path tracer et le rendu temps réel ; outil qui compare les deux images et montre où elles diffèrent (mesure d'écart perceptuel écrite en Rust), lancé par les tests et par MCP ; scènes d'essai : pièce fermée, miroir, métal rugueux, verre, rue mouillée de nuit, extérieur au soleil.
- **Validé si :** une surface blanche dans une lumière uniforme ne crée ni ne perd d'énergie (écart sous 1 %) ; une lampe suit la loi en 1/d² à 1 % près ; pour chaque scène d'essai, l'écart du rendu temps réel est mesuré, et chaque défaut (reflet faux, fuite de lumière, ombre décollée) est listé avec sa cause.

### [ ] Phase 121 — Lumières réalistes
- **Vague :** 3
- **Livrables :** projecteurs, panneaux et tubes lumineux, profils IES, intensités en lumens et en lux, compatibles avec Myriade, Lueur et Rayons ; correction des 13 défauts listés dans `docs/lumiere.md`, en commençant par la sonde de réflexion posée dans un objet (un métal reflète sa propre couleur ; test ignoré `metals_show_their_true_colour_in_high_quality`, à réactiver).
- **Validé si :** phares, néons et lampe torche ombrés dans la ville de nuit, 60 FPS en « moyen » sur le PC fixe ; en « ultra », écart moyen à l'image de référence sous 5 % sur toutes les scènes d'essai de la phase 149, sans reflet faux ni fuite de lumière visible.

### [x] Phase 122 — Rendu sur son propre fil
- **Vague :** 4
- **Livrables :** extraction de l'état puis rendu en parallèle de la logique ; repli sur un seul fil dans le navigateur.
- **Validé si :** un tick de 40 ms ne fait sauter aucune image à 60 FPS.
- **État :** mesuré le 2026-12-22 avec des ticks de 40 ms. En 3D sur la RTX 5070 Ti, limite à 60 FPS : aucune image sautée, pire image 20,2 ms (24 FPS sans ce fil). En réseau, même logique lourde : 180 FPS au lieu de 24. Le casque VR garde sa propre reprojection.

### [x] Phase 123 — Fumée, feu et particules réalistes
- **Vague :** 3
- **Livrables :** particules éclairées et ombrées, collisions avec le décor, fumée et feu volumétriques, tri correct avec la transparence.
- **Validé si :** une explosion de nuit éclaire sa fumée et ses étincelles rebondissent au sol.
- **État :** validé le 2026-12-22 par MCP seul (« une explosion de nuit avec des étincelles », `crates/client/tests/fumee_mcp.rs`). Un feu de 300 kW donne 304 kW et des flammes de 1,55 m contre 1,48 m mesuré. Reste : temps par image sur le PC fixe.

### [ ] Phase 159 — Nuages et météo vivants
- **Vague :** 3 (après les phases 121 et 158)
- **Livrables :** plusieurs types de nuages (cumulus, stratus, cirrus, cumulonimbus) à leur altitude réelle, qui naissent, grossissent, se déforment et se dissipent, poussés par le vent de leur altitude (phase 158) ; météo locale qui se déplace sur la carte (averse visible au loin, front orageux) au lieu d'une météo unique partout ; ombres des nuages au sol, lumière diffusée dans le nuage, halo autour du soleil, arc-en-ciel ; éclairs qui illuminent le nuage et tonnerre retardé selon la distance ; pluie qui mouille les surfaces puis sèche ; état des nuages décidé au serveur ; coût du ciel traité par la phase 106 si le mainteneur la lance.
- **Validé si :** un cumulus se forme et se dissipe en accéléré sans saut visible ; un orage traverse la carte et arrose une ville avant l'autre, au même moment pour tous les clients ; le tonnerre arrive 3 s après un éclair situé à 1 km, à 0,2 s près ; l'éclairage d'un nuage reste sous 10 % d'écart avec l'image de référence (phase 149, étendue aux volumes) ; 60 FPS en « moyen » sur le PC fixe.
- **État :** livrée pour le lot 7, pas encore validée en entier. Rejoué par MCP seul (`crates/client/tests/ciel_mcp.rs`) : cumulus sans saut, orage qui arrose une ville puis l'autre, sol mouillé puis sec ; même ciel pour un joueur arrivé en retard (`crates/server/tests/environment.rs`) ; tonnerre à 1 km (`crates/audio/tests/thunder.rs`).
- **Reste :** l'éclairage des nuages est à 10,1 % d'écart en moyenne, 11,7 % au pire, pour un but de 10 % (`docs/lumiere.md`, « Nuages » : autres formules et calcul en volume essayés sans succès) ; nouvelle mesure de fluidité sur le PC fixe (médiane de 11 ms en « moyen », 1080p, mais 80 saccades en 30 s, dont la cause trouvée est corrigée : cartes des nuages calculées à côté de l'image) ; ombre des nuages dans les rayons et Lueur (phase 121) ; terrain, herbe et modèles Maille mouillés aussi sous un toit (les objets, eux, y restent secs).

### [x] Phase 162 — Saisons et cycle de vie
- **Vague :** 3 (après les phases 73 et 159)
- **Livrables :** la phase 22 ne fait que teinter la végétation et accumuler la neige ; ici, les plantes germent, poussent, fleurissent, donnent des fruits, vieillissent et meurent selon l'eau, la lumière, la température et le sol ; feuilles qui changent de couleur, tombent et s'accumulent ; neige qui se tasse, fond et gonfle les rivières (phase 161) ; gel des lacs ; cultures et forêts qui repoussent après une coupe ou un incendie ; animaux qui naissent, migrent et meurent ; vitesse du temps réglable ; calcul par zones, rattrapé d'un coup quand un joueur revient.
- **Validé si :** en une année accélérée, une même forêt passe par les quatre saisons sans saut visible ; un champ sans eau meurt, le même arrosé donne une récolte ; une zone quittée puis retrouvée après 30 jours est dans le même état que si elle avait été calculée en continu, à 5 % près ; 1 million de plantes sous 1 ms par tick en moyenne.
- **Lié depuis :** la fonte de la neige gonfle les étendues d'eau de la phase 161 (`Climate.melt`).

### [ ] Phase 124 — Image finale
- **Vague :** 3
- **Livrables :** vecteurs de mouvement par objet (TAA, TAAU, flou de mouvement), sortie HDR, contrôle fin des couleurs.
- **Validé si :** pas de traînée derrière une voiture à 100 km/h ; sortie HDR vérifiée sur un écran compatible.
- **Reste :** le code est livré (lot 5) et le test de la voiture passe ; il manque la vérification de la sortie HDR sur un écran réel (`set_hdr_output {"mode": "auto"}`), puis passer ce réglage en `auto` par défaut.

### [ ] Phase 151 — Lumière optimisée à fond
- **Vague :** 4 (après les phases 121 et 149)
- **Livrables :** réemploi d'échantillons entre pixels et entre images (famille ReSTIR), échantillonnage guidé vers les lumières utiles, caches de lumière, débruitage qui garde les détails, calcul réservé aux zones qui changent ; chaque technique est réécrite pour SE à partir de publications et activable séparément pour mesurer son gain.
- **Validé si :** temps de calcul de la lumière divisé par 2 au moins par rapport à la fin de la phase 121, sur le PC fixe et en « ultra », avec un écart à l'image de référence qui n'augmente sur aucune scène d'essai ; ni scintillement ni traînée visible en mouvement.

## Bloc AD — Animation

*(Relier l'animation au reste du jeu.)*

### [x] Phase 125 — Animation qui agit
- **Vague :** 2
- **Livrables :** événements posés sur la timeline, déplacement porté par le clip (« root motion »), exposés à Luau, MCP et au réseau.
- **Validé si :** un coup d'épée blesse à la bonne image et avance le personnage, à l'identique sur deux clients.

### [x] Phase 126 — Animation légère
- **Vague :** 4
- **Livrables :** clips compressés, chargés à la demande, calcul des poses sur plusieurs cœurs.
- **Validé si :** mémoire des clips divisée par 4 au moins, écart de pose sous 1 mm.

### [x] Phase 127 — Corps crédible
- **Vague :** 3
- **Livrables :** mains posées sur les objets, regard, clips de relevé, ragdoll dans le monde physique commun (phase 114), masse de chaque membre tirée de tables anatomiques, articulations aux limites humaines, muscles à force limitée.
- **Validé si :** un personnage ouvre une porte, tombe dans un escalier meublé puis se relève sans traverser le décor ; aucune articulation ne dépasse sa limite, aucun membre ne tremble au repos, et la chute du centre de masse suit la gravité à 2 % près tant que le corps est en l'air.
- **Résultat :** scène refaite par MCP (`crates/client/tests/body_mcp.rs`) : immeuble créé en un appel puis meublé, porte ouverte à la main, chute dans l'escalier, relevé, mesures par `body_state`. Sur 30 chutes de face, de dos et de côté (`crates/anim/tests/credible_fall.rs`) : 30 relevés, aucun os dans le décor, 0,5° au plus au-delà d'une limite, accélération de 9,81 m/s² en l'air.

## Bloc AE — Audio

*(Un vrai mixage et une écoute en relief, écrits en Rust.)*

### [x] Phase 128 — Vrai mixage
- **Vague :** 2
- **Livrables :** bus libres (voix, ambiance, radio), réglages par état du jeu, musique qui baisse sous la voix, limiteur, reprise si le périphérique change ou apparaît après le lancement.
- **Validé si :** casque débranché puis rebranché en partie : le son revient seul ; 200 sons simultanés ne saturent jamais.
- **Résultat :** 200 notes à pleine échelle sortent sous −1 dBFS sans déformation ; carte son simulée débranchée, changée, figée ou branchée après le lancement, et vrai serveur de son arrêté puis relancé : le son revient seul (`crates/audio/tests/mixer.rs`). Critère refait par MCP avec `audio_mix_check` (`crates/mcp/tests/audio_tools.rs`).

### [ ] Phase 129 — Son en relief
- **Vague :** 3
- **Livrables :** rendu binaural (HRTF) maison, son qui contourne par les ouvertures, réflexions et réverbération calculées depuis la forme de la pièce et l'absorption réelle de ses matériaux (phase 152), par bande de fréquences ; son qui traverse les murs et passe sous les portes, étouffé selon la matière et l'épaisseur ; retard dû à la distance (343 m/s dans l'air, plus rapide dans l'eau) ; effet Doppler.
- **Validé si :** au casque et à l'aveugle, on distingue devant, derrière et dessus dans 8 cas sur 10 ; la durée de réverbération d'une salle simple suit la formule de Sabine à 10 % près ; fermer une porte en bois étouffe surtout les aigus.
- **État :** codée et mesurée ; il reste l'essai d'écoute par une personne (`audio_blind_test` prépare les sons). Réverbération à 3 % de Sabine ; porte en bois fermée : 20 dB en moins aux graves, 30 aux aigus ; retard et effet Doppler à moins de 0,1 % du calcul ; écarts entre oreilles conformes aux formules publiées. Un modèle d'auditeur reconnaît la direction 93 fois sur 100 en tournant la tête de 10°, comme dans un jeu, mais 73 fois sur 100 tête immobile. Critère refait par MCP avec `audio_space_check` (`crates/mcp/tests/audio_tools.rs`). Les murs pris en compte sont des boîtes : grottes, collines et maillages n'arrêtent pas encore le son du joueur.

### [x] Phase 130 — Sons du monde
- **Vague :** 3
- **Livrables :** pas, chocs et frottements produits selon le matériau et la force du contact (phase 116) ; voix en Opus par une bibliothèque Rust, sur son propre bus.
- **Validé si :** une caisse en bois qui tombe sur du métal sonne juste sans script ; la voix consomme moins qu'en ADPCM à qualité au moins égale.
- **Résultat :** une caisse en bois lâchée sur de l'acier donne ses chocs puis se tait, sans script ni fichier son ; hauteur d'une barre d'acier à 0,1 % de la formule, durée de contact à 1 % de celle de Hertz, amortissement à 1 %, et bois, métal et verre reconnus à leur seule résonance (`crates/audio/src/contact/tests.rs`). Le même choc s'entend chez un joueur en ligne quand il voit la caisse toucher le sol, et ses pas sonnent selon ce sol (`crates/server/tests/sons_du_monde.rs`). Voix en Opus : 17 kbit/s au lieu de 33, note PESQ de 3,6 au lieu de 2,7 sur huit voix réelles. Critère refait par MCP avec `world_sound_check` et `voice_codec_check`. Un objet qui casse (119) a aussi son bruit.

## Bloc AF — Entrées

*(Aujourd'hui, `se_input` ne connaît que le clavier et la manette.)*

### [x] Phase 131 — Entrées complètes
- **Vague :** 2
- **Livrables :** souris et molette dans les actions, contextes (à pied, en voiture, menu), touches modifiables en jeu, vibrations, une manette par joueur local et écran partagé.
- **Validé si :** un jeu de tir se joue à la souris ou à la manette, et 4 joueurs jouent sur un même écran.
- **Résultat :** `examples/arene`, joué à la souris, à la manette et à 4 sur un écran, puis refait par MCP (`crates/client/tests/arene.rs`).

### [x] Phase 132 — Tactile et gyroscope
- **Vague :** 4
- **Livrables :** gestes, joysticks et boutons à l'écran, visée au gyroscope.
- **Validé si :** le Pong et une scène 3D se jouent entièrement au doigt.
- **Résultat :** le Pong à deux pouces et `examples/arene` (marcher, viser, tirer, pause) joués au doigt (`crates/client/tests/tactile132.rs`), puis par une IA avec `touch_play` (`crates/mcp/tests/touch_play.rs`). Dans l'émulateur Android, Pong et l'Arène marchent au doigt et le gyroscope simulé tourne la vue ; l'essai sur un téléphone réel se fera avec la phase 147.

## Bloc AG — Ressources

*(Des liens qui ne cassent plus et des textures pour chaque machine.)*

### [x] Phase 133 — Assets sans lien cassé
- **Vague :** 2
- **Livrables :** identifiant stable par asset, lisible dans un fichier texte à côté, chemins toujours acceptés ; réglages d'import par asset ; réimport du seul fichier modifié.
- **Validé si :** déplacer 100 fichiers du projet de démo ne casse aucune scène.

### [x] Phase 172 — Créateur de matières (Patine)
- **Vague :** 2
- **Livrables :** matières par graphe de nœuds calculées sur la carte graphique (couleur, relief, occlusion, rugosité, métal, émission, hauteur), ouverture et export des `.ptex` de Material Maker, création d'une phrase, réglages simples modifiables pendant la partie, pose à taille réelle, outils MCP `patine_*`, panneau de l'éditeur.
- **Validé si :** « un mur de briques mouillé » par MCP habille un mur visible dans une capture ; un réglage changé pendant la partie change l'image sans arrêt ; un graphe construit nœud par nœud par MCP donne l'image attendue ; plus de 35 des 43 exemples de Material Maker s'ouvrent.
- **À faire plus tard :** version navigateur, éclats des objets brisés, foules.

### [x] Phase 134 — Textures pour chaque machine
- **Vague :** 4
- **Livrables :** ASTC et ETC2 pour mobile, BC5 pour les normales, BC6H pour le HDR, choisis au build ; encodeurs en Rust.
- **Validé si :** le même projet produit un paquet PC et un paquet mobile, chacun avec ses textures compressées.

## Bloc AH — Scripts Luau

*(Avant la phase 135, un script n'avait que `on_start` et `on_tick`.)*

### [x] Phase 135 — Événements et minuteries
- **Vague :** 1
- **Livrables :** contact, zone, clic, arrivée et départ d'un joueur, attente, messages entre scripts ; abonnements et minuteries rangés dans l'ECS, jamais dans Luau.
- **Validé si :** une porte automatique s'écrit en moins de 10 lignes et survit à un rechargement du script.

### [x] Phase 136 — API complète et typée
- **Vague :** 2
- **Livrables :** physique, caméra, interface, navigation, réseau ; types, documentation et auto-complétion produits depuis une seule source.
- **Validé si :** un test vérifie que chaque fonction a son type, sa documentation et un exemple qui tourne.

### [x] Phase 157 — Compatibilité dans le temps
- **Vague :** 2 (après les phases 111 et 136)
- **Livrables :** version du moteur inscrite dans chaque projet ; règle publique sur ce qui peut changer entre deux versions ; fonction Luau, outil MCP ou format remplacé gardé pendant une période annoncée, avec un avertissement qui donne la nouvelle écriture ; outil qui met un projet à jour, avec aperçu et retour arrière ; plusieurs versions du moteur installables côte à côte ; projets témoins des anciennes versions rejoués avant chaque sortie.
- **Validé si :** les projets d'exemple de chaque version publiée depuis la 0.2 s'ouvrent, se jouent et se compilent avec la version courante sans modification à la main ; retirer une fonction publique sans période de remplacement fait échouer la CI.

## Bloc AI — IA et navigation

*(Aujourd'hui, les PNJ ne perçoivent rien par eux-mêmes.)*

### [x] Phase 137 — Navigation à étages
- **Vague :** 2
- **Livrables :** navmesh à plusieurs niveaux, échelles, sauts, portes, ascenseurs, tailles d'agent différentes.
- **Validé si :** 100 PNJ rejoignent le 5e étage d'un immeuble par l'escalier et l'ascenseur.

### [x] Phase 138 — Sens des PNJ
- **Vague :** 3
- **Livrables :** vue avec obstacles, ouïe reliée aux sons du jeu, mémoire de ce qui a été perçu ; utilisables par Instinct et les arbres de comportement.
- **Validé si :** un garde entend un pas, cherche, perd le joueur caché derrière un mur, puis abandonne.

### [x] Phase 163 — Vies de PNJ reliées
- **Vague :** 3 (après les phases 137 et 138)
- **Livrables :** les routines (phase 54), les cerveaux (66 à 69) et les dialogues (68) existent séparément ; ici, ils forment une seule vie : logement, travail, famille, amis, horaires, besoins ; mémoire durable de ce que le PNJ a vu ou entendu (phase 138), relations et réputation, rumeurs qui circulent de proche en proche ; réaction au monde (pluie, incendie, panne, crime, mort d'un proche) ; dialogue de la mini IA locale nourri par ces souvenirs, sans Internet ; calcul réduit pour les PNJ lointains ; vie d'un PNJ lisible dans l'éditeur et par MCP.
- **Validé si :** dans une ville de 1000 PNJ, un vol vu par un témoin est connu du voisinage le lendemain, et le marchand volé en parle au joueur avec les bons faits ; un incendie fait fuir les habitants, puis ils se relogent ; les souvenirs survivent à un redémarrage ; moins de 5 ms par tick.

### [x] Phase 139 — Foules naturelles
- **Vague :** 4
- **Livrables :** évitement anticipé, files d'attente, groupes, abris au combat.
- **Validé si :** deux foules de 500 PNJ se croisent dans une rue sans blocage ni chevauchement.

## Bloc AJ — Réseau

*(Confronter le réseau aux mauvaises connexions et à la durée.)*

### [x] Phase 140 — Fluide sur mauvaise connexion
- **Vague :** 4
- **Livrables :** retard d'interpolation adaptatif (fixe à 100 ms aujourd'hui), mouvement prolongé en cas de perte, graphique réseau à l'écran.
- **Validé si :** 5 % de pertes et 50 ms de variation : aucun saut visible des autres joueurs.

### [x] Phase 141 — Actions instantanées
- **Vague :** 3
- **Livrables :** tirs, portes et objets prédits puis confirmés par le serveur ; touches par partie du corps en 3D, rembobinées.
- **Validé si :** à 150 ms de latence, un tir et une porte réagissent dès l'image suivante ; les triches de la phase 41 restent détectées.

### [ ] Phase 142 — Endurance
- **Vague :** 4
- **Livrables :** test de 24 h, coupures provoquées de la base, du serveur et du réseau, rapport automatique.
- **Validé si :** 1000 bots pendant 24 h : mémoire stable, aucune perte d'inventaire, tick sous 50 ms.

## Bloc AK — Interface en jeu

*(Du texte pour toutes les langues et des écrans vivants.)*

### [x] Phase 143 — Texte complet
- **Vague :** 4
- **Livrables :** mise en forme de toutes les écritures (arabe, hébreu, hindi), saisie asiatique, gras, couleurs et icônes dans une phrase, par une bibliothèque Rust.
- **Validé si :** le menu s'affiche correctement en arabe et en hindi, et le chat accepte une saisie japonaise.
- **Fait :** `crates/client/tests/texte_complet.rs` (menu traduit en arabe et en hindi par MCP, japonais composé puis validé dans un champ et dans le chat). Reste à essayer avec un vrai clavier japonais sous Windows, et à faire relire les traductions.

### [x] Phase 144 — Interface vivante
- **Vague :** 4
- **Livrables :** transitions, minimap et carte reliées au monde, panneaux placés dans la 3D, thèmes, options d'accessibilité appliquées partout (rendu 3D compris).
- **Validé si :** la minimap suit le joueur dans la ville de démo ; l'interface coûte moins de 1 ms par image.
- **Fait :** `crates/server/tests/ville_rp.rs` (la minimap suit le joueur dans la ville de démo), `crates/client/tests/interface_vivante.rs` (panneaux 3D, minimap et filtre des couleurs par MCP, coût d'un HUD complet : 0,37 ms par image, même sans optimisation du compilateur).

### [ ] Phase 165 — Accessibilité complète
- **Vague :** 4 (après les phases 131, 143 et 144)
- **Livrables :** le daltonisme, les sous-titres, la taille du texte et le contraste existent (phase 64), et la phase 144 les applique partout ; il manque : lecture d'écran des menus et du HUD, dans les jeux et dans l'éditeur (une bibliothèque Rust comme AccessKit est à évaluer) ; commandes adaptées (jouer à une main, maintenir ou basculer, aide à la visée, vitesse du jeu réduite en solo, manettes adaptées) ; sons importants montrés à l'écran avec leur direction ; alerte sur les flashs dangereux ; vérification automatique d'un projet, avec la liste des défauts.
- **Validé si :** une personne non-voyante crée une partie et règle ses options au lecteur d'écran, sous Windows ; un niveau de la démo se termine d'une seule main ; la vérification signale un texte trop peu contrasté et un flash trop rapide dans un projet piégé.
- **Fait :** `crates/client/tests/une_main.rs` (la quête de démonstration finie d'une seule main, gauche ou droite, au clavier et à la manette), `crates/client/tests/acces_complet.rs` (projet piégé : contraste et flash signalés, puis corrigés), `crates/editor/tests/lecteur_ecran.rs` (chaque contrôle de l'éditeur a un nom), et les options réglées à l'oreille par un joueur simulé.
- **Reste :** l'essai par une personne non-voyante, au lecteur d'écran, sous Windows.

## Bloc AL — Éditeur et plateformes

*(Les gestes de base pour construire une scène, des tests et le mobile.)*

### [x] Phase 145 — Construire vite
- **Vague :** 2
- **Livrables :** sélection multiple, grille et aimantation, glisser un asset dans la scène, arbre parent / enfant (phase 110), recherche.
- **Validé si :** une pièce meublée de 50 objets se construit à la souris en moins de 10 minutes.

### [x] Phase 146 — Éditeur testé
- **Vague :** 2
- **Livrables :** parcours complets rejoués automatiquement, grands projets fluides.
- **Validé si :** 20 parcours (créer, annuler, jouer, sauver, builder) passent en CI ; 100 000 objets à 60 FPS sur le PC fixe.
- **État (2026-12-22) :** mesuré sur le PC fixe, en déplaçant un objet dans une scène 3D de 100 000 objets : 3,9 ms par image (médiane), 5,0 ms au 99e centile au plus sur trois essais, pour 16,6 ms permises.

### [x] Phase 164 — Outils pour les créateurs
- **Vague :** 4
- **Livrables :** les rapports de plantage locaux (phase 63), les statistiques et sauvegardes Steam (61) et le portail de mods (90) existent ; il manque : envoi du rapport de plantage au créateur, avec l'accord du joueur, plantages identiques regroupés ; tableau de bord du jeu (joueurs, durée, niveau où ils abandonnent, FPS par machine) ; sauvegardes en ligne sans Steam, avec choix en cas de conflit ; hébergement par le créateur ou sur le portail ; rien n'est envoyé sans accord, données anonymes et effaçables (RGPD) ; lecture par MCP, pour que l'IA propose des corrections.
- **Validé si :** 100 plantages identiques donnent une seule fiche avec la ligne en cause ; une partie commencée sur un PC continue sur un autre ; un joueur qui refuse n'envoie aucune donnée (vérifié sur le réseau) ; l'IA cite par MCP le niveau le plus abandonné.
- **État (2026-12-22) :** fait, essayé en local seulement : aucun serveur en ligne n'a été ouvert. Cent plantages de dix joueurs donnent une fiche avec la ligne ; une partie enregistrée sur un PC est reprise sur l'autre avec un code ; un refus n'ouvre aucune connexion (faux serveur qui les compte) ; l'IA cite par MCP le niveau le plus abandonné. La question est posée aussi en rejoignant une partie en ligne.

### [ ] Phase 147 — Builds mobiles
- **Vague :** 4
- **Livrables :** Android puis iOS, depuis `sebuild` et le bouton « Build » ; iOS demande un Mac et un compte développeur Apple.
- **Validé si :** le Pong et une scène 3D tournent à 30 FPS ou plus sur un téléphone Android réel.
- **Fait (Android) :** `.apk` signé depuis `sebuild`, le bouton « Build Android » et le MCP, commandes tactiles, mise en arrière-plan, textures de téléphone.
- **Reste :** mesure sur un téléphone réel (critère de validation), iOS, format `.aab` de Google Play, client en ligne et mods sur téléphone.

## Bloc AM — Véhicules

*(Demande du mainteneur : créer n'importe quel véhicule et le simuler à fond. La phase 30 a cinq modèles simples (voiture, moto, bateau, avion, cheval). La phase 118 fait les voitures ; ce bloc ajoute l'atelier et les autres familles. Chaque véhicule se règle d'« arcade » à « simulation », et la règle « juste d'abord, rapide ensuite » s'applique.)*

### [x] Phase 171 — Un jeu de voiture en quelques phrases
- **Vague :** 2 (après les phases 108 et 114 ; commence avec les véhicules « arcade » actuels, profite ensuite des phases 118 et 166)
- **Livrables :** un débutant décrit son jeu à l'IA, qui le construit par MCP : outils de haut niveau pour le circuit ou la route (tracé, largeur, relief, virages relevés, décor, barrières), les voitures (« une petite sportive rouge, facile à conduire »), les règles (course, contre-la-montre, dérapage, poursuite, monde ouvert), les adversaires et le trafic, la caméra, le compteur et le classement, les sons, le multijoueur ; modèle de projet « Jeu de voiture » ; l'IA conduit elle-même le circuit pour vérifier qu'il se termine et règle la difficulté ; tout reste modifiable à la main dans l'éditeur ; les mêmes outils servent aux jeux de moto, de bateau et d'avion quand leurs phases sont faites.
- **Validé si :** avec la demande « fais-moi un jeu de course avec 8 voitures sur une île » et cinq retouches en langage courant, l'IA livre par MCP un jeu complet (menu, course de 3 tours, adversaires, classement, sons) en moins de 30 minutes, sans code écrit par le débutant ; le jeu se compile, se joue à 4 en réseau, et l'IA termine la course.
- **État (2026-12-22) :** fait avec les véhicules « arcade ». Par le vrai serveur MCP : jeu et cinq retouches en 3 s, course de 3 tours finie par l'IA et jeu compilé en 27 s au total (sans le temps de réflexion de l'IA qui parle au joueur) ; ce jeu compilé, avec son serveur, a été joué à 4 sur la même machine, chaque voiture conduite par l'IA, jusqu'au classement final (moins de 5 Ko/s par joueur). Suites : nouvelle physique (118, 166), motos, bateaux et avions (167 à 169), phares qui éclairent (le moteur n'a pas encore de projecteur).

### [x] Phase 166 — Atelier de véhicules
- **Vague :** 3 (après les phases 110, 116 et 118)
- **Livrables :** créer un véhicule en assemblant des pièces (châssis, moteurs, roues, pneus, amortisseurs, freins, ailes, hélices, rotors, coques, réservoirs, ballasts, propulseurs, sièges) sur un modèle 3D ; masse, centre de gravité et inertie calculés depuis les pièces et leurs matériaux (phase 152) ; assistant qui part d'un exemple ; banc d'essai (accélération, freinage, virage, soufflerie, bassin) avec courbes ; panne et usure par pièce, réparation, réglages en jeu ; création par Luau et par MCP (« fais une berline de 1 500 kg à traction ») ; anciens `.sevehicle` convertis.
- **Validé si :** un débutant crée une voiture qui roule en moins de 10 minutes, sans code ; l'IA crée par MCP un véhicule de chaque famille et le vérifie au banc d'essai ; un même fichier donne le même résultat au serveur et chez le client ; les anciens véhicules s'ouvrent.
- **État (2026-12-22) :** fait. Dans l'éditeur, trois clics (« Construire », « Essayer au banc », « Conduire ») donnent une voiture qui roule ; parcours rejoué à la souris et au clavier par un test, en attendant l'essai d'un vrai débutant (phase 109). Par MCP, un véhicule de chaque famille est créé d'une phrase et suit au banc les lois du mouvement. En réseau, à 100 ms de latence, une voiture, une moto, un hélicoptère et un vaisseau bougent chez leur conducteur exactement comme au serveur (0 correction sur 179 états relus). Suites : chaque famille s'affine dans les phases 167 à 170.

### [x] Phase 167 — Motos et engins terrestres
- **Vague :** 3 (après la phase 166)
- **Livrables :** motos et vélos (inclinaison, contre-braquage, poids du pilote, fourche, roue arrière, chute) ; quads, camions à remorque articulée, engins à chenilles, trains sur rails avec attelages, engins de chantier à bras hydraulique (phase 156).
- **Validé si :** à 15 m/s dans un virage de 30 m de rayon, une moto penche d'environ 37°, à 2° près ; une remorque trop chargée à l'arrière se met à osciller ; un train de 20 wagons s'arrête sur la distance calculée, à 10 % près.
- **État (2026-12-22) :** fait. La moto à 15 m/s sur 30 m de rayon se penche de 38,6° au banc (formule : 37,4°) et de 40,8° en jeu (40,0° pour sa vitesse réelle). Une berline qui tire 500 kg chargés à l'arrière de la remorque se met à osciller à 74 km/h (calcul : 81 km/h). Le train de 20 wagons s'arrête en 316 m (calcul : 326 m), et en 189 m en jeu (calcul : 196 m). Le tout est créé, conduit et mesuré par MCP. En réseau à 100 ms de latence, moto, camion, train et pelleteuse : 0 correction chez le conducteur. Limites : une remorque traverse les murs, pas d'aiguillages, le godet ne creuse pas. Suites : hydraulique reliée aux gaz (156), bateaux et avions (168, 169).

### [x] Phase 168 — Bateaux et sous-marins
- **Vague :** 3 (après les phases 153, 161 et 166)
- **Livrables :** flottaison calculée sur la vraie forme de la coque, stabilité, roulis et chavirement ; résistance de l'eau, hélice, gouvernail, voile poussée par le vent (phase 158) ; voie d'eau et compartiments qui se remplissent jusqu'au naufrage ; sous-marins : ballasts, barres de plongée, pression selon la profondeur et rupture de la coque (phase 156), sonar.
- **Validé si :** le tirant d'eau d'une coque simple suit Archimède à 2 % près ; un bateau trop chargé en hauteur chavire ; en eau profonde, le sillage s'ouvre d'environ 19,5° de chaque côté ; un sous-marin équilibré garde sa profondeur, puis sa coque cède sous la limite calculée.
- **État :** validé le 2026-12-22 par MCP seul (`crates/client/tests/naval168.rs`). Barge : 1,00 m de tirant d'eau, à moins de 2 % d'Archimède. La même charge laisse le bateau droit en bas et le retourne en haut. Sillage : aucun pixel de vague hors du coin de 19,5°. Sous-marin : 18,47 m tenus pendant une minute, coque cédée au passage de la limite calculée, 261 m.
- **Reste pour d'autres phases :** vagues d'un bateau dans l'eau simulée de la phase 161, usure par le sel, torpilles et combat naval.

### [x] Phase 169 — Avions et hélicoptères
- **Vague :** 3 (après les phases 158 et 166)
- **Livrables :** forces calculées aile par aile selon l'angle, la vitesse et la densité de l'air ; décrochage, vrille, volets, train d'atterrissage, hélices et réacteurs, effet de sol, givre ; hélicoptères et drones : rotor principal et de queue, vol stationnaire, souffle au sol, autorotation ; planeurs, parachutes, montgolfières ; pilotage assisté ou réaliste, instruments de bord.
- **Validé si :** un avion décroche à la vitesse prévue par la formule, à 5 % près ; moteur coupé, il plane selon sa finesse ; un hélicoptère en panne se pose en autorotation ; un vent de travers le fait dériver, comme calculé ; 100 aéronefs en réseau restent fluides à 150 ms de latence.
- **État (2026-12-22) :** fait. Au banc, avion léger, planeur et avion de ligne décrochent à moins de 5 % de la formule et planent à moins de 15 % de leur finesse calculée. Moteur en panne, des hélicoptères de 0,8 à 6 tonnes touchent le sol sous 3 m/s. Vent de travers de 10 m/s : la dérive suit le calcul à 5 % près. En réseau, 100 aéronefs simulés pièce par pièce à 150 ms de latence : aucune image figée, aucun saut. Six aéronefs créés, pilotés et mesurés par MCP. Suite : essai avec un casque VR et une manette.

### [x] Phase 170 — Vaisseaux spatiaux
- **Vague :** 4 (après les phases 113 et 169)
- **Livrables :** gravité de plusieurs astres, orbites, vol sans air, propulseurs et rotation dans tous les axes, carburant qui allège le vaisseau, étages, amarrage ; rentrée dans l'atmosphère et échauffement (phase 154) ; décollage et atterrissage sans écran de chargement ; intérieur où l'on marche pendant le vol, avec sa propre gravité ; accélération du temps en solo ; mode « science-fiction » plus simple à piloter.
- **Validé si :** à 400 km au-dessus d'une planète comme la Terre, une orbite dure environ 92 minutes, à 1 % près, et ne dérive pas après 100 tours ; un vaisseau décolle, s'amarre à une station et revient au sol sans saut ni chargement ; deux joueurs marchent dans un vaisseau en vol sans trembler.

## Bloc AN — Nouvelle génération : lumière, physique, optimisation

*(Ajouté le 22 décembre 2026 à la demande du mainteneur : des techniques plus réalistes **et** moins chères que celles d'aujourd'hui. Chaque phase se mesure contre l'existant, sur nos bancs, dans la même séance ; une technique qui ne le bat pas reste coupée et son résultat est noté dans `docs/decisions.md`. Tout est réécrit pour SE à partir de publications, après vérification des brevets.)*

### [ ] Phase 173 — Lumière partagée entre pixels
- **Vague :** 5 (après la phase 151)
- **Pourquoi :** la phase 151 sait déjà réemployer les chemins de lumière d'un pixel à l'autre (`path_reuse`), mais des voisins qui partagent le même chemin ont le même grain et le débruitage ne sait plus l'effacer : l'option est coupée. Des travaux de 2026 s'attaquent à ce défaut et annoncent un calcul 2 à 3 fois plus rapide que leur version précédente ([ReSTIR PT Enhanced](https://research.nvidia.com/labs/rtr/publication/lin2026restirptenhanced/)).
- **Livrables :** repérage des chemins trop copiés entre voisins, pour casser le grain commun ; échange réciproque entre deux pixels, moitié moins cher ; lumière directe et rebonds dans les mêmes réservoirs ; en essai séparé, petit réseau entraîné pendant le jeu qui prédit quelles lampes sont visibles, pour les zones qui viennent d'apparaître ([Neural Visibility Cache](https://arxiv.org/pdf/2506.05930)). Chaque technique s'active seule, dans `ray_tracing` et par MCP.
- **Validé si :** sur le PC fixe, en « ultra » 1080p, le temps de la lumière est divisé par 1,5 au moins par rapport à la fin de la phase 151 dans `rue_mouillee_nuit`, `verre` et `exterieur_soleil` ; l'écart à l'image de référence n'augmente dans aucune scène d'essai, ni à l'arrêt ni en mouvement (`banc_ecart_lumiere`) ; `rue_mouillee_nuit` et `salle_lampes` passent sous 0,05.

### [ ] Phase 174 — Solveur physique nouvelle génération
- **Vague :** 5
- **Pourquoi :** 20 000 corps dont 5 000 actifs coûtent 9,3 à 9,9 ms sur 16 fils, tout près de la limite de 10 ms, et un objet lourd posé sur des légers reste le cas difficile des solveurs par impulsions. La méthode [AVBD](https://graphics.cs.utah.edu/research/projects/avbd/) (SIGGRAPH 2025) traite contacts, articulations et corps souples dans un même calcul très parallèle ; ses auteurs mesurent 3,5 ms contre 14,1 ms pour un solveur par impulsions, sur 110 000 blocs et une RTX 4090, hors détection des contacts.
- **Livrables :** solveur maison en Rust branché sur la détection de contacts de `rapier`, au choix par monde à côté du solveur actuel ; version processeur multicœur et déterministe, qui fait foi sur le serveur ; version carte graphique pour les débris et objets de décor qui ne décident de rien ; rigides, articulations et corps souples ensemble ; réglage et comparaison des deux solveurs par MCP.
- **Validé si :** le banc `banc_physique` (20 000 corps dont 5 000 actifs) passe sous 5 ms sur le PC fixe, avec la même empreinte de 1 à 16 fils ; tous les essais de la phase 150 passent avec les mêmes seuils ; un bloc de 1 000 kg posé sur une pile de 5 caisses de 1 kg reste immobile 60 s, avec moins de 5 mm de pénétration ; 50 000 débris tombent et s'empilent sur la carte graphique en moins de 6 ms par image, détection comprise.

### [ ] Phase 175 — Réglage automatique par la mesure
- **Vague :** 5
- **Pourquoi :** les quatre préréglages sont les mêmes pour tous les jeux et choisis d'après le seul type de carte graphique (intégrée ou dédiée). Or SE sait déjà mesurer le temps de chaque passe et l'écart d'une image à une référence : il peut chercher seul où chaque milliseconde se voit le plus.
- **Livrables :** essai, sur les scènes du jeu et la machine présente, de chaque réglage de rendu ; mesure de son gain en temps et de sa perte à l'image, à l'arrêt et en mouvement ; choix de la meilleure image qui tient la cadence demandée ; résultat gardé par machine dans un fichier lisible, refait quand le jeu ou le pilote change ; explication en clair (« les ombres lointaines coûtaient 1,2 ms pour un écart invisible ») ; bouton chez le joueur, dans l'éditeur, et outil MCP « fais tourner mon jeu à 60 images par seconde ».
- **Validé si :** sur 5 scènes et sur les deux machines d'essai (RTX 5070 Ti et Radeon 780M), le réglage trouvé tient la cadence demandée quand un préréglage la tient, avec un écart à l'image « ultra » plus faible d'au moins 20 % que celui du meilleur préréglage qui la tient aussi ; la recherche dure moins de 2 minutes ; deux recherches de suite donnent la même cadence à 5 % près.

### [ ] Phase 176 — Sable, neige et boue en volume
- **Vague :** 5 (après la phase 174)
- **Livrables :** matière en grains calculée par la méthode des points matériels ([principes sur carte graphique](https://arxiv.org/pdf/2111.00699)) : le sable coule et s'entasse, la neige se tasse et se casse en blocs, la boue colle ; valeurs tirées des matériaux réels (phase 152) ; échange de forces avec les objets, roues et personnages ; loin du joueur, la matière au repos redevient du terrain creusé, sans perte de volume ; le serveur garde seulement la forme du sol, les grains sont dessinés chez chaque joueur. Outils MCP « mets une dune », « une pelle creuse un trou ».
- **Validé si :** un tas de sable versé s'arrête à l'angle de talus mesuré pour ce sable, à 2° près ; la masse est conservée à 0,1 % près après 60 s ; une voiture laisse des ornières et s'enlise dans la neige profonde, avec le même sol chez deux joueurs ; 200 000 grains en moins de 4 ms par image sur le PC fixe.

### [ ] Phase 177 — Créatures qui apprennent à marcher
- **Vague :** 5 (après la phase 174)
- **Livrables :** un corps dessiné ou décrit (« une araignée à six pattes, lourde devant ») devient un squelette articulé avec masses et muscles plausibles ; un cerveau `se_brain` apprend, par la simulation physique, à se tenir debout, avancer, tourner et se relever ; une fois figé, il réagit aux bosses, aux chocs et aux pentes sans animation enregistrée ; départ sur des allures déjà apprises pour des corps proches. Création, entraînement et essai par MCP et dans l'éditeur.
- **Validé si :** cinq corps différents (2, 4, 6 et 8 pattes, et un corps asymétrique), créés chacun d'une phrase par MCP, apprennent en moins de 10 minutes sur le PC fixe à parcourir 20 m de terrain bosselé sans tomber, dans au moins 9 essais sur 10 ; un choc latéral ne les fait pas tomber ou ils se relèvent ; 50 créatures figées coûtent moins de 1 ms de cerveau par tick, sur un fil.

# Feuille de route 3

*(Ouverte le 22 décembre 2026 à la demande du mainteneur. Elle rassemble ce qui viendra après les vagues ci-dessus. Rien ne démarre ici sans son accord ; les règles du début du document s'appliquent.)*

**Le but, pour toutes ses phases : le réalisme à la portée d'un débutant, dans un moteur fidèle et fiable.**

1. **Fidèle.** Les références (mesures, lois publiées, CSV, vidéos) disent ce que le résultat doit être. On s'en approche le plus possible, et l'écart qui reste est mesuré et écrit.
2. **Presque gratuit.** On cherche des techniques pour que cette fidélité ne coûte rien, ou vraiment peu : calculer finement là où cela se voit ou change le résultat, dormir ailleurs. On allège le calcul, jamais la loi. Les coûts maximaux des phases sont des plafonds, pas des objectifs.
3. **Sans réglage.** Un débutant pose l'objet ou le demande en une phrase, et le résultat est juste du premier coup. Les réglages existent pour qui les cherche.

Chaque phase porte donc trois critères : fidélité, coût maximal et débutant. Elle n'est cochée que si les trois sont tenus en même temps, avec les mêmes réglages.

## Bloc AO — Créer la nature

### [ ] Phase 178 — Créateur d'arbres
- **Vague :** feuille de route 3
- **Pourquoi :** un débutant ne peut pas demander un bel arbre à SE ; ceux de nos jeux de démonstration sont modélisés dans Blender.
- **Déjà là, à réutiliser :** `ScatterField` et Maille Sylve affichent des forêts d'un million d'arbres ; Semis (`se_proc`) et `se_populate` décident où planter ; `se_seasons` fait vivre huit arbres (chêne, hêtre, bouleau, érable, pin, épicéa, pommier, palmier), avec feuilles, fruits, sécheresse et incendies ; `se_building` a la coupe à la hache, la souche et la repousse (`tree_spawn`, `tree_chop` : chêne, pin, bouleau) ; `se_wind` donne le vent.
- **Ce qui manque :** les formes. `@sapin` et `@arbre` sont un tronc et quelques volumes simples ; `@feuillu` a de vraies branches, mais un seul arbre pour toute la forêt ; grandir ne change que la taille ; la neige n'est qu'une couleur sur le dessus des feuilles.
- **Livrables :**
  - arbre calculé par sa croissance, en Rust : les branches se disputent la lumière et la place ([colonisation de l'espace](https://www.academia.edu/25999351/Modeling_trees_with_a_space_colonization_algorithm)), leur épaisseur suit ce qu'elles portent ; proportions et port de chaque espèce tirés de mesures publiées, avec leur source ;
  - une phrase suffit, en français ou en anglais (« un vieux sapin enneigé », « un jeune bouleau penché par le vent ») : espèce, âge, saison, santé, neige, vent dominant, graine ; la même demande avec la même graine redonne le même arbre ;
  - écorce, feuilles et aiguilles en vraies matières (phases 152 et 172) ; neige en épaisseur, qui fait plier les branches et tombe quand on les secoue ;
  - famille de variantes de la même espèce ; versions simplifiées au loin fabriquées toutes seules, sans saut visible ; branches qui bougent selon leur épaisseur ;
  - coupe à l'endroit frappé, chute, tronc débité, souche et repousse, décidées par le serveur ;
  - une seule liste d'espèces pour la coupe, les saisons et l'affichage, à la place des deux d'aujourd'hui ;
  - plantation en nombre par `ScatterField` et Semis ; arbre gardé dans un fichier texte lisible, export `.glb` ; outils MCP, fonctions Luau et panneau de l'éditeur avec aperçu en direct.
- **Validé si :**
  - par MCP, « un vieux sapin enneigé » (espèce à ajouter), puis une phrase pour chacun des huit arbres de `se_seasons`, donnent chacune un arbre reconnaissable, vérifié par capture à 3 m, 30 m et 300 m ; hauteur et diamètre du tronc restent dans la fourchette publiée pour l'espèce et l'âge ;
  - **débutant :** un arbre demandé sans autre précision a un âge, une saison et une taille crédibles, bouge avec le vent et se coupe, sans rien régler ;
  - **coût :** un arbre détaillé est prêt en moins de 2 secondes sur le PC fixe, et la même graine donne le même fichier sous Windows et sous Linux ;
  - une forêt d'un million d'arbres, avec 4 espèces et 8 variantes chacune, tourne à au moins 90 % de la vitesse de la forêt d'aujourd'hui (`--example forest`), sur la même machine et dans la même séance ;
  - deux joueurs voient le même arbre coupé tomber au même endroit, puis la même repousse.

## Bloc AP — Physique vérifiée

### [ ] Phase 179 — Dix essais de physique de référence
- **Vague :** feuille de route 3
- **Pourquoi :** le banc de la phase 150 compare le moteur à des formules, surtout à l'arrivée. Le mainteneur a fourni dix essais complets, avec l'état de chaque objet à chaque image et une vidéo pour l'œil. Ils couvrent aussi ce que ce banc ne teste pas : l'air, l'eau, le roulement, les autres gravités et l'aile.
- **Référence :** [`docs/reference-physique/`](docs/reference-physique/README.md). Les CSV font foi ; les vidéos servent au contrôle visuel. Le README donne les paramètres, les tolérances et les limites.
- **Déjà là, à réutiliser :** le banc `se_physics::reference` et son outil MCP `physics_reference` (chute, rebond, pente) ; la traînée de `se_wind` ; Archimède, traînée et masse entraînée de `se_liquid` ; l'aile de `se_vehicle::flight`.
- **Livrables :** les dix essais rejoués par le vrai moteur, dans les tests et par MCP, comparés aux CSV image par image. Chaque essai rend la valeur mesurée, la valeur attendue, l'écart, la tolérance et l'instant du plus grand écart ; une scène par essai s'ouvre dans l'éditeur, avec la caméra de la vidéo pour comparer côte à côte.
- **À respecter :**
  - les paramètres de l'essai sont imposés pour lui seul (air à 1,225 kg/m³, coefficient de traînée fixe, courbe de portance). En jeu, le moteur garde ses propres lois : air à 1,204 kg/m³ et traînée d'une boule qui dépend de sa vitesse ;
  - la comparaison se fait aux sous-pas de 60 Hz, qui tombent sur les images des CSV, et non aux ticks de 20 Hz ;
  - aucun réglage du solveur ne change pour faire passer un essai si un seuil de la phase 150 en souffre ;
  - un écart qui vient d'une loi plus juste dans le moteur est expliqué et noté dans `docs/decisions.md`, jamais caché en élargissant la tolérance.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| 01 Chute de 6 m, vide | 1,106 s pour tous les objets | 1 image |
| 01 Chute de 6 m, air | bowling 1,11 s, ballon de plage 1,52 s (feuille : indicative) | 2 images |
| 02 Rebond depuis 2,5 m, restitution 0,88 / 0,78 / 0,35 / 0,15 | 1,94 / 1,52 / 0,31 / 0,06 m | 2 % |
| 03 Saut à 3 m/s | Lune 2,78 m, Mars 1,21 m, Terre 0,46 m, Jupiter 0,18 m | 2 % |
| 04 Poussée de 250 N pendant 0,6 s | 20 kg : 7,31 m ; 40 kg : 1,26 m ; 200 kg : immobile | 3 % |
| 05 Pente de 10°, 6 m | cube 2,65 s, boule 3,14 s, cylindre 3,25 s, anneau 3,75 s | 2 images |
| 06 Tir à 45°, 20 m/s | vide 40,8 m, acier 40,1 m, foot 29,1 m, plage 4,9 m | 2 % |
| 07 Impact sur 15 caisses | 1 kg : le mur tient ; 60 kg : il s'écroule | comportement, pas caisse par caisse |
| 08 Flottaison | part immergée au repos = densité de l'objet / densité de l'eau, 100 % au plus | 2 points, une fois l'objet calmé |
| 09 Décollage | vers 30 m/s | 1 m/s |
| 10 Décrochage | la portance chute au-delà de 16° d'incidence et l'avion perd de l'altitude | comportement |

  - les essais de la phase 150 passent toujours, avec leurs seuils ; si le solveur de la phase 174 existe, il passe les mêmes dix essais ;
  - **coût :** les lois ajoutées ou corrigées pour passer les dix essais allongent de moins de 2 % le calcul de la physique du banc de la phase 117 ; hors essai, les mesures ne coûtent rien ;
  - **débutant :** une balle, une caisse ou un avion posé avec ses réglages de départ se comporte comme dans les essais, sans choisir ni masse volumique, ni frottement, ni sous-pas ;
  - par MCP, « vérifie la physique du moteur » lance les dix essais et rend un tableau lisible ; une capture de chaque scène est comparée à la vidéo au même instant.

## Bloc AQ — Habiller son jeu

### [ ] Phase 180 — Écrans de chargement
- **Vague :** feuille de route 3
- **Pourquoi :** un créateur ne peut pas choisir ce que son joueur voit pendant une attente, et le joueur ne sait pas où elle en est.
- **Déjà là, à réutiliser :** au démarrage d'un jeu 3D, `Warmup` (`crates/client/src/warmup.rs`) crée le moteur, lit les modèles et compile les shaders de la scène sur d'autres fils, et mesure la durée de chaque étape ; les écrans `.seui` ont déjà un nœud `bar`, des thèmes et des transitions ; `assets/ui/loading.seui` donne une maquette ; `scene.load` change de scène.
- **Ce qui manque :** la barre du démarrage est un trait qui va et vient, sans pourcentage ni texte, et ne se personnalise pas ; elle ne sert ni aux jeux 2D ni au changement de scène ; `loading.seui` affiche des valeurs écrites à la main (« 71 % ») ; le téléchargement des assets n'écrit son état que dans la console.
- **Livrables :** un écran de chargement créé d'une phrase par MCP, ou en un clic dans l'éditeur, avec une barre qui suit le travail réel : téléchargement, modèles, textures, sons, shaders, scène et connexion au serveur.
  - **avancement vrai :** chaque étape compte ce qui est fait et ce qui reste (« 34 shaders sur 52 », « 18 Mo sur 26 »). La part de chaque étape vient des durées mesurées au lancement précédent sur cette machine, ou d'une moyenne la première fois. La barre ne recule jamais, et une étape sans total connu le dit au lieu d'inventer un pourcentage ;
  - **quand il s'affiche :** au lancement, au changement de scène, à l'entrée d'un serveur, ou à la demande d'un script. Le créateur ajoute ses propres étapes, comme la génération d'un monde, et choisit s'il faut tout attendre ou laisser le reste arriver pendant le jeu ;
  - **son allure :** modèles prêts (barre, anneau, étapes cochées, image plein écran avec astuces qui défilent), couleurs, logo, musique, transition ; durée d'affichage minimale en option, coupée par défaut ; bouton « Appuyer pour jouer » en option ;
  - **pour le créer :** outils MCP (créer, régler, prévisualiser, lire l'avancement et la durée de chaque étape), fonctions Luau et panneau de l'éditeur avec aperçu qui simule une attente lente, un échec ou une coupure ;
  - **si ça échoue :** message clair avec le fichier ou l'étape en cause, et un bouton pour réessayer ou revenir au menu ;
  - **partout :** jeux 2D et 3D, solo et en ligne, ordinateur, téléphone et navigateur ; textes traduits et lisibles par un lecteur d'écran.
- **Validé si :**
  - **débutant :** un jeu neuf, 2D ou 3D, a déjà un écran de chargement propre dont la barre est vraie, sans rien ajouter ;
  - par MCP, « ajoute un écran de chargement avec mon logo, une barre orange et des astuces » donne un écran qui marche au lancement et au changement de scène, vérifié par captures à trois moments de l'attente ;
  - sur un jeu 3D, un jeu 2D et un jeu en ligne qui télécharge ses assets, la barre ne recule jamais, n'atteint 100 % que quand le jeu est prêt, et reste à moins de 15 points du temps réellement écoulé à partir du deuxième lancement ;
  - pendant l'attente, l'écran reste animé, sans image de plus de 100 ms sur le PC fixe, et la fenêtre répond ;
  - **coût :** l'écran n'allonge pas le chargement de plus de 2 %, mesuré avec et sans lui dans la même séance ;
  - un modèle absent, un serveur injoignable et une coupure pendant le téléchargement affichent chacun leur message, et « Réessayer » repart sans relancer le jeu.

## Bloc AR — Corps en chair et en muscles

### [ ] Phase 181 — Chair, muscles et chutes de référence
- **Vague :** feuille de route 3
- **Pourquoi :** un personnage du moteur tombe déjà avec de vraies masses, mais sa peau suit les os comme une coque rigide : rien ne s'écrase au sol et aucun muscle ne se voit. Rien ne dit non plus si la force d'un choc est juste.
- **Référence :** [`docs/reference-corps-voiture/`](docs/reference-corps-voiture/README.md), sept chutes filmées avec la vitesse du bassin et la force au sol.
- **Déjà là, à réutiliser :** le ragdoll actif, l'anatomie, les limites des articulations, les réflexes de protection et le relevé (`crates/anim`, phase 127) ; les corps mous par éléments finis de `se_destruction` (phase 119) ; les personnages Figure (phase 77) ; les outils MCP `body_state`, `ragdoll_push` et `ragdoll_settings`.
- **Ce qui manque :** la chair entre l'os et la peau, les muscles visibles et leur tension, la force au sol dans les mesures, la réception roulée, et des chutes de référence rejouables.
- **Livrables :** un corps dont la chair s'écrase, ballotte et reprend sa forme au contact, avec des muscles qui se tendent vraiment, et sept chutes de référence rejouées par le moteur.
  - **chair :** elle se déforme là où le corps touche (cuisses, fesses, ventre, dos), garde son volume et s'amortit. Sa raideur et son épaisseur suivent la zone du corps et la corpulence du personnage ;
  - **muscles :** les grands groupes du corps, attachés aux os. Leur tension est celle que le ragdoll calcule, ils gonflent en se contractant et se relâchent quand le tonus tombe ;
  - **réception roulée :** le personnage plie les jambes, rentre la tête et roule quand sa vitesse et la place le permettent ;
  - **sept scènes prêtes :** trébuchement sur une poutre, poussée dans le dos, perte de tonus, escalier, chute à plat de 1,9 m, saut et réception roulée, roulade sur pente ;
  - **vues d'étude :** peau, muscles colorés selon leur tension, os et articulations colorées selon leur butée, carte de déformation en millimètres ; ralenti et vues côte à côte ;
  - **détail variable (socle de la phase 184) :** la chair n'est calculée finement que dans les zones qui touchent ou ballottent encore. Le contact réveille une zone et ses voisines, le repos la rendort ; ailleurs, elle suit l'os. La maille s'affine avec la taille du corps à l'écran, et le gonflement des muscles se fait au dessin ;
  - **pour le créer :** outils MCP (corpulence, fermeté, tonus, lancer une scène, lire la force au sol, la vitesse du bassin et la déformation), fonctions Luau et panneau de l'éditeur.
- **À respecter :**
  - calcul en direct dans le jeu, rien de précalculé. Le serveur décide de la chute ; la chair est de l'image, calculée par chaque client sans donnée de plus sur le réseau ;
  - la chair s'allège avec la distance et la qualité choisie, jusqu'à l'habillage actuel sur un téléphone, sans saut visible ;
  - les personnages existants marchent sans rien refaire ; un modèle importé reçoit une chair et des muscles estimés d'après son squelette et sa peau.
- **Validé si :**
  - les sept scènes, avec un corps de 80 kg, se déroulent comme sur la vidéo : mêmes parties du corps qui touchent, dans le même ordre, et même position finale à peu près ;
  - au repos, la force au sol vaut le poids à 2 % près ; à chaque choc, la somme de la force dans le temps égale la variation de quantité de mouvement à 5 % près ;
  - la vitesse maximale du bassin est à 15 % de celle de la vidéo et la force maximale à 30 % ; un écart plus grand est expliqué dans `docs/decisions.md` ;
  - la chair garde son volume à 3 % près, ne traverse ni les os ni le sol de plus de 5 mm, et revient à sa forme en moins d'une seconde ;
  - **coût :** sur le PC fixe, chair et muscles prennent moins de 2 ms par image pour dix personnages en chute vus de près, moins de 4 ms pour cent, et moins de 0,1 ms quand tous sont au repos ;
  - la déformation allégée reste à moins de 2 mm de la déformation complète pour un corps vu de près, et l'écart à l'écran sous un pixel de loin ;
  - **débutant :** un personnage neuf ou importé a sa chair, ses muscles et des chutes crédibles dès qu'il est posé, sans rien régler ;
  - par MCP, « fais tomber ce personnage dans l'escalier et montre ses muscles » donne la scène, les mesures et une capture ; en ligne, deux joueurs voient la même chute.

## Bloc AS — La voiture, dehors et dedans

### [ ] Phase 182 — Voiture comparée à une référence
- **Vague :** feuille de route 3
- **Pourquoi :** le banc des voitures vérifie l'arrêt et l'adhérence, mais pas ce que fait chaque roue. Une charge fausse sur un pneu ou une suspension trop raide passe inaperçue.
- **Référence :** [`docs/reference-corps-voiture/`](docs/reference-corps-voiture/README.md), séquences 02 à 05 et 11 ; fiche [`17_moteur.md`](docs/references-calculees/docs/17_moteur.md) pour l'accélération et la boîte.
- **Déjà là, à réutiliser :** la voiture réaliste (`crates/vehicle/src/real/`, phase 118) avec transfert de charge, pneus, braquage d'Ackermann, boîte et suspension ; l'outil MCP `vehicle_bench`, qui mesure déjà l'accélération, le freinage, le virage, la plongée et le roulis.
- **Ce qui manque :** la charge, le débattement et la dérive de chaque roue ne sortent pas du calcul ; aucun essai de braquage à l'arrêt, de changement de rapport ni de dos-d'âne ; aucune berline de référence.
- **Livrables :** la berline de la vidéo en préréglage et cinq essais mesurés roue par roue : accélération avec changements de rapport, freinage jusqu'à l'arrêt, braquage, virages à 54 km/h, dos-d'âne et obstacle sous une seule roue.
  - **mesures par roue :** charge, débattement, dérive, glissement, vitesse et angle, lisibles en jeu, dans `vehicle_status`, dans le banc et en Luau ;
  - **affichage :** flèches de charge sous les roues, axes de braquage qui se croisent au centre du virage, courbes dans l'éditeur, ralenti ;
  - **une scène par essai**, avec la caméra de la vidéo pour comparer côte à côte ;
  - **calcul là où il compte (socle de la phase 184) :** chaque roue choisit la finesse de ses sous-pas. Une roue qui tape une bosse, bloque ou glisse est calculée finement ; une roue qui roule droit l'est à grands pas. Une voiture garée ne coûte rien, et une voiture lointaine garde les mêmes lois avec moins de sous-pas.
- **À respecter :**
  - aucune loi n'est ajustée pour coller à un chiffre : seuls les réglages de cette berline changent (masse, ressorts, amortisseurs, pneus) ;
  - la somme des charges égale le poids sur sol plat, à tout instant où la caisse est stable ;
  - 1 287 kg résistent à l'accélération, pas 1 250 : les roues qui tournent comptent, et le moteur s'y ajoute quand l'embrayage est fermé. La fiche donne la formule et les réglages `RealCarParams` conseillés ;
  - la vitesse de passage des obstacles n'est pas connue : elle est cherchée une fois, puis notée avec l'essai.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Arrêt | 3 300 N par roue avant, 2 850 N par roue arrière | 3 % |
| Accélération, 1re / 2e / 3e | 0,52 / 0,31 / 0,20 g ; tangage de 1,5° en 1re | 10 % ; 0,3° |
| Régime | 3 550 tr/min à 32 km/h en 1re, 3 250 à 51 en 2e, 2 600 à 59 en 3e | 5 % |
| 0 à 100 km/h, depuis le premier mouvement | 8,0 s | 0,3 s |
| Passages de rapport | à 57, 97 et 141 km/h, 0,47 s sans couple | 3 % ; 0,05 s |
| Régime avant et après chaque passage | 6 385 à 3 724, 6 338 à 4 251, 6 319 à 4 495 tr/min | 5 % |
| Freinage | 1,00 g, plongée de 2,7°, un seul rebond à l'arrêt | 5 % ; 0,4° |
| Braquage | 34,4° et 26,2°, rayon de 4,5 m, un seul centre pour les quatre roues | 0,5° ; 0,1 m |
| Virage à 54 km/h | 0,81 g : roulis de 4,3°, dérive de 5,4° | 0,5° ; 1° |
| Charges au freinage et en virage | celles du tableau de référence | 15 % |
| Dos-d'âne | les roues avant dépassent deux fois leur charge, les roues arrière décollent | comportement |
| Roue qui roule | 2,01 m par tour sans glissement | 1 % |

  - **coût :** le calcul de cent voitures réalistes, dont vingt proches d'un joueur, prend au moins trois fois moins de temps qu'avant la phase, mesuré dans la même séance, avec moins de 1 % d'écart sur chaque ligne du tableau et la même empreinte de 1 à 16 fils ;
  - les essais des phases 118 et 166 passent toujours, et les autres voitures gardent leur comportement ;
  - **débutant :** la berline du catalogue, posée et conduite au clavier, tient ces valeurs sans rien régler ; les aides à la conduite de départ évitent le tête-à-queue et se coupent d'un bouton ;
  - par MCP, « compare cette voiture à la référence » rend le tableau, et une capture montre les charges de chaque roue.

### [ ] Phase 183 — Mécanique visible
- **Vague :** feuille de route 3
- **Pourquoi :** le moteur calcule le régime, le rapport, le son de chaque cylindre et la charge des roues, mais sous le capot il n'y a rien à voir. Un créateur ne peut pas faire un jeu de garage, une vue en transparence ou une panne que le joueur trouve de ses yeux.
- **Référence :** [`docs/reference-corps-voiture/`](docs/reference-corps-voiture/README.md), séquences 01 et 06 à 12 ; fiche [`17_moteur.md`](docs/references-calculees/docs/17_moteur.md), cycle complet d'un 4 cylindres de 2,0 L. Le niveau et le timbre de ses sons ne sont pas des cibles.
- **Déjà là, à réutiliser :** l'atelier de véhicules et ses pièces (phase 166) ; le son moteur calculé cylindre par cylindre (`crates/audio/src/motor/`) ; la boîte, l'embrayage et le différentiel de `crates/vehicle/src/real/` ; `se_heat` et `se_gas` pour l'échappement ; les capots et portes qui s'ouvrent et les dégâts (phase 118 et voitures déformables).
- **Ce qui manque :** pistons, bielles, vilebrequin, soupapes, cames, pignons, fourchettes, satellites, roulements et ligne d'échappement n'existent pas comme pièces ; le bloc ne bouge pas sur ses supports ; ni vue transparente, ni coupe, ni vue éclatée.
- **Livrables :** une voiture dont on ouvre le capot, qu'on voit en transparence ou en pièces détachées, et dont chaque pièce bouge selon le vrai calcul du véhicule.
  - **moteur :** de 1 à 12 cylindres, en ligne, en V ou à plat. Pistons, bielles, vilebrequin, soupapes, cames, distribution et accessoires se construisent d'après l'alésage, la course et l'ordre d'allumage ; les cames tournent à demi-vitesse et chaque cylindre montre son temps ;
  - **boîte :** arbres, pignons au bon nombre de dents, crabots, fourchettes et levier. Débrayer, passer le point mort et enclencher se voient, marche arrière comprise, et le chemin du couple s'éclaire ;
  - **différentiel, arbres et roulements :** couronne, satellites, cage et billes tournent aux bonnes vitesses ; un différentiel bloqué se voit aussi ;
  - **échappement :** une bouffée par combustion, dans l'ordre d'allumage, qui refroidit et se lisse jusqu'à la sortie ;
  - **vibrations :** le bloc tremble au ralenti, bascule sur ses silentblocs au coup de gaz et sursaute au démarrage ; l'échappement suit ;
  - **vues :** carrosserie transparente, coupe, vue éclatée animée, étiquettes traduites et ralenti des pièces tournantes, y compris moteur en marche ;
  - **pannes visibles :** courroie cassée, cylindre qui ne donne plus, silentbloc mort ou pignon abîmé changent l'image, le son et la conduite ensemble ;
  - **pour le créer :** outils MCP (choisir un moteur et une boîte, ouvrir une vue, démonter et remonter une pièce, lire l'état de chacune), fonctions Luau et atelier de l'éditeur ; un modèle Blender remplace une pièce par son nom.
- **À respecter :**
  - une seule source : image, son et conduite lisent le même angle de vilebrequin, le même rapport et les mêmes vitesses. Aucune animation à part ;
  - le serveur n'envoie que l'état du véhicule ; chaque client en déduit les pièces ;
  - la position de chaque pièce est une formule de l'angle du vilebrequin, du rapport et de la vitesse des roues : elle se calcule au dessin, sur la carte graphique, sans simulation de plus ;
  - une pièce cachée ou plus petite qu'un pixel n'est ni calculée ni dessinée ; capot fermé et sans vue ouverte, la mécanique ne coûte rien ;
  - à haut régime, les pièces rapides sont floutées selon leur vitesse, au lieu de sembler tourner à l'envers.
- **Validé si :**
  - sur le 4 cylindres de référence, l'allumage suit 1-3-4-2 tous les 180°, les cames sont à la moitié du vilebrequin à 0,1° près et la fréquence du son est celle des combustions à 1 % près ;
  - les dents donnent les rapports 3,50, 2,00, 1,37, 1,00 et 0,82 à 1 % près, et la vitesse des roues est celle du vilebrequin divisée par le rapport total, embrayage fermé ;
  - en virage, la moyenne des deux roues motrices égale la vitesse de la couronne ; en ligne droite, les satellites ne tournent pas sur leur axe ; cage et billes du roulement tournent à 0,41 et 2,75 fois le moyeu ;
  - le moteur de référence tient son ralenti à 861 tr/min à 20 près ; avec la pédale du CSV, ses coups de gaz montent à 3 540, 4 215 et 5 890 tr/min à 5 % près et il repasse sous 950 tr/min en 1,85, 2,03 et 2,48 s, à 0,5 s près ; pied levé, l'échappement est nettement plus discret qu'à pleine charge au même régime ;
  - au ralenti, le bloc bouge de moins de 0,3° ; au coup de gaz il bascule de 2,5 à 3°, et le retour au ralenti prend 1,5 à 2 s ;
  - **coût :** sur le PC fixe, la vue transparente avec toutes les pièces ajoute moins de 1,5 ms par image, dix capots ouverts moins de 2 ms, et cent voitures capot fermé coûtent autant qu'avant, à 2 % près ;
  - **débutant :** toute voiture du catalogue a un moteur visible qui correspond à son type dès qu'on ouvre le capot, sans rien assembler ;
  - par MCP, « montre le moteur de cette voiture en vue éclatée, puis passe la troisième au ralenti » donne la scène, vérifiée par captures ; en ligne, deux joueurs voient le même rapport et la même panne.

## Bloc AT — Simuler comme on dessine

### [ ] Phase 184 — Simulation à détail variable
- **Vague :** feuille de route 3 (avant les phases 181, 182, 183 et 185, qui s'en servent)
- **Pourquoi :** Maille ne dessine que les triangles qui se voient. La simulation, elle, calcule encore un objet proche en entier ou pas du tout : un détail invisible coûte autant qu'un détail au premier plan.
- **Déjà là, à réutiliser :** la fréquence de calcul par distance et le sommeil des corps (phase 99), la pyramide de profondeur et le tri des objets cachés (phases 91 à 93), le budget de temps par image et la baisse automatique de qualité (phase 94), Maille (phase 72).
- **Ce qui manque :** le détail se règle par objet entier et d'après la distance. Rien ne l'adapte à l'intérieur d'un objet, ni d'après l'erreur commise, et chaque système gère son budget dans son coin.
- **Livrables :** un socle commun qui répartit le calcul de la chair, des roues et des liquides là où il se voit ou change le résultat, comme Maille le fait pour les triangles.
  - **morceaux :** chaque système découpe son calcul en zones, du grossier au fin, qui se raffinent et se regroupent seules pendant le jeu ;
  - **erreur mesurée :** une zone s'affine quand l'erreur estimée dépasse un pixel à l'écran, ou un seuil physique (force, volume, vitesse) quand elle touche quelque chose, même hors de l'image ;
  - **temps local :** les zones agitées avancent à petits pas, les autres à grands pas, et elles se recalent ensemble à chaque tick ;
  - **passage d'un niveau à l'autre :** masse, volume et vitesse sont conservés et l'image fond de l'un à l'autre, sans saut ;
  - **un seul budget :** le créateur donne un temps par image, et le socle le partage là où l'erreur visible baisse le plus. Il anticipe une charge qui monte au lieu de la subir ;
  - **outils :** vue colorée du niveau de chaque zone, erreur et coût par système dans l'éditeur, par MCP et en Luau ; bouton « tout calculer » pour comparer à la référence.
- **À respecter :**
  - le serveur décide avec des seuils physiques seulement : ni la caméra d'un joueur ni la puissance d'une machine ne changent un résultat de jeu. Ce qui dépend de l'écran reste chez le client ;
  - calcul en direct, rien de précalculé ;
  - techniques à nous ou tirées d'articles publiés et cités, aucun code source repris d'un autre moteur.
- **Validé si :**
  - branché sur un premier système existant, les corps mous de la phase 119, il divise leur coût par trois au moins sur le PC fixe, avec moins de 1 % d'écart sur le volume et la position finale par rapport au calcul complet ;
  - **coût :** le socle lui-même prend moins de 0,2 ms par image pour 10 000 zones ; dans une scène qui réunit personnages, voitures, liquide, tissu et feu, toutes les simulations qui s'en servent tiennent ensemble en 4 ms par image, en « haute » 1080p sur le PC fixe ;
  - en approchant puis en reculant la caméra pendant 30 s, aucun saut visible d'une image à l'autre, et l'écart à l'image du calcul complet reste sous le seuil fixé par l'essai ;
  - quand la charge double d'un coup, le temps par image revient sous le budget en moins de 0,25 s, sans image de plus de deux fois le budget ;
  - deux clients de puissances différentes voient le même résultat de jeu, et le serveur donne la même empreinte de 1 à 16 fils ;
  - **débutant :** le socle est actif dans tout projet neuf et choisit seul son budget d'après la machine ; un créateur qui ne l'ouvre jamais garde un jeu fluide et juste ;
  - par MCP, « garde la physique sous 3 ms » règle le budget, et la réponse dit ce qui a été allégé et l'erreur que cela coûte.

### [ ] Phase 185 — Liquides à détail variable
- **Vague :** feuille de route 3 (après la phase 184)
- **Pourquoi :** l'écoulement réel est juste, mais cher : du miel et de l'eau versés ensemble prennent 8,4 à 9,1 ms par image en qualité haute sur le PC fixe (1280 × 720), et cinq liquides 11,6 à 13,4 ms. Il ne sert qu'aux petits volumes. Une rivière, un robinet et une cuve sont trois calculs séparés.
- **Référence :** le calcul complet actuel (`banc_ecoulement`) et ses lois vérifiées ; articles sur la [grille à octree avec surface adaptative](https://cs.uwaterloo.ca/~c2batty/papers/Ando2020/Ando2020.pdf) (Ando et Batty, 2020) et sur les [particules qui se divisent et fusionnent](https://history.siggraph.org/?p=102416) (Winchenbach et al., 2017). Une vidéo de référence du mainteneur est attendue : ses valeurs compléteront les critères de cette phase.
- **Déjà là, à réutiliser :** écoulement complet APIC sur grille creuse (`se_liquid::bulk`), nappe d'eau peu profonde en nombres entiers, dont les carreaux dorment (phase 161), cuves, vagues, valeurs réelles de plus de 60 liquides (phase 153).
- **Ce qui manque :** toutes les cellules d'un liquide versé ont la même taille, au cœur comme au bord ; quand la machine peine, tout devient grossier d'un coup ; un liquide ne passe pas de la nappe à l'écoulement complet quand il tombe, se brise ou entre dans un tuyau.
- **Livrables :** des liquides dont la finesse suit ce qui se voit, du filet de miel au lac, dans un seul calcul continu.
  - **fin au bord, gros au cœur :** petites cellules et petites particules à la surface, dans les filets, les gouttes et contre les objets ; grandes à l'intérieur. Les particules se divisent et fusionnent sans perdre ni masse ni élan ;
  - **un liquide, trois calculs :** nappe là où l'eau est calme et peu profonde, volume complet là où elle tombe, se brise ou heurte, gouttes là où elle éclate. Chaque zone change de calcul seule, dans les deux sens ;
  - **sommeil :** une flaque posée, un verre plein ou un tas de boue arrêté ne coûte presque rien et se réveille au contact ;
  - **surface à la taille du pixel :** la peau du liquide se construit seulement face à la caméra et à la finesse de l'écran ; rides et mousse plus petites passent dans la matière ;
  - **où ça se calcule :** la carte graphique quand elle a de la place, sinon les cœurs libres du processeur, avec le même résultat à l'œil ;
  - **pour le créer :** les outils MCP `liquid_*`, Luau et l'éditeur restent les mêmes. Le créateur verse un liquide, sans choisir de méthode.
- **À respecter :**
  - la viscosité, la tension de surface, le seuil d'écoulement et le refroidissement gardent leurs lois : on réduit le nombre de cellules, jamais la physique ;
  - le serveur garde les quantités et les niveaux, chaque client calcule le détail ; aucun gain de vitesse n'est pris sur la conservation ;
  - le sable, la neige et la boue en grains restent à la phase 176, qui peut se brancher sur le même socle.
- **Validé si :**
  - **coût :** sur le PC fixe, dans les réglages de la mesure actuelle, miel et eau ensemble passent sous 3 ms par image et cinq liquides sous 4,5 ms, sans calcul en retard ; vingt liquides posés coûtent moins de 0,3 ms ;
  - **justesse :** les essais de lois actuels (`bulk_laws`) passent avec les mêmes seuils ; débit, hauteur du tas et temps d'étalement restent à 3 % du calcul complet ;
  - la masse est conservée à 0,1 % près sur une heure, passages d'un calcul à l'autre compris ;
  - une scène suit l'eau d'un barrage à une cascade, une rivière, un seau puis un verre, sans couture visible, à 60 images par seconde en « haute » 1080p ;
  - l'image allégée, comparée côte à côte au calcul complet, garde la même forme de filet, de plis et d'éclaboussures ; captures et vidéo jointes ;
  - **débutant :** « verse du miel », « de l'eau » ou « de la lave » donne le bon écoulement du premier coup, sans régler viscosité, maille ni nombre de particules ;
  - par MCP, « verse du miel sur la table puis inonde la rue » donne la scène et son coût par image ; en ligne, deux joueurs voient les mêmes niveaux d'eau.

## Bloc AU — Comparer au réel

*Six sujets de [`docs/references-calculees/`](docs/references-calculees/README.md), à lire avant toute phase de ce bloc. Règles communes : la valeur publiée passe avant le CSV, et le CSV avant la vidéo ; ce que la fiche marque « ne pas viser » n'est jamais une cible ; aucun paramètre physique ne change pour cacher un écart, qui se note dans `docs/decisions.md` ; tout est calculé en direct dans le jeu. Chaque phase commence par ouvrir ses scènes, qui n'ont jamais tourné dans le moteur, et ajoute ses essais à l'outil MCP `physics_reference` ou, pour l'image, à `compare_with_reference`.*

### [ ] Phase 186 — Pièce de référence, jour et nuit
- **Vague :** feuille de route 3 (après la phase 121)
- **Pourquoi :** les scènes de la phase 149 comparent le moteur à son propre traceur. Une pièce calculée par un autre logiciel, en lux et en candelas, montre aussi les erreurs que les deux partageraient.
- **Référence :** fiche [`11_lumiere.md`](docs/references-calculees/docs/11_lumiere.md) : pièce de 4,50 × 3,60 × 2,50 m, une fenêtre, trois scènes cibles (`11a_jour_ciel_uniforme`, `11b_nuit_lampe1`, `11b_nuit_deux_lampes`).
- **Déjà là, à réutiliser :** traceur de référence et outil `compare_with_reference` (phase 149), lampes en lumens (phase 121), ciel vivant (phase 159).
- **Ce qui manque, d'après la fiche (à confirmer) :** l'image de référence garde le vignettage, qui donne à lui seul un FLIP de 0,107 à 0,146 ; la météo « clear » garde 15 % de nuages et ôte 4,4 % au soleil ; soleil et lampes n'ont pas la même échelle (29 412 cd/m² par unité contre 100), donc une lampe est 294 fois trop forte à côté du soleil ; l'exposition automatique ne remonte que d'un cran quand cette pièce en demande plus de cinq.
- **Livrables :** la même pièce, éclairée le jour par sa fenêtre et la nuit par ses lampes, rendue par le moteur et comparée en lux, en candelas et en image à un calcul indépendant.
  - **une seule échelle de lumière** pour le soleil, le ciel, les lampes et les écrans, sans que les projets existants changent d'allure ;
  - **luxmètre et luminancemètre** dans l'éditeur, par MCP et en Luau : viser un point donne son éclairement, la part directe et celle des rebonds ;
  - **ciel vraiment dégagé**, et exposition automatique qui s'adapte à une pièce sombre comme un œil ;
  - **comparaison propre :** tous les effets d'affichage coupés d'un seul réglage, carte des écarts par zone.
- **À respecter :**
  - les scènes à ciel physique et `11a_journee` servent à l'allure et aux bords de la tache de soleil, jamais à régler la lumière ;
  - on règle d'abord sur les 576 zones, le FLIP vient en dernier ; les zones blanches sont écartées.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Éclairement direct en 37 points | géométrie pure (`11_direct_geometrie.csv`) | 1 % |
| Feuille sur la table, jour | 1 756 lux, 429 cd/m² | 5 % |
| Feuille, nuit, une lampe puis deux | 189,7 puis 211,7 lux | 3 % |
| Part reçue après 1, 2, 4 et 8 rebonds, jour | 38, 65, 87 et 98 % | 1 point |
| 576 zones de l'image (`11_zones_32x18.csv`) | valeurs du CSV | 5 % en médiane, 10 % au pire |
| Bords de la tache de soleil | de z = 0,78 à −0,16 m | 2 cm |
| Image entière en « ultra » | photo de référence | FLIP de 0,05 |

  - **coût :** en « haute » 1080p sur le PC fixe, la pièce tient 60 images par seconde avec les 576 zones à 10 % en médiane ; la mesure d'un point ne coûte rien quand elle est fermée ;
  - **débutant :** une pièce neuve avec une fenêtre et une lampe du catalogue, choisie en watts ou en lumens, est bien exposée de jour comme de nuit, sans toucher à l'exposition ni aux rebonds ;
  - par MCP, « éclaire cette pièce comme en plein jour et donne-moi les lux sur la table » rend la valeur et une capture.

### [ ] Phase 187 — Choc de voiture comparé à de vrais essais
- **Vague :** feuille de route 3 (après les phases 182 et 184)
- **Pourquoi :** les voitures se plient déjà, mais rien ne dit si elles freinent, rebondissent et s'écrasent comme de vraies voitures.
- **Référence :** fiche [`12_choc.md`](docs/references-calculees/docs/12_choc.md). Seule la partie « Mesuré sur de vraies voitures » est une cible.
- **Déjà là, à réutiliser :** tôle qui se plie, pièces qui se décrochent, vitres et choc (`crates/vehicle/src/damage/`), voiture réaliste (phase 118).
- **Ce qui manque :** une force d'écrasement tirée d'essais réels, l'enregistrement du choc et la comparaison aux mesures.
- **Livrables :** trois chocs normalisés (mur à 50 km/h, poteau de face à 40, poteau de côté à 32) rejoués par le moteur, avec la force, le rebond et la tôle enfoncée de vraies voitures.
  - **force selon l'écrasement :** la structure résiste par tranches de profondeur, d'abord tendre puis plus dure quand le bloc moteur touche ; un poteau n'engage que la tôle qu'il rencontre ;
  - **presque aucun rebond :** l'énergie part dans la tôle ;
  - **la déformation reste où elle doit :** l'avant s'écrase, l'habitacle tient, l'arrière reste droit derrière le montant milieu ;
  - **boîte noire :** décélération, vitesse, force et enfoncement de chaque choc, lisibles en jeu, par MCP et en Luau, avec ralenti et courbes ;
  - **réglage par type de véhicule :** citadine, berline, utilitaire, à partir de la masse et de la longueur de l'avant.
- **À respecter :**
  - la voiture calculée des vidéos est trop molle (26,7 g contre 38 g mesurés) : ni ses courbes, ni son pli arrière, ni ses vitres latérales en miettes ne se copient ;
  - le poteau de face n'a aucun essai réel comparable : il se juge à l'œil ;
  - le serveur décide du choc et envoie les bosses ; chaque client construit la tôle.
- **Validé si :**

| Choc | Résultat attendu | Tolérance |
|---|---|---|
| Mur, 48 à 50 km/h, pic de décélération (CFC 60) | 38 g à 51 ms | 28 à 48 g ; 40 à 62 ms |
| Mur, durée de l'impulsion (CFC 18, 5 % du pic) | 98 ms | 83 à 113 ms |
| Mur, 50 km/h, variation de vitesse, rebond compris | 56,5 km/h | 10 % |
| Mur, rebond sur arrivée | 0,12 | 0,10 à 0,22 |
| Mur, 56 km/h, enfoncement en six points | 0,37, 0,47, 0,45, 0,44, 0,42 et 0,34 m (Ford Focus 2012) | 20 % |
| Mur, longueurs derrière le montant milieu | inchangées | 10 mm |
| Poteau de côté, porte à 221, 493, 594 et 895 mm du sol, puis en haut de la vitre | 305, 318, 330, 293 et 101 mm (Volkswagen Jetta 2012) | 20 % |
| Poteau de côté, pic au bas de caisse opposé | 17,5 g à 34 ms | 25 % |

  - l'énergie perdue par la voiture égale celle prise par la tôle, les pièces et le sol, à 5 % près ;
  - **coût :** un choc prend moins de 1 ms par tick sur un fil du PC fixe, un carambolage de vingt voitures moins de 4 ms, et une voiture intacte ne coûte rien de plus ;
  - **débutant :** une voiture du catalogue lancée contre un mur se plie et ralentit selon ces valeurs, sans rien régler ;
  - par MCP, « lance cette voiture contre un mur à 50 km/h » rend le tableau et une capture ; en ligne, deux joueurs voient les mêmes bosses.

### [ ] Phase 188 — Sable, neige et boue comparés aux mesures
- **Vague :** feuille de route 3 (après la phase 176, qui crée la matière)
- **Pourquoi :** la phase 176 vérifie l'angle d'un tas et la masse. Un pas, une roue et une coulée de boue demandent aussi des forces et des vitesses justes.
- **Référence :** fiche [`13_sable_neige_boue.md`](docs/references-calculees/docs/13_sable_neige_boue.md).
- **Déjà là, à réutiliser :** les grains de la phase 176, les matériaux réels (phase 152), l'écoulement épais de `se_liquid` pour comparer la boue.
- **Livrables :** un banc de trois matières (tas qui s'écroule, pas dans une couche de 10 cm, coulée sur une pente) qui compare les grains du moteur à des lois et à des mesures publiées.
  - **trois scènes prêtes :** trois cylindres lâchés ensemble, le pas d'une personne de 80 kg, une roue de 64 cm chargée de 3 300 N ;
  - **mesures :** hauteur, rayon, force du sol sur un objet, enfoncement et vitesse de surface, lisibles dans l'éditeur, par MCP et en Luau ;
  - **empreintes utiles au jeu :** la force que rend le sol freine le pied et la roue, selon la matière.
- **À respecter :**
  - le frottement du sable reste à 34° : il ne monte pas à 38 ou 42° pour rattraper la forme du tas ;
  - ne pas viser le tas à 30° du calcul, la boue des trois clips, ni l'enfoncement du pied et de la roue.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Couche de sable sur une pente | immobile à 33,5°, coule à 34,5° | comportement |
| Tas de sable | 34° | 2° |
| Cylindre de sable de 20 × 20 cm lâché | rayon de 29,3 cm (32,6 par la loi publiée), hauteur de 8,5 cm | 15 % ; 25 % |
| Cylindre de neige | tient debout, 20 cm | 5 % |
| Pas dans le sable, puis dans la neige : pic, creux, pic | 819, 580, 651 N ; 770, 582, 675 N | 15 %, avec la même jambe |
| Boue de 38 Pa et 2,1 Pa·s, pente de 10°, 5 cm | 0,845 m/s en surface | 5 % |
| Boue de 200 Pa et 15 Pa·s^0,35, pente de 15°, 7 cm | 0,754 m/s après 20 s | 10 % |
| Cylindre de boue de 10 cm, 200 Pa | s'affaisse de 40 % | 10 % |

  - la masse est conservée à 0,1 % près dans chaque essai ;
  - **coût :** le banc tient dans le budget de la phase 176, moins de 4 ms par image pour 200 000 grains ;
  - **débutant :** « mets du sable », « de la neige » ou « de la boue » donne une matière qui tient, coule et garde les empreintes comme la vraie, sans choisir de grandeur physique ;
  - par MCP, « fais marcher ce personnage dans la neige et donne la force du sol » rend les valeurs et une capture.

### [ ] Phase 189 — Tissu vivant, drapeaux et vêtements
- **Vague :** feuille de route 3 (après la phase 184)
- **Pourquoi :** un drapeau et un t-shirt bougent déjà, mais un coureur par temps calme ne sent pas l'air, et un personnage ne porte qu'un vêtement simulé.
- **Référence :** fiche [`14_tissu.md`](docs/references-calculees/docs/14_tissu.md) : drapeau de 1,5 × 1 m à 3, 7 et 14 m/s, t-shirt et short sur un coureur à 2,70 m/s. Ce sont des calculs sans mesure en face : ils donnent une allure et un ordre de grandeur, pas une vérité.
- **Déjà là, à réutiliser :** solveur `se_cloth` et sa version graphique, composants `Cloth` et `WindCloth`, vent réel (phase 158), personnages Figure (phase 77).
- **Ce qui manque :** l'air vu par le vêtement est coupé quand le vent du monde est nul ; le vent est lu en un seul point par tissu, donc le dos n'est pas à l'abri du corps ; d'après la fiche, raideur et pliage de `WindCloth` sont fixes, le corps se réduit à neuf capsules, et il n'y a ni frottement sur la peau, ni contact du tissu avec lui-même ou avec un autre vêtement.
- **Livrables :** des drapeaux et des vêtements qui suivent l'air, le corps et leur matière, avec plusieurs vêtements par personnage.
  - **air relatif :** la vitesse du tissu suffit à le pousser, même sans vent. Le vent se lit en plusieurs points, et le corps abrite ce qui est derrière lui ;
  - **matières :** jersey, toile, polyester, laine, cuir ou soie, avec masse, étirement et pliage réels, réglables ;
  - **contact :** le tissu suit la vraie forme du corps, frotte sur la peau, ne se traverse pas et se superpose (t-shirt sous une veste) ;
  - **détail variable (socle de la phase 184) :** calcul fin là où le tissu plie et se voit, vêtement collé au corps au loin, sommeil quand rien ne bouge ;
  - **pour le créer :** outils MCP (habiller, choisir la matière, régler le vent), fonctions Luau et panneau de l'éditeur avec aperçu en marche et en course.
- **À respecter :**
  - la force de l'air existe déjà : on la corrige, on n'en ajoute pas une seconde ;
  - ne pas viser la traînée, la tension ni les fréquences du drapeau, ses valeurs à 3 m/s, ni la force de l'air sur le vêtement ;
  - les mesures durent au moins deux minutes, car le mouvement est chaotique.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Drapeau à 7 m/s : hauteur et portée du bout | 0,43 m et 1,40 m | 0,35 à 0,48 m ; 0,05 m |
| Drapeau à 14 m/s : hauteur et portée du bout | 0,48 m et 1,41 m | 0,05 m |
| Débattement de côté à 7 et 14 m/s, avec les rafales de la fiche | 0,60 et 0,73 m | 30 % |
| Ourlet du dos en course | 88,6 cm de haut, 12,1 cm de va-et-vient deux fois par foulée | 2 cm |
| Ourlet de devant | 85,4 cm et 11,9 cm | 2 cm |
| Dos du t-shirt, écart moyen au corps | 3,3 cm, le ventre reste au contact | 1 cm |
| Passage à travers le corps | aucun | 2 mm |

  - un coureur par temps calme a le même vêtement qu'un personnage immobile dans un vent de 2,70 m/s, à 2 cm près ;
  - **coût :** sur le PC fixe, dix personnages habillés de deux vêtements vus de près prennent moins de 2 ms par image, cent moins de 4 ms, et un tissu au repos ne coûte rien ;
  - **débutant :** un vêtement ou un drapeau du catalogue tombe, flotte et suit le corps correctement dès qu'il est posé, sans choisir ni raideur ni maille ;
  - par MCP, « mets-lui un t-shirt ample et une veste, et fais-le courir » donne la scène, vérifiée par captures.

### [ ] Phase 190 — Marcher et courir comme une personne
- **Vague :** feuille de route 3 (après la phase 181)
- **Pourquoi :** les personnages marchent, tournent et montent des marches, mais rien ne compare leur vitesse, leurs appuis et leur poids au sol à ceux d'une vraie personne.
- **Référence :** fiche [`15_marche.md`](docs/references-calculees/docs/15_marche.md), mouvements captés d'une personne de 1,755 m et 80 kg.
- **Déjà là, à réutiliser :** Allure et ses transitions, pose des pieds (`foot_ik`), limites des articulations et équilibre (phases 125 à 127), créatures de la phase 177.
- **Ce qui manque :** une analyse de la marche réunie en un tableau ; d'après la fiche, la pose des pieds lit la direction et la hauteur de l'entité, ce qui gêne un virage et un escalier ; des mouvements captés dépassent les limites d'articulation du moteur (pied tourné de 12 à 44° alors que 0° est permis).
- **Livrables :** une marche, une course, un virage serré, un arrêt et un escalier jugés sur la vitesse, la cadence, les appuis, le glissement et la force au sol, pour tout personnage du moteur.
  - **analyse de la marche :** vitesse, cadence, foulée, part d'appui, angles, glissement et force au sol de n'importe quel personnage, animé ou physique, dans l'éditeur, par MCP et en Luau ;
  - **pieds justes :** posés sans glisser en virage, à l'arrêt, sur une pente et dans un escalier, montée et descente ;
  - **poids visible :** ralentir avant de tourner, se pencher, amortir la réception, s'arrêter en plusieurs pas ;
  - **limites d'articulation revues** avec des sources anatomiques, là où elles coupent un mouvement humain normal ;
  - **toutes les tailles :** foulée et cadence s'adaptent à la longueur des jambes, sans animation nouvelle.
- **À respecter :**
  - la gravité reste à 9,81 m/s², même si la capture en vol en donne moins ;
  - ne pas viser la force d'un seul pied au double appui, la place des pieds sur les marches, la cheville, le genou en appui ni le clip `repos` ;
  - le serveur décide du déplacement ; la réponse aux touches ne s'allonge pas, et le créateur choisit entre réaliste et nerveux.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Marche | 1,11 m/s, 102 pas par minute, foulée de 1,31 m | 3 % |
| Marche, appui et double appui | 63 % et 29 % du cycle | 5 points |
| Course | 2,75 m/s, 149 pas par minute, foulée de 2,26 m, appui de 31 % | 3 % ; 3 points |
| Course, pic de force au sol | 2,4 à 2,7 fois le poids | 0,3 |
| Course, temps en l'air | 0,15 à 0,16 s | 0,02 s |
| Genou en vol | 60 à 72° en marche, 90 à 106° en course | plage |
| Arrêt de course | de 2,64 à 0,2 m/s en 1,25 s et 1,60 m | 5 % |
| Virage de 91° | ralentit à 0,55 m/s, tourne à 200° par seconde au plus | 10 % |
| Escalier | 0,31 m/s en montée, 0,30 en descente ; réception à 1,57 fois le poids | 5 % ; 0,3 |
| Pied en appui, partout | ne glisse pas | 1 cm par appui |
| Force verticale moyenne sur un cycle régulier | le poids | 3 % |

  - **coût :** l'analyse fermée ne coûte rien ; la pose des pieds de cent personnages proches prend moins de 0,5 ms par image sur le PC fixe ;
  - **débutant :** un personnage neuf ou importé, de 1,20 à 2,10 m, marche, court, tourne et monte un escalier sans glisser, avec les seules touches du modèle de jeu ;
  - par MCP, « ce personnage marche-t-il bien ? » rend le tableau, ce qui cloche et une capture ; en ligne, les pieds des autres joueurs ne glissent pas non plus.

### [ ] Phase 191 — Feu comparé aux lois publiées
- **Vague :** feuille de route 3 (après la phase 184)
- **Pourquoi :** le moteur vérifie la chaleur dégagée et compare la hauteur de ses flammes à une loi, mais avec une autre définition de cette hauteur. La température, la vitesse et le battement de la flamme ne sont pas comparés aux mesures publiées.
- **Référence :** fiche [`16_feu.md`](docs/references-calculees/docs/16_feu.md) : feu de bois de 60 kW sur 0,40 m et feu de 300 kW sur 0,80 m, lois de Heskestad et de McCaffrey.
- **Déjà là, à réutiliser :** `SmokeFire` et son calcul de gaz (phase 123), `se_heat` (phase 154), vent (phase 158).
- **Ce qui manque :** la hauteur mesurée est celle qui contient 90 % de la chaleur, lue par tranches épaisses (0,5 m d'après la fiche) ; la loi, elle, donne la hauteur moyenne des flammes visibles. D'après la fiche, le vent d'un feu est le même à toutes les hauteurs.
- **Livrables :** un feu dont la hauteur, la chaleur, la vitesse et le battement suivent les lois publiées, du feu de camp au feu de 300 kW.
  - **mesure juste :** hauteur des flammes visibles, présentes une image sur deux, lue tous les 5 cm ; température et vitesse moyennes sur l'axe ; nombre de battements par seconde ;
  - **profils dans l'éditeur, par MCP et en Luau :** courbe du feu à côté de la loi ;
  - **vent selon la hauteur**, presque nul au ras du sol, et flamme qui se couche en conséquence ;
  - **détail variable (socle de la phase 184) :** maille fine dans la flamme, grosse dans la fumée ; un feu lointain garde sa hauteur, sa lumière et sa chaleur.
- **À respecter :**
  - ne pas viser les températures calculées au-dessus de 0,7 m (jusqu'à 56 % de trop), la suie, le rayonnement ni l'inclinaison sous le vent ;
  - la comparaison porte sur des moyennes d'au moins 30 s ;
  - la chaleur reste celle de `se_heat`, décidée par le serveur ; la flamme est de l'image.
- **Validé si :**

| Feu | Résultat attendu | Tolérance |
|---|---|---|
| 60 kW, hauteur | 0,80 m | 15 % |
| 60 kW, axe à 0,3 et 0,6 m | 873 et 591 °C | −30 à +40 % |
| 60 kW, axe à 0,9, 1,2 et 1,5 m | 401, 272 et 194 °C | 20 % |
| 60 kW, vitesse à 0,3, 0,6, 0,9, 1,2 et 1,5 m | 3,7, 4,3, 4,3, 4,1 et 3,8 m/s | 15 % |
| 60 kW, battement | 2,4 par seconde | 25 % |
| 300 kW, hauteur et battement | 1,49 m et 1,7 par seconde | 15 % ; 25 % |

  - **coût :** sur le PC fixe, un feu de camp proche prend moins de 1 ms par image et dix feux moins de 3 ms, avec les mêmes tolérances en « haute » ;
  - les essais des phases 123 et 154 passent toujours ;
  - **débutant :** un feu de camp, une torche ou un brasier du catalogue a la bonne hauteur, la bonne chaleur et la bonne lumière, sans régler ni puissance ni maille ;
  - par MCP, « allume un feu de camp et vérifie-le » rend le tableau et une capture, de jour et de nuit.

# Repères

## Jalons

| Jalon | Après la phase | Signification |
|---|---|---|
| Premier jeu public | 65 | Un vrai jeu en ligne |
| Technos maison | 85 | Nos équivalents libres des technologies AAA |
| Version 0.2 | 109 | Un débutant crée son premier jeu sans terminal |
| Socle solide | 110, 111, 114, 115, 120, 135, 149, 150, 152 | Un monde physique commun, des objets attachés, des scripts qui réagissent, un moteur qui survit aux plantages |
