# Le hameau (E3, électricité et nuit)

Neuf maisons, trois quartiers, une centrale. Pendant 150 s d'orage, les joueurs gardent les
maisons éclairées : ils relèvent les manettes des disjoncteurs (E) et portent un touret de câble
(E) jusqu'aux lignes rompues, là où des étincelles éclairent le sol. Le score est la part de
lumière gardée ; la partie se remet à zéro toute seule 12 s après la fin.

## Placer la zone

- **Emplacement** : E3, centre (330, 0, 50), disque de 40 m, sol à y = 0, sans rotation : la caméra en
  ligne regarde vers −Z et les façades sont tournées vers elle. Déplacer toutes les entités
  `electricite/…` du même décalage, y compris les points de passage (`path`) des `Cable`.
- **À retirer** : `essai/ciel`, `essai/sol`, `essai/camera`, posés pour l'essai seul.
- **Identifiants** : chaque `Cable` cite ses deux bouts par identifiant (`from`, `to`). Si la fusion
  renumérote les entités, il faut les refaire. Aucune entité n'utilise `Parent`.
- **Noms** : le script cherche les entités par nom ; ne pas renommer. `electricite/origine` donne la
  hauteur du sol, `electricite/regles` porte la zone de jeu (64 × 14 × 60 m) et l'état de la partie.
- **Heure et météo** : la zone ne les change pas. Elle est pensée pour la nuit (`time_of_day` 20,2).
  En plein jour elle se joue, mais les maisons éclairées ne se remarquent plus.
- **Chargement** : le dossier est une ressource. `--resources demos/dernier-virage/zones` la démarre
  avec les autres. Un script posé dans `assets/scripts` ne tourne pas sur un serveur.
- **Départ conseillé** : (−11, 0, 2.2), devant la manette jaune.

## Essai en ligne

Lot 8 (914937d6, protocole 24), deux vraies fenêtres commandées au clavier (déplacement et
E), rendu logiciel sans carte graphique, machine partagée avec d'autres essais.

| Mesure (`server_metrics`, `script_budget`) | Valeur |
|---|---|
| Fréquence tenue | 20 Hz pour 20 visés |
| Tick moyen | 5,6 ms |
| Tick le plus long | 24 ms (budget : 50 ms) |
| Débit par joueur | 4,4 Ko/s au plus |
| Script | 0,10 ms par tick en moyenne |
| Score d'une veille à deux | 54 % de lumière, 11 incidents |

Joué en entier : manette générale, foudre qui coupe les neuf maisons, réarmement quartier par
quartier, pic de consommation, touret porté jusqu'à deux ruptures, fin, remise à zéro, deuxième
veille.

## Ce qui marche

- `electric_device`, `electric_cable` : le réseau est réel. Un pic de 20 kW fait sauter le disjoncteur
  de 16 A du quartier ; un câble rompu éteint les maisons placées après la rupture, pas les autres.
- `electric.strike` : la foudre suit les câbles et fait sauter les trois disjoncteurs d'un coup.
- `action_object_add` (`kind = "carry"`) et `nav_door_add` (porte basculante servant de manette) : la
  touche E suffit, sans script chez le joueur.
- Les `PointLight` et `ParticleEmitter` arrivent chez les joueurs en lot 8. En lot 7, d'après le code,
  ces deux composants ne sont pas envoyés : la zone y serait bien moins lisible.

## Ce qui manque ou casse dans le moteur

1. **La foudre tue, et rien ne le dit.** Une décharge près d'un joueur vide `Health`. À zéro, il lâche ce
   qu'il porte (`free_dead_hands`), continue de marcher, et aucun message ne l'explique. La zone remet
   donc la vie au maximum deux fois par seconde et affiche « Foudroyé ! ».
2. **Un objet lâché reste suspendu en l'air** à hauteur de main (`Grabbable` sans physique). La zone le
   repose au sol par script.
3. **`script_budget` ne dit pas quelle fonction est lente** : une ligne par fichier. Un script n'a pas
   d'horloge non plus : « attempt to index nil with 'clock' (« os » n'existe pas …) ». Les alertes
   « script lent : 4271 µs ce tick pour un budget de 2000 µs » restent (19 ticks sur 5 235), alors que la
   moyenne est de 0,10 ms ; elles semblent venir de la machine chargée (non prouvé).
4. **`action_perform` avec une action qui ne va pas à l'objet** (« take » sur un objet à porter) répond « objet à
   ramasser 6 introuvable ; existants : [] » au lieu de proposer « grab ».
5. **`check_script` ne lit que `assets/scripts`** : le script d'une ressource ne peut pas être vérifié avant de
   démarrer le serveur.

## Non vérifié

- L'affichage de « Foudroyé ! » en partie (aucun joueur n'a été touché pendant le dernier essai).
- Plus de deux joueurs, une vraie carte graphique, une machine au repos.
- Les câbles aériens sont très fins et ne se voient pas dans les fenêtres d'essai (640 × 360).
