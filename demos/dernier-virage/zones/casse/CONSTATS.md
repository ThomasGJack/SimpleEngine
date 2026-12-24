# La casse (E1)

En 90 secondes, briser le plus d'objets possible : murs de brique, vitres, vases et caisses. E sur un levier rouge tire le canon voisin, qui balaie tout seul ; le clic gauche tire. Le premier coup de canon lance la manche. À la fin, le score et le record s'affichent 12 secondes, puis tout se reconstruit.

## Placement

- Disque de 40 m, sol à y = 0, cibles vers +X, entrée côté −X, donc vers le parking (portique à x = −34). Emplacement prévu : E1 (130, 50).
- Ne pas reprendre les entités `essai/…` (ciel, sol, caméra) : elles servent à lancer la zone seule.
- Heure d'essai : 14 h 30. La zone ne change ni l'heure ni la météo.
- Le dossier est une ressource : le script part de `casse/server/main.luau` avec `--resources demos/dernier-virage/zones`. Un script de serveur rangé dans `assets/scripts` ne tournerait pas en ligne.
- Déplacer ou tourner toute la zone, `casse/origine` comprise : le script lit cette entité pour orienter les canons.
- L'arme (sans dégâts aux joueurs) est donnée à l'entrée de la zone et reprise à la sortie.

Essai seul : `server --config demos/dernier-virage/zones/casse.seserver --resources demos/dernier-virage/zones`

## Essayé

Les parties au clavier datent d'avant le quart de tour qui met l'entrée vers le parking. Après ce quart de tour, essai avec deux clients sans fenêtre : leviers, canons (les boulets partent bien vers +X), 13 cibles brisées sur 31 en 24 s, 20 Hz tenus. Avec la caméra fixe actuelle, qui regarde vers −Z, les cibles sont à droite de l'image : la zone attend la caméra du joueur.

Serveur et clients du lot 8 (914937d6), 22 décembre 2026, conteneur de 4 cœurs partagé avec d'autres essais.

- Deux fenêtres, au clavier et à la souris : une manche entière (13 objets brisés sur 31, 1060 points, scores des deux joueurs), fin, reconstruction, puis départ d'une deuxième manche.
- Pendant cette partie : 20 Hz tenus, tick moyen de 6,6 à 14,9 ms par tranche de 10 s, pire tick 100 ms (écroulement des murs). Jusqu'à 17,9 Ko/s par joueur.
- Reconstruction contrôlée sur deux manches : les 31 cibles reviennent à moins de 5 cm de leur place.
- La hausse des canons est passée de 4 à 5,5 degrés après la partie au clavier : à 4 degrés, le boulet butait sur l'étagère du milieu. En 36 s de tir continu des trois canons : 19 à 21 objets brisés au lieu de 12. Essayé avec des clients sans fenêtre.

## Ce qui marche

- `destruction_object` pour les murs, vitres, vases et caisses ; `on_break` donne l'auteur, donc un score par joueur.
- `destruction.object{ id, repair = true }` remet l'objet entier ; il faut remettre sa place soi-même.
- `nav_door_add` sert de levier (`NavDoor.latched`), utilisable avec E.
- Les débris, l'affichage et le score sont les mêmes chez les deux joueurs.

## Défauts et manques du moteur

- **Une caisse s'écrase sous deux caisses identiques posées dessus.** `destruction_object` avec `kind = "crate"`, 0,8 m de côté : au chargement, celle du bas se brise sans aucun choc (`destruction_state` : `rubbles: 2, loose: 24`). Les caisses sont donc posées au sol.
- **`on_break` arrive plusieurs fois pour le même objet**, jusqu'à cinq dans le même tick pour une vitre. Le script marque la cible pour ne la compter qu'une fois ; la documentation devrait le dire.
- **`action_perform` peut faire bannir le joueur.** L'appel est compté comme un geste du joueur : « Tu es banni de ce serveur encore 57 min : triche détectée (impossible_action) : 21 gestes impossibles en 1 min (dernier : porte 88 hors de portée : 9.1 m (1.8 m)) ». Le ban reste dans `.simpleengine/save/admin/sanctions.json`, même avec `--no-database`. `admin_unban` le lève.
- **Pics de tick** de 50 à 130 ms quand plusieurs murs s'écroulent ensemble, au-dessus des 50 ms du pas.
- **Script au-dessus de son budget** par moments : « script lent : 2165 µs ce tick pour un budget de 2000 µs (voir le rapport script_budget) », en partie parce que la machine était chargée.
- Un script client en ligne ne peut pas lire les touches (`input` absent) : tout passe par E, le clic et les zones.

## Pas vérifié

- Plus de deux joueurs, et la fluidité de l'image : la carte graphique est simulée ici (environ 4 images/s par fenêtre).
- La zone tournée ou déplacée à sa place définitive.
