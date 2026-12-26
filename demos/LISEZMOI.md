# Démos techniques

Des jeux et des scènes qui montrent ce que le moteur sait faire. Elles sont lourdes : ni l'installeur ni l'image du serveur ne les contiennent. Pour apprendre, partir plutôt de [`examples/`](../examples).

| Démo | Ce qu'elle montre | La lancer, depuis la racine du dépôt |
|---|---|---|
| [`dernier-virage`](dernier-virage/LISEZMOI.md) | Course à six en ligne, puis une carte libre : voitures qui se déforment, feu, eau, électricité, saisons, avions, bateaux | `cargo run --release -p server -- --config demos/dernier-virage/assets/course.seserver --bind 127.0.0.1`, puis `cargo run --release -p client -- --connect 127.0.0.1:5000 --name Joueur1 --assets demos/dernier-virage/assets` |
| [`piste-essais`](piste-essais/LISEZMOI.md) | Un break diesel dont le moteur, la boîte, la direction et la suspension bougent pour de vrai, sur une piste d'essai de constructeur | `cargo run --release -p client -- --project demos/piste-essais` |
| [`circuit-cevenne`](circuit-cevenne/LISEZMOI.md) | Une course de six breaks sur une route de montagne, seul ou en ligne | `cargo run --release -p client -- --project demos/circuit-cevenne` |
| [`voiture-reference`](voiture-reference/LISEZMOI.md) | Une berline comparée à une vidéo de référence sur cinq essais, avec la charge de chaque roue à l'écran | `cargo run --release -p client -- --project demos/voiture-reference` |
| `maison-electrique` | Six pièces branchées pour de vrai ; un cordon trop court chauffe, puis le disjoncteur du salon saute | `cargo run --release -p client -- demos/maison-electrique/assets/scenes/maison.sescene` |
| [`essais-physique`](essais-physique/LISEZMOI.md) | Dix scènes de physique au résultat connu, filmées comme leurs vidéos de référence : chute, rebonds, gravités, frottement, pente, tir, choc, flottaison, décollage, décrochage | `cargo run --release -p client -- --project demos/essais-physique` |
| [`lac-de-montagne`](lac-de-montagne/LISEZMOI.md) | Le monde de référence du rendu : un village au bord d'un lac au coucher du soleil, filmé toujours de la même façon (modèles à fabriquer d'abord) | `cargo run --release -p client -- --project demos/lac-de-montagne` |
| [`sable-neige-boue`](sable-neige-boue/LISEZMOI.md) | Trois essais en vrais grains au résultat connu : cylindre lâché, pas d'une personne, roue chargée | `cargo run --release -p client -- --project demos/sable-neige-boue` |

Modèles, textures et sons sont fabriqués par les scripts rangés à côté d'eux ; rien n'est repris d'ailleurs. Les images du lac de montagne ont été générées avec Higgsfield. Les noms de voitures et de lieux sont inventés.

Une démo se met à jour avec le moteur : `crates/client/tests/maison_electrique.rs`, `crates/client/tests/sols_meubles_mcp.rs`, `crates/server/tests/demos.rs`, `crates/server/tests/piste_essais.rs` et `crates/server/tests/voiture_reference.rs` vérifient qu'elles s'ouvrent toujours.
