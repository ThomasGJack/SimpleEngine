# ROADMAP — SimpleEngine

La ligne directrice du moteur : rendre chaque système de base plus stable, plus optimisé, plus fonctionnel et plus réaliste, et laisser tout le monde créer son jeu en le décrivant. Elle remplace l'ancienne feuille de route depuis le 21 décembre 2026, sur décision du mainteneur.

**Phases terminées** (entre 0 et 104) : [`docs/roadmap-archive.md`](docs/roadmap-archive.md).

**Une phase = une tâche.** Une phase est cochée `[x]` quand son critère est rempli, testé et commité ; elle reste ici jusqu'à la fin de sa vague, puis rejoint l'archive. Les numéros ne changent jamais. **Prochain numéro libre : 229**.

Légende : **Livrables** = ce qui doit exister. **Validé si** = test concret à réussir.

## Où on en est

*(Feuille de route 3. Résumé écrit par `python3 tools/roadmap/tableau.py`, à partir des cases de ce fichier et de `tools/roadmap/en-cours.toml` : ne pas le modifier à la main. Les mêmes phases en cartes : [tableau GitHub](https://github.com/users/ThomasGJack/projects/2).)*

<!-- avancement -->
| Étape | Terminé | En cours | À venir |
|---|:-:|:-:|:-:|
| A. Mesurer et partager le temps | 3 | 1 | 0 |
| B. Bases du réalisme | 6 | 1 | 0 |
| C. Matières, météo et voitures | 10 | 0 | 0 |
| D. Nature, gestes et machines | 15 | 0 | 0 |
| E. Petite IA qui allège le calcul | 1 | 0 | 0 |
| Aides pour les débutants | 9 | 0 | 0 |
| Créer en équipe | 5 | 0 | 0 |

**En cours**

| Phase | Ce qui reste |
|---|---|

**Codé, reste une mesure ou un essai**

| Phase | Ce qui reste |
|---|---|
| [109. Tutoriels et aide aux débutants](#--phase-109--tutoriels-et-aide-aux-débutants) | Un débutant doit suivre le tutoriel jusqu'à un petit jeu, sans aide. |
| [124. Image finale](#--phase-124--image-finale) | Vérifier la sortie HDR sur un vrai écran. |
| [129. Son en relief](#--phase-129--son-en-relief) | Une écoute à l'aveugle par une personne. |
| [147. Builds mobiles](#--phase-147--builds-mobiles) | Android est mesuré sur un vrai téléphone (30 FPS dépassés). Reste iOS, qui demande un Mac. |
| [165. Accessibilité complète](#--phase-165--accessibilité-complète) | Un essai par une personne non voyante, au lecteur d'écran. |
| [184. Simulation à détail variable](#--phase-184--simulation-à-détail-variable) | Mesurer une scène entière sur la carte graphique. |
| [185. Liquides à détail variable](#--phase-185--liquides-à-détail-variable) | Mesurer le miel, l'eau et la cascade en 1080p. |
<!-- /avancement -->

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
| Feuille de route 3 (en cours, lancée le 25 décembre 2026) | 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 188, 189, 190, 191, 192, 193, 194, 195, 196, 197, 198, 199, 200, 201, 202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214, 215, 216, 217, 218 |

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

### [x] Phase 121 — Lumières réalistes
- **Vague :** 3
- **Livrables :** projecteurs, panneaux et tubes lumineux, profils IES, intensités en lumens et en lux, compatibles avec Myriade, Lueur et Rayons ; correction des 13 défauts listés dans `docs/lumiere.md`, en commençant par la sonde de réflexion posée dans un objet (un métal reflète sa propre couleur ; test ignoré `metals_show_their_true_colour_in_high_quality`, à réactiver).
- **Validé si :** phares, néons et lampe torche ombrés dans la ville de nuit, 60 FPS en « moyen » sur le PC fixe ; en « ultra », écart moyen à l'image de référence sous 5 % sur toutes les scènes d'essai de la phase 149, sans reflet faux ni fuite de lumière visible.
- **État :** validé le 2026-12-25 sur la RTX 5070 Ti, 1080p. En « ultra », à l'arrêt, les neuf scènes sont sous 0,05 (0,045 au pire). Ville de nuit en « moyen » : 82 images par seconde, phares, néons et lampe torche ombrés. Chiffres dans `docs/lumiere.md`.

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

### [x] Phase 159 — Nuages et météo vivants
- **Vague :** 3 (après les phases 121 et 158)
- **Livrables :** plusieurs types de nuages (cumulus, stratus, cirrus, cumulonimbus) à leur altitude réelle, qui naissent, grossissent, se déforment et se dissipent, poussés par le vent de leur altitude (phase 158) ; météo locale qui se déplace sur la carte (averse visible au loin, front orageux) au lieu d'une météo unique partout ; ombres des nuages au sol, lumière diffusée dans le nuage, halo autour du soleil, arc-en-ciel ; éclairs qui illuminent le nuage et tonnerre retardé selon la distance ; pluie qui mouille les surfaces puis sèche ; état des nuages décidé au serveur ; coût du ciel traité par la phase 106 si le mainteneur la lance.
- **Validé si :** un cumulus se forme et se dissipe en accéléré sans saut visible ; un orage traverse la carte et arrose une ville avant l'autre, au même moment pour tous les clients ; le tonnerre arrive 3 s après un éclair situé à 1 km, à 0,2 s près ; l'éclairage d'un nuage reste sous 10 % d'écart avec l'image de référence (phase 149, étendue aux volumes) ; 60 FPS en « moyen » sur le PC fixe.
- **État :** validé le 2026-12-24. Rejoué par MCP seul (`crates/client/tests/ciel_mcp.rs`) : cumulus sans saut, orage qui arrose une ville puis l'autre, sol mouillé puis sec ; même ciel pour un joueur arrivé en retard (`crates/server/tests/environment.rs`) ; tonnerre à 1 km (`crates/audio/tests/thunder.rs`). Fluidité tenue sur le PC fixe le 2026-12-24 (RTX 5070 Ti, 1080p, « moyen ») : 426 images par seconde avec un orage au loin, 282 sous une averse au milieu d'un village ; l'abri de la pluie n'a pas de coût mesurable. L'image ralentissait pendant les éclairs, jusqu'à 37 ms : corrigé, 7,6 ms au plus. Éclairage des nuages : 3,6 à 7,7 % d'écart selon la vue, 6,1 % en moyenne, grâce à de vrais rayons suivis pendant le jeu (`docs/lumiere.md`, « Rebonds »). Ils sont actifs en « haut » et « ultra » ; ajoutés aux réglages « moyen », ils laissent 159 images par seconde sous l'averse. En « moyen » par défaut, l'estimation seule donne 8,1 à 11,7 % d'écart, pour un coût nul.
- **Reste :** une image de 53 à 62 ms environ 5 s après l'ouverture en « haut » et « ultra » ; ombre des nuages dans les rayons et Lueur (phase 121) ; terrain, herbe et modèles Maille mouillés aussi sous un toit (les objets, eux, y restent secs).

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

### [x] Phase 151 — Lumière optimisée à fond
- **Vague :** 4 (après les phases 121 et 149)
- **Livrables :** réemploi d'échantillons entre pixels et entre images (famille ReSTIR), échantillonnage guidé vers les lumières utiles, caches de lumière, débruitage qui garde les détails, calcul réservé aux zones qui changent ; chaque technique est réécrite pour SE à partir de publications et activable séparément pour mesurer son gain.
- **Validé si :** temps de calcul de la lumière divisé par 2 au moins par rapport à la fin de la phase 121, sur le PC fixe et en « ultra », avec un écart à l'image de référence qui n'augmente sur aucune scène d'essai ; ni scintillement ni traînée visible en mouvement.
- **État (2026-12-26) :** fait. Sur la RTX 5070 Ti en 1080p, la lumière est divisée par 2,0 (verre) à 4,8 (salle des lampes) dans les neuf scènes. Face à la même image de référence, l'écart baisse dans toutes les scènes éclairées, à l'arrêt et en mouvement ; face à la référence de l'époque, dehors, il montait de 0,003 à 0,004 (référence corrigée depuis). Aucune traînée, et le bord des objets reflétés reste lisse quand la caméra bouge. Au tout premier lancement, la carte met environ une minute à préparer l'ultra ; le jeu s'affiche en « haut » en attendant. Chiffres dans `docs/lumiere.md`.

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

### [x] Phase 142 — Endurance
- **Vague :** 4
- **Livrables :** test de 24 h, coupures provoquées de la base, du serveur et du réseau, rapport automatique.
- **Validé si :** 1000 bots pendant 24 h : mémoire stable, aucune perte d'inventaire, tick sous 50 ms.
- **Fait :** cochée par décision du mainteneur le 24 décembre 2026, avant la fin de l'essai de 24 h, sur un essai de 9 h (main `96e0e4a1`, 1 000 bots et 50 joueurs simulés, 35 coupures provoquées). Aucun objet perdu. Mémoire : 96 Mo au départ, 185 Mo après 1 h, 194 Mo après 9 h (369 Mo avec la 0.2.0), soit encore environ 1 Mo par heure. **Essai de 24 h** (main `e567e756`, serveur OVH, 24 au 25 décembre 2026, mêmes réglages) : réussi sur les quatre critères. Mémoire : 97 Mo au départ, 185 Mo après 1 h, 189 Mo après 4 h, 193 Mo après 9 h, 198 Mo après 16 h, 201 Mo après 24 h (maximum 201 Mo) : la montée ralentit, d'environ 0,6 Mo par heure après la mise en route à 0,3 Mo par heure sur les 8 dernières heures. 4 310 650 objets suivis, aucun perdu ; 1 727 735 ticks, aucun en retard, 6,3 ms en moyenne, 26 ms au pire ; 95 coupures provoquées, toutes rattrapées en 1,4 s au plus ; aucune erreur dans le journal.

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
- **Critère rempli (2026-12-26) :** Galaxy S22 (Exynos, Android 16), 3 minutes par jeu, sans plantage : Pong 59 FPS, Circuit 42 (minimum 34), Arène 53 (minimum 40), en qualité « bas ». Chargement 3D de 21 et 26 s, 1,2 Go au plus. Avec la 3D sur 720 lignes : Circuit 58 (minimum 54), Arène 58 (minimum 57).
- **Reste :** iOS (la phase reste ouverte pour lui), chauffe du téléphone (Circuit passe de 46 à 39 FPS en 3 minutes), format `.aab` de Google Play, client en ligne et mods sur téléphone.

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

### [x] Phase 173 — Lumière partagée entre pixels
- **Vague :** 5 (après la phase 151)
- **Pourquoi :** la phase 151 sait déjà réemployer les chemins de lumière d'un pixel à l'autre (`path_reuse`), mais des voisins qui partagent le même chemin ont le même grain et le débruitage ne sait plus l'effacer : l'option est coupée. Des travaux de 2026 s'attaquent à ce défaut et annoncent un calcul 2 à 3 fois plus rapide que leur version précédente ([ReSTIR PT Enhanced](https://research.nvidia.com/labs/rtr/publication/lin2026restirptenhanced/)).
- **Livrables :** repérage des chemins trop copiés entre voisins, pour casser le grain commun ; échange réciproque entre deux pixels, moitié moins cher ; lumière directe et rebonds dans les mêmes réservoirs ; en essai séparé, petit réseau entraîné pendant le jeu qui prédit quelles lampes sont visibles, pour les zones qui viennent d'apparaître ([Neural Visibility Cache](https://arxiv.org/pdf/2506.05930)). Chaque technique s'active seule, dans `ray_tracing` et par MCP.
- **Validé si :** sur le PC fixe, en « ultra » 1080p, le temps de la lumière est divisé par 1,5 au moins par rapport à la fin de la phase 151 dans `rue_mouillee_nuit`, `verre` et `exterieur_soleil` ; l'écart à l'image de référence n'augmente dans aucune scène d'essai, ni à l'arrêt ni en mouvement (`banc_ecart_lumiere`) ; `rue_mouillee_nuit` et `salle_lampes` passent sous 0,05.

### [x] Phase 174 — Solveur physique nouvelle génération
- **Vague :** 5
- **Pourquoi :** 20 000 corps dont 5 000 actifs coûtent 9,3 à 9,9 ms sur 16 fils, tout près de la limite de 10 ms, et un objet lourd posé sur des légers reste le cas difficile des solveurs par impulsions. La méthode [AVBD](https://graphics.cs.utah.edu/research/projects/avbd/) (SIGGRAPH 2025) traite contacts, articulations et corps souples dans un même calcul très parallèle ; ses auteurs mesurent 3,5 ms contre 14,1 ms pour un solveur par impulsions, sur 110 000 blocs et une RTX 4090, hors détection des contacts.
- **Livrables :** solveur maison en Rust branché sur la détection de contacts de `rapier`, au choix par monde à côté du solveur actuel ; version processeur multicœur et déterministe, qui fait foi sur le serveur ; version carte graphique pour les débris et objets de décor qui ne décident de rien ; rigides, articulations et corps souples ensemble ; réglage et comparaison des deux solveurs par MCP.
- **Validé si :** le banc `banc_physique` (20 000 corps dont 5 000 actifs) passe sous 5 ms sur le PC fixe, avec la même empreinte de 1 à 16 fils ; tous les essais de la phase 150 passent avec les mêmes seuils ; un bloc de 1 000 kg posé sur une pile de 5 caisses de 1 kg reste immobile 60 s, avec moins de 5 mm de pénétration ; 50 000 débris tombent et s'empilent sur la carte graphique en moins de 6 ms par image, détection comprise.

### [x] Phase 175 — Réglage automatique par la mesure
- **Vague :** 5
- **Pourquoi :** les quatre préréglages sont les mêmes pour tous les jeux et choisis d'après le seul type de carte graphique (intégrée ou dédiée). Or SE sait déjà mesurer le temps de chaque passe et l'écart d'une image à une référence : il peut chercher seul où chaque milliseconde se voit le plus.
- **Livrables :** essai, sur les scènes du jeu et la machine présente, de chaque réglage de rendu ; mesure de son gain en temps et de sa perte à l'image, à l'arrêt et en mouvement ; choix de la meilleure image qui tient la cadence demandée ; résultat gardé par machine dans un fichier lisible, refait quand le jeu ou le pilote change ; explication en clair (« les ombres lointaines coûtaient 1,2 ms pour un écart invisible ») ; bouton chez le joueur, dans l'éditeur, et outil MCP « fais tourner mon jeu à 60 images par seconde ».
- **Validé si :** sur 5 scènes et sur les deux machines d'essai (RTX 5070 Ti et Radeon 780M), le réglage trouvé tient la cadence demandée quand un préréglage la tient, avec un écart à l'image « ultra » plus faible d'au moins 20 % que celui du meilleur préréglage qui la tient aussi ; la recherche dure moins de 2 minutes ; deux recherches de suite donnent la même cadence à 5 % près.
- **État (2026-12-28) :** livré. Les critères sont remplis sur RTX 5070 Ti : cadence tenue 10 fois sur 10, recherche de moins de deux minutes, deux recherches à 5 % près, image au moins 20 % plus proche de l'ultra partout où l'ultra ne tient pas (20,3 % au plus juste). La Radeon 780M n'est pas vérifiée. Tableau dans `docs/decisions.md`.
- **Validée par décision du mainteneur le 28 décembre 2026, sans tous les essais :** Radeon 780M (PC portable) non essayée : le critère n'est prouvé que sur RTX 5070 Ti.

### [x] Phase 176 — Sable, neige et boue en volume
- **Vague :** 5 (après la phase 174)
- **Livrables :** matière en grains calculée par la méthode des points matériels ([principes sur carte graphique](https://arxiv.org/pdf/2111.00699)) : le sable coule et s'entasse, la neige se tasse et se casse en blocs, la boue colle ; valeurs tirées des matériaux réels (phase 152) ; échange de forces avec les objets, roues et personnages ; loin du joueur, la matière au repos redevient du terrain creusé, sans perte de volume ; le serveur garde seulement la forme du sol, les grains sont dessinés chez chaque joueur. Outils MCP « mets une dune », « une pelle creuse un trou ».
- **Validé si :** un tas de sable versé s'arrête à l'angle de talus mesuré pour ce sable, à 2° près ; la masse est conservée à 0,1 % près après 60 s ; une voiture laisse des ornières et s'enlise dans la neige profonde, avec le même sol chez deux joueurs ; 200 000 grains en moins de 4 ms par image sur le PC fixe.

### [x] Phase 177 — Créatures qui apprennent à marcher
- **Vague :** 5 (après la phase 174)
- **Livrables :** un corps dessiné ou décrit (« une araignée à six pattes, lourde devant ») devient un squelette articulé avec masses et muscles plausibles ; un cerveau `se_brain` apprend, par la simulation physique, à se tenir debout, avancer, tourner et se relever ; une fois figé, il réagit aux bosses, aux chocs et aux pentes sans animation enregistrée ; départ sur des allures déjà apprises pour des corps proches. Création, entraînement et essai par MCP et dans l'éditeur.
- **Validé si :** cinq corps différents (2, 4, 6 et 8 pattes, et un corps asymétrique), créés chacun d'une phrase par MCP, apprennent en moins de 10 minutes sur le PC fixe à parcourir 20 m de terrain bosselé sans tomber, dans au moins 9 essais sur 10 ; un choc latéral ne les fait pas tomber ou ils se relèvent ; 50 créatures figées coûtent moins de 1 ms de cerveau par tick, sur un fil.
- **Résultat :** sur le PC fixe, autruche, chien, insecte, araignée et chien à trois pattes apprennent en 5 min 14 s au plus, traversent 10 fois sur 10 et encaissent 10 chocs sur 10 ; 50 cerveaux prennent 0,19 ms par tick sur un fil (`banc_creatures`). Les cinq refaits par MCP, d'une phrase chacun, sont reçus au même examen (`crates/mcp/tests/creature_tools.rs`). Une créature à deux pattes tombée ne se relève pas encore.

# Feuille de route 3

*(Ouverte le 22 décembre 2026 à la demande du mainteneur. Elle rassemble ce qui viendra après les vagues ci-dessus. Le mainteneur a donné son accord le 25 décembre 2026 : elle est commencée, dans l'ordre conseillé à la fin de cette feuille de route. Les règles du début du document s'appliquent.)*

**Le but, pour toutes ses phases : le réalisme à la portée d'un débutant, dans un moteur fidèle et fiable.**

1. **Fidèle.** Les références (mesures, lois publiées, CSV, vidéos) disent ce que le résultat doit être. On s'en approche le plus possible, et l'écart qui reste est mesuré et écrit.
2. **Presque gratuit.** On cherche des techniques pour que cette fidélité ne coûte rien, ou vraiment peu : calculer finement là où cela se voit ou change le résultat, dormir ailleurs. On allège le calcul, jamais la loi. Les coûts maximaux des phases sont des plafonds, pas des objectifs.
3. **Sans réglage.** Un débutant pose l'objet ou le demande en une phrase, et le résultat est juste du premier coup. Les réglages existent pour qui les cherche.

Chaque phase porte donc trois critères : fidélité, coût maximal et débutant. Elle n'est cochée que si les trois sont tenus en même temps, avec les mêmes réglages.

**En cours depuis le 25 décembre 2026.** L'avancement est en haut de ce fichier, « Où on en est ».

**Par où commencer :** la phase 192 (tableau de fidélité), puis la 184 (détail variable et budget commun). L'ordre complet, les références à fournir et les idées pour la suite sont à la fin de cette feuille de route.

## Bloc AO — Créer la nature

### [x] Phase 178 — Créateur d'arbres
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

### [x] Phase 179 — Dix essais de physique de référence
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
- **État (2026-12-25) :** fait. Les dix essais passent à 60 et à 20 ticks par seconde (`se_trials`, outil MCP `physics_trials`) ; leurs scènes sont dans `demos/essais-physique`, cadrées comme les vidéos. Le vol d'un corps libre est maintenant exact, et le banc de la phase 117 ne ralentit pas (19,5 ms avant, 18,8 ms après). La feuille A4 dans l'air reste indicative. Choix et écarts : `docs/decisions.md`.

## Bloc AQ — Habiller son jeu

### [x] Phase 180 — Écrans de chargement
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
- **État (2026-12-25) :** fait. Mesuré sur le PC fixe (RTX 5070 Ti, Dernier Virage, 1600 x 900, qualité haute) : l'écran allonge l'attente de 0,7 % au plus ; pire image 98 ms quand tous les shaders se recompilent, 25 ms quand le pilote les a gardés ; barre à 9 points près au plus sur cinq lancements de suite, lents (25,7 s) et rapides (2,8 s) mêlés, sans jamais reculer. Jeu en ligne qui télécharge ses assets : 4,4 points près, mesuré en conteneur, comme les trois échecs et « Réessayer ». Sur le PC fixe, un petit jeu 2D (Pong) est prêt 50 ms après l'ouverture de sa fenêtre : la barre n'a pas le temps de s'y lire. Pas essayé : un téléphone, et la 3D WebGPU dans un navigateur (seule la vue simplifiée l'a été).

## Bloc AR — Corps en chair et en muscles

### [x] Phase 181 — Chair, muscles et chutes de référence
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
- **Résultat :** sur le PC fixe (RTX 5070 Ti, 1080p, qualité haute), la chair et les muscles prennent au plus 0,3 ms de processeur et 0,05 ms de carte graphique par image pour dix corps en chute, 2,1 et 0,3 ms pour cent. Au repos, cent corps demandent 0,04 à 0,08 ms de processeur, et leurs ombres ne sont plus redessinées. Les écarts à la vidéo sont dans `docs/decisions.md`.

## Bloc AS — La voiture, dehors et dedans

### [x] Phase 182 — Voiture comparée à une référence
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

### [x] Phase 183 — Mécanique visible
- **Vague :** feuille de route 3
- **Pourquoi :** le moteur calcule le régime, le rapport, le son de chaque cylindre et la charge des roues, mais sous le capot il n'y a rien à voir. Un créateur ne peut pas faire un jeu de garage, une vue en transparence ou une panne que le joueur trouve de ses yeux.
- **Référence :** [`docs/reference-corps-voiture/`](docs/reference-corps-voiture/README.md), séquences 01 et 06 à 12 ; fiche [`17_moteur.md`](docs/references-calculees/docs/17_moteur.md), cycle complet d'un 4 cylindres de 2,0 L. Le niveau et le timbre de ses sons ne sont pas des cibles.
- **Déjà là, à réutiliser :** l'atelier de véhicules et ses pièces (phase 166) ; le son moteur calculé cylindre par cylindre (`crates/audio/src/motor/`) ; la boîte, l'embrayage et le différentiel de `crates/vehicle/src/real/` ; `se_heat` et `se_gas` pour l'échappement ; les capots et portes qui s'ouvrent et les dégâts (phase 118 et voitures déformables).
- **Ce qui manque :** pistons, bielles, vilebrequin, soupapes, cames, pignons, fourchettes, satellites, roulements et ligne d'échappement n'existent pas comme pièces ; le bloc ne bouge pas sur ses supports ; ni coupe, ni vue éclatée. La vue transparente existe (`vehicle_equip`, `cutaway`), mais coûte 8,5 ms par image sur la RTX 5070 Ti au dos-d'âne, contre 0,26 ms opaque : chaque couche de tôle est éclairée en entier.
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
- **Vague :** feuille de route 3 (après la phase 192 ; avant les phases 181, 182, 183 et 185, qui s'en servent)
- **Pourquoi :** Maille ne dessine que les triangles qui se voient. La simulation, elle, calcule encore un objet proche en entier ou pas du tout : un détail invisible coûte autant qu'un détail au premier plan.
- **Déjà là, à réutiliser :** la fréquence de calcul par distance et le sommeil des corps (phase 99), la pyramide de profondeur et le tri des objets cachés (phases 91 à 93), le budget de temps par image et la baisse automatique de qualité (phase 94), Maille (phase 72).
- **Ce qui manque :** le détail se règle par objet entier et d'après la distance. Rien ne l'adapte à l'intérieur d'un objet, ni d'après l'erreur commise, et chaque système gère son budget dans son coin.
- **Livrables :** un socle commun qui répartit le calcul de la chair, des roues et des liquides là où il se voit ou change le résultat, comme Maille le fait pour les triangles.
  - **morceaux :** chaque système découpe son calcul en zones, du grossier au fin, qui se raffinent et se regroupent seules pendant le jeu ;
  - **erreur mesurée :** une zone s'affine quand l'erreur estimée dépasse un pixel à l'écran, ou un seuil physique (force, volume, vitesse) quand elle touche quelque chose, même hors de l'image ;
  - **temps local :** les zones agitées avancent à petits pas, les autres à grands pas, et elles se recalent ensemble à chaque tick ;
  - **passage d'un niveau à l'autre :** masse, volume et vitesse sont conservés et l'image fond de l'un à l'autre, sans saut ;
  - **un seul budget :** le créateur donne un temps par image, et le socle le partage là où l'erreur visible baisse le plus. Il anticipe une charge qui monte au lieu de la subir ;
  - **budget commun à tout le moteur :** image, physique, animation, son, scripts et mini IA annoncent leur coût et ce qu'ils peuvent alléger. Le moteur répartit seul les millisecondes entre eux, en gardant d'abord ce que le joueur regarde et touche ; il relie les budgets séparés d'aujourd'hui (image de la phase 94, scripts de la 102, destruction de la 119) et sert de cadence au réglage de la phase 175 ;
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
  - **budget commun :** dans une ville avec foule, voitures, pluie et incendie, chaque système chargé tour à tour au double ne fait pas perdre plus de 5 % de la cadence ; la fidélité ne baisse que là où le tableau de la phase 192 garde sa ligne dans la tolérance, et l'erreur rendue en échange est affichée ;
  - deux clients de puissances différentes voient le même résultat de jeu, et le serveur donne la même empreinte de 1 à 16 fils ;
  - **débutant :** le socle est actif dans tout projet neuf et choisit seul son budget d'après la machine ; un créateur qui ne l'ouvre jamais garde un jeu fluide et juste ;
  - par MCP, « garde la physique sous 3 ms » règle le budget, et la réponse dit ce qui a été allégé et l'erreur que cela coûte.

### [ ] Phase 185 — Liquides à détail variable
- **État (2 janvier 2027) :** codée, mesurée quatorze fois sur le PC fixe, pas encore validée. Fait et testé : grosses particules au cœur, pression par niveaux, finesse selon l'écran, sommeil, nappe qui tombe en volume puis redevient nappe sans couture, liquides versés par MCP sans réglage avec leur coût, eau suivie du barrage à la chute, au seau puis au verre (masse et niveaux), masse conservée à 0,0007 % près sur une heure et 180 passages. Le 25 décembre, sur le PC fixe, miel et eau en ultra (1280 × 720) prenaient 9,0 ms par image, contre 13,5 à 13,8 avant la phase. Le 30 décembre, bilan complet (`banc_ecoulement --check 3`), temps ajouté par image : miel et eau 1,15 ms (limite 3), cinq liquides 1,77 ms (4,5), vingt posés 1,40 ms (0,3, manqué), cascade en 1080p à 9,22 ms par image, sans image en retard après la première seconde. L'eau de la cascade ralentit de 2 %, celle des cinq liquides de 5 %. Les vingt posés dorment tous ; il reste leur dessin (0,56 ms), le verre autour d'eux (0,26 ms net), l'attente du processeur (0,35 ms), l'envoi à la carte (0,2 ms) et le tick (0,14 ms). Le 31 décembre, trois lancements alternés avec l'ancien code donnent 0,98 à 1,60 ms ajoutées : la limite de 0,3 reste manquée. Depuis, une flaque arrêtée garde sa couleur d'une image à l'autre, sans écart visible : le 1er janvier 2027, les vingt posées ajoutent 0,70 ms au lieu de 1,21 caméra fixe, et 1,28 au lieu de 1,41 caméra en mouvement. La carte graphique n'y est plus que pour 0,16 ms ; le reste est le processeur. Presque toute l'eau de ces bacs était alors cachée sous leur fond ; ce défaut corrigé, elles ajoutent 1,04 ms au lieu de 1,72 caméra fixe (hors passages où la carte a ralenti d'elle-même), et miel et eau en ultra 1,49 ms (limite 3). Le 2 janvier 2027, caméra fixe, leur dessin tombe de 0,337 à 0,042 ms et elles ajoutent 0,51 ms au lieu de 1,05 : il reste surtout du travail du processeur, et la limite de 0,3 est encore manquée. Reste aussi : un léger pointillé d'un pixel là où la nappe rejoint la chute (le trait sombre juste dessous est la pierre mouillée du bord, de la même teinte que le pied des murs mouillés, avant que la lame ne s'en écarte) ; côte à côte avec le calcul complet en vidéo ; la même scène vue à l'écran jusqu'au verre ; grandes chutes (phase 197) ; valeurs de la vidéo de référence. La peau se construit tout autour du liquide, pas seulement face à la caméra, et le calcul reste sur le processeur, dans ses propres fils.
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

### [x] Phase 186 — Pièce de référence, jour et nuit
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

### [x] Phase 187 — Choc de voiture comparé à de vrais essais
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

### [x] Phase 188 — Sable, neige et boue comparés aux mesures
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

### [x] Phase 189 — Tissu vivant, drapeaux et vêtements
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
- **État (2026-12-26) :** fait. Les 13 lignes « tissu » du tableau de fidélité sont dans leurs tolérances. Sur le PC fixe (RTX 5070 Ti, 1080p), carte graphique, dix personnages en course 1,96 à 1,99 ms sur quatre passes, cent 1,84 ms, dix ou cent au repos 0 ms. Restent, notés dans `docs/decisions.md` : la marge des dix est mince (les pires images montent à 2,5 ms) ; cent personnages mettent 40 à 48 s à se poser, quatre à la fois, pour environ 1,35 ms pendant ce temps ; sur trente-deux courses décalées, une ou deux gardent un sommet à 3 mm dans la peau ; la peau dépasse du short de plus de 2 mm sur 0,2 cm² par image en course, 1,5 cm² au pire ; dans le vent, l'ourlet du t-shirt reste pris au poignet dans 2 courses sur 32, et le bas du t-shirt se chiffonne par moments près d'une main ; quelques points du short percent encore le t-shirt en course.

### [x] Phase 190 — Marcher et courir comme une personne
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
- **État (2026-12-25) :** fait. Le composant `Stride` marche, court, tourne, s'arrête et prend les escaliers dans les tolérances du tableau, à douze moments du pas et de 1,20 à 2,10 m ; `gait_check` (MCP) rend le tableau, ce qui cloche et l'image. Sur le PC fixe (Ryzen 7 9800X3D), les pieds de cent personnages proches prennent 0,06 ms par image. Limites : à 6 m/s, un pied peut glisser de 2,5 cm, et de plus à l'instant où un jeu nerveux change de direction d'un coup ; un modèle Mixamo qui se relève d'une chute physique n'est pas encore retourné.

### [x] Phase 191 — Feu comparé aux lois publiées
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
- **État (2026-12-28) :** fait. Coût mesuré deux fois sur le PC fixe (RTX 5070 Ti, 1080p, « haute », calcul du gaz compris) : un feu de camp à 3 m prend 0,95 ms par image, dix feux 2,6 ms. En « haute », les feux de 60 et 300 kW tiennent tous les nombres du tableau, comme le feu de camp de 100 kW : hauteur à 5 % près, vitesse à 14 %, battement à 22 %. La torche et le brasier ont la bonne hauteur à 6 % près. `fire_check` (MCP), le bouton « Comparer aux vrais feux » et `heat.fire_profile` (Luau) rendent la courbe et le tableau. Limites : la torche bat un tiers trop lentement et le brasier un tiers trop vite ; en « moyenne », l'air chaud au-dessus de la flamme est trop chaud de 31 % au plus ; en « ultra », il monte 17 % trop lentement à 1,50 m ; la fumée d'un feu lointain monte jusqu'à 40 % trop vite ; avec du verre ou des étincelles dans l'image, un feu coûte plus cher (non mesuré) ; en « ultra », un feu proche ajoute 2,8 ms et dix feux 4,4.

## Bloc AV — Juger et compléter le réalisme

*Règles communes aux phases 192 à 218 : chaque nombre attendu porte sa source ; quand aucune mesure publiée n'a été confirmée, la phase le dit et commence par en trouver une. Les coûts en millisecondes et les tolérances sont des choix de départ, pas des mesures. Un jeu de données n'entre dans le dépôt qu'après vérification de sa licence ; sinon, on garde le lien.*

### [x] Phase 192 — Tableau de fidélité
- **Vague :** feuille de route 3 (la première : avant toutes les autres phases de réalisme)
- **Pourquoi :** les références arrivent en nombre et chaque système a son propre banc. Rien ne dit d'un coup d'œil où le moteur est fidèle, où il s'écarte, ni si une optimisation d'hier vient d'abîmer le réalisme.
- **Référence :** toutes celles du dépôt ([`reference-physique`](docs/reference-physique/README.md), [`reference-corps-voiture`](docs/reference-corps-voiture/README.md), [`references-calculees`](docs/references-calculees/README.md)), puis celles des phases suivantes.
- **Déjà là, à réutiliser :** `physics_reference` (lois et essais), `compare_with_reference` (image temps réel contre tracé de chemins), `vehicle_bench`, `world_sound_check`, `check_engine_sound`, `audio_space_check`, `perf_check` et ses mesures gardées par machine, `golden_check`, les bancs `banc_ecart_lumiere`, `banc_ecoulement` et `bulk_laws`.
- **Ce qui manque :** ces outils sont séparés, avec chacun son format. Aucun ne met l'écart et le coût sur la même ligne, et aucun ne garde l'historique des écarts.
- **Livrables :** une seule commande qui compare le moteur à toutes les références et donne, pour chacune, l'écart et le coût.
  - **une ligne par essai :** valeur attendue et sa source, valeur mesurée, écart, tolérance, coût en millisecondes, évolution depuis la version précédente ; « pas encore branché » tant qu'une phase n'est pas faite ;
  - **alerte :** une ligne passe au rouge quand un écart sort de sa tolérance ou grandit nettement, avec le commit qui l'a changé ; une optimisation qui abîme la fidélité se voit donc avant d'entrer ;
  - **réglages identiques :** fidélité et coût se mesurent avec les mêmes réglages, pour chaque préréglage de qualité ;
  - **mode court** pour le travail de tous les jours, **mode complet** avant une version ;
  - **ajouter une référence :** un petit fichier texte (valeur, unité, source, tolérance, scène) suffit, sans code ;
  - **où la lire :** commande, outil MCP, panneau de l'éditeur et page de la documentation produite par la commande.
- **À respecter :** le tableau mesure, il ne règle rien ; une tolérance ne s'élargit qu'avec une raison écrite dans `docs/decisions.md` ; les mesures de temps se comparent sur la même machine seulement.
- **Références que le mainteneur peut fournir :** celles listées en fin de feuille de route.
- **Validé si :**
  - les bancs cités plus haut et les dix essais de la phase 179 déjà rejouables apparaissent dans un seul tableau, avec les mêmes valeurs que lancés un par un ;
  - trois défauts introduits exprès (frottement faux, lampe trop forte, son décalé) passent chacun au rouge sur la bonne ligne, et aucune autre ligne ne change ;
  - deux lancements de suite, sans changement, donnent les mêmes écarts ;
  - **coût :** le mode court dure moins de 3 minutes sur le PC fixe ; le tableau n'ajoute rien au temps d'image d'un jeu ;
  - **débutant :** le panneau dit en une phrase par sujet « fidèle », « proche » ou « à revoir », avec une image ou une courbe ; aucun réglage n'est demandé ;
  - par MCP, « est-ce que mon moteur est toujours fidèle ? » rend le tableau, les lignes rouges et leur cause probable.
- **État (2026-12-25) :** fait. Sur le PC fixe (RTX 5070 Ti, 1920 × 1080), 251 mesures sur 252 sont dans leur tolérance ; la page est dans [`docs/fidelite.md`](docs/fidelite.md).
  - **Durée :** 85 s en mode court, 19 min en mode complet. Le premier lancement sur une machine, ou après un changement de scène ou du tracé de référence, calcule les images de référence et dure 15 min. Le tableau ne tourne que sur demande : rien n'est ajouté à un jeu.
  - **Deux lancements de suite :** mêmes verdicts. Un seul écart bouge de plus de 1 % d'un lancement à l'autre : la scène du miroir (0,0204 ou 0,0208 pour une limite de 0,05), cause non trouvée.
  - **Défauts volontaires :** frottement, lampe et son rougissent leurs lignes, avec la bonne cause ; aucune autre ligne ne change d'état.
  - **Ligne rouge :** la pièce à fenêtre, caméra immobile, dépasse sa tolérance de 0,28 % (0,0501 pour 0,05). Elle reste rouge jusqu'à ce que la lumière soit corrigée (phases 121 et 151).
  - **Pas encore branché :** 64 références, qui attendent leur phase (181 à 183, 187 à 189, 191…).

### [x] Phase 193 — Peau, yeux et cheveux de référence
- **Vague :** feuille de route 3 (après les phases 192 et 186)
- **Pourquoi :** c'est sur un visage que l'œil voit le faux en premier. La peau du moteur reçoit une lumière adoucie par une formule simple, la même pour toute matière translucide.
- **Référence :**
  - peau : coefficients mesurés par [Jensen et al. (2001)](https://formaurbis.stanford.edu/papers/bssrdf/bssrdf.pdf) et moyenne de [149 visages mesurés](https://www.merl.com/publications/docs/TR2006-071.pdf) (Weyrich et al., 2006) ;
  - cheveux : fibres mesurées par [Marschner et al. (2003)](https://graphics.stanford.edu/papers/hair/) ;
  - pupille : formule de [Watson et Yellott](https://humansystems.arc.nasa.gov/publications/watson_formula_pupilsize.pdf).
- **Déjà là, à réutiliser :** personnages Figure (phase 77) avec peau, cheveux, yeux et dents, mèches et niveaux de détail ; matières translucides ; image de référence et `compare_with_reference` (phase 149).
- **Ce qui manque :** aucune fonction dédiée à la diffusion dans la peau, au reflet double d'une fibre de cheveu ni à la réfraction de la cornée n'a été trouvée dans le rendu : le nom « refraction » existe dans les niveaux de détail de Figure, rien de propre à l'œil ne le dessine. La pupille ne réagit pas à la lumière.
- **Livrables :** une peau, des yeux et des cheveux dont la lumière suit les mesures, du gros plan à la foule.
  - **peau :** la lumière entre, se diffuse plus loin dans le rouge que dans le bleu et ressort ; oreilles et narines qui s'éclairent à contre-jour ; pores, film gras et sueur ; teint calculé depuis la mélanine et le sang ;
  - **yeux :** cornée bombée qui dévie l'iris, reflet net, ombre des paupières, bord humide, pupille qui suit la lumière ;
  - **cheveux :** premier reflet blanc et second reflet coloré, lumière qui traverse les mèches claires, ombre des cheveux entre eux et sur le front ;
  - **détail variable (socle de la phase 184) :** calcul complet en gros plan, version moyenne à quelques mètres, simple couleur au loin, sans saut visible ;
  - **la même loi dans l'image de référence** (phase 149), pour mesurer l'écart du temps réel.
- **À respecter :** toutes les couleurs de peau sont jugées avec le même soin ; aucune photo de personne n'entre dans le dépôt sans son accord écrit.
- **Références que le mainteneur peut fournir :** photos d'un visage volontaire de face, de profil et à contre-jour, avec une charte grise dans l'image et la lampe notée ; gros plan d'un œil dans le noir puis au soleil ; une mèche éclairée par une seule lampe.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Peau claire et peau plus foncée de Jensen, réflexion diffuse R, V, B | 0,63, 0,44, 0,34 et 0,44, 0,22, 0,13 | 10 % |
| Distance de diffusion moyenne (inverse de σtr de Weyrich) | 1,82, 1,02 et 0,65 mm en R, V, B | 15 % |
| Reflet principal d'un cheveu | décalé de 5 à 10° vers la racine, large de 5 à 10° | dans la fourchette |
| Second reflet | teinté, décalé de l'autre côté de 1,5 fois le premier, deux fois plus large | 20 % |
| Pupille à 1, 100 et 1 000 cd/m² (champ de 100 degrés carrés, deux yeux) | 6,8, 4,4 et 3,3 mm | 0,3 mm |

  - l'écart entre temps réel et image de référence reste sous 5 % sur un visage de trois teints, au soleil, à l'ombre et à la lampe ;
  - **coût :** sur le PC fixe, en « haute » 1080p, un visage en gros plan coûte moins de 0,8 ms de plus qu'aujourd'hui, et cinquante personnages à plus de 10 m moins de 0,3 ms ;
  - **débutant :** un personnage créé d'une phrase a cette peau, ces yeux et ces cheveux sans rien régler, y compris les personnages déjà créés ;
  - par MCP, « fais son portrait à contre-jour et compare-le à la référence » rend la capture et le tableau.
- **État (2026-12-26) :** fait. Les 28 lignes du sujet « visage » du tableau de fidélité sont dans leur tolérance ; l'écart avec l'image de référence va de 2,2 à 4,8 % selon le teint et la lumière, contre-jour compris (le plus serré : peau foncée à la lampe, 4,79 pour 5). RTX 5070 Ti, « haute » 1080p, médiane de trois passages : un visage en gros plan coûte 0,46 ms de plus qu'avant la phase, cinquante personnages à plus de 10 m 0,21 ms de moins. `character_portrait` (MCP) rend la capture et le tableau. Limites : les écarts sont mesurés sur des têtes sans cheveux ; sur l'essai le plus dur, des cheveux blancs à contre-jour sur une peau foncée, il atteint 23 %. La foule prend 0,9 ms de plus au processeur. Il reste des fentes claires au bord des cheveux longs, et ils traversent l'épaule.

### [x] Phase 194 — Pluie, orages et surfaces mouillées de référence
- **Vague :** feuille de route 3 (après les phases 184 et 192)
- **Pourquoi :** le moteur a déjà ses averses, ses orages, ses flaques et son eau qui sèche. Presque rien n'est comparé à des mesures : taille et vitesse des gouttes, assombrissement d'un sol mouillé, temps de séchage, rythme des éclairs. *(Cette phase réunit la pluie de référence et l'idée « orages » : la phase 159 a déjà les éclairs et le tonnerre retardé.)*
- **Référence :**
  - gouttes : répartition de [Marshall et Palmer (1948)](https://en.wikipedia.org/wiki/Raindrop_size_distribution), vitesse de chute de Gunn et Kinzer (1949), reprise dans ce [tableau](https://par.nsf.gov/servlets/purl/10533483) ;
  - sol mouillé : albédos d'Ångström cités par [Lekner et Dorf (1988)](https://www.wgtn.ac.nz/scps/staff/pdf/darkerwhenwet.pdf) ;
  - aquaplanage : [relation de Horne](https://ntrs.nasa.gov/citations/19640000612) (NASA, 1963) ;
  - éclairs : [caractéristiques mesurées](https://www.osti.gov/servlets/purl/1124903) des éclairs qui touchent le sol.
- **Déjà là, à réutiliser :** `se_sky` (averses locales, éclairs tirés de l'état du ciel, tonnerre calculé, rafale qui sort de l'averse) ; film d'eau de 0,5 mm et évaporation de Penman (`wet.rs`) ; matières mouillées ; abri sous un toit (`cover.rs`) ; ruissellement (phase 161) ; adhérence qui suit la pluie du lieu et aquaplanage selon la pression (`se_vehicle`).
- **Ce qui manque :** gouttes de tailles et de vitesses mesurées ; flaques placées par le relief et non par un motif ; trace sèche derrière une roue ; gerbe d'eau des pneus ; coulures sur les vitres et les murs ; un éclair n'est pas découpé en plusieurs décharges ; comparaison de tout cela à des mesures.
- **Livrables :** une pluie, des orages et des surfaces mouillées qui suivent les mesures, de la première goutte à la route sèche.
  - **gouttes :** tailles et vitesses selon l'intensité en mm/h, inclinées par le vent, impacts et ronds dans l'eau ;
  - **sol :** il s'assombrit selon sa matière, l'eau rejoint les creux, la route sèche par les bords et par les passages de roues ;
  - **vitres et murs :** coulures, buée, essuie-glaces ;
  - **orage :** plusieurs décharges par éclair, lumière qui tremble, tonnerre selon la distance, rafale qui précède la pluie ;
  - **véhicules :** hauteur d'eau, sculpture et pression décident ensemble de l'adhérence ; gerbe et brouillard derrière les roues ;
  - **coût maîtrisé :** gouttes proches dessinées, pluie lointaine en voile, film d'eau calculé seulement là où il change.
- **Références que le mainteneur peut fournir :** vidéo d'une route qui se mouille puis sèche, plan fixe, avec l'heure, la température et une règle dans une flaque ; gerbe d'eau d'une voiture à vitesse connue ; un orage filmé avec le son, sans coupe.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Nombre de gouttes par taille à 1, 10 et 50 mm/h | 8 000 e^(−ΛD) par m³ et par mm, Λ = 4,1 R^−0,21 | 15 % |
| Chute d'une goutte de 1 à 1,2 mm, puis de 1,8 à 2 mm | 4,0 à 4,6 m/s ; 6,1 à 6,5 m/s | 5 % |
| Albédo du sable, sec puis mouillé | 0,182 puis 0,091 | 15 % |
| Albédo du terreau noir, sec puis mouillé | 0,141 puis 0,084 | 15 % |
| Aquaplanage à 2,3 bar | environ 96 km/h (relation de Horne) | 5 % |
| Éclair au sol négatif, valeurs médianes | 3 à 5 décharges, 60 ms d'écart, 200 ms en tout, 30 kA | 20 % |
| Tonnerre à 1 km | 3 s après l'éclair | 0,2 s |

  - l'eau tombée, coulée, évaporée et restante s'équilibre à 1 % près sur une averse d'une heure ;
  - le temps de séchage suit le calcul de Penman pour trois météos ; une mesure publiée avec ses conditions, ou la vidéo du mainteneur, sert de contrôle ;
  - **coût :** averse, sol mouillé, flaques et gerbes prennent moins de 1 ms par image de plus que le temps sec, en « haute » 1080p sur le PC fixe ;
  - **débutant :** « fais pleuvoir » ou le bouton orage donne la scène entière, du premier bruit au séchage, sans régler ni taille de goutte ni rugosité ;
  - par MCP, « fais tomber 10 mm/h pendant dix minutes sur cette route puis laisse sécher » rend le tableau, une vidéo courte et l'adhérence mesurée ; deux joueurs voient les mêmes flaques et les mêmes éclairs.
- **Fait (31 décembre 2026) :** sur la RTX 5070 Ti, en « haute » 1080p, l'averse entière (20 mm/h, flaques et gerbes de six voitures) coûte 0,78 à 0,83 ms de plus que le temps sec, pour moins de 1 ms ; elle en coûtait 3,26 le 28 décembre. Les autres critères sont mesurés depuis le 25 décembre (`docs/decisions.md`, « Pluie, orages et surfaces mouillées »). Aucune vidéo de contrôle du séchage n'a été fournie : il suit le calcul de Penman.

### [x] Phase 195 — Sons de référence
- **Vague :** feuille de route 3 (après la phase 192)
- **Pourquoi :** les sons d'impact, de pas et de moteur sont calculés d'après la matière, et vérifiés par des formules seulement. Aucun n'a été comparé à un vrai enregistrement.
- **Référence :**
  - impacts : [RealImpact (2023)](https://arxiv.org/abs/2306.09944), 150 000 enregistrements de 50 objets réels frappés en 5 points, avec la force du marteau et 600 places de micro ; licence des données à vérifier avant tout usage ;
  - pas : [étude d'un plancher en bois](https://acta-acustica.edpsciences.org/10.1051/aacus/2021033) (Acta Acustica, 2021), qui mesure la force des pas et leurs sons graves, sous 100 Hz ;
  - moteurs : aucun enregistrement libre avec régime et distance connus n'est retenu à ce jour.
- **Déjà là, à réutiliser :** `crates/audio/src/contact/` (vibration de l'objet selon matière, forme et force), pas selon le sol, `se_audio::motor` et `check_engine_sound`, acoustique et son en relief (phase 129), `world_sound_check`.
- **Ce qui manque :** une comparaison avec des enregistrements ; la façon dont un objet tenu, posé ou plein amortit son propre son ; la semelle et le poids dans le bruit des pas.
- **Livrables :** des impacts, des pas et des moteurs jugés contre de vrais enregistrements, avec la même force, la même distance et le même lieu.
  - **comparateur :** notes principales, durée de chaque note, niveau, enveloppe et attaque, avec lecture alternée du vrai et du calculé ;
  - **corrections :** amortissement par matière et par appui, bruit de choc court, rayonnement selon la direction ;
  - **pas :** talon puis pointe, semelle, poids, vitesse, sol creux ou plein ;
  - **moteurs :** régime et charge imposés, spectre comparé rapport par rapport ;
  - **test à l'aveugle** simple, à lancer dans l'éditeur : « lequel est le vrai ? ».
- **À respecter :** les enregistrements servent à juger et à régler des lois, jamais à être joués à la place du calcul.
- **Références que le mainteneur peut fournir :** au téléphone, sans traitement du son : un verre, une planche, une clé et une balle lâchés de 50 cm sur du carrelage puis du bois, le micro à 1 m, avec un mètre visible ; dix pas sur cinq sols ; une voiture à l'arrêt à 1 000, 2 000 et 3 000 tr/min, compteur filmé.
- **Validé si :**
  - sur dix objets jamais utilisés pour régler, les trois notes les plus fortes sont à 5 % près et leur durée à 25 % près ; la distance spectrale est plus faible qu'avec le calcul d'aujourd'hui sur au moins huit objets ;
  - à force double, le niveau monte comme sur l'enregistrement, à 2 dB près ;
  - le même objet frappé puis écouté de près et de loin garde le bon écart de niveau, à 2 dB près ;
  - au test à l'aveugle, dix paires tirées au hasard, le vrai n'est pas reconnu plus de 7 fois sur 10 par le mainteneur ;
  - **coût :** cent sons de contact en même temps prennent moins de 1 ms d'un cœur par bloc de 10 ms de son, sur le PC fixe ;
  - **débutant :** un objet posé dans la scène avec sa matière a le bon son sans fichier audio à chercher ;
  - par MCP, « compare le bruit de ce verre à la référence » rend l'écart, les deux spectres et les deux sons.
- **État (25 décembre 2026) :** tout est codé, sauf la preuve par de vrais enregistrements. RealImpact ne porte pas de licence sur ses données : rien n'en a été repris. Le calcul est jugé contre six objets mesurés en laboratoire, dont quatre n'ont pas réglé le calcul (`docs/decisions.md`). Reste à faire : dix objets enregistrés, un moteur à régime connu, l'essai à l'aveugle, et la durée des notes, encore trop longue pour un verre à pied et une plaque pendue. Coût tenu sur le PC fixe : 0,95 ms au pire.
- **Validée par décision du mainteneur le 28 décembre 2026, sans tous les essais :** non vérifiés : dix objets réels enregistrés, un moteur à régime connu et l'essai à l'aveugle. Défaut connu, toujours là : la durée des notes sort de la limite de 25 % pour trois objets de laboratoire (verre à pied 50 %, plaque pendue 132 %, duralumin tenu par des élastiques 356 %).

## Bloc AW — Nature vérifiée

### [x] Phase 196 — Mer, houle et rouleaux
- **Vague :** feuille de route 3 (après les phases 184 et 185)
- **État (2026-12-27) :** faite. Spectres, vitesse des vagues, déferlement et trois relevés d'une vraie bouée dans les tolérances. Sur le PC fixe (RTX 5070 Ti), en qualité haute et en 1080p, la mer jusqu'à l'horizon coûte 0,93 ms par image (limite 1), la plage 0,65 ms (limite 2) et cent bateaux 0,137 ms par tick (limite 0,2). Limites : le premier plan du large garde un léger grain, l'eau peu profonde est un peu laiteuse, et les coûts en moyenne et en ultra ne sont pas mesurés.
- **Pourquoi :** la mer du moteur est la somme de quatre trains de vagues aux longueurs fixes, et leur hauteur se règle à la main. Une vraie mer mélange des centaines de vagues, dont la taille dépend du vent, et se brise sur la plage.
- **Référence :** [spectres de Pierson-Moskowitz et JONSWAP](https://wikiwaves.org/Ocean-Wave_Spectra) ; [indice de déferlement](https://marinespecies.org/traits/wiki/Breaker_index) de Battjes (1974) ; [nombre d'Iribarren](https://en.wikipedia.org/wiki/Iribarren_number) pour la forme du rouleau ; [bouées NDBC](https://www.ndbc.noaa.gov/faq/wave.shtml), qui publient leurs spectres mesurés.
- **Déjà là, à réutiliser :** `Waves`, la même houle pour l'image et les coques (phase 161) ; sillages de Kelvin (168) ; vent réel (158) ; couleur de l'eau selon l'épaisseur (153) ; nappe d'eau peu profonde qui se brise sur le rivage (161).
- **Ce qui manque :** une houle qui naît du vent, de sa durée et de la place qu'il a eue ; l'écume qui reste ; le passage de la houle du large au rouleau ; l'eau qui monte et se retire sur le sable.
- **Livrables :** une mer dont les vagues naissent du vent et finissent en rouleaux sur la plage, la même pour l'image, les bateaux et les nageurs.
  - **large :** spectre directionnel complet, houle lointaine ajoutée à la mer du vent, sans motif qui se répète à l'œil ;
  - **côte :** vagues qui ralentissent, se redressent, tournent autour des caps et déferlent selon la pente ;
  - **écume, embruns et mousse** là où l'eau se brise, puis qui s'effacent ; sable mouillé ;
  - **corps :** bateaux, objets et nageurs lisent la même hauteur et le même courant que l'image ;
  - **détail variable (socle de la phase 184) :** grandes vagues partout, petites vagues près de la caméra, volume d'eau seulement dans le rouleau.
- **À respecter :** le serveur garde la houle, calculée depuis l'heure et le vent, sans envoyer la surface ; le détail d'écume reste chez le client.
- **Références que le mainteneur peut fournir :** une vidéo de plage en plan fixe avec un repère de taille connue, et une vue du large par vent connu.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Hauteur significative à 10, 15 et 20 m/s de vent établi | 2,2, 5,0 et 9,0 m | 10 % |
| Période du pic aux mêmes vents | 7,5, 11,2 et 15,0 s | 10 % |
| Vitesse d'une vague selon sa longueur et la profondeur | relation de dispersion | 2 % |
| Hauteur sur profondeur au déferlement | 1,06 + 0,14 ln ξ (Battjes) | 20 % |
| Forme du rouleau | glissant sous ξ₀ = 0,5, plongeant de 0,5 à 3,3, gonflant au-delà | la bonne forme |

  - le spectre relevé par une bouée virtuelle suit celui d'une bouée réelle, choisie avec son vent, à 20 % près sur la hauteur significative ;
  - **coût :** mer entière jusqu'à l'horizon sous 1 ms par image, plage avec rouleaux sous 2 ms, en « haute » 1080p sur le PC fixe ; 100 bateaux lisent la houle en moins de 0,2 ms par tick ;
  - **débutant :** « une plage avec du vent » donne une mer juste ; seul le vent change la mer, sans régler de hauteur de vague ;
  - par MCP, « mets une tempête et vérifie la mer » rend le tableau et une capture ; deux joueurs voient la même vague au même instant.

### [x] Phase 197 — Rivières et érosion vérifiées
- **Vague :** feuille de route 3 (après les phases 185 et 192)
- **Fait (27 décembre 2026) :** une phrase donne montagne, sources, cascades, méandres et delta ; méandres, courbure, loi de Hack et bilan de matière dans les tolérances (tableau de fidélité) ; berge emportée vue pareille par deux joueurs, à 5 mm près ; outils MCP et captures. Mesuré sur le PC fixe en « haute » 1080p : une rivière de 1 km en crue prend 0,44 ms par tick et 0,93 ms par image, une rivière calme 0,60 ms par image, mille ans passent en 2,8 s. La loi de Hack est tenue par les montagnes basses (300 m, 0,52) ; les hautes suivent les vraies Écrins (0,39 à 0,46), hors de la fourchette de 0,50 à 0,57. Non fait : le tri des galets par taille.
- **Pourquoi :** l'eau du moteur creuse, transporte et dépose déjà (phase 161), mais une rivière dessinée reste une courbe creusée dans le sol, et rien ne vérifie ni ses méandres ni ses dépôts.
- **Référence :** méandres de [Leopold et Wolman (1960)](https://bpb-us-e1.wpmucdn.com/blogs.uoregon.edu/dist/5/10896/files/2015/04/Leopold_Wolman_1960-1wypmnk.pdf), sur 50 rivières ; [forme des bassins](https://pmc.ncbi.nlm.nih.gov/articles/PMC6141598) (loi de Hack), sur plusieurs dizaines de milliers de bassins.
- **Déjà là, à réutiliser :** `flow::silt`, `flow::erode` et leurs sols ; `TerrainWear` ; érosion à la création du terrain ; rivières par courbes (phase 26) ; crues, fonte des neiges.
- **Ce qui manque :** une rivière qui choisit son lit et se déplace ; berges qui cèdent ; galets triés par taille ; temps long accéléré ; végétation, navigation et véhicules qui lisent le terrain creusé (reste noté en phase 161).
- **Livrables :** des rivières qui trouvent leur lit, creusent l'extérieur des virages et déposent à l'intérieur, en jeu comme à la création du terrain.
  - **création :** une phrase donne un réseau complet, des sources à la mer, avec cascades, méandres et delta ;
  - **temps long :** « avance de mille ans » transforme la vallée en quelques secondes, avec le même calcul que le jeu, à pas plus grands ;
  - **en jeu :** crue qui emporte une berge, gué qui se déplace, eau trouble après l'orage ;
  - **tout suit :** plantes, chemins des personnages, roues et collisions lisent le sol d'aujourd'hui.
- **Références que le mainteneur peut fournir :** vidéo d'un filet d'eau versé en haut d'un tas de sable humide, avec une règle et le débit (temps pour remplir un litre).
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Longueur d'un méandre selon la largeur du lit | 10,9 fois la largeur environ | 30 % |
| Longueur d'un méandre selon le rayon du virage | 4,7 fois le rayon environ | 30 % |
| Rayon sur largeur, valeur médiane | 2,7 (deux rivières sur trois entre 1,5 et 4,3) | dans la fourchette |
| Longueur du cours d'eau selon la surface du bassin | exposant de 0,50 à 0,57 | dans la fourchette |

  - la matière creusée est retrouvée en dépôt ou en suspension à 1 % près ;
  - **coût :** une rivière de 1 km en crue prend moins de 1 ms par image et 0,5 ms par tick sur le PC fixe ; une rivière stable ne coûte que son dessin ; mille ans de vallée de 2 km en moins de 20 s ;
  - **débutant :** « une rivière qui descend de la montagne à la mer » coule dans le bon sens et a un lit crédible sans placer de point ;
  - par MCP, la même phrase puis « fais une crue » rendent la scène, les mesures et deux captures ; deux joueurs voient la même berge emportée.

### [x] Phase 198 — Roches et terrains d'une phrase
- **Vague :** feuille de route 3 (après la phase 197)
- **Fait (28 décembre 2026) :** dix phrases, relevés réels, 10 911 blocs au repos une minute, même pays sous Windows et sous Linux, outils MCP, 4 km créés en 16 à 24 s sur le PC fixe. Le prix à l'image, 2 ms visées en « haute » 1080p, est ce que le pays ajoute à un sol plat vu du même endroit : canyon, 1,35 ms au pied d'une paroi, 1,87 ms devant un bloc au fond d'une gorge, 0,35 ms à 100 m, 0,26 ms de loin ; vallée, 1,44, 1,55, 0,83 et 0,17 ms ; éboulis de granite, 0,1 ms au plus de près et à 100 m, 0,26 ms de loin, parce que le sol plat y coûte autant que lui. L'image entière prend 3,2 à 5,1 ms de près. Marge mince au fond d'une gorge, mesurée une fois. Les bassins des hautes montagnes suivent les vraies Écrins (0,39 à 0,46) et non la moyenne des rivières (voir docs/decisions.md).
- **Pourquoi :** le terrain se crée déjà d'une phrase, mais ses falaises sont des bosses lisses, ses rochers des formes simples et sa roche une seule couche peinte.
- **Référence :** la même loi de Hack que la phase 197 pour les vallées ; relevés d'altitude publics pour comparer pentes et rugosité, à choisir avec leur licence au début de la phase ; pentes d'éboulis à relever dans une publication, aucune valeur n'étant confirmée à ce jour.
- **Déjà là, à réutiliser :** `se_terrain` (recette par le texte, érosion, couches), Relief (surplombs, arches, falaises, phase 83), Patine (phase 172), Semis (82), `ScatterField`, Maille, matériaux réels (phase 152).
- **Ce qui manque :** la nature du sous-sol. Rien ne dit où est le granite, le calcaire ou l'argile, donc rien ne casse, ne s'arrondit ni ne s'éboule selon sa roche.
- **Livrables :** des montagnes, falaises et rochers formés par leur roche, demandés en une phrase.
  - **sous-sol :** couches, plis et failles ; chaque roche résiste à sa manière à l'eau, au gel et à la pente ;
  - **formes :** falaise en strates, colonnes de basalte, dalles de granite arrondies, calcaire creusé de grottes, dunes, canyons ;
  - **rochers :** blocs, galets et éboulis sortis de la falaise voisine, de même matière et de même couleur, posés en équilibre et solides ;
  - **surface :** mousse au nord, lichen, coulées d'eau, neige sur les replats, par Patine ;
  - **détail variable :** du massif au grain de la pierre, sans saut, avec les niveaux de détail de Maille.
- **Références que le mainteneur peut fournir :** photos d'une falaise, d'un éboulis et d'un rocher proche, avec un objet de taille connue ; le lieu, pour retrouver le relevé d'altitude.
- **Validé si :**
  - dix phrases (« falaise de calcaire sur la mer », « orgues de basalte », « éboulis sous un sommet de granite »…) donnent dix terrains reconnaissables par capture à 5 m, 100 m et 5 km ;
  - pentes, creux et rugosité de trois paysages restent dans la fourchette du relevé d'altitude réel choisi ; les bassins suivent l'exposant de la phase 197 ;
  - aucun rocher ne flotte ni ne vibre : dix mille blocs restent au repos 60 s ;
  - la même phrase et la même graine donnent le même terrain sous Windows et sous Linux ;
  - **coût :** un terrain de 4 km se crée en moins de 60 s sur le PC fixe, et se dessine en moins de 2 ms par image en « haute » 1080p ;
  - **débutant :** une phrase suffit, le terrain est praticable à pied et en voiture dès sa création ;
  - par MCP, « une vallée de montagne avec une falaise en strates » crée, vérifie et montre le résultat, annulable d'un coup.

### [x] Phase 199 — Animaux, troupeaux, nuées et bancs
- **Vague :** feuille de route 3 (après les phases 177, 181 et 190)
- **Pourquoi :** les animaux du moteur naissent, migrent et meurent (phase 162), mais ils se déplacent sans vraie allure, et aucun oiseau ne vole en groupe ni poisson ne nage en banc.
- **Référence :** [nuées d'étourneaux de Rome](https://pmc.ncbi.nlm.nih.gov/articles/PMC2234121) (Ballerini et al., 2008), reconstruites en 3D jusqu'à 2 600 oiseaux ; [similitude des allures du cheval](https://cob.silverchair.com/jeb/article/209/3/455/16439/Dynamically-similar-locomotion-in-horses), par le nombre de Froude (vitesse² / (pesanteur × longueur de jambe)). Les valeurs du passage du pas au trot et au galop restent à relever dans une publication avant de coder.
- **Déjà là, à réutiliser :** sept espèces de `se_seasons` (cerf, mouton, vache, cheval, lapin, loup, oie) et leurs besoins ; motion matching Allure (79) ; foules (81, 139) ; sens des PNJ (138) ; cerveaux `se_brain` ; créatures qui apprennent à marcher (177).
- **Ce qui manque :** squelettes et allures à quatre pattes, vol battu et plané, nage, décisions de groupe.
- **Livrables :** des animaux qui marchent, trottent, galopent, volent ou nagent comme les vrais, seuls ou en groupe.
  - **allures :** pas, trot, galop, saut et changement d'allure selon la vitesse et la taille ; sabots qui ne glissent pas, tête et queue vivantes ;
  - **groupes :** troupeau qui broute et fuit, nuée, banc, meute qui chasse, formation d'oies ;
  - **réactions :** bruit, odeur portée par le vent, route, feu, joueur calme ou brusque ;
  - **création :** une phrase donne l'espèce, le nombre et l'humeur ; espèce nouvelle décrite par ses mesures (taille, masse, pattes) ;
  - **détail variable :** corps complet de près, pose simplifiée plus loin, point animé dans une nuée lointaine.
- **Références que le mainteneur peut fournir :** vidéos de profil d'un chien, d'un cheval ou d'une vache au pas puis au trot, plan fixe et sol gradué ; une nuée ou un vol d'oies.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Voisins suivis par un oiseau de la nuée | 6,5 | 0,9 |
| Distance au plus proche voisin | 0,68 à 1,51 m selon la nuée | dans la fourchette |
| Vitesse de la nuée | 11 m/s environ | 15 % |
| Glissement d'un pied posé | moins de 1 cm par appui | critère de la phase 190 |

  - chaque espèce change d'allure au nombre de Froude publié pour elle, à 20 % près ;
  - une nuée coupée en deux par un rapace se referme, sans collision entre oiseaux ;
  - **coût :** cent animaux proches sous 1,5 ms par image, une nuée ou un banc de 5 000 sous 0,5 ms, et moins de 1 ms par tick au serveur pour 1 000 animaux, sur le PC fixe ;
  - **débutant :** « un troupeau de cerfs à l'orée du bois » broute, écoute et s'enfuit sans rien régler ;
  - par MCP, la même phrase rend la scène et ses mesures ; deux joueurs voient le même troupeau fuir du même côté.
- **Résultat :** la nuée suit 6,5 voisins, à 1,2 m du plus proche et 9,9 m/s ; un sabot posé glisse de 0,2 mm ; cerfs au trot à un nombre de Froude de 0,35 et au galop à 2,5, tout cela rendu par MCP avec la scène (`crates/client/tests/animaux_mcp.rs`). Deux joueurs voient la même fuite (`crates/server/tests/decor_en_ligne.rs`). Sur le PC fixe, en qualité haute : 1,41 ms par image pour cent cerfs proches, 0,33 ms pour 5 000 étourneaux, 0,11 ms par tick pour mille animaux. En « ultra », cent cerfs coûtent 3,8 ms et une nuée 1,2 ms.

## Bloc AX — Personnages vivants

### [x] Phase 200 — Visages qui ressentent et parlent
- **Vague :** feuille de route 3 (après les phases 193 et 181)
- **Pourquoi :** la bouche suit déjà un texte français ou une voix, et Miroir capture un visage, mais il n'a que huit canaux : cinq formes de bouche, le sourire et les deux paupières. Ni sourcils, ni joues, ni front.
- **Référence :** seuils où l'œil remarque un décalage entre l'image et le son ([UIT-R BT.1359](https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.1359-1-199811-I!!PDF-E.pdf), résumés [ici](https://en.wikipedia.org/wiki/Audio-to-video_synchronization)) ; fréquence des clignements au repos, en lisant et en parlant ([valeurs citées ici](https://pmc.ncbi.nlm.nih.gov/articles/PMC8500445)). Mouvements classés selon le système FACS, décrit dans de nombreuses publications.
- **Déjà là, à réutiliser :** `LipSync` et ses visèmes, Miroir (`.seface`, phase 78), Figure (77), regard automatique (`se_senses::gaze`), humeurs du mode vie (`Mood`), dialogues et voix maison (68).
- **Ce qui manque :** des muscles du visage, des émotions qui se mélangent et passent avec le temps, des yeux qui bougent par saccades, des paroles dans d'autres langues que le français.
- **Livrables :** des visages dont les muscles, le regard et les paroles portent une émotion juste, sans capture obligatoire.
  - **muscles :** sourcils, paupières, joues, nez, lèvres, mâchoire et cou, avec les plis et le sang qui vient aux joues ;
  - **émotions :** joie, tristesse, peur, colère, surprise, dégoût, gêne, fatigue, dosées et mélangées, qui montent et retombent ;
  - **parole :** lèvres, langue et mâchoire calées sur la voix dans toutes les langues du moteur ; accent des mots marqué par les sourcils et la tête ;
  - **regard :** petites saccades, fixation, clignements selon l'activité, coup d'œil à ce qui bouge ;
  - **sources :** texte, voix, humeur du PNJ, Miroir enrichi ou réglage direct ;
  - **détail variable :** tout en gros plan, trois ou quatre mouvements à 10 m, rien au loin.
- **À respecter :** aucune émotion lue sur le visage d'un joueur n'est envoyée ni gardée ; la webcam reste locale, comme aujourd'hui.
- **Références que le mainteneur peut fournir :** dix phrases filmées de face, avec le son, par une personne volontaire, puis huit émotions tenues cinq secondes.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Son en avance sur les lèvres | jamais plus de 45 ms | aucun dépassement |
| Son en retard sur les lèvres | jamais plus de 125 ms | aucun dépassement |
| Clignements au repos, en lisant, en parlant | 17, 4 à 5, 26 par minute | 20 % |

  - huit émotions montrées sans son ni texte sont reconnues au moins 7 fois sur 8 par le mainteneur, sur deux visages différents ;
  - les lèvres se ferment sur chaque p, b et m des dix phrases ;
  - **coût :** sur le PC fixe, dix visages en gros plan prennent moins de 0,5 ms par image, cent personnages qui parlent moins de 1 ms ;
  - **débutant :** un PNJ qui reçoit une réplique la dit avec la bonne bouche et une émotion qui va avec le texte, sans rien animer ;
  - par MCP, « dis cette phrase avec colère puis regrette » rend une vidéo courte et les mesures de décalage.
- **Résultat :** sur la RTX 5070 Ti du PC fixe, en 1080p, dix gros plans coûtent au plus 0,48 ms par image et cent personnages qui parlent 0,53 ms ; les 34 lignes « visage » du tableau de fidélité sont dans leur tolérance. Émotions : le mainteneur a demandé de faire l'essai à sa place. Deux lectures d'IA séparées, sans son ni légende, ont reconnu 8 émotions sur 8 sur chacun des deux visages. Elles connaissaient la liste des huit, et la peur est la moins sûre.

### [x] Phase 201 — Mains qui saisissent vraiment
- **Vague :** feuille de route 3 (après les phases 181 et 192)
- **Pourquoi :** un personnage pose déjà la main sur une poignée et tient une épée, mais l'objet est collé à son os. Les doigts ne se ferment pas sur la forme, et rien ne glisse.
- **Référence :** [taxonomie GRASP](https://www.eng.yale.edu/grablab/pubs/Feix_THMS2016.pdf) (Feix et al., 2016) : 33 prises, réunies en 17, avec leur fréquence relevée chez des employés de maison et des machinistes ; loi du frottement et couples de matières de la phase 152.
- **Déjà là, à réutiliser :** `BoneSocket`, `HandTarget`, `Reach`, `anim.hold` (phase 127) ; articulations et contacts (116) ; saisie en réalité virtuelle (84) ; muscles à force limitée ; chair (181).
- **Ce qui manque :** des doigts articulés dans le personnage de base, le choix d'une prise d'après la forme, une force de serrage, le glissement et la prise à deux mains.
- **Livrables :** des mains qui choisissent leur prise, ferment les doigts sur l'objet et le tiennent par la force et le frottement.
  - **doigts :** squelette complet, limites humaines, bout des doigts qui s'écrase (phase 181) ;
  - **choix de la prise :** d'après la taille, la forme, le poids et l'usage (anse, marteau, verre plein, feuille, balle) ;
  - **tenue physique :** la force suit le poids ; mouillé ou trop lourd, l'objet glisse et tombe ;
  - **gestes :** prendre, passer d'une main à l'autre, donner, lancer, pousser à deux mains, tourner une clé, tirer un levier ;
  - **économie :** calcul complet pendant la prise ; ensuite, l'objet suit la main et le calcul dort jusqu'au prochain effort.
- **À respecter :** le serveur décide qui tient quoi ; les doigts sont de l'image, sauf en réalité virtuelle où la main du joueur compte.
- **Références que le mainteneur peut fournir :** vidéos rapprochées de vingt objets du quotidien saisis, soulevés puis reposés, avec leur poids.
- **Validé si :**
  - trente objets couvrant les 17 familles de prise sont saisis sans doigt qui traverse de plus de 2 mm ni espace visible de plus de 3 mm, avec la prise attendue pour au moins 25 ;
  - un objet tient tant que serrage × frottement dépasse son poids et glisse dès que ce n'est plus vrai, à 10 % près de la formule ; un verre mouillé demande plus de force qu'un verre sec ;
  - un verre plein est porté sur 5 m sans renverser plus de 1 % ;
  - **coût :** vingt mains en train de saisir prennent moins de 0,5 ms par image sur le PC fixe, cent objets déjà tenus moins de 0,1 ms ;
  - **débutant :** tout objet du catalogue, et tout modèle importé avec sa matière, se prend en main sans placer de point d'attache ;
  - par MCP, « prends la tasse par l'anse et donne-la à l'autre personnage » se joue en entier, vérifié par captures ; en ligne, les deux joueurs voient l'objet changer de main au même moment.
- **Résultat :** trente prises attendues sur trente, 1,6 mm de profondeur et 2,4 mm d'espace au pire ; sur le PC fixe, vingt mains qui saisissent ajoutent 0,1 ms par image (0,2 ms pour des objets jamais vus) et cent objets tenus 0,06 ms. Détails dans `docs/decisions.md`.

### [x] Phase 202 — Grimper, nager, sauter, porter lourd
- **Vague :** feuille de route 3 (après les phases 190 et 201)
- **Pourquoi :** un personnage a déjà pied, nage et dérive, et un PNJ emprunte une échelle. Mais nager et grimper n'ont ni gestes vérifiés ni fatigue, le joueur ne s'agrippe pas à un rebord, et porter 40 kg ne change rien.
- **Référence :** loi du saut (hauteur = vitesse² / 2g) ; [équation de Pandolf](https://en.wikipedia.org/wiki/Pandolf_equation) pour l'effort d'une marche chargée, avec ses limites connues (elle sous-estime les fortes charges) ; coefficients à relire dans l'article d'origine. Vitesses de nage et d'escalade, hauteurs de saut : à relever dans des études publiées au début de la phase, aucune n'étant confirmée à ce jour.
- **Déjà là, à réutiliser :** contrôleur de personnage solide (115), poussée d'Archimède et courants (153, 161), Allure et pieds posés (79, 190), mains (201), échelles et sauts des PNJ (137), muscles (181), effort de survie.
- **Ce qui manque :** prises trouvées dans le décor, nage par la poussée des bras et des jambes, centre de gravité avec une charge, fatigue commune à tous les efforts.
- **Livrables :** un corps qui grimpe, nage, saute et porte avec ses muscles, son poids et sa fatigue.
  - **grimper :** rebords, murs à prises, arbres, cordes, échelles et grillages, sans point placé à la main ; trois appuis sur quatre gardés quand la paroi est raide ;
  - **nager :** crawl, brasse, sur place, plongée ; le corps flotte selon ses poumons, ses habits et sa charge ;
  - **sauter :** élan, impulsion, réception selon la hauteur, saut agrippé ;
  - **porter :** sur l'épaule, dans les bras, à deux, en tirant ou en poussant ; le corps se penche, ralentit et s'arrête quand c'est trop lourd ;
  - **fatigue :** une seule réserve d'effort, visible dans la posture et le souffle, réglable ou coupée d'un bouton ;
  - **PNJ compris :** la navigation connaît ces passages.
- **À respecter :** le serveur valide le déplacement ; les prises sont calculées de la même façon chez le client et le serveur, pour que la prédiction tienne.
- **Références que le mainteneur peut fournir :** vidéos de profil avec mètre visible : saut sur place, montée d'un muret, dix mètres de nage, marche avec un sac de 20 kg puis un carton.
- **Validé si :**
  - la hauteur du bassin pendant un saut suit la loi à 3 % près, et la force au sol donne la même vitesse de départ à 5 % près ;
  - avec 0, 20 et 40 kg, la vitesse de marche tenue à effort égal baisse comme l'équation de Pandolf le prévoit, à 15 % près, dans son domaine de validité ;
  - un corps immobile dans l'eau flotte ou coule selon sa densité, à 2 % près ;
  - un parcours de vingt obstacles tirés au hasard (murets, échelle, corde, falaise à prises, rivière) est franchi 19 fois sur 20 sans rester bloqué ni traverser le décor ;
  - **coût :** cinquante personnages en train de grimper, nager ou porter prennent moins de 1 ms par tick et 1 ms par image sur le PC fixe ;
  - **débutant :** dans un projet neuf, le personnage grimpe, nage et porte dès la première scène, sur n'importe quel décor, avec les touches de base ;
  - par MCP, « fais-lui traverser la rivière avec la caisse puis grimper sur le toit » se joue et se mesure ; à 150 ms de latence, aucune correction visible chez le joueur.
- **Résultat :** les six lignes « gestes » du tableau de fidélité sont dans leur tolérance ; sur le PC fixe, cinquante personnages qui grimpent, nagent et portent coûtent 0,092 ms par tick et 0,2 ms par image. Détails dans `docs/decisions.md`.

### [x] Phase 203 — Foule en mouvement réel
- **Vague :** feuille de route 3 (après les phases 190 et 192)
- **Pourquoi :** deux foules de 500 PNJ se croisent sans blocage (phase 139), mais elles s'évitent toujours. Une foule serrée se pousse, forme une arche devant une porte et peut tomber.
- **Référence :** passages étroits mesurés par [Seyfried et al. (2007)](https://arxiv.org/pdf/physics/0702004v1) avec 60 personnes ; synthèse de [Seyfried et al. (2008)](https://arxiv.org/pdf/0810.1945) sur la densité, la vitesse et le débit.
- **Déjà là, à réutiliser :** `se_nav` (évitement, files, groupes, sens de marche par case, portes et étages), Cohue (81), ragdoll et chutes (127, 181), dangers des sens (138), feu et fumée (123, 154).
- **Ce qui manque :** le contact entre corps, la poussée transmise d'un rang à l'autre, la densité mesurée, la panique et le choix d'une sortie.
- **Livrables :** une foule qui ralentit, se serre, se pousse et évacue comme une vraie, avec la pression mesurée en chaque point.
  - **densité et vitesse :** chacun ralentit quand la place manque ;
  - **contact :** épaules qui se frôlent, poussée qui se transmet, vague de foule, chute et piétinement évité ou non ;
  - **évacuation :** sorties connues ou suivies, fumée qui cache, porte bloquée, aide à une personne tombée, agents qui guident ;
  - **outils pour le créateur :** carte de densité et de pression, temps d'évacuation, zones dangereuses colorées, pour dessiner un stade ou une salle ;
  - **détail variable :** corps complets dans la zone serrée ou proche, courant de foule au loin, avec le même débit.
- **À respecter :** l'outil sert au jeu ; il n'est jamais présenté comme un calcul de sécurité pour un vrai bâtiment.
- **Références que le mainteneur peut fournir :** aucune à filmer : les données publiées suffisent, et une vraie bousculade ne se provoque pas.
- **Validé si :**

| Essai, 60 personnes | Débit mesuré | Tolérance |
|---|---|---|
| Passage de 0,8 m | 1,61 personne par mètre et par seconde | 15 % |
| Passage de 1,0 m | 1,90 | 15 % |
| Passage de 1,2 m | 1,97 | 15 % |
| Densité au débit maximal, foule en marche | entre 1,75 et 7 personnes par m² selon les études | dans la fourchette |

  - une salle de 1 000 personnes à quatre sorties se vide, et fermer une sortie allonge le temps comme le prévoient les débits, à 15 % près ;
  - aucun corps ne traverse un mur ni un autre corps de plus de 3 cm ;
  - **coût :** 2 000 personnes dont 300 au contact prennent moins de 3 ms par tick et 3 ms par image sur le PC fixe ;
  - **débutant :** « remplis le stade puis déclenche l'alarme » donne une évacuation crédible sans régler de force ;
  - par MCP, la même phrase rend le temps, la carte de densité et une vidéo courte ; deux joueurs voient la même évacuation.

## Bloc AY — Matières et objets

### [x] Phase 204 — Casser comme en laboratoire
- **Vague :** feuille de route 3 (après la phase 192)
- **Pourquoi :** une poutre du moteur casse déjà à la charge de la formule (phase 160). La formule n'est pas l'essai : une vraie poutre de béton se fissure, faiblit puis cède, et une vitre trempée ne se brise pas comme une vitre ordinaire.
- **Référence :** fragmentation du verre trempé selon la norme EN 12150, [résumée ici](https://www.glassonweb.com/article/thermally-toughened-safety-glass-correlation-between-flexural-strength-fragmentation-and) ; [ConcreteTBF](https://data.mendeley.com/datasets/d3f74x9yry), données d'essais de flexion du béton (CC BY 4.0) ; résistances sourcées de `se_matter`. Bois et métal : courbes d'essai à choisir au début de la phase, avec leur licence.
- **Déjà là, à réutiliser :** fracture propre au verre, au bois, au béton et au métal, structures et report de charge (119, 160), affaiblissement par la chaleur (154), matériaux réels (152), sons (130), bulles d'explosion (156).
- **Ce qui manque :** l'essai de laboratoire lui-même ; la courbe entière force et déformation ; la fissure qui avance ; verre trempé, feuilleté et ordinaire ; le sens du fil du bois ; la fatigue.
- **Livrables :** les quatre essais classiques (traction, compression, flexion, choc) rejoués par le moteur et comparés aux courbes publiées.
  - **banc :** éprouvette normalisée, machine d'essai visible, courbe en direct à côté de la mesure ;
  - **verre :** ordinaire en longs éclats, trempé en petits morceaux d'un coup, feuilleté qui reste en place ;
  - **bois :** fort le long du fil, fendu en travers, échardes ; **béton :** fissure, armatures qui retiennent ; **métal :** plie, s'amincit, se déchire ;
  - **fissure :** elle part du point le plus chargé, se voit avant la rupture et s'arrête si la charge s'enlève ;
  - **économie (socle de la phase 184) :** le détail n'existe qu'autour de la fissure ; le reste demeure un bloc.
- **Références que le mainteneur peut fournir :** au ralenti (240 images par seconde), avec protections : latte de bois appuyée aux deux bouts et chargée de bouteilles pesées, brique, tasse lâchée de 1 m, trombone plié jusqu'à la rupture en comptant les plis.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Verre trempé, carré de 50 × 50 mm | au moins 40 morceaux (30 pour 15 mm d'épaisseur) | minimum tenu |
| Verre ordinaire, même choc | nettement moins de morceaux, longs et pointus | comportement |
| Béton en flexion trois points | force maximale des essais choisis dans ConcreteTBF | 15 % |
| Pin et béton, charge de rupture | formule de la phase 160 | 10 %, comme aujourd'hui |

  - l'énergie prise par la rupture égale celle perdue par le choc, à 10 % près ;
  - les essais des phases 119 et 160 passent toujours ;
  - **coût :** une vitre, une planche et un mur qui cassent ensemble prennent moins de 2 ms par image et par tick sur le PC fixe, et rien une fois les débris au repos ;
  - **débutant :** un objet dont on a choisi la matière casse de la bonne façon, sans dessiner de morceaux ;
  - par MCP, « casse cette planche au banc et montre la courbe » rend la courbe, l'écart et une capture ; deux joueurs voient les mêmes morceaux.

### [x] Phase 205 — Cordes, câbles, chaînes et ponts suspendus
- **Vague :** feuille de route 3 (après la phase 184)
- **Pourquoi :** la corde du moteur est un lien entre deux points qui ne s'éloignent pas trop. Elle ne s'enroule pas sur une poulie, ne frotte pas, et un pont suspendu est une suite de planches liées.
- **Référence :** lois exactes : chaînette, [frottement d'une corde enroulée](https://en.wikipedia.org/wiki/Capstan_equation), [fréquence d'un câble tendu](https://www.fhwa.dot.gov/publications/research/infrastructure/bridge/05083/appendg.cfm) (FHWA). Ponts et cordes de montagne : mesures à choisir au début de la phase.
- **Déjà là, à réutiliser :** `JointKind::Rope` et ses treuils, `mechanism_create` (pont de corde, grue), cordons électriques qui se tendent et cassent leurs brins (155), vent (158), structures (160), matériaux réels.
- **Ce qui manque :** une corde qui a une masse, une raideur et une épaisseur, et qui touche tout ce qu'elle rencontre.
- **Livrables :** des cordes, câbles et chaînes qui pendent, s'enroulent, frottent, vibrent et rompent selon leur matière.
  - **une seule brique** pour ficelle, corde, câble d'acier, chaîne à maillons, élastique et tuyau ;
  - **contact :** poulies, arêtes, poteaux, puis mains une fois la phase 201 faite ; nœuds simples qui tiennent par frottement ;
  - **effort :** tension lisible en chaque point, usure sur une arête, brins qui lâchent un à un, coup de fouet ;
  - **ponts suspendus** créés d'une phrase, avec câbles, suspentes et tablier calculés, qui ondulent sous les pas, les voitures et le vent ;
  - **économie (socle de la phase 184) :** peu de points quand la corde est droite, beaucoup là où elle se courbe ou touche ; une corde au repos dort.
- **Références que le mainteneur peut fournir :** vidéo d'une corde pendue entre deux points de hauteur connue, puis d'un poids connu lâché au bout ; dix secondes de tours autour d'un poteau avec un peson.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Câble pendu entre deux points | chaînette, flèche et tension aux bouts | 1 % |
| Corde enroulée d'un tour, frottement de 0,3 | force retenue multipliée par 6,6 | 5 % |
| Câble tendu, première fréquence | (1 / 2L) √(T / m) | 2 % |
| Câble chargé jusqu'à la rupture | résistance de sa matière × section | 5 % |

  - une grue lève 1 tonne par quatre brins : le treuil tire le quart du poids, plus les pertes des poulies (phase 209) ;
  - aucune corde ne traverse un poteau, même tirée à 20 m/s ;
  - **coût :** cent cordes actives sous 1 ms par tick, un pont de 200 m avec dix voitures sous 1 ms, mille cordes au repos sous 0,05 ms, sur le PC fixe ;
  - **débutant :** « attache la caisse à la grue avec un câble » ou « un pont suspendu sur le ravin » donne un objet stable qui porte ce qu'il doit porter ;
  - par MCP, la même phrase puis « combien de voitures avant qu'il casse ? » rend la réponse, vérifiée par l'essai.

### [x] Phase 206 — Usure : rouille, poussière, boue et rayures
- **Vague :** feuille de route 3 (après la phase 194)
- **Pourquoi :** rouille, poussière, saleté, peinture écaillée et mouillé existent comme couches de matière, mais c'est le créateur qui les peint. Rien ne vieillit, ne se salit ni ne se raye de lui-même.
- **Référence :** corrosion de l'acier selon les catégories de la norme ISO 9223 ([tableau](https://pmc.ncbi.nlm.nih.gov/articles/PMC8467660/table/materials-14-05219-t001)). Dépôt de poussière et rayures : aucune valeur confirmée à ce jour, à relever avant de coder.
- **Déjà là, à réutiliser :** `MaterialLayer` et ses masques (phase 74), Patine (172), film d'eau et séchage (194), boue et ornières (176, 188), vent (158), dureté des matériaux (152), saisons et temps accéléré (162), usure des pneus et des freins (118).
- **Ce qui manque :** un état d'usure gardé par objet, là où il a vraiment été touché, et les lois qui le font avancer.
- **Livrables :** des objets qui rouillent, se salissent, se rayent et se nettoient selon ce qu'ils vivent.
  - **causes réelles :** eau et sel pour la rouille, vent et abri pour la poussière, projections de roues pour la boue, contact et dureté pour les rayures, mains et pas pour le lustre ;
  - **au bon endroit :** creux, bords, dessous de caisse, trace d'un frottement, coulure sous une vis ;
  - **nettoyage :** pluie, jet d'eau, chiffon, ponçage, peinture ;
  - **effet en jeu :** pièce rouillée plus faible, vitre sale qui gêne, phare terni, réglable ou coupé ;
  - **temps :** état initial demandé d'une phrase (« abandonnée depuis vingt ans au bord de la mer »), puis évolution en direct ;
  - **économie :** l'usure est une petite carte par objet, mise à jour seulement quand un événement la touche.
- **Références que le mainteneur peut fournir :** photos datées d'un même objet en acier laissé dehors ; une voiture avant et après un chemin de boue ; une rayure faite avec une clé sur une tôle peinte.
- **Validé si :**

| Climat, acier nu, première année | Épaisseur perdue | Tolérance |
|---|---|---|
| Intérieur sec (C1) | 1,3 µm au plus | dans la classe |
| Campagne (C2) et ville (C3) | 1,3 à 25 µm, puis 25 à 50 µm | dans la classe |
| Côte et industrie (C4, C5) | 50 à 80 µm, puis 80 à 200 µm | dans la classe |

  - une clé raye la peinture et l'aluminium mais pas le verre, selon les duretés de `se_matter` ;
  - la même voiture, calculée en direct ou rattrapée d'un coup, a la même usure à 5 % près ;
  - **coût :** 500 objets qui s'usent autour du joueur prennent moins de 0,3 ms par image et 0,2 ms par tick sur le PC fixe, et moins de 1 Ko par objet en sauvegarde ;
  - **débutant :** l'usure est active et discrète dans un projet neuf ; « une vieille voiture rouillée » suffit ;
  - par MCP, « vieillis cette grange de vingt ans » rend avant, après et la mesure ; deux joueurs voient la même rayure.
- **Fait (27 décembre 2026) :** les 17 lignes « usure » du tableau de fidélité sont dans leur tolérance, les cinq climats dans leur classe. 500 objets usés, sales et rayés, sur le PC fixe en 1080p : +0,24 et +0,19 ms par image en haute qualité (deux séries de cinq passages ; un passage sur cinq monte à 0,56), aucun surcoût en « ultra », 0,009 ms par tick au plus, 463 octets par objet au plus dans une sauvegarde. Choix, sources et limites : `docs/decisions.md`, « Usure ».

## Bloc AZ — Véhicules et machines

### [x] Phase 207 — Pneus comparés aux mesures
- **Vague :** feuille de route 3 (après les phases 182 et 194)
- **Pourquoi :** le pneu du moteur chauffe, s'use, se dégonfle et éclate (phase 118). Ses courbes, dont l'adhérence selon la température, sont des choix raisonnables, sans mesure en face. La phase 182 juge la voiture ; ici, on juge le pneu seul.
- **Référence :** [usure mesurée sur route](https://publications.jrc.ec.europa.eu/repository/handle/JRC139217) par le centre de recherche de la Commission européenne ; relation de Horne (phase 194). Adhérence selon la charge, la dérive et la température : jeu de mesures à trouver ou à fournir, aucun n'étant retenu à ce jour.
- **Déjà là, à réutiliser :** `se_vehicle::real::tyre` (`heat_factor`, `heat_and_wear`, `aquaplaning_speed`, `flatness`), fuites et éclatements par le gaz (156), `vehicle_bench`, mesures par roue de la phase 182.
- **Ce qui manque :** un banc de pneu seul ; température en surface et au cœur ; usure inégale sur la largeur ; gomme laissée au sol ; carcasse qui se déforme et se voit.
- **Livrables :** un pneu essayé seul sur un banc, puis sur la route, avec température, usure et éclatement comparés à des mesures.
  - **banc :** charge, dérive, glissement, carrossage, vitesse, sol et eau imposés ; courbes à côté de la référence ;
  - **chaleur :** bande de roulement, carcasse et air séparés, chauffés par le glissement et la flexion, refroidis par l'air, l'eau et la route ;
  - **usure :** centre, bords ou plats selon la pression et les blocages ; matière perdue vue à la sculpture ;
  - **fin de vie :** hernie, crevaison lente, éclatement, roulage sur la jante, avec ce que sent le conducteur ;
  - **visible :** flanc qui s'écrase, traces de gomme et fumée là où le pneu glisse.
- **À respecter :** les réglages de voiture existants gardent leur comportement tant qu'on ne choisit pas un pneu mesuré.
- **Références que le mainteneur peut fournir :** traces et distance d'un freinage à vitesse connue sur terrain privé ; photos d'une sculpture avec une jauge et le kilométrage ; température d'un pneu au thermomètre infrarouge avant et après dix minutes de route.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Matière perdue par une voiture, conduite normale | 22 à 123 mg/km selon route et température | dans la fourchette |
| Trajet moyen ramené à la même température | environ 60 mg/km | 25 % |
| Profondeur perdue | 0,8 à 1,4 mm pour 10 000 km | dans la fourchette |
| Départ de l'aquaplanage selon la pression | relation de Horne | 5 % |

  - la chaleur produite égale le travail du glissement et de la flexion, à 5 % près ;
  - les critères des phases 118 et 182 passent toujours, avec les mêmes réglages ;
  - **coût :** le pneu complet coûte moins de 15 % de plus que celui d'aujourd'hui pour cent voitures ;
  - **débutant :** les voitures du catalogue ont un pneu adapté ; aucune valeur à choisir, et les pneus ne s'usent vite que si on le demande ;
  - par MCP, « fais chauffer ce pneu puis donne sa courbe » rend le tableau et la capture du banc.
- **Fait (26 décembre 2026) :** les 21 lignes « pneu » du tableau de fidélité sont dans leur tolérance ; le trajet moyen perd 11 % de gomme de plus que la mesure (25 % permis). Cent voitures qui ne se touchent pas, sur une Ryzen 7 9800X3D : +1,8 % sur sol plat et +1,7 % sur collines avec tous les cœurs, +2,0 % et +8,3 % sur un seul. Choix, sources et limites : `docs/decisions.md`, « Pneus mesurés ».

### [x] Phase 208 — Avions et bateaux face aux vraies données
- **Vague :** feuille de route 3 (après les phases 196 et 192)
- **État (2026-12-27) :** faite. Vols de la NASA, profils, KVLCC2, avion d'école, voilier jaugé et bateaux dans la houle de la phase 196 dans leurs tolérances. Sur le PC fixe (Ryzen 7 9800X3D), cent avions et cinquante bateaux coûtent 0,657 ms par tick, contre 0,689 avant (limite 3). Écart gardé : le voilier va 15 % trop vite dans 16 nœuds de vent.
- **Pourquoi :** un avion décroche à la vitesse de la formule et un bateau s'enfonce comme Archimède le prévoit (phases 168 et 169). Il manque la preuve sur des engins réels, en mouvement.
- **Référence :**
  - avions : [45 cas de vérification de la NASA](https://nescacademy.nasa.gov/flightsim/2015), 19 dans l'air et 26 en orbite, avec modèles et trajectoires à télécharger (boule, F-16, fusée à deux étages) ; conditions d'usage non indiquées sur la page, à vérifier ;
  - profils d'aile : [essais en soufflerie du NACA](https://pressbooks.lib.vt.edu/aerodynamics/?p=52), dont NACA 0012 et 2412 ;
  - bateaux : essais libres du pétrolier KVLCC2 et du porte-conteneurs KCS, utilisés par [Yasukawa et Yoshimura (2015)](https://link.springer.com/10.1007/s00773-014-0293-y) ; valeurs à relever dans leurs tableaux.
- **Déjà là, à réutiliser :** `se_vehicle::flight` (ailes, rotors, hélices, réacteurs), coques, voiles et sillages (168), `se_space` (170), essais d'aile de la phase 179.
- **Ce qui manque :** un avion et un bateau de référence, l'essai de virage d'un navire, la réponse dans les vagues, les cas de la NASA.
- **Livrables :** un avion léger, un chasseur, un cargo et un voilier essayés contre des données réelles, du décollage au virage serré.
  - **avions :** cas atmosphériques de la NASA rejoués, courbes de portance et de traînée des profils connus, montée, plané, décrochage, virage ;
  - **bateaux :** arrêt, cercle de giration, zigzag, roulis dans la houle de la phase 196 ;
  - **corrections :** ce que l'écart révèle (portance au sol, ailes qui se gênent, résistance de vague), sans coefficient caché ;
  - **scènes et courbes** pour chaque essai, dans l'éditeur ;
  - **économie (socle de la phase 184) :** moins de tranches d'aile et de coque au loin, avec la même trajectoire.
- **Références que le mainteneur peut fournir :** manuel de vol d'un avion qu'il connaît, vidéo de bord avec les instruments ; un bateau filmé en giration, avec sa trace GPS.
- **Validé si :**
  - les cas atmosphériques de la NASA retenus (chute, boule lancée, F-16 en palier et en virage) suivent les trajectoires publiées à 1 % près sur la position et 1° sur l'attitude ;
  - portance et traînée du NACA 0012 et du 2412 avant décrochage sont à 5 % et 15 % de la soufflerie, et l'angle de décrochage à 1° ;
  - avance et diamètre de giration d'un des deux navires sont à 10 % des essais ;
  - les critères des phases 168 et 169 passent toujours ;
  - **coût :** cent aéronefs et cinquante bateaux ensemble prennent moins de 3 ms par tick sur le PC fixe, sans dépasser le coût d'aujourd'hui ;
  - **débutant :** l'avion léger du catalogue décolle, vire et se pose au clavier avec l'aide de base ; le bateau tient la mer sans réglage de lest ;
  - par MCP, « compare cet avion à la référence » rend le tableau et la trajectoire superposée.

### [x] Phase 209 — Machines : engrenages, grues, treuils et hydraulique
- **Vague :** feuille de route 3 (après les phases 183 et 205)
- **Pourquoi :** charnières, glissières, ressorts, cordes et treuils existent (phase 116), ainsi que les vérins à gaz (156) et les pelles (167). Il n'y a ni engrenage, ni courroie, ni poulie, ni circuit d'huile : on ne peut pas construire une machine qui transmet un effort.
- **Référence :** lois exactes : rapport de dents, conservation de l'énergie, force d'un vérin = pression × surface ; pertes des poulies, de 3 à 5 % par réa, et exemple chiffré du [guide de levage de Nouvelle-Galles du Sud](https://www.nsw.gov.au/employment/dogging-and-rigging/guide/part-1-general-rigging-principles/lifting-equipment/winches-sheaves-and-purchases-flexible-steel-wire-rope/mechanical-advantage). Rendement des engrenages : mesures à relever.
- **Déjà là, à réutiliser :** `Joints3d` et ses moteurs, bras et vérins de `se_vehicle::land`, gaz sous pression (156), boîte et différentiel visibles (183), câbles (205), électricité (155), structures (160).
- **Ce qui manque :** les liaisons qui transmettent : dents, chaîne, courroie, vis, came, crémaillère, poulie, huile.
- **Livrables :** des machines qu'on assemble pièce par pièce et qui transmettent force et vitesse sans rien créer ni perdre d'inexpliqué.
  - **pièces :** engrenages droits, coniques, à vis sans fin et planétaires, courroies, chaînes, poulies et moufles, bielles, cames, cliquets, freins ;
  - **hydraulique :** pompe, vérin, distributeur, clapet, fuite, huile qui chauffe ;
  - **sources :** moteur électrique ou thermique, manivelle, roue à eau, vent, ressort ;
  - **limites :** couple maximal, dents qui sautent, courroie qui patine, charge trop lourde qui bascule la grue ;
  - **assemblage facile :** les pièces s'aimantent au bon écart, les rapports s'affichent, une erreur s'explique (« ces deux roues tournent dans le même sens et se bloquent ») ;
  - **calcul :** un train d'engrenages compte comme une seule rotation tant que rien ne casse ; le contact des dents n'est que dessiné.
- **Références que le mainteneur peut fournir :** vidéo d'un palan ou d'un treuil avec poids connu et peson ; un cric hydraulique avec le diamètre de ses pistons ; un vélo sur trois rapports.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Moufle à 5 brins et 7 réas, 10 t, 5 % de perte par réa | 2,7 t au treuil | 2 % |
| Train d'engrenages 12, 36 et 60 dents | vitesse divisée par 5, couple multiplié par 5 moins les pertes | 1 % |
| Vérin de 50 mm de diamètre à 100 bar | 19,6 kN | 2 % |
| Énergie sortie plus pertes | énergie entrée | 1 % |

  - une horloge de vingt roues tourne une heure sans dérive ;
  - une grue bascule à la charge et à la portée prévues par son équilibre, à 3 % près ;
  - **coût :** cent machines de vingt pièces prennent moins de 1 ms par tick sur le PC fixe, et rien à l'arrêt ;
  - **débutant :** « un moulin à eau qui fait tourner une scie » fonctionne du premier coup, et ses pièces se remplacent à la souris ;
  - par MCP, la même phrase puis « pourquoi elle ralentit ? » rend la machine, les efforts et la cause ; deux joueurs voient la même position des roues.
- **Fait (27 décembre 2026) :** tous les essais sont dans leur tolérance. Cent machines de vingt pièces : 0,045 ms par tick sur une Ryzen 7 9800X3D, 0,002 ms à l'arrêt. Les pièces ne sont pas encore dessinées dans le navigateur. Choix, sources et limites : `docs/decisions.md`, « Machines ».

### [x] Phase 219 — Blocs moteur complets, avec leur vrai son
- **Vague :** feuille de route 3 (à venir ; après les phases 183 et 195)
- **État (2026-12-27) :** terminée. Timbre comparé aux trois enregistrements : écarts de 6,3, 11,6 et 18,1 dB, seuils fixés à cette première mesure. Coût sur le PC fixe (Ryzen 7 9800X3D) : dix moteurs proches, 0,933 ms par image au pire de cinq passages, pour une limite de 1 ms.
- **Pourquoi :** le bruit d'un moteur se calcule déjà cylindre par cylindre, et le moteur se voit sous le capot. Mais la pièce 3D, la puissance et le son se règlent à part, et le pot d'échappement n'est qu'une longueur et un étouffement.
- **Référence :** acoustique des tuyaux et des chambres (Munjal, *Acoustics of Ducts and Mufflers*) ; fréquence des explosions, exacte d'après le régime et le nombre de cylindres. Trois enregistrements libres (CC0) à écouter et à comparer, dont l'écoute reste à faire : Freesound 432508 (vieux V8 sans silencieux), 433866 (camion Dodge Dakota) et 865228 (Hyundai Elantra 2004). Leur régime n'est pas donné ; il se déduit de la fréquence des explosions si le nombre de cylindres est connu.
- **Déjà là, à réutiliser :** moteur sonore calculé (`crates/audio/src/motor/`), mécanique visible (183), comparaison de sons (195), pannes et usure des pièces (183).
- **Ce qui manque :** un échappement en vraies pièces, des détails de moteur, et un bloc où tout va ensemble.
- **Livrables :** « un V8 6,2 L avec double sortie sport » donne d'un coup la pièce 3D, la puissance et le son.
  - **échappement :** collecteur, catalyseur, silencieux, simple ou double sortie ; la longueur, le diamètre et le volume de chaque pièce agissent sur le son ;
  - **moteur :** angle du V, ordre d'allumage au choix, compresseur, usure, moteur froid ou chaud ;
  - **blocs complets :** voiture, moto et camion, à poser dans un véhicule, puis à modifier pièce par pièce ;
  - **timbre :** comparé à de vrais moteurs, avec l'écart affiché dans le tableau de fidélité.
- **À respecter :** tout le son est simulé. Les enregistrements servent seulement de référence d'écoute et de comparaison : aucun n'entre dans le moteur ni dans les jeux, et seuls ceux sous licence CC0 sont pris.
- **Références que le mainteneur peut fournir :** un moteur connu enregistré à 1 000, 2 000 et 3 000 tr/min, micro à 1 m de l'échappement.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Fréquence des explosions, de 1 à 16 cylindres | régime × cylindres ÷ 120 (quatre temps) | 0,5 % |
| Résonance d'un tuyau d'échappement simple | calcul du quart d'onde ou de la demi-onde | 3 % |
| Atténuation d'un silencieux à une chambre | formule de Munjal | 2 dB |
| Timbre face aux enregistrements | énergie par tiers d'octave | seuil à fixer à la première mesure |

  - changer de silencieux, d'angle du V ou d'ordre d'allumage s'entend et se voit ;
  - **coût :** dix moteurs proches coûtent moins de 1 ms de processeur par image sur le PC fixe ;
  - **débutant :** la phrase ci-dessus suffit, par MCP ou dans l'éditeur ; deux joueurs entendent le même moteur.

## Bloc BA — Lumière et image

### [x] Phase 210 — Caméra réelle
- **Vague :** feuille de route 3 (après les phases 186 et 124)
- **État (2026-12-26) :** faite. Coût sur RTX 5070 Ti, 1080p, qualité haute, trois passages (`cargo run --release -p se_render --example appareil -- 1920 1080 240 captures`) : exposition 0,03 à 0,05 ms sur l'image entière, dont 0,017 ms pour la cellule ; flou, objectif et mouvement 0,71 à 0,74 ms. Essais en rendu logiciel : plein soleil 14,9 EV, ciel d'orage 12,4, maison le soir 5,7 ; flou d'un point à 3,3 % au pire de la loi des lentilles minces ; flou de mouvement à 2,3 % ; flou temps réel à 2,9 % de la référence tracée ; portrait à 85 mm f/1,8 au coucher du soleil par `photo_capture`. Limites dans `docs/decisions.md`, « Caméra réelle ».
- **Pourquoi :** le flou du moteur se règle par une distance et une largeur, et l'exposition par une moyenne de l'image. Un appareil réel lie tout : ouverture, durée, sensibilité, focale et taille du capteur.
- **Référence :** [indice de lumination](https://en.wikipedia.org/wiki/Exposure_value) (EV) et ses scènes types ; loi des lentilles minces pour la taille du flou.
- **Déjà là, à réutiliser :** lumières en lux et candelas (149, 121), exposition automatique, profondeur de champ, flou de mouvement, sortie HDR et ambiances (124), mode photo et cinématiques (59), caméras de `se_camera`.
- **Ce qui manque :** des réglages d'appareil photo, un flou tiré de l'optique, un temps de pose qui donne le flou de mouvement, des objectifs.
- **Livrables :** une caméra qui se règle comme un vrai appareil et donne la même image.
  - **appareil :** ouverture, vitesse, sensibilité, focale, capteur, mise au point ; ou tout en automatique ;
  - **flou :** taille et forme venues de l'objectif et du diaphragme, premier plan compris ; flou de mouvement égal au temps de pose ;
  - **objectifs :** grand-angle, portrait, téléobjectif, anamorphique, avec distorsion, vignettage, reflets internes et respiration ;
  - **exposition automatique** qui s'adapte comme l'œil ou comme une caméra, au choix, sans pomper ;
  - **bruit du capteur** à haute sensibilité, dosable ;
  - **portée :** jeu, cinématiques, mode photo et captures MCP.
- **À respecter :** le jeu garde par défaut une image nette et lisible ; le flou et les défauts d'objectif se choisissent, et l'accessibilité peut les couper.
- **Références que le mainteneur peut fournir :** la même scène photographiée à f/1,8, f/4 et f/16 puis à 1/30 et 1/500 s, avec les réglages notés et un mètre au sol ; une source ponctuelle floue de nuit.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Scène au plein soleil, exposition automatique | EV 15 à 100 ISO | 0,5 EV |
| Ciel très couvert | EV 12 | 0,5 EV |
| Intérieur de maison | EV 5 à 7 | dans la fourchette |
| Fermer d'un cran ou doubler la vitesse | moitié moins de lumière | 1 % |
| Diamètre du flou d'un point à trois distances | loi des lentilles minces | 5 % |
| Longueur du flou d'un objet à vitesse connue | vitesse × temps de pose | 3 % |

  - le flou en temps réel reste à moins de 5 % d'écart de l'image de référence, calculée par tracé de chemins avec le même objectif ;
  - **coût :** l'exposition est gratuite à 0,05 ms près ; flou, objectif et mouvement ensemble prennent moins de 0,8 ms en « haute » 1080p sur le PC fixe ;
  - **débutant :** quatre boutons (jeu, portrait, paysage, cinéma) suffisent ; l'exposition est juste de jour comme de nuit ;
  - par MCP, « fais un portrait à 85 mm f/1,8 au coucher du soleil » rend la photo et ses réglages.

### [x] Phase 211 — Soleil, lune et étoiles exacts
- **Vague :** feuille de route 3 (après la phase 192)
- **Pourquoi :** le soleil suit déjà la latitude et la date, mais à l'heure solaire, sans longitude ni équation du temps. La nuit, aucune lune dessinée n'a été trouvée, et les étoiles sont des points tirés au hasard.
- **Référence :** [éphémérides Horizons du JPL](https://ssd.jpl.nasa.gov/horizons/manual.html), qui donnent azimut et hauteur des astres pour un lieu et une date ; [Bright Star Catalogue](https://en.wikipedia.org/wiki/Bright_Star_Catalogue) : 9 110 objets, dont 9 095 étoiles jusqu'à la magnitude 6,5 ; conditions d'usage à vérifier.
- **Déjà là, à réutiliser :** `Environment` (latitude, date, heure), ciel et Voûte (22, 106), nuages (159), astres de `se_space`.
- **Ce qui manque :** longitude et fuseau, lune et ses phases, planètes, vraies étoiles et constellations, voie lactée, éclipses, lumière de la nuit mesurée.
- **Livrables :** le vrai ciel d'un lieu, d'une date et d'une heure, de jour comme de nuit.
  - **soleil et lune :** position, taille, phase, lever et coucher, éclipses, réfraction près de l'horizon ;
  - **étoiles :** catalogue réel, couleur et éclat de chacune, scintillement, voie lactée ; pollution lumineuse des villes ;
  - **planètes et passages :** Vénus au crépuscule, étoiles filantes aux bonnes dates ;
  - **lumière de nuit :** clair de lune selon la phase, nuit noire sans lune ;
  - **mondes inventés :** autre soleil, deux lunes, durée du jour libre, avec les mêmes lois ;
  - **léger :** positions calculées une fois par seconde, étoiles dans un seul appel de dessin.
- **Références que le mainteneur peut fournir :** photos du ciel de nuit et de la lune, avec lieu et heure exacts ; l'ombre d'un bâton de 1 m, relevée à trois heures connues.
- **Validé si :**
  - pour cent couples de lieux et de dates entre 1950 et 2100, soleil et lune sont à 0,1° d'Horizons, les planètes visibles à 0,2° ;
  - lever et coucher sont à une minute près du calcul fait avec Horizons, horizon dégagé, aux latitudes de moins de 60° ;
  - les étoiles du catalogue sont à 0,1° de leur place ; Orion, la Grande Ourse et la Croix du Sud se reconnaissent sur capture ;
  - la part éclairée de la lune est à 1 % près ;
  - **coût :** moins de 0,1 ms par image de plus que le ciel d'aujourd'hui, sur le PC fixe comme sur la Radeon 780M ;
    - **mesuré le 26 décembre 2026 :** tenu sur le PC fixe (RTX 5070 Ti), 0,01 ms de plus la nuit étoilée, rien de visible le jour ;
    - **réserve :** la Radeon 780M n'a pas été remesurée (mesures sur le PC fixe seulement, choix du mainteneur). Dernier chiffre relevé : 0,45 ms de plus la nuit étoilée, donc au-dessus de la limite, avant le second allègement, jamais essayé sur cette carte ;
  - **débutant :** choisir une ville et une date suffit ; sans choix, le ciel reste celui d'une belle nuit d'été sous nos latitudes ;
  - par MCP, « le ciel de Lyon le 24 décembre 2026 à 22 h » rend la capture et la liste des astres visibles ; tous les joueurs voient le même ciel.

### [x] Phase 212 — Verre, eau et lumière au fond de la piscine
- **Vague :** feuille de route 3 (après les phases 186, 185 et 121)
- **Pourquoi :** au fond d'une vraie piscine, la lumière danse. Dans le moteur, elle traverse le verre et l'eau en ligne droite : une boule de verre ne concentre rien. L'image de référence elle-même a cette limite, écrite dans `docs/lumiere.md`.
- **Référence :** lois de Snell et de Fresnel, [angle limite de l'eau](https://en.wikipedia.org/wiki/Total_internal_reflection) ; [Specular Manifold Sampling](https://rgl.epfl.ch/publications/Zeltner2020Specular) (Zeltner et al., 2020) pour calculer ces chemins dans l'image de référence.
- **Déjà là, à réutiliser :** image de référence (149), rayons matériels (104), verre teinté et reflets de vitre (121), surface d'eau et réfraction (153), houle (196), indices optiques mesurés (152).
- **Ce qui manque :** la concentration de la lumière par une surface courbe, dans l'image de référence d'abord, puis en temps réel ; la séparation des couleurs dans le verre.
- **Livrables :** la lumière concentrée par l'eau, le verre et le métal poli, juste dans l'image de référence et en temps réel.
  - **référence :** l'image de référence calcule ces chemins, avec un bruit mesuré ;
  - **eau :** réseau mouvant au fond et sur les murs, qui suit les vraies vagues, plus fin en eau peu profonde ; rayons visibles dans l'eau trouble ;
  - **verre et métal :** tache claire derrière un verre plein, une loupe ou une carafe, courbe dans une bague ; prisme et arc-en-ciel sur la table ;
  - **œil sous l'eau :** cercle de ciel au-dessus du nageur, miroir au-delà ;
  - **économie (socle de la phase 184) :** rayons lancés seulement depuis les surfaces qui concentrent et vers ce que l'on voit ; repli simple sans rayons matériels.
- **Références que le mainteneur peut fournir :** vidéo du fond d'une piscine ensoleillée avec un carrelage de taille connue ; un verre d'eau et une loupe au soleil sur une feuille blanche quadrillée.
- **Validé si :**

| Essai | Résultat attendu | Tolérance |
|---|---|---|
| Cercle de ciel vu sous l'eau (indice 1,333) | demi-angle de 48,6° | 0,5° |
| Loupe d'indice et de rayon connus | tache nette à sa distance focale | 3 % |
| Énergie arrivée au fond d'une piscine calme puis agitée | la même, moins l'absorption | 2 % |
| Prisme, angle entre rouge et bleu | loi de Snell avec les indices mesurés du verre | 5 % |

  - en temps réel, l'écart à l'image de référence reste sous 10 % sur une piscine, un verre plein et une bague ;
    - **mesuré le 27 décembre 2026 (RTX 5070 Ti, 1080p) :** piscine carrelée 8,9 % en haute et 5,7 % en ultra ; verre plein 1,8 et 2,1 %, bague 2,5 et 1,3 % en petite image ;
  - **coût :** une piscine et dix objets de verre prennent moins de 1 ms par image en « haute » 1080p sur le PC fixe, et rien quand aucun n'est visible ;
    - **mesuré :** 0,65 ms, et 0 dos tourné ;
  - **débutant :** une piscine, un aquarium ou un verre du catalogue a ses reflets sans case à cocher ;
  - par MCP, « une piscine au soleil, vue du fond » rend la capture et l'écart à la référence.

## Bloc BB — Alléger sans tricher

### [x] Phase 213 — Petite IA à la place d'un calcul lourd
- **Vague :** feuille de route 3 (après les phases 181, 189 et 192 ; le troisième essai après la 173)
- **Pourquoi :** une petite IA gagne quand un calcul est lourd, répété des milliers de fois, et qu'une petite erreur ne se voit pas. Trois essais choisis par le mainteneur diront si l'idée tient dans SE ; les autres candidats attendent leurs résultats.
- **Référence :** notre propre calcul exact, lui-même comparé aux références des phases 181, 189 et 186. Point de départ publié : [Subspace Neural Physics](https://theorangeduck.com/page/subspace-neural-physics-fast-data-driven-interactive-simulation) (Holden et al., 2019), qui annonce 300 à 4 000 fois plus vite sur des tissus et des objets déformables.
- **Déjà là, à réutiliser :** `se_brain` (réseaux en Rust, poids sur 8 bits, calcul groupé, imitation et distillation d'un calcul coûteux) ; NeDO, réseau déjà employé par `se_cloth` en Rust et en WGSL ; débruiteur classique des rayons (phase 104).
- **Ce qui manque :** faire tourner les réseaux de `se_brain` sur la carte graphique, produire les exemples d'apprentissage depuis le calcul exact, et savoir quand le réseau sort de ce qu'il connaît.
- **Livrables :** trois essais, la chair, les plis des vêtements et le nettoyage de la lumière, chacun gardé seulement s'il est plus rapide sans écart visible.
  - **1. chair et muscles :** le réseau apprend la déformation du calcul de la phase 181, puis la redonne pour chaque personnage ;
  - **2. plis des vêtements :** un tissu grossier donne le mouvement de la phase 189, le réseau ajoute les petits plis ;
  - **3. nettoyage de la lumière :** moins de rayons par pixel, le réseau enlève le grain sans effacer les détails ni laisser de traînée ;
  - **outillage commun :** exemples tirés du calcul exact, apprentissage en Rust sur la carte graphique, fiche du réseau (données, erreur, domaine connu), rejeu identique avec la même graine ;
  - **interrupteur** « calcul exact » à tout moment, pour comparer côte à côte.
- **À respecter :**
  - jamais pour ce qui décide du jeu (collisions, tirs, conduite, argent) : tous les joueurs doivent avoir le même résultat ;
  - jamais à la place d'une loi simple, comme une chute ou un ressort : la formule est déjà exacte et plus rapide ;
  - si la situation sort de ce que le réseau a appris, le vrai calcul reprend, sans saut visible ;
  - le réseau tourne pendant le jeu, rien n'y est précalculé ; seul son apprentissage est fait avant, comme pour les mini IA actuelles ;
  - apprentissage sur nos données seulement, ou sur des données dont la licence le permet.
- **Références que le mainteneur peut fournir :** aucune de plus que celles des phases 181, 186 et 189 ; son œil, au test à l'aveugle.
- **Validé si :**

| Essai | Écart permis avec le calcul exact | Gain exigé, réseau compris |
|---|---|---|
| Chair, 100 personnages | 2 mm de près, un pixel de loin | au moins 2 fois plus rapide |
| Plis, 100 vêtements | 5 mm en moyenne, aucun passage à travers le corps | au moins 2 fois plus rapide |
| Lumière en « ultra » 1080p | pas plus d'écart à l'image de référence qu'avec le débruiteur classique | au moins 1,5 fois plus rapide |

  - les gains sont mesurés sur le PC fixe, dans la même séance ; le nombre de personnages à partir duquel le réseau gagne est écrit, et le moteur choisit seul le meilleur des deux ;
  - les mesures portent sur des corps, des vêtements et des scènes jamais vus à l'apprentissage ; une situation étrangère (corps écrasé, vêtement noué, éclair) fait bien revenir le calcul exact ;
  - un essai qui ne tient pas sa ligne est retiré, et son résultat est écrit dans `docs/decisions.md` ; la phase est cochée quand les trois essais ont leur verdict ;
  - **coût :** chaque réseau tient en moins de 20 Mo de mémoire graphique, et le contrôle « est-ce connu ? » prend moins de 5 % de son temps ;
  - **débutant :** rien à activer ni à entraîner ; les réseaux gardés sont livrés avec le moteur ;
  - par MCP, « compare la chair exacte et la chair apprise » rend l'écart, le temps de chacune et deux captures.
- **État (2026-12-27) :** fait, trois verdicts négatifs mesurés sur le PC fixe ; aucun réseau n'entre dans le moteur. La chair apprise est juste (1,64 mm sur 95 % de la peau), mais à 100 personnages le calcul exact est déjà presque partout à sa finesse la plus légère. Les plis restent à 22 mm du calcul exact pour 5 mm demandés. Pour la lumière, moins de rayons ne fait gagner que 1,21 fois au mieux pour 1,5 demandé. Chiffres et raisons : `docs/decisions.md`.

## Bloc BC — Créer et partager sans rien connaître

### [x] Phase 214 — Publier en un clic
- **Vague :** feuille de route 3 (peut avancer à part du réalisme)
- **Pourquoi :** l'éditeur exporte déjà un jeu Windows, Linux ou navigateur en un clic. Ensuite, le débutant se retrouve avec un dossier, sans savoir où le mettre ni comment le partager.
- **Référence :** pas de mesure physique ici : on chronomètre le parcours entier, avec une personne qui débute.
- **Déjà là, à réutiliser :** `build_web` et `sebuild` (38, 16), `se_portal` (comptes, analyse, revue humaine, signalements, âge, phase 90), site et ses cinq démos jouables, `se_creator` (serveur, statistiques avec accord, 164), écran de chargement (180), déploiement d'un serveur (40).
- **Ce qui manque :** l'envoi du jeu, une adresse à lui, sa page, ses mises à jour et le tri de ce qui est publié.
- **Livrables :** un bouton « Publier » qui donne un lien jouable dans le navigateur, sans installation pour les joueurs.
  - **avant l'envoi :** vérification automatique (le jeu démarre, pas de fichier manquant, licences des ressources, taille, accessibilité) et liste claire de ce qui bloque ;
  - **page du jeu :** titre, image prise en jeu, description, touches, âge, tout proposé puis modifiable ;
  - **lien :** privé, à partager ou public ; QR code ; version téléchargeable en plus ;
  - **mises à jour :** republier garde le lien et les parties enregistrées ; retour à la version d'avant ;
  - **chez soi :** le même export part aussi vers un autre hébergeur, sans dépendre du site de SE ;
  - **modération :** signalement, retrait, limites de taille et de nombre par compte.
- **À respecter :**
  - publier est un acte public : rien ne part sans un dernier « oui » de la personne, y compris par MCP, où l'outil porte l'annotation « vers l'extérieur » ;
  - un jeu publié tourne isolé du site et des autres jeux ; données en Europe, effaçables ;
  - l'hébergement chez le mainteneur, son coût et ses règles sont décidés par lui avant l'ouverture.
- **Références que le mainteneur peut fournir :** une personne qui n'a jamais publié de jeu, filmée ou chronométrée du bouton au lien.
- **Validé si :**
  - trois modèles de jeu (2D, 3D, voiture) sont publiés puis ouverts depuis un autre réseau, sur ordinateur et sur téléphone Android ;
  - un jeu cassé exprès est arrêté avant l'envoi, avec la cause ; un jeu signalé puis retiré n'est plus servi ;
  - **coût :** du clic au lien, moins de 3 minutes pour un petit jeu avec 10 Mbit/s d'envoi ; chez le joueur, première image en moins de 10 s à 50 Mbit/s ; aucun coût dans le jeu ;
  - **débutant :** une personne sans connaissance publie et envoie son lien sans aide ni compte technique à créer ;
  - par MCP, « publie mon jeu en lien privé » prépare tout, attend le « oui », puis rend le lien et la vérification.
- **État (2026-12-27) :** fait, avec un service d'essai sur le PC de la personne et un service en ligne sur le serveur du mainteneur (liens privés ouverts, jeux publics relus). Vérifié : jeu cassé arrêté avec sa cause, jeu signalé puis retiré qui n'est plus servi, publication complète par MCP et dans l'éditeur, les trois modèles joués dans Chromium, commandes au doigt, parties retrouvées. Sur le PC fixe (RTX 5070 Ti, Edge, 50 Mbit/s simulés, deux passages), première image après le clic : 2D en 3,0 et 3,2 s, collecte 3D en 9,3 et 9,4 s, voiture en 9,6 et 9,8 s ; aux visites suivantes 0,9 s, 7,5 s et 7,2 s au plus. Les trois tournent à 180 images par seconde, le plafond de l'écran. La limite de 10 s est tenue, avec peu de marge en 3D : une carte plus lente à préparer les programmes de dessin peut la dépasser. Depuis leur lien en ligne, ouverts d'un autre réseau avec le même PC et une connexion non limitée : voiture en 7,5 s, collecte 3D en 8,1 s, 2D en 1,1 s. **Reste :** l'ouverture des trois jeux sur un vrai téléphone Android, et l'essai d'une personne qui débute.
- **Validée par décision du mainteneur le 28 décembre 2026, sans tous les essais :** non vérifiés : les trois jeux ouverts sur un vrai téléphone Android, et le parcours chronométré d'une personne qui débute.

### [x] Phase 215 — Jouer entre amis par un code
- **Vague :** feuille de route 3 (peut avancer à part du réalisme ; utile avec la phase 214)
- **Pourquoi :** jouer à deux demande aujourd'hui une adresse, un port ouvert ou Steam. Un débutant veut lire un code à son ami.
- **Référence :** [mesure à grande échelle des connexions directes](https://arxiv.org/abs/2510.27500v1) (4,4 millions d'essais, 167 pays) : 70 % réussissent, à 7,1 points près. Environ trois connexions sur dix ont donc besoin d'un relais.
- **Déjà là, à réutiliser :** `renet2`, `se_lobby` (serveur maître, comptes, file d'attente, relais Steam), reconnexion par jeton, WebTransport et WebSocket pour le navigateur (38), prédiction sur mauvaise connexion (140), codes de `se_creator` pour relier deux PC, voix et chat (36).
- **Ce qui manque :** un code d'invitation, la mise en relation sans port ouvert, un relais à nous, une partie hébergée par un joueur.
- **Livrables :** un bouton « Inviter » qui donne un code court, et une partie commune sans rien configurer.
  - **code :** six caractères lisibles à voix haute, lien et QR code, durée limitée, révocable ;
  - **connexion :** directe quand c'est possible, par relais sinon, sans que le joueur s'en rende compte ; ordinateur, téléphone et navigateur ensemble ;
  - **hôte :** la partie tourne chez un joueur avec les règles du serveur autoritaire ; si l'hôte part, elle passe à un autre ou se met en pause ;
  - **création à deux :** le même code ouvre l'éditeur partagé (phase 58) ;
  - **sans réseau :** même maison, même code, sans internet.
- **À respecter :** l'adresse d'un joueur n'est jamais montrée aux autres ; tout est chiffré ; un code ne se devine pas (essais limités) ; un hôte peut tricher chez lui, ce qui est dit clairement, et les jeux compétitifs gardent un vrai serveur ; le relais et son coût sont décidés par le mainteneur avant l'ouverture.
- **Références que le mainteneur peut fournir :** des essais avec des amis sur box, partage 4G ou 5G et réseau d'entreprise ou d'école.
- **Validé si :**
  - sur huit réseaux simulés, dont deux qui interdisent la connexion directe, la partie s'ouvre 100 fois sur 100 ;
  - quatre joueurs (Windows, Linux, Android, navigateur) jouent 30 minutes ; l'hôte coupe et la partie reprend en moins de 10 s sans perte de l'état ;
  - un million de codes essayés au hasard n'ouvrent aucune partie ;
  - **coût :** du code saisi au jeu, moins de 5 s ; en direct, aucune latence ajoutée ; par relais, moins de 30 ms de plus en Europe ; le relais tient sous 20 Ko/s par joueur, comme le reste du réseau ;
  - **débutant :** tout modèle de jeu multijoueur a le bouton « Inviter » dès sa création, sans ouvrir de port ni écrire de ligne ;
  - par MCP, « ouvre ma partie à deux amis » rend le code et la liste des joueurs.
- **Fait (27 décembre 2026) :** tout est codé. Essais sur une seule machine Linux : sur chacun des huit réseaux simulés, la partie s'ouvre 100 fois sur 100 ; un million de codes au hasard n'ouvrent rien. Du code tapé à la partie, environ 1 s. L'hôte coupé net, elle reprend chez un ami en 5,6 s avec les scores (0,7 s s'il quitte), et une page dans Chromium la retrouve en 4,7 s. Le modèle d'arène et les jeux passés en ligne ont le bouton dès leur création ; `invite_open` rend le code et la liste des joueurs.
- **Partie de 30 minutes par le vrai relais (27 décembre 2026) :** trois joueurs Windows et une page dans Chromium sur le PC fixe en Wi-Fi, un joueur Linux sur le serveur dédié pendant 18 minutes. Environ 1 Ko/s de jeu reçu par joueur ; 31 ms d'aller-retour par le relais contre 4 ms en direct, soit 27 ms de plus ; au relais, 7,3 Ko/s en tout pour les deux joueurs relayés. L'hôte coupé au milieu, les joueurs rejouent en 3,9 s et la page en 5,8 s, scores gardés ; aucune autre interruption. Relais tenu sur le serveur dédié du projet.
- **Reste :** Android, qui n'a pas été essayé, puis la même partie avec les quatre appareils ensemble.
- **Validée par décision du mainteneur le 28 décembre 2026, sans tous les essais :** non vérifiée : la partie à quatre appareils avec un vrai téléphone Android.

### [x] Phase 216 — Une photo devient un objet du jeu
- **Vague :** feuille de route 3 (après la phase 192)
- **Pourquoi :** `generate_model_from_image` existe, mais il découpe la silhouette et l'épaissit : une chaise photographiée devient une plaque en forme de chaise.
- **Référence :** l'objet lui-même, mesuré à la règle. Point de départ publié : [TripoSR](https://github.com/VAST-AI-Research/TripoSR), sources et poids sous licence MIT, une image vers un modèle 3D, environ 6 Go de mémoire graphique ; il est en Python.
- **Déjà là, à réutiliser :** `se_gen` (interface `ModelProvider`, nettoyage, simplification, UV, niveaux de détail, squelette), Maille, matériaux réels (152), Patine (172), collisions tirées de la forme, Blender en option.
- **Ce qui manque :** la vraie forme en trois dimensions, le dos de l'objet, sa taille, sa matière et son poids.
- **Livrables :** un objet solide, à la bonne taille et dans la bonne matière, à partir d'une photo ou, mieux, de quelques-unes.
  - **une photo :** forme complète devinée, avec ce qui est inventé signalé ;
  - **dix à trente photos ou une courte vidéo :** forme mesurée, bien plus fidèle ;
  - **taille :** pièce de monnaie, feuille A4 ou mesure dite en une phrase ;
  - **matière :** reconnue puis proposée (« bois, chêne ? »), lumière de la photo retirée de la couleur, reflets réglés ;
  - **prêt à jouer :** collisions, masse, son, casse, prise en main, niveaux de détail et portes ou tiroirs séparés quand ils se voient ;
  - **en Rust :** le réseau tourne dans SE par la carte graphique, comme NeDO ; aucun Python à installer.
- **À respecter :** les photos restent sur la machine ; un modèle de service payant n'est jamais appelé sans demande ; prévenir quand l'image montre une personne, une marque ou une œuvre ; origine de l'objet notée dans sa fiche.
- **Références que le mainteneur peut fournir :** vingt objets simples photographiés sous tous les angles, avec leurs trois dimensions et leur poids.
- **Validé si :**
  - sur vingt objets jamais vus, avec vingt photos et une échelle, les dimensions sont à 3 % et le volume à 10 % ; avec une seule photo, les dimensions visibles sont à 10 % ;
  - la matière principale est la bonne pour au moins 15 objets sur 20, et le poids est alors à 25 % près ;
  - l'objet rendu depuis l'angle d'une photo non utilisée reste reconnaissable, avec un écart d'image écrit dans le tableau de fidélité ;
  - **coût :** moins de 30 s pour une photo et 3 minutes pour vingt, sur le PC fixe ; l'objet final respecte le budget de triangles du projet et ne coûte pas plus qu'un objet du catalogue ;
  - **débutant :** glisser une photo dans l'éditeur suffit ; l'objet tombe, sonne et se prend en main comme il faut ;
  - par MCP, « fais-en un objet, il mesure 80 cm » rend l'objet posé, ses mesures et une capture ; annulable.
- **État (27 décembre 2026) :** codé. Sur vingt objets jamais vus, photographiés dans un studio simulé : dimensions à 3 % pour 18, volume à 10 % pour 7 (les creux et les dessous que rien ne montre sont devinés), matière juste pour 18. Temps tenus sur le PC fixe : 8 s pour une photo, moins d'une minute pour vingt. Avec une seule photo, les dimensions ne sont à 10 % que pour 5 objets sur 20. Restent ce point, le poids et la prise de vue sur de vrais objets, la courte vidéo (à exporter en images) et les portes ou tiroirs séparés. Détails dans `docs/decisions.md`.
- **Validée par décision du mainteneur le 28 décembre 2026, sans tous les essais :** aucun objet réel n'a été photographié ni pesé. Critères non tenus dans le studio simulé : volume à 10 % pour 7 objets sur 20 seulement ; avec une seule photo, les trois dimensions à 10 % pour 5 objets sur 20. Le poids n'est pas vérifié.

### [x] Phase 217 — Testeur IA qui joue à votre jeu
- **Vague :** feuille de route 3 (après la phase 192 ; utile avant la 214)
- **Pourquoi :** une IA branchée au moteur peut déjà voir, agir et écrire un rapport de partie, mais il faut la guider pas à pas. Un débutant n'a personne pour essayer son jeu cent fois.
- **Référence :** joueurs artificiels poussés par la curiosité, [Gordillo et al. (2021)](https://arxiv.org/abs/2103.13798v2), qui explorent une carte 3D et montrent les endroits à problème ; et surtout des défauts placés exprès, dont on connaît la liste.
- **Déjà là, à réutiliser :** `view_from`, `observe`, `press_action`, `playtest_report` (43) ; agents et rôle « qualité » (45) ; `se_brain` (66, 67) ; parties rejouables `.sesession` (111) ; parcours d'éditeur (146) ; bots de charge ; statistiques de `se_creator` (164).
- **Ce qui manque :** un joueur qui explore seul, plusieurs façons de jouer, la mesure de ce qui a été visité et la preuve rejouable de chaque défaut.
- **Livrables :** un bouton « Tester mon jeu » qui y joue seul, trouve les défauts et les montre.
  - **plusieurs joueurs :** curieux, pressé, maladroit, qui essaie de tout casser, qui suit la quête ; en local, sans service payant ;
  - **ce qu'il cherche :** plantage, trou dans le décor, blocage, objectif impossible, script en erreur, ralentissement, texte coupé, son absent, difficulté qui monte trop vite ;
  - **preuve :** chaque défaut a sa partie rejouable, sa capture, sa place sur la carte et une cause probable ;
  - **carte :** zones visitées, morts, abandons, temps passé ;
  - **suite :** l'IA propose une correction, la personne l'accepte, le testeur rejoue la même partie pour vérifier ;
  - **vite :** jeu accéléré sans image, plusieurs parties à la fois.
- **À respecter :** le testeur joue avec les touches et les règles d'un joueur, sans pouvoir caché ; il ne modifie jamais le jeu seul ; il ne remplace pas l'avis d'une vraie personne sur le plaisir de jouer, et le rapport le dit.
- **Références que le mainteneur peut fournir :** la liste des défauts qu'il a trouvés à la main dans ses propres jeux, gardée secrète jusqu'à l'essai.
- **Validé si :**
  - dans trois jeux (2D, 3D, voiture) où vingt défauts connus sont cachés, il en trouve au moins 16, avec moins de trois fausses alertes par jeu ;
  - chaque défaut signalé se reproduit en rejouant sa partie ;
  - en une heure, il visite au moins 90 % des zones qu'un joueur peut atteindre ;
  - **coût :** dix minutes de recherche sur le PC fixe, à au moins dix fois la vitesse réelle, suffisent pour un petit jeu ; rien ne reste dans le jeu exporté ;
  - **débutant :** un clic, puis une liste en français simple, du plus grave au moins grave, avec « me montrer » et « corriger » ;
  - par MCP, « joue à mon jeu et dis-moi ce qui ne va pas » rend le rapport, les preuves et la carte.
- **Mesuré le 27 décembre 2026 (PC fixe) :** 18 défauts sur 20 et aucune fausse alerte dans les trois jeux piégés ; 100 % des zones atteignables en 26 minutes pour les trois jeux ; 124 à 299 fois la vitesse réelle. Détail et limites : [`docs/testeur-ia.md`](docs/testeur-ia.md).
- **Écart, écrit en clair :** les vingt défauts ont été choisis par l'auteur du testeur. Dans un autre niveau que la scène de départ, il ne reconnaît plus son héros : ce niveau se teste en l'ouvrant dans l'éditeur.

### [x] Phase 220 — Capture d'écran en un clic dans l'éditeur
- **Vague :** feuille de route 3 (à venir ; sans dépendance)
- **Pourquoi :** montrer son jeu demande aujourd'hui l'outil de capture du système, qui prend aussi les panneaux de l'éditeur. Seule une IA branchée au moteur obtient une image propre de la scène.
- **Référence :** l'image rendue à l'écran au même instant.
- **Déjà là, à réutiliser :** rendu hors écran de `crates/client/src/capture.rs`, qui sert à l'outil MCP `screenshot` ; mode photo (164) ; registre des actions et des raccourcis de l'éditeur (`actions.rs`).
- **Ce qui manque :** un bouton et un raccourci pour la personne, dans la scène et pendant l'essai du jeu.
- **Livrables :** un bouton « Capture d'écran » sur la vue et un raccourci modifiable, qui enregistrent un PNG.
  - **depuis la scène :** la vue telle qu'on la voit, sans grille, poignées ni panneaux ; une case les garde ;
  - **pendant l'essai :** l'image du jeu avec son interface, sans mettre la partie en pause ni lâcher la souris ;
  - **taille :** celle de la vue, 1080p ou 4K ;
  - **après :** un message court montre l'image, avec « ouvrir le dossier » et « copier » ; les fichiers vont dans `captures/` du projet, avec la date, et n'entrent pas dans le jeu exporté.
- **Références que le mainteneur peut fournir :** aucune.
- **Validé si :**
  - la capture d'une scène fixe est la même image que la vue, au pixel près et à la même taille ;
  - une capture 4K pendant l'essai ne retient pas la partie plus de 100 ms sur le PC fixe, et aucun tick n'est perdu ;
  - le bouton se trouve sans aide, et marche dans un projet 2D comme 3D ;
  - par MCP, « prends une capture du jeu » range le même fichier au même endroit et rend l'image.
- **Mesuré le 27 décembre 2026 (PC fixe, RTX 5070 Ti, pendant une partie), jusqu'à l'image suivante :**
  - modèle 3D, tous les pixels calculés ou presque (0,999 au moins) : 69 à 78 ms en « high », 72 à 80 ms en « ultra » ;
  - lac de montagne : 81 à 93 ms en « high », 78 à 86 ms en « ultra » ;
  - aucun tick perdu : la boucle n'en abandonne qu'au-delà de 250 ms, et un essai compte les mêmes avec et sans capture.
- **Écart, écrit en clair :** au lac de montagne, l'image fait bien 3840 × 2160, mais elle est calculée à environ la moitié de cette largeur (0,41 à 0,55) puis agrandie, et l'aperçu le dit. Une vraie 4K de cette scène fige la vue 147 ms en « high » et 200 ms en « ultra » : la case « Toujours calculer tous les pixels » la donne, au prix de cette pause. Hors d'une partie, tous les pixels sont toujours calculés.

### [x] Phase 227 — Forge à sons : klaxons, trompes et sirènes calculés
- **Vague :** feuille de route 3 (à tout moment)
- **Pourquoi :** un son est une vibration. Le moteur calcule déjà les chocs, les pas, les pneus et les moteurs ; aucun véhicule n'avait de klaxon, et il aurait fallu des enregistrements.
- **Déjà là, à réutiliser :** voix calculées en direct et leur placement (`crates/audio/src/motor/`, `spatial.rs`), équipement répliqué des véhicules (183), mesure et écriture d'un essai en `.wav`.
- **Ce qui manque :** le modèle des avertisseurs, une touche, un outil qui part d'une phrase.
- **Livrables :** « klaxon de camion très grave » donne un avertisseur qui sonne, simulé pièce par pièce, sans fichier.
  - **modèle :** bobine, membrane et pavillon enroulé ou disque ; trompe à air ; roue dentée des années 1920 ; rebond sur la carrosserie et le sol, traîne dehors ;
  - **véhicules :** chacun a le sien d'après ce qu'il est ; touche H, entendu par les autres joueurs ;
  - **partout ailleurs :** composant `Horn` sur n'importe quel objet (port, chantier, porte) ;
  - **outil :** `horn_sound` par MCP, et la même chose dans l'Atelier de l'éditeur.
- **À respecter :** tout est simulé ; les enregistrements servent seulement de référence d'écoute.
- **Validé si :**
  - chaque avertisseur prêt sonne à moins de 2,5 % de sa note, au niveau d'un vrai (règlement 28 de l'ONU pour les voitures) ;
  - un joueur klaxonne et un autre l'entend, puis plus rien une fois relâché, même s'il descend sans relâcher ;
  - par MCP, une phrase fabrique un avertisseur, le pose, le règle, l'écrit en `.wav` et s'annule ;
  - huit avertisseurs proches coûtent moins de 1 ms par image sur le PC fixe.
- **Essais :** `crates/audio/tests/klaxons.rs`, `crates/server/tests/mecanique_en_ligne.rs`, `crates/mcp/tests/horn_tools.rs`, `crates/editor/tests/atelier.rs`. Coût sur le PC fixe, huit proches, au pire de cinq essais : voitures 0,87 ms, camions 0,74, paquebots 0,78, trains 0,91.

### [x] Phase 226 — Rapports de plantage et usage du moteur, avec l'accord de chacun
- **Vague :** feuille de route 3 (à tout moment ; rien n'est envoyé avant cette phase)
- **Pourquoi :** quand l'éditeur se ferme tout seul chez quelqu'un, l'équipe n'en sait rien. Des rapports envoyés avec l'accord de la personne montrent quoi corriger d'abord, et sur quelles cartes graphiques.
- **Déjà là, à réutiliser :** rapports `.secrash` (63) ; accord, regroupement et serveur de `se_creator` (164), qui servent aujourd'hui aux jeux des créateurs.
- **Ce qui manque :** la question posée par l'éditeur, le tri de ce qui part, la réception pour le moteur lui-même.
- **État au 27 décembre 2026 :** codée et essayée avec un serveur local, à travers un vrai réseau : accord, nettoyage, regroupement, limites, conservation, effacement, page de l'équipe, outil MCP `reports_status`. La réception est installée sur le serveur du projet, avec l'accord du mainteneur ; l'éditeur s'en sert à partir de la prochaine version. Essai refait en HTTPS depuis le PC fixe : un rapport piégé part, le serveur en compte un, puis aucun après l'effacement. Le contenu reçu, lui, a été vérifié sans donnée privée avec un serveur local du même code.
- **Livrables :** l'éditeur demande, puis envoie seulement ce qui a été accepté.
  - **deux choix séparés, refusés par défaut :** « Plantages et journaux » et « Statistiques d'usage » (outils utilisés, durée, images par seconde, matériel) ;
  - **aperçu** du contenu exact avant l'envoi ; choix modifiable à tout moment dans les paramètres ;
  - **réception** sur le serveur dédié du projet, en HTTPS, avec une taille et un nombre d'envois limités ;
  - **tri :** plantages identiques regroupés, par version et par carte graphique ;
  - **GitHub, en option :** une tâche par groupe de plantages, sans donnée personnelle, créée par le serveur ou d'un clic par l'équipe. L'éditeur ne parle jamais à GitHub : il lui faudrait une clé, et le dépôt est public ;
  - **suppression** des données sur demande, et durée de conservation limitée et affichée.
- **À respecter :** jamais de projet, de script, de conversation avec l'IA, de mot de passe, de clé ni de jeton ; chemins de fichiers et nom d'utilisateur masqués. Une IA ne peut pas donner l'accord à la place de la personne. Le moteur marche pareil après un refus ou sans Internet.
- **Validé si :**
  - sans accord, ou après un retrait, aucune requête ne part, vérifié en écoutant le réseau ;
  - un rapport rempli exprès de chemins, de clés et de noms arrive sans aucun d'eux ;
  - cent plantages identiques et trois différents donnent quatre groupes ;
  - une demande de suppression efface les données du serveur et de ses sauvegardes dans le délai annoncé ;
  - par MCP, une IA lit l'état des deux choix et l'aperçu, et ne peut pas les activer.

## Bloc BD — Un cœur à nous

### [x] Phase 218 — Notre propre ECS, à partir de Bevy
- **Vague :** feuille de route 3 (étapes 1 et 2 tôt, entre deux lots ; les suivantes après leurs mesures)
- **Pourquoi :** tous les objets d'un jeu vivent dans `bevy_ecs`, une brique que nous ne maîtrisons pas. Le mainteneur veut l'indépendance d'abord, et craint qu'elle freine le moteur un jour. Rien ne l'a encore mesuré : `banc_cpu` donne le temps de chaque étape du tick, pas la part de l'ECS.
- **Référence :** `bevy_ecs` 0.20.1 tel qu'il est aujourd'hui : même résultat, et sa vitesse comme plancher. Licence MIT ou Apache 2.0, qui permet une copie modifiée.
- **Relevé du 24 décembre 2026 :** 615 fichiers Rust le citent, dans 53 crates. L'usage est concentré : `World`, `Entity`, `Component`, `Resource` et les filtres de requête en font l'essentiel. Les endroits délicats sont peu nombreux : ordre des systèmes (`ordering.rs`), arrêt d'un système en panne (`Stepping`), détection des changements, composants retirés.
- **Déjà là, à réutiliser :** `se_ecs`, qui réexporte déjà `bevy_ecs` ; `banc_cpu` (un million d'objets) et `TickProfile` ; empreinte du monde et parties rejouables (phase 111) ; copies modifiées de Rapier et de wgpu-core dans `vendor/`, avec leur règle « même résultat ».
- **Ce qui manque :** une porte unique. Réexporter ne suffit pas : `#[derive(Component)]` et `#[derive(Resource)]` viennent de Bevy et cherchent le nom `bevy_ecs` dans les dépendances de chaque crate. Il faut donc aussi nos propres dérivations.
- **État au 25 décembre 2026 :** étapes 1 et 2 faites : porte unique, nos dérivations, banc `banc_ecs`, mesures sur le PC fixe dans `docs/decisions.md`. Les parties d'avant se rejouent à l'identique sous Windows et sous Linux, et le tick de `banc_cpu` est plus court de 13 à 20 %. Étape 3 livrée avec le lot 25 : la copie est dans `vendor/bevy_ecs`, avec un lancement des systèmes récrit et une suppression en masse plus rapide ; mesures et rejeu faits sur le PC fixe le 28 décembre par `scripts/mesures-ecs.ps1` : même résultat à 1, 4 et 16 fils, compilation à égalité, aucune ligne au-dessus de +2 %. Une ligne sur 42 a demandé une seconde mesure, plus longue (`vendor/bevy_ecs/LISEZ-MOI.md`). L'outil MCP `get_tick_profile` rend la part de l'ECS, et le tableau de fidélité suit sa vitesse. Étapes 4 et 5 faites : README, wiki, site et `CLAUDE.md` parlent de `se_ecs`, et aucun exemple Rust ne cite plus Bevy.
- **Livrables :** un moteur dont l'ECS est à nous : une porte unique, puis notre copie améliorée de `bevy_ecs`.
  - **1. une seule porte :** tous les crates passent par `se_ecs`, avec nos propres dérivations (`Component`, `Resource`, messages) ; `bevy_ecs`, `bevy_platform` et leurs types ne sont plus cités que dans `se_ecs` ; un test de la CI refuse tout retour en arrière et dit quoi écrire à la place ;
  - **2. mesurer :** banc à 100 000 puis 1 000 000 d'objets, qui isole l'ECS des règles du jeu : créer, supprimer, parcourir, ajouter ou retirer un composant, trouver ce qui a changé, lancer les systèmes à vide, de 1 à 16 fils ; puis part de l'ECS dans le tick de `banc_cpu`. Résultats suivis dans le tableau de fidélité (phase 192) ;
  - **3. notre copie améliorée :** `bevy_ecs` entre dans `vendor/`, comme Rapier, réduit à ce que SE utilise ; le banc dit quoi améliorer en premier et prouve qu'on ne perd rien. *(Choix du mainteneur, 24 décembre 2026 : pas d'ECS écrit de zéro dans cette phase.)*
  - **4. documents :** une fois la copie en place, et pas avant, `README.md` et `README.en.md`, le wiki (Architecture, Technologies), le site en français et en anglais, `CLAUDE.md`, `INDEX.md` et les guides parlent de `se_ecs`. Le journal, les décisions et l'archive gardent leur histoire ;
  - **5. exemples :** les exemples Rust du dépôt, lus par les créateurs, importent `se_ecs` et jamais `bevy_ecs`.
- **À respecter :**
  - l'étape 1 ne change aucun comportement ; elle se fait d'un bloc, entre deux lots, pour ne pas gêner les autres travaux ;
  - une copie se maintient : `LISEZ-MOI.md` liste chaque écart, et les corrections utiles de la version d'origine sont relues à chaque nouvelle version ;
  - la copie contient du code `unsafe`, comme l'original ; il reste dans `vendor/`, et tout ajout de notre part y est justifié et essayé ;
  - licence et auteurs de Bevy restent cités dans la copie et dans le `LICENCES.txt` livré avec les jeux exportés. Relevé : ce fichier ne cite aujourd'hui que SimpleEngine et les nœuds de Patine, ni Bevy ni les autres briques Rust ; la liste est donc à compléter, sans attendre la copie.
- **Références que le mainteneur peut fournir :** aucune ; seulement du temps calme sur le PC fixe pour les mesures.
- **Validé si :**
  - hors de `se_ecs` et de `vendor/`, une recherche de `bevy` dans le code, les exemples et les `Cargo.toml` ne trouve rien, et le test refuse un ajout fait exprès ;
  - la même recherche dans le README, le wiki, le site et les guides ne trouve que les mentions de licence ; un jeu exporté contient bien la licence et les auteurs de Bevy ;
  - **fidélité :** les parties enregistrées avant la phase se rejouent avec la même empreinte à chaque tick, de 1 à 16 fils, sous Windows et sous Linux ;
  - les scènes, prefabs, sauvegardes et projets d'exemple d'avant s'ouvrent sans conversion, et un client dialogue avec le serveur sans changer de version de protocole ;
  - **coût :** aucune ligne du banc ni de `banc_cpu` n'est plus lente de plus de 2 % qu'avant, mesuré dans la même séance sur le PC fixe ; la compilation complète ne s'allonge pas de plus de 5 % ;
  - chaque amélioration de la copie est écrite dans son `LISEZ-MOI.md`, avec sa mesure avant et après ;
  - **débutant :** rien ne change pour lui : mêmes scripts Luau, mêmes noms de composants, mêmes messages d'erreur, sans le mot « bevy » ;
  - par MCP, les outils d'entités et de composants rendent les mêmes réponses qu'avant, et un outil rend la part de l'ECS dans le tick.

## Bloc BE — Créer en équipe

*Version visée : 0.3. Demande et accord du mainteneur le 26 décembre 2026. Les durées et tailles sont des objectifs, pas encore mesurés. Ordre : 221, 222, 223, 224, 225.*

### [x] Phase 221 — Serveur d'équipe, panneau et comptes
- **Vague :** feuille de route 3, version 0.3 (première du bloc)
- **Pourquoi :** la collaboration de la phase 58 partage une scène entre des éditeurs ouverts en même temps, sans comptes ni chiffrement. Une équipe a besoin d'un lieu commun, toujours allumé.
- **Déjà là, à réutiliser :** rôles et console web de `se_admin` (39), sauvegardes de `se_deploy` (40), `axum`, paquet Linux des versions (éditeur, client et serveur compilés).
- **Ce qui manque :** un programme de serveur d'équipe (`se_team`), un panneau ouvert de loin, des comptes, des projets, l'installation simple.
- **Livrables :** une commande installe le serveur sur Linux et ouvre un panneau web sécurisé.
  - **installation :** programme déjà compilé, empreinte vérifiée, service, code à usage unique pour créer l'administrateur ; assistant dans l'éditeur ; mises à jour ;
  - **comptes :** invitations par lien, mots de passe en Argon2id, blocage après trop d'essais, double authentification en option, appareils connectés ;
  - **rôles par projet :** administrateur, chef de projet, développeur, testeur, lecteur, et rôles sur mesure (par type de fichier ou dossier) ;
  - **sûreté :** HTTPS même avec une simple adresse IP, utilisateur Linux sans droits, sauvegardes et restauration.
- **À respecter :** l'IA ne demande et ne lit jamais une clé SSH ni un mot de passe ; elle a au plus les droits de la personne.
- **Validé si :**
  - sur un serveur Linux neuf, on passe de la commande au panneau ouvert en moins de 5 minutes, sans modifier de fichier ;
  - chaque case du tableau des permissions est testée, y compris par des demandes envoyées sans passer par le panneau ;
  - un serveur effacé puis restauré depuis une sauvegarde retrouve ses comptes et ses projets.
- **Fait (26 décembre 2026) :** Ubuntu 24.04 neuf avec systemd, dans un conteneur et avec l'archive sur le réseau local : 1,5 s de la commande au panneau ouvert ; sur Internet s'ajoute le téléchargement (environ 7 Mo). Chaque case du tableau est testée par des demandes directes (`crates/team/tests/permissions.rs`), la restauration sur un serveur effacé aussi (`serveur.rs`, puis avec le vrai script d'installation). Fenêtre et outils MCP essayés avec un vrai serveur (`crates/editor/tests/equipe.rs`). Certificat public obtenu d'une autorité d'essai ; reste à le voir délivré par Let's Encrypt sur un serveur en ligne.

### [x] Phase 222 — Projet partagé
- **Vague :** feuille de route 3, version 0.3 (après la phase 221)
- **Pourquoi :** `se_collab` ne partage pas les fichiers : scripts, images, sons et modèles restent sur chaque PC.
- **Déjà là, à réutiliser :** manifeste par empreinte, différences et cache de `se_assets` (12), fiches `.semeta` (133).
- **Ce qui manque :** l'envoi dans les deux sens, l'historique, le travail hors ligne.
- **Livrables :** un projet entier, le même chez tous.
  - **importer un projet déjà commencé :** depuis le panneau (dossier ou `.zip`) et depuis l'éditeur (« Équipe → Envoyer ce projet »), avec vérification, liste de ce qui part et reprise après coupure ;
  - **synchronisation** de tous les fichiers, seulement ce qui a changé ;
  - **historique :** qui a changé quoi, retour en arrière, versions nommées ;
  - **hors ligne :** on continue sur sa copie ; deux versions qui se croisent sont gardées toutes les deux ;
  - **version du moteur** comparée à la connexion, avec un message clair.
- **À respecter :** le dossier d'origine n'est jamais effacé ; un projet du même nom n'est jamais écrasé ; un fichier qui semble contenir un secret est signalé avant l'envoi.
- **Validé si :**
  - le même projet importé par le panneau et par l'éditeur donne deux copies identiques ;
  - un projet de 5 Go s'ouvre sur un second PC, identique fichier par fichier ;
  - une coupure pendant l'envoi reprend sans recommencer ni abîmer un fichier ;
  - deux PC modifient le même fichier hors ligne et aucune des deux versions n'est perdue.
- **Fait (26 décembre 2026) :** un projet de 6 Go (30 045 fichiers) envoyé puis ouvert dans un second dossier, avec trois coupures à l'aller et trois au retour, est identique fichier par fichier (essai `gros_projet`, serveur et les deux copies sur la même machine : 66 s et 53 s ; le réseau s'y ajoute). Même copie par le panneau et par l'éditeur, reprise, et deux versions gardées : `crates/team/tests/projets.rs`. Panneau essayé dans Chromium avec le serveur arrêté en plein envoi ; fenêtre et outils MCP avec deux éditeurs et un vrai serveur (`crates/editor/tests/equipe.rs`). Reste à voir : deux PC réels sur Internet, et Windows.

### [x] Phase 223 — Travail en direct, réservations et « Qui fait quoi »
- **Vague :** feuille de route 3, version 0.3 (après la phase 222)
- **Pourquoi :** deux personnes, ou leurs IA, peuvent faire le même travail sans le savoir, ou se gêner.
- **Déjà là, à réutiliser :** scène en direct, présence et plages d'identifiants de `se_collab` (58), système de commandes, outils MCP `collab_*`.
- **Ce qui manque :** les réservations, les notes, le passage par le serveur d'équipe.
- **Livrables :** toute l'équipe travaille en même temps, avec l'IA de chacun.
  - **scène** modifiable à plusieurs ; script, prefab, image, son et modèle par une personne à la fois ;
  - **réservations** d'un objet, d'un fichier, d'un dossier, d'une zone ou d'une scène, prises seules ou à la demande, libérées après 30 minutes sans activité (réglable) ; bouton « Demander la place » ;
  - **« Qui fait quoi » :** liste dans l'éditeur et le panneau, avec une note de chaque IA ;
  - **MCP :** voir, réserver, libérer, noter, demander la place, lire l'historique.
- **À respecter :** c'est le serveur qui refuse, pas la bonne volonté des IA ; la note d'un autre est une information, jamais un ordre.
- **Validé si :**
  - dix éditeurs, dont cinq pilotés par une IA, travaillent une heure et finissent avec le même projet ;
  - une modification arrive chez les autres en moins de 200 ms avec 50 ms de réseau ;
  - par MCP, une IA qui vise une partie réservée est refusée, dit qui l'occupe et propose autre chose ;
  - une réservation oubliée se libère seule sans perdre de travail.
- **Fait (26 décembre 2026) :** dix éditeurs, dont cinq pilotés par une IA, ont travaillé une heure sur le même projet, avec 156 528 gestes acceptés et 98 673 refusés par le serveur, et finissent avec la même scène. Une modification arrive chez les autres en 78 ms (médiane) et 104 ms au pire avec 50 ms de réseau. Essais : `crates/team/tests/direct.rs` et `crates/editor/tests/equipe.rs`. Dix éditeurs sans fenêtre sur une même machine : reste à voir sur de vrais PC, par Internet.

### [x] Phase 224 — Serveurs de test de l'équipe
- **Vague :** feuille de route 3, version 0.3 (après la phase 222)
- **Pourquoi :** le bouton Déployer actuel demande les sources du moteur, et Docker ou SSH.
- **Déjà là, à réutiliser :** `server`, vérification qu'un joueur peut entrer et suivi de `se_deploy` (40).
- **Ce qui manque :** le lancement par le serveur d'équipe, l'isolement, les limites.
- **Livrables :** un bouton « Déployer un serveur de test » dans l'éditeur et sur le panneau, et par MCP.
  - état actuel ou version nommée ; lien pour rejoindre ; joueurs, mémoire et journal ; redémarrer, arrêter ;
  - limites par projet et arrêt automatique après deux heures sans joueur ; données séparées du projet.
- **À respecter :** seul un compte autorisé peut lancer un serveur ; ces serveurs servent à essayer, pas à ouvrir le jeu au public.
- **Validé si :**
  - du clic à la partie rejointe, il faut moins de 30 secondes pour un petit jeu déjà synchronisé ;
  - un script qui boucle sans fin ou remplit la mémoire ne gêne ni l'équipe ni les autres serveurs ;
  - un développeur sans ce droit est refusé, par le bouton comme par MCP.
- **Fait (26 décembre 2026) :** « Le loup », déjà partagé, se rejoint moins d'une seconde après le clic (serveur et joueur sur la même machine). Trente secondes à côté d'une boucle sans fin, d'un tableau et d'un monde qui grossissent sans arrêt : la partie voisine continue, le serveur d'équipe répond en 2 ms, et le monde trop gros est arrêté à sa limite. Refus sans le droit, par la fenêtre et par MCP : `crates/server/tests/essais_equipe.rs`. Installation essayée sur un Ubuntu 24.04 neuf (conteneur) : chaque partie a son utilisateur jetable et ne voit ni les projets, ni les comptes. Pour rejoindre : un bouton dans l'éditeur, une adresse et un mot de passe à copier dans le panneau. Reste à voir : un vrai serveur sur Internet, et la limite de mémoire de l'ensemble (75 %), que le conteneur d'essai ne permettait pas de vérifier.

### [x] Phase 225 — Aperçus, démos et retours
- **Vague :** feuille de route 3, version 0.3 (après la phase 224)
- **Pourquoi :** un testeur doit voir et essayer le jeu sans installer l'éditeur.
- **Déjà là, à réutiliser :** export du jeu (16), client navigateur (38), fiches de `se_creator` (164).
- **Ce qui manque :** une place pour les démos dans le panneau, et le retour des bugs dans l'éditeur.
- **Livrables :** images, vidéos et démos dans le panneau ; signalement d'un bug avec capture, version et endroit de la carte, repris dans l'éditeur ou par MCP.
- **À respecter :** publier une démo demande le oui d'une personne. Dans le navigateur, seuls les jeux en ligne marchent aujourd'hui : un jeu solo se télécharge.
- **Validé si :**
  - un testeur sans SimpleEngine rejoint une démo et signale un bug en moins de 3 minutes ;
  - ce bug s'ouvre dans l'éditeur au bon endroit et dans la bonne version.
- **Fait (26 décembre 2026) :** dans un vrai navigateur, sans compte ni SimpleEngine, un testeur ouvre le lien d'une démo du « Loup », entre dans la partie en 2 secondes et envoie son bug 22 secondes après avoir ouvert la page, avec la capture, la version et l'endroit. L'éditeur l'ouvre ensuite dans la même scène, au même endroit, objet voisin choisi ; le projet ayant changé entre-temps, il ouvre une copie de la version du testeur. Même chose par MCP, et avec un jeu 3D. Essais : `crates/server/tests/essais_equipe.rs` et `crates/team/tests/vitrine.rs`. Une IA prépare une démo, seule une personne la publie. Reste à voir : de vrais testeurs, sur leurs téléphones et par Internet.

### [x] Phase 228 — Boîte noire : tout ce que le moteur mesure, relu par l'IA
- **Vague :** feuille de route 3 (à tout moment)
- **Pourquoi :** quand un jeu rame, il faut aujourd'hui lancer une mesure, rejouer la même chose et savoir lire le résultat. Une IA branchée au moteur n'a aucune trace de ce qui s'est passé pendant qu'on jouait.
- **Déjà là, à réutiliser :** profileur des images (63), profil du tick (98), mémoire des modèles et chargement à la demande (94), budget des simulations (184), rapport de mémoire (101).
- **Ce qui manque :** un enregistrement permanent, l'état de la machine, et le lien entre les deux.
- **Livrables :** le moteur note seul, deux fois par seconde, tout ce qu'il sait, et répond à « pourquoi mon jeu a ramé ? ».
  - **mesures :** FPS, durée des images et pire image, logique, rendu, carte graphique, processeur, RAM, mémoire vidéo, disque, objets, physique, sons, place de la caméra ;
  - **mémoire :** ce qui la remplit, par famille puis par fichier ;
  - **à-coups et événements :** la cause de chaque image longue, et ce que l'IA ou la personne venait de faire ;
  - **format :** fichier `.seblackbox`, une ligne de texte par mesure, lisible même après un plantage ;
  - **constats :** en français simple, du plus grave au moins grave, avec les nombres et le moment ;
  - **éditeur :** courbes en direct et constats en haut du panneau **Profileur**.
- **À respecter :** une valeur que la machine ne donne pas est dite absente, jamais inventée ; un lien entre deux courbes n'est pas présenté comme une preuve ; rien ne quitte l'ordinateur.
- **Validé si :**
  - une partie où la RAM se remplit donne le moment, la baisse de FPS liée et ce qui a rempli la mémoire ;
  - enregistrer coûte moins de 0,1 ms par image, avec 50 000 objets ;
  - par MCP, « pourquoi mon jeu a ramé ? » reçoit la réponse sans rien lancer avant ;
  - sur le PC fixe, charge de la carte et mémoire vidéo sont lues, et les FPS sont les mêmes avec et sans enregistrement, à 1 % près.
- **Essais :** `crates/debug/src/blackbox/tests.rs`, `crates/client/src/blackbox.rs` (coût), `crates/mcp/tests/blackbox_tools.rs`. Coût dans le conteneur, 50 000 objets, sans optimisation : 0,025 ms par image.
- **Mesuré sur le PC fixe** (RTX 5070 Ti, lac de montagne avec ses modèles, 1920 × 1080) : durée des images changée de -0,5 % ± 1,2 % par l'enregistrement, sur 28 blocs, une fois retirée la variation due à la caméra qui tourne ; l'écart est donc sous ce que l'essai sait voir. Mémoire vidéo : 3 895 Mo pour la boîte noire comme pour `nvidia-smi`, charge 100 % contre 99 à 100 %.

## Ordre conseillé

*Ordre proposé pour la feuille de route 3 entière. Les phases 121, 124, 173, 174, 176 et 177, citées comme dépendances, viennent des vagues précédentes.*

| Vague | Phases | Pourquoi là |
|---|---|---|
| A. Mesurer et partager le temps | 192, puis 218 (étapes 1 et 2), 184 et 179 | Le tableau de fidélité montre chaque écart ; la porte unique de la 218 passe avant que d'autres phases citent encore `bevy_ecs` ; le socle 184, avec son budget commun, rend les suivantes presque gratuites. La copie améliorée de la 218 attend ses mesures |
| B. Bases du réalisme | 186, 181, 185, 182, 190, 204, 211 | Lumière, corps, liquides, voiture, marche et matières servent à presque tout le reste |
| C. Ce qui s'appuie dessus | 183, 187, 188, 189, 191, 193, 194, 195, 205, 210 | 188 après 176 ; 193 et 210 après 186 (210 aussi après 124) ; 194, 189, 191 et 205 après 184 |
| D. Nature, gestes et machines | 178, 196, 197, 198, 199, 200, 201, 202, 203, 206, 207, 208, 209, 212, 219 | 196 et 197 après 185 ; 198 après 197 ; 199 après 177, 181 et 190 ; 200 après 193 et 181 ; 201 après 181 ; 202 après 190 et 201 ; 206 après 194 ; 207 après 182 et 194 ; 208 après 196 ; 209 après 183 et 205 ; 212 après 121, 185 et 186 ; 219 après 183 et 195 |
| E. Petite IA | 213 | Elle apprend du calcul exact : 181 et 189 doivent être finies, et 173 pour la lumière |
| En parallèle, à tout moment | 180, 214, 215, 216, 217, 220, 226, 227, 228 | Pour les débutants, sans attendre le réalisme ; 216 et 217 après 192, et 217 de préférence avant 214 |
| Pour la version 0.3 | 221, 222, 223, 224, 225 | Serveur d'équipe : chaque phase s'appuie sur les précédentes ; 224 peut commencer dès la fin de 222 |

## Références que le mainteneur peut encore fournir

*Un téléphone suffit : plan fixe, sans zoom, avec un mètre ou un objet de taille connue dans l'image, la date, le lieu et ce qui a été mesuré. Le son se prend sans traitement. Aucune prise dangereuse, et l'accord écrit de toute personne reconnaissable. Rien n'est obligatoire : sans elles, les phases utilisent les mesures publiées.*

| Priorité | À filmer, photographier ou enregistrer | Phases |
|---|---|---|
| 1 | Vidéo du liquide, déjà annoncée | 185 |
| 1 | Visage volontaire de face, de profil et à contre-jour avec une charte grise ; gros plan d'un œil ; mèche sous une seule lampe | 193 |
| 1 | Route qui se mouille puis sèche ; gerbe d'eau d'une voiture à vitesse connue ; orage avec le son | 194 |
| 1 | Objets lâchés de 50 cm sur deux sols, dix pas sur cinq sols, voiture à 1 000, 2 000 et 3 000 tr/min, micro à 1 m | 195 |
| 2 | Plage en plan fixe et mer du large par vent connu | 196 |
| 2 | Objets du quotidien saisis de près ; saut, muret, nage et marche chargée de profil | 201, 202 |
| 2 | Dix phrases et huit émotions filmées de face | 200 |
| 2 | Latte, brique et tasse cassées au ralenti, avec protections | 204 |
| 2 | Même scène à trois ouvertures et deux vitesses ; piscine, verre d'eau et loupe au soleil | 210, 212 |
| 3 | Chien, cheval ou vache au pas et au trot ; nuée d'oiseaux | 199 |
| 3 | Filet d'eau sur du sable ; falaise, éboulis et rocher avec une échelle | 197, 198 |
| 3 | Corde pendue et enroulée, palan avec peson, cric hydraulique | 205, 209 |
| 3 | Acier laissé dehors, voiture avant et après la boue ; sculpture et température d'un pneu | 206, 207 |
| 3 | Vidéo de bord d'un avion avec instruments, bateau en giration avec trace GPS | 208 |
| 3 | Ciel de nuit et lune avec lieu et heure exacts | 211 |
| 3 | Vingt objets photographiés sous tous les angles, mesurés et pesés ; essais entre amis sur plusieurs réseaux ; une personne débutante chronométrée ; liste secrète de défauts | 216, 215, 214, 217 |

## Pour une feuille de route 3.1 ou 3.2

*Autres calculs que la petite IA de la phase 213 pourrait remplacer. Rien n'est décidé, et les trois essais de la 213 ont été négatifs : avant tout réseau, mesurer sur le PC fixe que le calcul allégé seul est assez rapide.*

- **Fumée, feu et mer :** un calcul grossier donne le mouvement, le réseau ajoute les détails fins.
- **Nuages :** il devine l'éclairage intérieur, très long à calculer.
- **Personnages lointains :** il donne une marche crédible sans tout calculer.
- **Réglages :** il propose tout de suite les bons réglages de chaque PC, vérifiés ensuite par la phase 175.

# Repères

## Jalons

| Jalon | Après la phase | Signification |
|---|---|---|
| Premier jeu public | 65 | Un vrai jeu en ligne |
| Technos maison | 85 | Nos équivalents libres des technologies AAA |
| Version 0.2 | 109 | Un débutant crée son premier jeu sans terminal |
| Socle solide | 110, 111, 114, 115, 120, 135, 149, 150, 152 | Un monde physique commun, des objets attachés, des scripts qui réagissent, un moteur qui survit aux plantages |
