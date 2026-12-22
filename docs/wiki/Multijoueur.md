# Multijoueur

SimpleEngine est conçu pour les jeux en ligne **massifs à rythme lent** : jusqu'à **1000 joueurs par serveur**, et davantage avec le sharding.

## Le modèle

- **Serveur autoritaire** : le serveur (programme `server`, sans fenêtre) exécute toute la logique à **20 ticks par seconde** (10 pour les entités lointaines). Il décide seul des résultats.
- **Client** : il affiche, **prédit** le déplacement du joueur local (pas de latence ressentie) et **interpole** les autres. Pas de rollback.
- **Transport** : UDP via `renet2`.

## Des personnages solides

Les joueurs ne traversent ni les murs, ni le terrain, ni les véhicules. Le serveur décide, et le client applique la même règle pour répondre sans attendre. Tout marche sans réglage ; la section `[character]` du `.seserver` change la taille ou le saut :

```toml
[character]
height = 1.8        # taille debout (m)
step_height = 0.35  # marche franchie sans sauter (m)
max_slope = 50      # pente la plus raide (degrés)
jump_height = 1.0   # hauteur d'un saut (m)
```

Pour que les joueurs courent en tenant **Maj** (bouton « Courir » au tactile), ajoutez une vitesse de course. L'élan et l'endurance sont facultatifs :

```toml
sprint_speed = 2.5      # vitesse de course, en multiple de la marche (1 = on ne court pas)
acceleration = 8.0      # élan (m/s²) ; 0 = vitesse atteinte tout de suite
braking = 12.0          # freinage (m/s²) ; 0 = arrêt immédiat
stamina = 6.0           # secondes de course avant l'essoufflement ; 0 = sans limite
stamina_recovery = 8.0  # secondes pour récupérer
```

L'outil MCP `walk_settings` change ces valeurs en pleine partie, pour tous les joueurs à la fois.

### Des animations qui suivent le joueur

Donnez un graphe d'animation aux joueurs (`AnimGraph`) : le serveur remplit les paramètres suivants dès que le graphe les déclare, sans script.

| Paramètre | Valeur |
|---|---|
| `walk.speed` | vitesse au sol (m/s) |
| `walk.rise` | vitesse verticale en l'air (m/s, négative en chute) |
| `walk.grounded`, `walk.crouched`, `walk.winded` | au sol, accroupi, essoufflé (0 ou 1) |
| `drive.seat` | 0 à pied, 1 au volant, 2 et plus passager |
| `drive.steer` | volant, de -1 (gauche) à 1 (droite) |

Dans un jeu 2D, `view = "side"` donne un jeu de plateforme et `view = "top_down"` une vue de dessus.

## Économiser la bande passante

- **Zones d'intérêt** (AOI) par grille de ~50 m : chaque joueur ne reçoit que les cellules voisines.
- **Deltas** : seuls les changements sont envoyés.
- **Quantification** : positions sur 16 bits, priorité par distance.
- Objectif : **moins de 20 Ko/s par joueur**. Mesuré : 4 Ko/s avec 1000 bots, 8 Ko/s dans une foule serrée.

Les composants envoyés aux clients sont **marqués explicitement** (registre de réplication) : rien ne part sur le réseau par accident. Ce qui se voit ou s'entend dans une scène (lampes, feux, eau, tuiles, sons…) en fait partie, sans réglage.

Un grand sol, un lac ou un son qui porte loin restent connus du joueur à proportion de leur taille. Pour un objet à garder visible de plus loin, posez `{"NetReach": 400}` : le rayon, en mètres.

## Des gestes sans attente

Ouvrir une porte, ramasser un objet (touche E) ou tirer (clic gauche) se voit **dès l'image suivante**, même à 150 ms de latence. Le serveur vérifie ensuite et confirme ; s'il refuse, tout revient en douceur. En 3D, un tir touche la tête, le torse, les bras ou les jambes, là où le tireur les voyait.

Rien à programmer : demandez à l'IA de poser une porte (`nav_door_add`) ou un objet (`action_object_add`). Sur un serveur en marche, `action_probe` mesure ce que ressent un joueur à la latence de votre choix.

## Fluide même sur une mauvaise connexion

En Wi-Fi ou en 4G, des paquets se perdent et d'autres arrivent en retard. Les autres joueurs continuent pourtant d'avancer sans à-coups : leur retard d'affichage s'allonge juste ce qu'il faut, et leur mouvement est prolongé un court instant quand le serveur se tait.

En jeu, **F8** affiche l'état de la connexion : aller-retour, pertes, débit et une barre par dixième de seconde (rouge : une mise à jour du serveur manque).

Tout marche sans réglage. La section `[smoothing]` du `.seserver`, ou l'outil MCP `net_smoothing` en cours de partie, change les limites :

```toml
[smoothing]
min_delay_ms = 100   # retard sur une bonne connexion
max_delay_ms = 200   # retard maximal quand elle se dégrade
extend_ms = 250      # durée du mouvement prolongé
```

`net_probe` connecte deux joueurs témoins avec les pertes et la variation de votre choix, puis compte les sauts et les arrêts visibles.

## Persistance

Les joueurs et le monde sont sauvegardés dans **PostgreSQL** par lots, et à chaque déconnexion. Un joueur coupé se **reconnecte par jeton** et retrouve sa position.

Chaque joueur garde aussi son inventaire, son argent, ses compétences et ses quêtes. Un changement est écrit sur le disque du serveur avant d'être montré : si le serveur plante ou si la base est coupée, rien n'est perdu. Pour garder autre chose, listez les composants dans le `.seserver`, ou demandez-le à l'IA (outil `player_save`) :

```toml
[player_save]
keep = ["Inventory", "Wallet", "Skills", "QuestLog"]   # à l'abri dès qu'ils changent
periodic = ["Job", "CriminalRecord", "Data"]           # une fois par seconde
```

### Vérifier que votre serveur tient la durée

```
server --endurance essai-24h
```

Un serveur témoin tourne pendant 24 h avec 1000 bots et 50 joueurs, pendant que le réseau, la base et le serveur sont coupés à tour de rôle. `essai-24h/rapport.html` dit si la mémoire est stable, si des objets ont été perdus et si le serveur a tenu sa cadence. Il faut une base PostgreSQL (`SE_DATABASE_URL`). Ajoutez `--endurance-seconds 600` pour un premier essai de dix minutes, ou demandez à l'IA : `endurance_start`, `endurance_status`, `endurance_stop`.

## Au-delà de 1000 joueurs

- **Sharding** : plusieurs serveurs se partagent la carte ; un joueur passe d'une zone à l'autre sans le voir.
- **File d'attente** et liste de serveurs, comptes.
- **Voix et chat de proximité**, canaux radio et téléphone. La voix est encodée en Opus : environ 2,7 Ko/s par personne qui parle.
- **Sons du monde** : une caisse qui tombe au serveur s'entend chez tous les joueurs proches, au moment où ils la voient toucher le sol.

## Sécurité et exploitation

- **Anti-triche** : 13 types de triche détectés (test `crates/server/tests/anticheat.rs`).
- **Administration web** (joueurs, bannissements, métriques), outils RGPD.
- Voir [Déployer un serveur](Deployer-un-serveur).

## Une ville habitée en un composant

`assets/ville_rp.seserver` lance la démo publique : une ville procédurale avec piétons, circulation, voitures à conduire et commerces.

```
cargo run --release -p server -- --config assets/ville_rp.seserver
cargo run --release -p client -- --connect 127.0.0.1:5000
```

Toute la ville tient dans un composant de la scène. Changer la graine donne une autre ville :

```json
{ "LivingCity": { "seed": 65, "size": [600, 600], "walkers": 1500, "cars": 400, "shops": 40 } }
```

Pour distribuer un jeu qui rejoint votre serveur au lancement, placez à côté de l'exécutable un fichier `multijoueur.toml` :

```toml
version = 1
connect = "mon-jeu.fr:5000"
```

## Tester avec des bots

```bash
server --headless --bots 200     # 200 joueurs simulés dès le démarrage
```

L'outil MCP `spawn_bots(n)` ajoute n joueurs simulés ; `server_metrics` donne le temps par tick et la bande passante.

## Jouer dans le navigateur (Toile)

Un serveur peut accueillir des joueurs **navigateur** à côté des joueurs PC, dans la même partie. Il suffit d'ouvrir la section `[web]` du `.seserver` :

```toml
[web]
websocket_port = 5001      # secours, marche partout
webtransport_port = 5002   # plus rapide (UDP), certificat créé tout seul
```

Derrière un proxy qui sert le WebSocket en `wss://` (Caddy, nginx : obligatoire quand la page est en HTTPS), ajouter `websocket_tls_proxy = true` dans `[web]` et donner à la page l'adresse publique (`?ws=wss://mon-site/ws`). Sans cette ligne, la page reste bloquée sur « connexion… » puis s'arrête avec `ConnectionRequestTimedOut`.

Au démarrage, le serveur affiche l'adresse à donner à la page (`index.html?wt=…&cert=…&ws=…`). La page elle-même se construit en un clic : bouton **Build web** de l'éditeur, `sebuild --web`, ou en demandant à l'IA (`build_game` avec `platform: "web"`). Le dossier `dist/web` se sert avec n'importe quel serveur HTTP.

Quand le projet a un `.seserver` avec la section `[web]`, la page construite connaît déjà son serveur : il suffit de l'ouvrir. `create_game` écrit cette section.

Le navigateur dessine le jeu avec le même moteur de rendu que le PC : sprites 2D, modèles 3D animés, soleil, ciel, lampes, feux, fumées, particules, matières, marques et herbe. Il joue aussi les sons posés dans la carte, dès que le joueur a cliqué ou appuyé sur une touche. Les images, modèles et sons viennent du dossier `assets/` placé à côté de la page (le build web le copie quand on lui donne le projet).

Sur un écran tactile, un doigt glisse pour marcher et un second fait sauter. Si la connexion tombe, la page reprend la partie toute seule pendant deux minutes ; recharger la page la garde aussi. `&debug=1` dans l'adresse affiche l'état technique.

La 3D demande WebGPU (Chrome, Edge, Firefox et Safari récents) ; avec WebGL2 seul, la 2D marche et un jeu 3D montre une vue simplifiée avec un message. Le navigateur ne fait pas encore : la voix, les scripts et les écrans d'interface côté client, les personnages composés, le dessin du terrain, l'eau, les drapeaux, les panneaux, les véhicules de l'atelier, le tir à la souris et, en 2D, les grilles de tuiles, les lumières et les décors à défilement. Un jeu qui en dépend se joue sur PC.

Avec `secure = true`, chaque joueur, navigateur compris, entre avec son propre jeton. Le service de connexion du jeu (un administrateur au rôle `login` dans `admin.toml`) le demande au serveur avec l'outil `admin_connect_token`, puis ajoute le `page_query` reçu (`wt_token=…&cert=…`) à l'adresse de la page. Une page sans jeton est refusée.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/toile_3d_webgpu.jpg" alt="Le village 3D dans Chromium (WebGPU)" width="640"></p>
