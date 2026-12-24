# Démos techniques

Des jeux et des scènes qui montrent ce que le moteur sait faire. Elles sont lourdes : ni l'installeur ni l'image du serveur ne les contiennent. Pour apprendre, partir plutôt de [`examples/`](../examples).

| Démo | Ce qu'elle montre | La lancer, depuis la racine du dépôt |
|---|---|---|
| [`dernier-virage`](dernier-virage/LISEZMOI.md) | Course à six en ligne, puis une carte libre : voitures qui se déforment, feu, eau, électricité, saisons, avions, bateaux | `cargo run --release -p server -- --config demos/dernier-virage/assets/course.seserver --bind 127.0.0.1`, puis `cargo run --release -p client -- --connect 127.0.0.1:5000 --name Joueur1 --assets demos/dernier-virage/assets` |
| `maison-electrique` | Six pièces branchées pour de vrai ; un cordon trop court chauffe, puis le disjoncteur du salon saute | `cargo run --release -p client -- demos/maison-electrique/assets/scenes/maison.sescene` |

Modèles, textures et sons sont fabriqués par les scripts rangés à côté d'eux ; rien n'est repris d'ailleurs. Les noms de voitures et de lieux sont inventés.

Une démo se met à jour avec le moteur : `crates/client/tests/maison_electrique.rs` et `crates/server/tests/demos.rs` vérifient qu'elles s'ouvrent toujours.
