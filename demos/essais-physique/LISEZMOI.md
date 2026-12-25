# Essais de physique

Dix scènes dont le résultat est connu d'avance. Les valeurs, les trajectoires et les vidéos à comparer sont dans [`docs/reference-physique`](../../docs/reference-physique/README.md).

| Scène | À regarder |
|---|---|
| `01_chute_vide_air` | Dans le vide, la boule, le ballon et la feuille arrivent ensemble ; dans l'air, non |
| `02_rebonds` | Chaque balle remonte à e² fois sa hauteur de départ |
| `03_gravite_mondes` | Le même saut sur la Lune, Mars, la Terre et Jupiter |
| `04_frottement` | La même poussée sur 20, 40 et 200 kg |
| `05_pente_inertie` | Plus un objet est creux, plus il roule tard |
| `06_tir_trainee` | Quatre tirs à 45°, freinés par l'air ; objets dessinés trois fois plus gros |
| `07_impact_masse` | Une balle de 1 kg et un boulet de 60 kg contre le même mur |
| `08_flottaison` | Une sphère s'enfonce selon sa densité |
| `09_portance_decollage` | L'avion quitte la piste vers 30 m/s |
| `10_decrochage` | Au-delà de 16° d'incidence, l'aile ne porte plus |

Ouvrir `essais-physique.seproj` dans l'éditeur, choisir une scène, puis lancer le jeu. La caméra est celle de la vidéo.

Demander à une IA branchée au moteur : « vérifie la physique du moteur ». L'outil `physics_trials` rejoue les dix essais et rend un tableau des écarts.

Les scènes viennent de `crates/trials/src/scenes.rs`. Après un changement : `SE_ECRIRE=1 cargo test -p se_trials --test dix_essais`.
