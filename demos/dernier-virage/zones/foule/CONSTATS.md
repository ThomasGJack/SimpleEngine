# Le voleur du marché (O1, village et foule)

## Le jeu

E sur la cloche lance une manche de 180 s. Un passant vole un étal, puis se fond dans la foule. Les
marchands qui l'ont vu, ou à qui on l'a raconté, donnent chacun un détail (haut, pantalon, chapeau)
au joueur qui s'approche. Rester collé 1,5 s à un passant le contrôle : le voleur est arrêté et un
autre vol commence, un innocent coûte 5 s à l'équipe. Le voleur s'enfuit dès qu'il voit un joueur
à moins de 7 m : à deux, on le coince.

## Placement

- Origine : `foule/origine`, sol à y = 0, entrée côté +Z (cloche en z = 9, départ conseillé en
  z = 11,5). Emprise : environ 34 m de rayon, maisons sur les trois autres côtés.
- Retirer à l'assemblage les entités `essai/…` (ciel, sol, caméra).
- Les lieux de promenade sont les entités `foule/lieu_*` : le script relit leur place au démarrage.
- Le script appelle `nav.build(36, origine)` une seule fois. **Il n'y a qu'un navmesh par monde** :
  si une autre zone en a besoin, en construire un seul, assez grand, dans la scène assemblée et
  retirer cet appel.
- Identifiants à refaire en fusionnant les scènes : `Resident.work` des cinq marchands vise le lieu
  de travail (`lives_place`).
- Heure et temps voulus : matin (9 h 10), beau temps. Rien n'est imposé par la zone.
- Essai seul : `server --config demos/dernier-virage/zones/foule.seserver --resources
  demos/dernier-virage/zones`.

## Construit par le MCP avec

`create_entity`, `nav_build`, `nav_door_add` (la cloche), `lives_place`, `lives_settle`,
`save_scene`. En jeu, le script utilise `lives.report`, `lives.tell`, `lives.who_knows`,
`senses.give`, `senses.can_see`, `nav.build`, `nav.go_to`, `nav.state`.

## Ce qui marche

- 48 passants et 5 marchands marchent, s'évitent et contournent les étals : navigation 0,2 ms par
  tick (`crowd_status` : `last_step_ms`), aucun PNJ bloqué.
- Les couleurs de `CrowdLook`, le chapeau de `CrowdOutfit` et la marche de `CrowdGait` arrivent chez
  les joueurs en ligne.
- `lives.report` rend les vrais témoins, `lives.who_knows` dit qui est au courant et
  `senses.can_see` fait fuir le voleur : aucune règle à écrire pour la vue ni pour la mémoire.

## Ce qui manque ou gêne

- **`crowd_spawn` avec un modèle animé** (`models/personnage_lod0.glb`) ne pose ni `Animator`, ni
  `CrowdGait`, ni `CrowdLook` : les PNJ glissent sans marcher et se ressemblent tous.
  `crowd_spawn_unique` fait l'inverse : apparence et marche, mais sans `NavAgent`. Contournement :
  créer chaque passant avec `create_entity` et tous ces composants.
- **`lives_recall` se trompe d'heure** : « Cette nuit, foule/passant_43 m'a volé un saumon à la
  boulangerie. » alors que `Environment.time_of_day` valait 10,6 (`day_length` 0). La phrase reprend
  aussi le nom technique de l'entité, faute de nom affiché distinct. Le jeu écrit donc ses propres
  phrases.
- **La rumeur ne circule pas entre marchands qui restent à leur poste** (étals à une douzaine de
  mètres) : 90 s après un vol sans témoin, seule la victime savait. Le script fait passer la nouvelle
  avec `lives.tell` toutes les 10 s.
- `lives_place` répond `{"result": {"place": …}}` alors que `create_entity` et `nav_door_add` donnent
  l'identifiant à la racine.
- `spawn_bots` pose les bots au hasard très loin de la scène (à 450 m du départ) si `bot_area` n'est
  pas réglé dans le `.seserver`.
- `screenshot` du client d'auteur sur GPU logiciel : « « screenshot » dure plus de 30 s et peut encore
  aboutir ». Les captures viennent donc du client en ligne.
- « script lent : 2357 µs ce tick pour un budget de 2000 µs » revient pendant une manche : lire la
  place des 48 passants coûte cher en Luau (`physics.overlap`
  ne trouve que les corps avec un collider, et les passants n'en ont pas).

## Mesures (lot 8, conteneur 4 cœurs, deux vraies fenêtres à côté)

- Serveur : 20 Hz tenus (19,97), tick moyen 7,1 ms, pire 20,5 ms, 1 dépassement sur 4390 ticks.
- Réseau : environ 8,4 Ko/s par joueur, 730 entités visibles.
- Une fenêtre met 80 s environ à afficher la première image sur le GPU logiciel.

## Essais

- Au clavier, à deux fenêtres : cloche, vol, trois indices, contrôles d'innocents, temps et affichage
  identiques des deux côtés. Le pilote automatique du clavier, trop lent, n'a pas arrêté de voleur.
- Avec deux bots du serveur, qui marchent comme des joueurs : quatre voleurs arrêtés en 65 s, le
  voleur fuyant à 3,6 m/s. Il fuit depuis à 3,3 m/s, réglage pas encore rejoué.
- Fin de manche, pause et cloche réarmée : vérifiées avec deux clients sans fenêtre.
