# API Luau

Toutes les fonctions utilisables dans un script, avec leurs types et un exemple. Cette page est produite par le moteur : chaque exemple est exécuté par les tests.

Un exemple sans `function` est le contenu de `on_start(self)`. Pour apprendre à écrire un script, commencer par [Scripts Luau](Scripts-Luau).

## Modules

- [entity](#entity) : Entités et composants (12)
- [world](#world) : Requêtes sur le monde (4)
- [timer](#timer) : Attendre, répéter (4)
- [message](#message) : Messages entre scripts (4)
- [zone](#zone) : Qui est dans une zone (2)
- [physics](#physics) : Rayons, vitesses, poussées, articulations (13)
- [clothes](#clothes) : Vêtements taillés sur un personnage (4)
- [hands](#hands) : Prendre, donner, lancer, pousser (12)
- [material](#material) : Matériaux réels : poids, frottement, son, aspect (5)
- [liquid](#liquid) : Liquides réels : cuves, lacs, flottaison, reflets (10)
- [body](#body) : Corps humain : chair, muscles, chutes de référence (6)
- [creature](#creature) : Créatures qui marchent : ordres, bousculades, état (3)
- [gas](#gas) : Gaz réels : pression, fuites, vérins, explosions (7)
- [heat](#heat) : Chaleur et feu : allumer, éteindre, mesurer (7)
- [electric](#electric) : Électricité : brancher, couper, réparer, mesurer (5)
- [vehicle](#vehicle) : Atelier de véhicules : créer, régler, réparer pièce par pièce (28)
- [destruction](#destruction) : Casse et corps mous : murs, vitres, caisses, objets déformables (7)
- [soil](#soil) : Sable, neige et boue : sols, dunes, traces, force du sol, essais (6)
- [detail](#detail) : Budget de temps : limiter une simulation, voir ce qui est allégé (2)
- [space](#space) : Vaisseaux spatiaux : orbites, amarrage, passagers (8)
- [structure](#structure) : Bâtiments qui portent une charge et s'effondrent, explosions, débris (3)
- [wind](#wind) : Vent réel : force, abris, ventilateurs, drapeaux (5)
- [camera](#camera) : Caméra du jeu (5)
- [cine](#cine) : Cinématiques : objets, caméra et événements (3)
- [trail](#trail) : Trajets à suivre (Sillage) (3)
- [scene](#scene) : Niveau suivant, recommencer, retour au menu (5)
- [light](#light) : Luxmètre : mesurer la lumière d'un endroit (2)
- [loading](#loading) : Écran de chargement et étapes du jeu (6)
- [ui](#ui) : Écrans et menus du jeu (8)
- [nav](#nav) : Déplacement des personnages (7)
- [senses](#senses) : Vue, ouïe et mémoire des PNJ (8)
- [net](#net) : Messages entre le serveur et les joueurs (9)
- [save](#save) : Parties enregistrées (5)
- [stats](#stats) : Niveaux suivis par le créateur du jeu (2)
- [input](#input) : Actions du joueur (input.toml) (28)
- [audio](#audio) : Sons et musique (11)
- [i18n](#i18n) : Traductions (4)
- [anim](#anim) : Animation des personnages (14)
- [log](#log) : Console (3)
- [inventory](#inventory) : Inventaires (8)
- [wallet](#wallet) : Argent (4)
- [trade](#trade) : Échanges (1)
- [shop](#shop) : Boutiques (4)
- [economy](#economy) : Contrôle de l'économie (1)
- [craft](#craft) : Fabrication (4)
- [data](#data) : Définitions du jeu (objets, recettes, quêtes…) (10)
- [events](#events) : Événements de gameplay (2)
- [quest](#quest) : Quêtes (7)
- [dialogue](#dialogue) : Dialogues écrits (5)
- [skill](#skill) : Compétences (3)
- [job](#job) : Métiers (4)
- [survival](#survival) : Survie : faim, récolte, culture, combat (12)
- [estate](#estate) : Logements et propriétés (8)
- [phone](#phone) : Téléphones (4)
- [dispatch](#dispatch) : Appels d'urgence (3)
- [police](#police) : Police (4)
- [medic](#medic) : Médecins (2)
- [life](#life) : Simulation de vie (10)
- [crowd](#crowd) : Foules : files d'attente, groupes, abris au combat, évitement (15)
- [lives](#lives) : Vies des habitants : logement, travail, souvenirs, rumeurs, alertes (15)
- [season](#season) : Saisons : date, climat, prévisions, neige et glace (5)
- [plants](#plants) : Plantes vivantes : forêts, champs, arrosage, récolte, coupe (11)
- [trees](#trees) : Arbres : une phrase, coups de hache, chute, bûches, repousse (9)
- [animals](#animals) : Troupeaux et animaux sauvages (6)
- [wear](#wear) : Usure des objets : rouille, poussière, boue et rayures (6)
- [face](#face) : Visages : émotions, paroles et muscles (4)
- [mmo](#mmo) : Classes et combat de groupe (4)
- [party](#party) : Groupes (4)
- [dungeon](#dungeon) : Donjons (3)
- [auction](#auction) : Hôtel des ventes (4)
- [npc](#npc) : Personnages non joueurs (11)
- [director](#director) : Directeur d'ambiance (3)
- [brain](#brain) : Mini IA (2)
- [living](#living) : Mini vies (3)
- [talk](#talk) : Dialogues générés (3)
- [math](#math) : Calculs (44)
- [string](#string) : Textes (17)
- [table](#table) : Listes et tables (13)
- [utf8](#utf8) : Caractères accentués et symboles (6)
- [bit32](#bit32) : Opérations sur les bits (15)
- [globales](#globales) : Fonctions globales (21)

## Événements

Écrire une de ces fonctions dans un script suffit : le moteur l'appelle au bon moment. Un script global (de ressource) reçoit les mêmes arguments sans `self`, sauf pour les événements d'une entité (contact, zone, clic, arrivée) où `self` est l'entité concernée.

### on_start

Une fois, quand l'entité reçoit le script.

```lua
function on_start(self: EntityId)
    log.info("prêt", self)
end
```

### on_tick

À chaque tick (20 fois par seconde) ; dt = secondes écoulées.

```lua
function on_tick(self: EntityId, dt: number)
    local t = entity.get(self, "Transform3d")
    t.rotation[2] += 90 * dt
    entity.set(self, "Transform3d", t)
end
```

### on_contact

Une autre entité commence à toucher celle-ci (colliders).

```lua
function on_contact(self: EntityId, other: EntityId)
    log.info("touché par", other)
end
```

### on_contact_end

Une autre entité cesse de toucher celle-ci.

```lua
function on_contact_end(self: EntityId, other: EntityId)
    log.info("plus de contact avec", other)
end
```

### on_enter

Une entité entre dans la Zone de celle-ci.

```lua
function on_enter(self: EntityId, other: EntityId)
    log.info(other, "entre")
end
```

### on_exit

Une entité sort de la Zone de celle-ci.

```lua
function on_exit(self: EntityId, other: EntityId)
    log.info(other, "sort")
end
```

### on_click

Clic sur l'entité : bouton "left", "right" ou "middle", et joueur s'il est connu.

```lua
function on_click(self: EntityId, button: string, by: EntityId?)
    if button == "left" then
        log.info("clic")
    end
end
```

### on_player_join

Un joueur arrive sur le serveur.

```lua
function on_player_join(self: EntityId, player: EntityId, name: string)
    log.info("bienvenue", name)
end
```

### on_player_leave

Un joueur quitte le serveur (son entité n'existe plus).

```lua
function on_player_leave(self: EntityId, player: EntityId, name: string)
    log.info("au revoir", name)
end
```

### on_arrive

Fin d'un trajet lancé par nav.go_to : true si le but est atteint, false s'il est inaccessible.

```lua
function on_arrive(self: EntityId, reached: boolean)
    log.info(if reached then "arrivé" else "pas de chemin")
end
```

### on_fire

L'objet prend feu (true) ou s'éteint (false) ; position : centre des flammes. Un objet entièrement brûlé a déjà disparu : seuls les scripts globaux reçoivent alors l'extinction.

```lua
function on_fire(self: EntityId, burning: boolean, position: Vec3)
    if burning then
        log.warn("au feu !", position)
    end
end
```

### on_power

Un appareil électrique se met en marche (true) ou s'arrête (false) ; fault : la panne en clair (fusible fondu, court-circuit, grillé…), sinon nil.

```lua
function on_power(self: EntityId, on: boolean, fault: string?)
    if fault then
        log.warn("panne :", fault)
    end
end
```

### on_served

Quelqu'un en tête de la file d'attente de l'entité (crowd.queue) vient d'être servi.

```lua
function on_served(self: EntityId, other: EntityId)
    log.info("au suivant !", other)
end
```

### on_burst

Le volume de gaz ou la charge de l'entité vient d'exploser ; kind : explosion, burst (la paroi cède) ou implosion ; energy en joules.

```lua
function on_burst(self: EntityId, kind: string, position: Vec3, energy: number)
    log.info(kind, energy)
end
```

### on_see

L'entité, qui porte des sens (composant Senses), vient de repérer quelqu'un.

```lua
function on_see(self: EntityId, other: EntityId?)
    log.info("halte !", other)
end
```

### on_lose

Elle ne le voit plus ; position : le dernier endroit où elle l'a vu.

```lua
function on_lose(self: EntityId, other: EntityId?, position: Vec3)
    nav.go_to(self, position)
end
```

### on_hear

Elle entend un bruit : "step", "sound", "impact", "shot" ou un genre choisi par senses.noise. La position est approximative.

```lua
function on_hear(self: EntityId, kind: string, position: Vec3, source: EntityId?)
    log.info("bruit", kind, position[1], position[3])
end
```

### on_give_up

Elle abandonne ses recherches et retrouve son calme.

```lua
function on_give_up(self: EntityId)
    log.info("sans doute un chat")
end
```

### on_anim_event

L'animation jouée par l'entité atteint un événement posé sur sa timeline (pas, lancer, hit…).

```lua
function on_anim_event(self: EntityId, name: string, data: any, clip: string)
    if name == "pas" then
        log.info("un pas dans", clip)
    end
end
```

### on_break

L'entité (composant Breakable) vient de se briser : ce qui l'a frappée, son nombre de morceaux, le point d'impact et l'énergie du choc (J). Reçu une seule fois par objet, même si la brèche s'agrandit ; un objet réparé peut se briser de nouveau. Un objet brisé porte Rubble au lieu de Breakable : world.query("Rubble") le retrouve pour le réparer.

```lua
function on_break(self: EntityId, by: EntityId?, pieces: number, position: Vec3, energy: number)
    log.info("brisé en", pieces, "morceaux")
end
```

### on_hurt

L'entité (composant Health) vient d'être blessée par le coup d'une animation ; sa vie est déjà à jour.

```lua
function on_hurt(self: EntityId, damage: number, by: EntityId?)
    log.info("touché :", damage)
end
```

### on_ui_action

Le joueur a activé un bouton de l'interface qui porte une action.

```lua
function on_ui_action(self: EntityId, action: string, screen: string)
    if action == "play" then
        ui.close()
    end
end
```

### on_ui_change

Le joueur a changé une valeur de l'interface (curseur, choix, interrupteur).

```lua
function on_ui_change(self: EntityId, key: string, value: UiValue)
    log.info(key, value)
end
```

## Types

| Type | Définition | Sens |
|---|---|---|
| `EntityId` | `number` | Numéro d'une entité (entier ≥ 1). |
| `Vec2` | `{number}` | Point ou vecteur 2D : { x, y }, en mètres. |
| `Vec3` | `{number}` | Point ou vecteur 3D : { x, y, z }, en mètres, Y vers le haut. |
| `RayHit` | `{entity: EntityId, distance: number, point: Vec2 \| Vec3, normal: Vec2 \| Vec3}` | Premier objet touché par un rayon : entité, distance, point touché et direction de la surface. |
| `LightReading` | `{position: Vec3, normal: Vec3, lux: number, direct_lux: number, bounce_lux: number, luminance: number, color: {number}, uncertainty: number}` | Relevé du luxmètre : lumière reçue (lux), part directe et part venue des rebonds, lumière renvoyée vers la caméra (cd/m²), couleur et incertitude (lux). |
| `SaveInfo` | `{slot: string, title: string, saved_at: number, played: number}` | Partie enregistrée : emplacement, titre, date (secondes Unix) et temps de jeu (s). |
| `JointMotor` | `{speed: number?, position: number?, max_force: number?}` | Moteur d'une articulation. speed seul : tourne sans fin (°/s ou m/s) ; position : va s'y mettre (° ou m ; pour une corde, longueur de câble) ; max_force : couple (N·m) ou force (N) au-delà duquel il cale. |
| `Joint` | `{kind: string, to: EntityId?, at: (Vec2 \| Vec3)?, to_at: (Vec2 \| Vec3)?, axis: (Vec2 \| Vec3)?, limits: {number}?, motor: JointMotor?, friction: number?, length: number?, stiffness: number?, damping: number?, break_force: number?, collide: boolean?}` | Articulation à créer : kind = "hinge" (charnière), "slider" (glissière), "ball" (rotule), "spring" (ressort), "rope" (corde) ou "fixed" (soudure) ; to = l'autre entité, ou rien pour le monde ; at, to_at et axis dans le monde. |
| `JointState` | `{kind: string, to: EntityId?, position: number, force: number, error: number}` | Articulation en jeu : angle (°), déplacement ou longueur (m), force transmise (N) et écart à la position parfaite (m). |
| `CameraView` | `{entity: EntityId, position: Vec2 \| Vec3, target: Vec3?, zoom: number, following: EntityId?}` | Caméra du jeu : position, point regardé (3D), zoom (angle de vue en degrés en 3D, hauteur visible en mètres en 2D) et entité suivie. |
| `UiValue` | `boolean \| number \| string \| {item: string, qty: number}` | Valeur d'un élément d'interface : interrupteur, curseur, texte ou emplacement d'inventaire. |
| `ItemStack` | `{item: string, count: number}` | Objets d'un même genre |
| `Vitals` | `{health: number, hunger: number, thirst: number, stamina: number, hunger_rate: number, thirst_rate: number, dead: boolean}` | Besoins vitaux (0 à 100) |
| `DialogueView` | `{active: boolean, dialogue: string?, node: string?, npc: EntityId?, speaker: string?, text: string?, choices: {{choice: number, text: string, ends: boolean}}?}` | Conversation en cours ; seulement active = false quand elle est finie |
| `QuestReward` | `{items: {ItemStack}, coins: number, xp: {{skill: string, xp: number}}, flags: {string}}` | Récompense d'une quête |
| `QuestLog` | `{active: {{quest: string, objectives: {{id: string, kind: string, target: string, progress: number, count: number, description: string}}}}, done: {string}, available: {string}, flags: {string}}` | Journal de quêtes d'un joueur |
| `NetPlayer` | `{entity: EntityId, name: string}` | Joueur connecté. |

## entity

Entités et composants.

### entity.get

`entity.get(id: EntityId, component: string): any`

Valeur d'un composant, ou nil s'il est absent.

```lua
local t = entity.get(self, "Transform3d")
log.info("hauteur", t.translation[2])
```

### entity.set

`entity.set(id: EntityId, component: string, value: any)`

Ajoute ou remplace un composant.

```lua
entity.set(self, "Name", "Gardien")
```

### entity.patch

`entity.patch(id: EntityId, component: string, fields: {[string]: any})`

Change seulement les champs donnés d'un composant.

```lua
entity.patch(self, "Transform3d", { translation = { 0, 2, 0 } })
```

### entity.remove

`entity.remove(id: EntityId, component: string)`

Retire un composant.

```lua
entity.set(self, "Name", "Provisoire")
entity.remove(self, "Name")
```

### entity.create

`entity.create(components: {[string]: any}?): EntityId`

Crée une entité et renvoie son numéro.

```lua
local caisse = entity.create({ Name = "Caisse", Transform3d = { translation = { 2, 0, 0 } } })
log.info("créée", caisse)
```

### entity.delete

`entity.delete(id: EntityId)`

Supprime une entité et celles qui lui sont attachées.

```lua
local caisse = entity.create({ Name = "Caisse" })
entity.delete(caisse)
```

### entity.attach

`entity.attach(id: EntityId, parent: EntityId, place: {translation: Vec3?, rotation: Vec3?, scale: Vec3?}?)`

Attache une entité à une autre, qu'elle suit alors. place = position dans le repère du parent ; sans elle, l'entité reste où elle est.

```lua
local chapeau = entity.create({ Name = "Chapeau", Transform3d = { translation = { 0, 0, 0 } } })
entity.attach(chapeau, self, { translation = { 0, 1.8, 0 } })
```

### entity.detach

`entity.detach(id: EntityId): boolean`

Détache une entité, laissée en place ; faux si elle n'était pas attachée.

```lua
local sac = entity.create({ Name = "Sac", Transform3d = { translation = { 0, 0, 0 } } })
entity.attach(sac, self)
if entity.detach(sac) then log.info("sac posé") end
```

### entity.parent

`entity.parent(id: EntityId): EntityId?`

Entité suivie par celle-ci, ou nil.

```lua
local sac = entity.create({ Name = "Sac", Transform3d = { translation = { 0, 0, 0 } } })
entity.attach(sac, self)
if entity.parent(sac) == self then log.info("sac porté") end
```

### entity.children

`entity.children(id: EntityId): {EntityId}`

Entités attachées directement à celle-ci.

```lua
for _, objet in entity.children(self) do
    log.info("porte", objet)
end
```

### entity.part

`entity.part(id: EntityId, name: string): EntityId?`

Partie d'un objet posé depuis un prefab, par son nom, ou nil. S'appelle depuis l'objet ou depuis n'importe laquelle de ses parties ; chaque objet posé trouve les siennes.

```lua
local lampe = entity.part(self, "lampe")
if lampe ~= nil then entity.patch(lampe, "PointLight", { intensity = 5 }) end
```

### entity.exists

`entity.exists(id: EntityId): boolean`

Vrai si l'entité existe.

```lua
if entity.exists(self) then log.info("présente") end
```

## world

Requêtes sur le monde.

### world.query

`world.query(...: string): {EntityId}`

Numéros des entités qui ont tous ces composants, triés.

```lua
for _, id in world.query("Transform3d", "Name") do
    log.info(entity.get(id, "Name"))
end
```

### world.find

`world.find(name: string): EntityId?`

Entité qui porte ce nom, ou nil. S'il y en a plusieurs, la première.

```lua
local joueur = world.find("Joueur")
if joueur ~= nil then log.info("trouvé", joueur) end
```

### world.find_all

`world.find_all(name: string): {EntityId}`

Entités de ce nom, numérotées ou non : « piece », « piece 2 », « piece 3 ».

```lua
for _, piece in world.find_all("piece") do
    log.info(entity.get(piece, "Name"))
end
```

### world.tick

`world.tick(): number`

Numéro du tick courant.

```lua
log.info("tick", world.tick())
```

## timer

Attendre, répéter.

### timer.after

`timer.after(seconds: number, callback: string, data: any?): number`

Appelle une fonction du script après une attente ; renvoie le numéro de la minuterie.

```lua
function on_start(self: EntityId)
    timer.after(0.5, "sonner", "midi")
end
function sonner(self: EntityId, heure: string)
    log.info("il est", heure)
end
```

### timer.every

`timer.every(seconds: number, callback: string, data: any?): number`

Appelle une fonction du script à intervalle régulier.

```lua
function on_start(self: EntityId)
    timer.every(0.25, "battre")
end
function battre(self: EntityId)
    log.info("tic")
end
```

### timer.cancel

`timer.cancel(timer: number | string): number`

Arrête une minuterie (numéro) ou toutes celles d'une fonction (nom) ; renvoie combien.

```lua
function on_start(self: EntityId)
    timer.every(0.25, "battre")
    timer.cancel("battre")
end
function battre(self: EntityId)
    log.info("tic")
end
```

### timer.remaining

`timer.remaining(timer: number | string): number?`

Secondes restantes, ou nil si aucune minuterie ne correspond.

```lua
function on_start(self: EntityId)
    local minuterie = timer.after(3, "finir")
    log.info(timer.remaining(minuterie))
end
function finir(self: EntityId) end
```

## message

Messages entre scripts.

### message.on

`message.on(name: string, callback: string)`

S'abonne : la fonction reçoit (self, donnée, expéditeur) à chaque message.

```lua
function on_start(self: EntityId)
    message.on("alarme", "fuir")
    message.broadcast("alarme", { niveau = 2 })
end
function fuir(self: EntityId, data: { niveau: number }, from: EntityId?)
    log.info("alarme", data.niveau)
end
```

### message.off

`message.off(name: string, callback: string?): number`

Se désabonne d'un message ; renvoie le nombre d'abonnements retirés.

```lua
function on_start(self: EntityId)
    message.on("alarme", "fuir")
    message.off("alarme")
end
function fuir(self: EntityId) end
```

### message.send

`message.send(id: EntityId, name: string, data: any?)`

Envoie un message à une entité, reçu au tick suivant.

```lua
message.send(self, "soigner", 10)
```

### message.broadcast

`message.broadcast(name: string, data: any?)`

Envoie un message à tous les abonnés, reçu au tick suivant.

```lua
message.broadcast("nuit")
```

## zone

Qui est dans une zone.

### zone.inside

`zone.inside(id: EntityId): {EntityId}`

Numéros des entités présentes dans la Zone d'une entité.

```lua
for _, visiteur in zone.inside(self) do
    log.info("présent", visiteur)
end
```

### zone.count

`zone.count(id: EntityId): number`

Nombre d'entités dans la Zone d'une entité.

```lua
log.info(zone.count(self), "visiteur(s)")
```

## physics

Rayons, vitesses, poussées, articulations.

### physics.raycast

`physics.raycast(origin: Vec2 | Vec3, direction: Vec2 | Vec3, distance: number?, ignore: EntityId?): RayHit?`

Premier objet touché en partant d'un point dans une direction, ou nil. Deux nombres : monde 2D, trois : monde 3D. ignore = entité à ne pas voir (souvent self).

```lua
local depart = entity.get(self, "Transform3d").translation
local touche = physics.raycast(depart, { 0, 0, -1 }, 20, self)
if touche then
    log.info("obstacle à", touche.distance, "m")
end
```

### physics.overlap

`physics.overlap(center: Vec2 | Vec3, radius: number, ignore: EntityId?): {EntityId}`

Entités (avec collider) qui touchent un cercle ou une sphère, triées.

```lua
for _, cible in physics.overlap({ 0, 1, 0 }, 5, self) do
    log.info("dans l'explosion :", cible)
end
```

### physics.velocity

`physics.velocity(id: EntityId): Vec2 | Vec3`

Vitesse d'un corps, en mètres par seconde.

```lua
local v = physics.velocity(self)
log.info("chute", v[2])
```

### physics.set_velocity

`physics.set_velocity(id: EntityId, velocity: Vec2 | Vec3)`

Change la vitesse d'un corps (m/s).

```lua
physics.set_velocity(self, { 3, 0, 0 })
```

### physics.push

`physics.push(id: EntityId, velocity: Vec2 | Vec3)`

Ajoute une vitesse à un corps (m/s), quelle que soit sa masse : saut, recul. Pour pousser sans arrêt depuis on_tick, multiplier par dt.

```lua
physics.push(self, { 0, 5, 0 })
```

### physics.impulse

`physics.impulse(id: EntityId, impulse: Vec2 | Vec3)`

Donne un choc à un corps (en N·s) : plus il est lourd, moins il bouge.

```lua
function on_start(self: EntityId)
    timer.after(0.1, "frapper")
end
function frapper(self: EntityId)
    physics.impulse(self, { 0, 0, -20 })
end
```

### physics.mass

`physics.mass(id: EntityId): number?`

Masse d'un corps en kg ; nil s'il est immobile ou pas encore simulé (il l'est dès le tick suivant).

```lua
log.info("masse", physics.mass(self), "kg")
```

### physics.join

`physics.join(id: EntityId, joint: Joint): number`

Relie un objet à un autre, ou au monde, et rend le rang de l'articulation (1 pour la première).

```lua
local place = entity.get(self, "Transform3d").translation
physics.join(self, {
    kind = "hinge",
    at = { place[1] - 0.5, place[2], place[3] },
    axis = { 0, 1, 0 },
    limits = { 0, 110 },
})
```

### physics.motor

`physics.motor(id: EntityId, motor: JointMotor?, index: number?)`

Commande une articulation : ouvrir une porte, lever une charge ; nil coupe le moteur.

```lua
physics.join(self, { kind = "hinge", axis = { 0, 1, 0 } })
physics.motor(self, { position = 90, speed = 45 }) -- s'ouvre à 90° en deux secondes
```

### physics.joints

`physics.joints(id: EntityId): {JointState}`

Angle, longueur et force de chaque articulation de l'objet ; vide avant le premier tick.

```lua
for _, lien in physics.joints(self) do
    log.info(lien.kind, lien.position, lien.force, "N")
end
```

### physics.unjoin

`physics.unjoin(id: EntityId, index: number?)`

Détache un objet : une articulation, ou toutes sans index.

```lua
physics.join(self, { kind = "rope", at = { 0, 1, 0 }, to_at = { 0, 3, 0 } })
physics.unjoin(self) -- lâche la corde
```

### physics.gravity

`physics.gravity(flat: boolean?): Vec2 | Vec3`

Gravité du monde 3D, ou du monde 2D avec true (m/s²).

```lua
log.info("gravité", physics.gravity()[2])
```

### physics.set_gravity

`physics.set_gravity(gravity: Vec2 | Vec3)`

Change la gravité : deux nombres pour le monde 2D, trois pour le monde 3D.

```lua
physics.set_gravity({ 0, -1.62, 0 }) -- comme sur la Lune
```

## clothes

Vêtements taillés sur un personnage.

### clothes.wear

`clothes.wear(args: {id: EntityId, pieces: {string | {garment: string, fabric: string?, color: {number}?, ease: number?, length: number?, density: number?, stretch: number?, bend: number?}}, replace: boolean?}): string`

Met des vêtements simulés : un nom suffit (short, pantalon, jupe, tshirt, chemise, robe, pull, veste, blouson, cape) ; ease va de 0 (près du corps) à 2 (très ample).

```lua
clothes.wear({ id = self, pieces = { { garment = "tshirt", ease = 1.6 }, { garment = "veste", fabric = "cuir" } } })
```

### clothes.remove

`clothes.remove(args: {id: EntityId, garments: {string}?}): string`

Ôte des vêtements simulés, ou tous si garments est absent.

```lua
clothes.wear({ id = self, pieces = { "tshirt", "cape" } })
clothes.remove({ id = self, garments = { "cape" } })
```

### clothes.worn

`clothes.worn(id: EntityId): {{garment: string, layer: number, fabric: string, color: {number}, ease: number, length: number, density_kg_m2: number, stretch_n_m: {number}, bend_n_m: number}}`

Vêtements simulés que porte un personnage, de la peau vers l'extérieur.

```lua
clothes.wear({ id = self, pieces = { "pull" } })
for _, piece in clothes.worn(self) do
    log.info(piece.garment, piece.fabric)
end
```

### clothes.catalog

`clothes.catalog(): {garments: {{garment: string, label: string, covers: string, layer: number, fabric: string}}, fabrics: {{fabric: string, label: string, usage: string, density_kg_m2: number, stretch_n_m: {number}, shear_n_m: number, bend_n_m: number, thickness_mm: number, friction: number}}}`

Vêtements que l'on sait tailler et étoffes, avec leurs grandeurs réelles.

```lua
for _, etoffe in clothes.catalog().fabrics do
    log.info(etoffe.fabric, etoffe.density_kg_m2, "kg/m2")
end
```

## hands

Prendre, donner, lancer, pousser.

### hands.take

`hands.take(id: EntityId, item: EntityId, hand: "right" | "left" | nil, grip: string?)`

Le personnage prend un objet à portée de bras ; la prise est choisie d'après sa forme, son poids et son nom. Les ordres d'un même personnage s'enchaînent.

```lua
local tasse = world.find("Tasse")
if tasse then
    hands.take(self, tasse)
end
```

### hands.lift

`hands.lift(id: EntityId, item: EntityId, way: "arms" | "shoulder" | "back" | "drag" | nil, with: EntityId?)`

Soulève un objet lourd : dans les bras, sur l'épaule, dans le dos, ou tiré au sol ; `with` prend l'autre bout. Le poids penche, ralentit et fatigue le personnage. `hands.put` le pose, `hands.drop` le lâche.

```lua
local caisse = world.find("Caisse")
if caisse then
    hands.lift(self, caisse, "shoulder")
end
```

### hands.give

`hands.give(id: EntityId, to: EntityId, hand: "right" | "left" | nil)`

Donne l'objet tenu à un autre personnage, à moins de 1,35 m.

```lua
local ami = world.find("Ami")
if ami then
    hands.give(self, ami)
end
```

### hands.pass

`hands.pass(id: EntityId)`

Passe l'objet tenu dans l'autre main.

```lua
hands.pass(self)
```

### hands.put

`hands.put(id: EntityId, at: Vec3, yaw: number?, hand: "right" | "left" | nil)`

Pose l'objet tenu : son origine arrive au point `at` du monde, tournée de `yaw` degrés.

```lua
hands.put(self, { 0, 0.8, -0.5 })
```

### hands.throw

`hands.throw(id: EntityId, at: Vec3?, hand: "right" | "left" | nil)`

Lance l'objet tenu vers un point du monde, ou droit devant. La vitesse dépend du poids de l'objet.

```lua
hands.throw(self, { 0, 0, -8 })
```

### hands.drop

`hands.drop(id: EntityId, hand: "right" | "left" | nil)`

Lâche l'objet tenu.

```lua
hands.drop(self)
```

### hands.push

`hands.push(id: EntityId, item: EntityId, force: number?, seconds: number?)`

Pousse des deux mains l'objet placé devant le personnage : force en newtons (250), durée en secondes (1).

```lua
local caisse = world.find("Caisse")
if caisse then
    hands.push(self, caisse, 400, 2)
end
```

### hands.turn

`hands.turn(id: EntityId, item: EntityId, degrees: number, axis: Vec3?, seconds: number?, hand: "right" | "left" | nil)`

Tourne sur place un objet fixe (clé dans une serrure, levier, vanne) autour de son origine ; axe Z de l'objet par défaut.

```lua
local vanne = world.find("Vanne")
if vanne then
    hands.turn(self, vanne, 90)
end
```

### hands.held

`hands.held(id: EntityId, hand: "right" | "left" | nil): EntityId?`

Objet tenu par une main, ou par l'une des deux ; nil si elles sont vides.

```lua
local objet = hands.held(self)
if objet then
    log.info("en main :", objet)
end
```

### hands.busy

`hands.busy(id: EntityId): boolean`

Vrai tant qu'un geste est en cours ou attend.

```lua
if not hands.busy(self) then
    hands.drop(self)
end
```

### hands.last_event

`hands.last_event(id: EntityId): {what: string, item: EntityId, tick: number, detail: string}?`

Dernier événement des mains du personnage : taken, given, put, thrown, dropped, slipped, pushed, turned, ou failed avec la raison.

```lua
local e = hands.last_event(self)
if e and e.what == "slipped" then
    log.info("tombé :", e.detail)
end
```

## material

Matériaux réels : poids, frottement, son, aspect.

### material.apply

`material.apply(args: {entity: EntityId, material: string, finish: string?, wet: boolean?}): {material: string, finish: string, physics: any, assumptions: {string}}`

Donne une matière réelle à une entité : poids, frottement, rebond, son et aspect.

```lua
local pose = material.apply({ entity = self, material = "chêne", finish = "raboté" })
log.info(pose.material, pose.physics.density.value, "kg/m3")
```

### material.info

`material.info(args: {material: string}): any`

Fiche d'un matériau : grandeurs avec unité, marge et source, et propriétés inconnues.

```lua
local fiche = material.info({ material = "acier" })
log.info(fiche.name_fr, fiche.properties.density.value, fiche.properties.density.unit)
```

### material.contact

`material.contact(args: {a: string, b: string, surface: ("dry" | "wet" | "lubricated")?}): {static_friction: any, kinetic_friction: any, restitution: any}`

Frottement et rebond entre deux matériaux, à sec, mouillés ou lubrifiés.

```lua
local pneu = material.contact({ a = "caoutchouc", b = "béton", surface = "wet" })
log.info("adhérence", pneu.static_friction.value)
```

### material.element

`material.element(args: {element: string}): any`

Fiche d'un élément du tableau périodique, par symbole, nom ou numéro.

```lua
local fer = material.element({ element = "fer" })
log.info(fer.symbol, fer.number)
```

### material.list

`material.list(args: {query: string?, family: string?}): {string}`

Identifiants des matériaux dont le nom contient query, le plus proche d'abord.

```lua
for _, id in material.list({ query = "chêne" }) do
    log.info(id)
end
```

## liquid

Liquides réels : cuves, lacs, flottaison, reflets.

### liquid.tank

`liquid.tank(args: {id: EntityId?, position: {number}?, size: {number}?, contents: {{liquid: string, liters: number}}?, add: {{liquid: string, liters: number}}?, outlet: {diameter: number?, length: number?, height: number?, open: boolean?, into: EntityId?}?, glass: boolean?}): EntityId`

Crée ou modifie une cuve de vrais liquides, rangés par densité, et renvoie son identifiant.

```lua
local cuve = liquid.tank({ size = { 1, 1, 1 }, contents = { { liquid = "eau", liters = 200 } } })
liquid.tank({ id = cuve, add = { { liquid = "huile de tournesol", liters = 50 } } })
```

### liquid.surface

`liquid.surface(args: {id: EntityId?, position: {number}?, size: {number}?, depth: number?, liquid: string?, wave_height: number?, flow: {number}?}): EntityId`

Crée ou modifie un lac, une mer ou une rivière de n'importe quel liquide.

```lua
local lac = liquid.surface({ position = { 0, 0, 0 }, size = { 40, 40 }, depth = 5, liquid = "eau" })
log.info("lac", lac)
```

### liquid.state

`liquid.state(args: {id: EntityId?}): {tanks: {any}, flows: {any}, worn_grounds: {any}, drops: {any}, bodies: {any}, problems: {string}}`

Niveaux et débits des cuves, volume des étendues qui coulent, terrain creusé et déposé, gouttes en l'air, part immergée des objets, au dernier tick.

```lua
for _, corps in liquid.state({}).bodies do
    log.info(corps.id, corps.submerged_percent)
end
```

### liquid.optics

`liquid.optics(args: {liquid: string, angles: {number}?, meters: {number}?}): any`

Reflet selon l'angle (degrés) et couleur selon l'épaisseur (mètres) d'un liquide.

```lua
local eau = liquid.optics({ liquid = "eau", angles = { 0, 80 } })
log.info("reflet de face", eau.reflectance_by_angle["0"])
```

### liquid.flow

`liquid.flow(args: {id: EntityId?, name: string?, position: {number}?, size: {number}?, cell: number?, liquid: string?, pools: {{level: number, min: {number}, max: {number}}}?, edges: any?, ground: string?, yield_stress: number?, rain: number?, absorption: number?, erosion: number?, soil: string?, reset: boolean?}): EntityId`

Crée ou modifie une étendue où un liquide coule sur le sol, déborde et inonde.

```lua
local crue = liquid.flow({ position = { 0, 0, 0 }, size = { 60, 60 }, rain = 50, edges = "wall" })
log.info("étendue", crue)
```

### liquid.source

`liquid.source(args: {id: EntityId?, name: string?, position: {number}?, liters_per_second: number?, radius: number?, open: boolean?, into: EntityId?, jet: {number}?, from: EntityId?, liquid: string?, celsius: number?}): EntityId`

Crée ou modifie une source ; un débit négatif pompe, vers la cuve ou l'entité « into ».

```lua
local tuyau = liquid.source({ position = { 0, 0, 0 }, liters_per_second = 20 })
liquid.source({ id = tuyau, open = false })
```

### liquid.gate

`liquid.gate(args: {id: EntityId?, name: string?, position: {number}?, yaw: number?, width: number?, height: number?, opening: number?}): EntityId`

Crée ou modifie une vanne ; « opening » va de 0 (fermée) à 1 (levée).

```lua
local vanne = liquid.gate({ position = { 0, 0, 0 }, width = 6, height = 3 })
liquid.gate({ id = vanne, opening = 0.5 })
```

### liquid.pour

`liquid.pour(args: {position: {number}, liters: number, radius: number?, liquid: string?, velocity: {number}?}): EntityId`

Verse un seau (ou en retire, si négatif) et renvoie l'étendue qui l'a reçu.

```lua
liquid.pour({ position = { 0, 0, 0 }, liters = 10 })
```

### liquid.sea

`liquid.sea(args: {id: EntityId?, name: string?, position: {number}?, size: {number}?, depth: number?, wind: number?, toward: {number}?, fetch_km: number?, wind_hours: number?, swells: {{height: number, period: number, toward: {number}?}}?}): EntityId`

Crée ou modifie une vraie mer, établie sous son vent (m/s) ; la hauteur des vagues ne se règle pas, le vent la donne.

```lua
local mer = liquid.sea({ wind = 9, toward = { 1, 0 } })
liquid.sea({ id = mer, wind = 20 })
```

### liquid.at

`liquid.at(position: {number}): {position: {number}, wet: boolean, surface: number?, depth: number?, velocity: {number}?}`

Eau en un point, vagues comprises : sous l'eau ou non, hauteur de la surface, profondeur, courant.

```lua
if liquid.at({ 0, 1, 0 }).wet then
    log.info("la tête est sous l'eau")
end
```

## body

Corps humain : chair, muscles, chutes de référence.

### body.travel

`body.travel(id: EntityId, to: Vec3?, speed: number?, sprint: boolean?)`

Mène un personnage à un point du monde : il marche, nage, saute, grimpe et se hisse selon ce qu'il rencontre. Sans point, il s'arrête.

```lua
body.travel(self, { 12, 3, -4 })
```

### body.state

`body.state(id: EntityId): {position: Vec3?, does: string, grounded: boolean, speed: number, vertical_speed: number, load: number, loaded_pace: number, lean: number, fatigue: number, winded: boolean, travel: {status: string, next: number, points: number, seconds: number, distance: number, swum_seconds: number, climbed_seconds: number, jumps: number, arrived: boolean}?}?`

Ce que fait le corps d'un personnage : marche, grimpe, nage ; charge portée, fatigue, trajet en cours. nil sans CharacterController.

```lua
body.travel(self, { 12, 3, -4 })
local corps = body.state(self)
if corps and corps.fatigue > 0.8 then
    log.info("à bout de souffle")
end
```

### body.fall

`body.fall(id: EntityId, fall: "trip" | "push" | "faint" | "stairs" | "flat" | "jump_roll" | "slope", position: Vec3?)`

Monte le décor d'une chute de référence autour du personnage et le fait tomber une demi-seconde plus tard.

```lua
body.fall(self, "stairs")
```

### body.set

`body.set(id: EntityId, settings: {corpulence: number?, firmness: number?, tone: number?, mass: number?, visible: boolean?})`

Règle le corps d'un personnage : épaisseur et fermeté de la chair, tonus des muscles (1 = moyens), masse en kg. Ce qui n'est pas donné reste.

```lua
body.set(self, { corpulence = 1.4, tone = 0.8 })
```

### body.study

`body.study(id: EntityId, view: "skin" | "muscles" | "bones" | "strain" | "inside")`

Montre la peau, les muscles, le squelette, la déformation de la chair ou l'intérieur du corps, et active body.measure.

```lua
body.study(self, "muscles")
```

### body.measure

`body.measure(id: EntityId): {seconds: number, ground_force: number, peak_ground_force: number, pelvis_speed: number, peak_pelvis_speed: number, deformation: number, peak_deformation: number}?`

Mesures d'un personnage étudié : force du sol (N), vitesse du bassin (m/s), déformation de la chair (mm), maintenant et au plus fort de la chute. nil avant le premier tick d'étude.

```lua
local cascadeur: EntityId?

function on_start(self: EntityId)
    cascadeur = entity.create({ Transform3d = {}, Model3d = { model = "models/corps_reference.glb" } })
    body.study(cascadeur, "skin")
    body.fall(cascadeur, "flat")
end

function on_tick(self: EntityId, dt: number)
    local m = if cascadeur then body.measure(cascadeur) else nil
    if m then
        log.info("force au sol", m.ground_force, "N")
    end
end
```

## creature

Créatures qui marchent : ordres, bousculades, état.

### creature.walk

`creature.walk(args: {entity: EntityId, speed: number?, aside: number?, turn: number?, goal: {number}?, follow: EntityId?, stop: number?}): boolean`

Dit à une créature où aller : vers un but, derrière une entité, ou à une vitesse (m/s, rad/s). Sans rien d'autre que entity, elle s'arrête.

```lua
for _, id in world.query("CreatureBody") do creature.walk({ entity = id, goal = { 10, 0, -5 } }) end
```

### creature.push

`creature.push(args: {entity: EntityId, velocity: {number}}): boolean`

Bouscule une créature : velocity (m/s) s'ajoute à la vitesse de tout son corps.

```lua
for _, id in world.query("CreatureBody") do creature.push({ entity = id, velocity = { 0.8, 0, 0 } }) end
```

### creature.state

`creature.state(entity: EntityId): {stance: string, falls: number, speed: number, walked: number, arrived: boolean, legs: number, mass: number, cruise_speed: number, problem: string?}`

État d'une créature : debout, tombée ou en train de se relever, vitesse, chemin parcouru, arrivée à son but.

```lua
for _, id in world.query("CreatureBody") do log.info(creature.state(id).stance) end
```

## gas

Gaz réels : pression, fuites, vérins, explosions.

### gas.volume

`gas.volume(args: {id: EntityId?, name: string?, kind: string?, position: {number}?, size: {number}?, shape: string?, gas: string?, mix: {{gas: string, share: number?, mass: number?}}?, add: {{gas: string, share: number?, mass: number?}}?, pressure: number?, mass: number?, temperature: number?, heating: number?, insulated: boolean?, shell: {material: string?, thickness_mm: number?}?, breakable: boolean?, movable: boolean?}): EntityId`

Crée ou règle un volume de gaz réel : kind = "room", "tank", "balloon" ou "cabin" ; pression en bars au-dessus de l'air, température en °C.

```lua
local ballon = gas.volume({ kind = "balloon", gas = "hélium", position = { 0, 2, 0 } })
log.info("il s'envole", ballon)
```

### gas.link

`gas.link(args: {id: EntityId?, name: string?, from: EntityId?, to: EntityId?, position: {number}?, diameter: number?, length: number?, open: number?, one_way: boolean?, pump: {flow: number?, max_pressure: number?, on: boolean?}?}): EntityId`

Relie deux volumes de gaz (trou, porte, tuyau, vanne, pompe) ; sans « to », le gaz fuit dans l'air autour.

```lua
local cuve = gas.volume({ kind = "tank" })
local vanne = gas.link({ from = cuve, diameter = 0.01, open = 0 })
gas.link({ id = vanne, open = 1 })
```

### gas.piston

`gas.piston(args: {id: EntityId?, name: string?, position: {number}?, direction: {number}?, diameter: number?, rod: number?, stroke: number?, chamber: EntityId?, pressure: number?, flow: number?, drive: number?}): EntityId`

Crée un vérin et renvoie sa tige, ou la commande : drive = 1 la sort, -1 la rentre, 0 l'arrête. « flow » (L/min) en fait un vérin hydraulique.

```lua
function on_start(self: EntityId)
    local verin = gas.piston({ position = { 0, 0, 0 }, pressure = 6 })
    timer.after(2, "rentrer", verin)
end
function rentrer(self: EntityId, verin: EntityId)
    gas.piston({ id = verin, drive = -1 })
end
```

### gas.ignite

`gas.ignite(args: {id: EntityId}): EntityId`

Allume une étincelle dans un volume ; erreur si le mélange ne peut pas brûler.

```lua
local piece = gas.volume({ mix = { { gas = "air", share = 90 }, { gas = "méthane", share = 10 } } })
gas.ignite({ id = piece })
```

### gas.blast

`gas.blast(args: {name: string?, position: {number}?, tnt: number?}): EntityId`

Fait exploser une charge (kg de TNT) : onde de choc, objets projetés, boule de feu.

```lua
gas.blast({ position = { 0, 1, 0 }, tnt = 0.5 })
```

### gas.state

`gas.state(args: {id: EntityId?}): {volumes: {any}, openings: {any}, pistons: {any}, blasts: {any}, problems: {string}}`

Pressions, températures, débits, forces et explosions du dernier tick.

```lua
for _, volume in gas.state({}).volumes do
    log.info(volume.id, volume.pressure_bars)
end
```

### gas.pressure

`gas.pressure(args: {point: {number}}): {point: {number}, absolute_bars: number, temperature_celsius: number, density: number, depth: number, liquid: string?, inside: EntityId?}`

Pression en un point : altitude, profondeur sous l'eau ou intérieur d'un volume.

```lua
local plongeur = gas.pressure({ point = { 0, -30, 0 } })
log.info(plongeur.absolute_bars)
```

## heat

Chaleur et feu : allumer, éteindre, mesurer.

### heat.object

`heat.object(args: {id: EntityId, ignite: boolean?, watts: number?, celsius: number?, face: string?, insulated: boolean?, seconds: number?, start_celsius: number?, stop: boolean?}): EntityId`

Allume, chauffe ou refroidit un objet en vraie matière ou une cuve ; renvoie son identifiant.

```lua
local caisse = entity.create({ Transform3d = { translation = { 0, 1, 0 } } })
material.apply({ entity = caisse, material = "pin" })
heat.object({ id = caisse, ignite = true })
```

### heat.room

`heat.room(args: {id: EntityId?, name: string?, position: {number}?, size: {number}?, opening: {number}?, open: boolean?}): EntityId`

Crée ou modifie l'air d'une pièce fermée : chaleur, oxygène et fumée.

```lua
local piece = heat.room({ position = { 0, 0, 0 }, size = { 4, 2.5, 4 } })
heat.room({ id = piece, open = false })
```

### heat.spray

`heat.spray(args: {id: EntityId?, name: string?, target: EntityId?, position: {number}?, agent: string?, liters_per_minute: number?, radius: number?, liters: number?, on: boolean?}): EntityId`

Verse de l'eau ("water") ou de la mousse ("foam") sur un objet ou un endroit.

```lua
heat.spray({ position = { 0, 1, 0 }, radius = 2, liters = 30, agent = "foam" })
```

### heat.state

`heat.state(args: {id: EntityId?}): {objects: {any}, rooms: {any}, computed: number, problems: {string}}`

Températures en °C, flammes, combustible et résistance restants de tout ce qui est chaud.

```lua
for _, objet in heat.state({}).objects do
    log.info(objet.id, objet.celsius, objet.burning)
end
```

### heat.at

`heat.at(position: {number}): {air_celsius: number, oxygen_percent: number, smoke_g_per_m3: number, radiation_kw_per_m2: number, in_flames: boolean, danger: string}`

Ce que subit quelqu'un à cet endroit ; danger : "aucun", "douloureux" ou "mortel".

```lua
local ici = heat.at({ 0, 1, 0 })
if ici.danger ~= "aucun" then
    log.warn("trop chaud", ici.radiation_kw_per_m2)
end
```

### heat.glow

`heat.glow(celsius: number): {celsius: number, color: {number}, luminance_cd_per_m2: number, visible: boolean}`

Couleur d'un objet chauffé à cette température (loi de Planck).

```lua
local rouge = heat.glow(800).color
log.info(rouge[1], rouge[2], rouge[3])
```

### heat.fire_profile

`heat.fire_profile(args: {id: EntityId, measure: boolean?, seconds: number?}): {ready: boolean, law: {flame_height: number, puffing: number}, flame_height: number?, puffing: number?, heat_kw: number?, points: {any}, checks: {any}}`

Un feu (SmokeFire) face aux lois mesurées sur de vrais feux. `measure = true` demande l'essai, prêt quand `ready` est vrai ; il faut un rendu, jamais sur un serveur sans image.

```lua
local feu = entity.create({ Transform3d = {}, SmokeFire = { power = 60 } })
local essai = heat.fire_profile({ id = feu, measure = true })
log.info("hauteur attendue", essai.law.flame_height)
for _, p in essai.points do
    log.info(p.height, p.celsius, p.law_celsius)
end
```

## electric

Électricité : brancher, couper, réparer, mesurer.

### electric.device

`electric.device(args: {id: EntityId?, name: string?, position: {number}?, kind: string?, sealed: boolean?, repair: boolean?, volts: number?, watts: number?, watt_hours: number?, charge: number?, rechargeable: boolean?, ohms: number?, on: boolean?, earthed: boolean?, lamp: string?, rpm: number?, load: number?, blocked: boolean?, closed: boolean?, amps: number?, differential: number?, primary: number?, secondary: number?, turns: number?, pole: number?}): EntityId`

Crée, règle ou répare un appareil : battery, generator, lamp, motor, heater, resistor, appliance, switch, fuse, breaker, transformer, electromagnet ou socket.

```lua
local bouton = electric.device({ kind = "switch", position = { 0, 1, 0 } })
electric.device({ id = bouton, closed = true })
```

### electric.cable

`electric.cable(args: {id: EntityId?, name: string?, from: EntityId?, to: EntityId?, from_pole: string?, to_pole: string?, material: string?, section: number?, wires: number?, length: number?, path: {{number}}?, insulated: boolean?, cut: boolean?, flexible: boolean?, strands: number?, broken: number?, repair: boolean?}): EntityId`

Relie deux appareils (deux fils : aller et retour) ou règle un câble ; section en mm².

```lua
local secteur = electric.device({ kind = "generator" })
local lampe = electric.device({ kind = "lamp", position = { 3, 2, 0 } })
electric.cable({ from = secteur, to = lampe, section = 1.5 })
```

### electric.magnet

`electric.magnet(args: {id: EntityId?, name: string?, position: {number}?, tesla: number?, size: {number}?}): EntityId`

Crée un aimant permanent ou aimante un objet : il tire le fer, l'acier et les autres aimants.

```lua
electric.magnet({ position = { 0, 2, 0 }, tesla = 1.3 })
```

### electric.strike

`electric.strike(args: {position: {number}, kiloamps: number?}): EntityId`

Fait tomber la foudre autour d'un point, sur ce qui dépasse le plus ; renvoie l'éclair.

```lua
electric.strike({ position = { 10, 0, 5 } })
```

### electric.state

`electric.state(args: {id: EntityId?}): {devices: {any}, cables: {any}, faults: {any}, shocked: {any}, problems: {string}, total: any, listed: boolean, active_circuits: number, last_strike: any}`

Tensions, courants, puissances, températures et pannes de tous les circuits, ou d'un seul appareil.

```lua
for _, panne in electric.state({}).faults do
    log.warn(panne.id, panne.why)
end
```

## vehicle

Atelier de véhicules : créer, régler, réparer pièce par pièce.

### vehicle.create

`vehicle.create(args: {text: string?, example: string?, family: string?, parts: any?, trailers: any?, assist: number?, wear: number?, instruments: boolean?, color: string?, position: {number}?, yaw: number?, name: string?}): EntityId`

Crée un véhicule d'une phrase, d'un exemple ou de pièces, et le pose dans la scène.

```lua
local auto = vehicle.create({ text = "une berline de 1500 kg à traction", position = { 20, 0, 0 } })
vehicle.create({ example = "moto", parts = { moteur = { power_kw = 60 } }, position = { 24, 0, 0 } })
log.info("voiture", auto)
```

### vehicle.examples

`vehicle.examples(): {string}`

Noms des exemples de l'atelier : un ou plusieurs par famille de véhicule.

```lua
log.info(table.concat(vehicle.examples(), ", "))
```

### vehicle.state

`vehicle.state(vehicle: EntityId): {family: string, mass: number, speed_kmh: number, energy_left: number, parts: {{name: string, kind: string, state: number}}}`

Masse (kg), vitesse, énergie restante (0 à 1) et état de chaque pièce (0 à 100).

```lua
local moto = vehicle.create({ example = "moto", position = { 20, 0, 0 } })
for _, piece in vehicle.state(moto).parts do
    log.info(piece.name, piece.state)
end
```

### vehicle.set_part

`vehicle.set_part(vehicle: EntityId, part: string, settings: any): number`

Règle une pièce pendant la partie, ou en ajoute une (kind, size), et renvoie la masse du véhicule (kg).

```lua
local auto = vehicle.create({ example = "sportive", position = { 20, 0, 0 } })
vehicle.set_part(auto, "moteur", { power_kw = 300 })
vehicle.set_part(auto, "coffre", { kind = "load", position = { 0, 0.2, 1.4 }, size = { 1, 0.4, 0.6 }, mass = 60 })
```

### vehicle.instruments

`vehicle.instruments(vehicle: EntityId): {airspeed_kmh: number, ground_speed_kmh: number, altitude_m: number, height_m: number, climb_ms: number, heading_deg: number, pitch_deg: number, bank_deg: number, throttle_percent: number, engine_on: boolean?, rotor_percent: number?, flaps_percent: number?, gear_percent: number?, canopy_percent: number?, stall_kmh: number?, ice_percent: number, energy_percent: number, alerts: {string}}`

Instruments de bord d'un aéronef : vitesse dans l'air, hauteur, montée, assiette, volets, train, rotor et alertes.

```lua
local avion = vehicle.create({ example = "avion", position = { 0, 300, 0 } })
local bord = vehicle.instruments(avion)
log.info(bord.airspeed_kmh, bord.height_m, table.concat(bord.alerts, ", "))
```

### vehicle.drive

`vehicle.drive(vehicle: EntityId, controls: {throttle: number?, steer: number?, buttons: {string}?, horn: boolean?})`

Tient les commandes d'un véhicule sans joueur, jusqu'au prochain appel : throttle et steer valent -1, 0 ou 1 ; boutons d'un aéronef : throttle_up, throttle_down, yaw_left, yaw_right, config (volets, train, parachute), engine ; horn = true klaxonne.

```lua
local helico = vehicle.create({ example = "helicoptere", position = { 0, 60, 0 } })
vehicle.drive(helico, { throttle = 1, buttons = { "throttle_up" } })
```

### vehicle.remove_part

`vehicle.remove_part(vehicle: EntityId, part: string): number`

Retire une pièce et renvoie la masse du véhicule (kg).

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
vehicle.set_part(auto, "coffre", { kind = "load", size = { 1, 0.4, 0.6 }, mass = 60 })
vehicle.remove_part(auto, "coffre")
```

### vehicle.set_trailers

`vehicle.set_trailers(vehicle: EntityId, trailers: any): number`

Attelle des remorques ou des wagons (noms, ou tables example, count, parts), et renvoie leur nombre. Une table vide dételle.

```lua
local auto = vehicle.create({ example = "tout-terrain", position = { 20, 0, 0 } })
log.info(vehicle.set_trailers(auto, { "caravane" }), "remorque attelée")
vehicle.set_trailers(auto, {})
```

### vehicle.set_arm

`vehicle.set_arm(vehicle: EntityId, angles: any, payload: number?): {tip: {number}, payload: number, lift_limit: number}`

Place tourelle et bras hydraulique (degrés par nom de pièce) et charge le bout du bras (kg). Renvoie le bout du bras et la charge que les vérins lèvent encore.

```lua
local pelle = vehicle.create({ example = "pelleteuse", position = { 20, 0, 0 } })
local bras = vehicle.set_arm(pelle, { ["flèche"] = 10, tourelle = 45 }, 800)
log.info("charge maximale", bras.lift_limit)
```

### vehicle.rails

`vehicle.rails(args: {points: {{number}}?, closed: boolean?, gauge: number?, name: string?, siding_of: EntityId?, position: {number}?, length: number?, right: boolean?}): EntityId`

Trace une voie ferrée : points {x, z} posés sur le terrain, ou {x, y, z}. Un bout posé près d'une autre voie s'y raccorde par un aiguillage ; siding_of trace seul un évitement.

```lua
vehicle.rails({ points = { { 0, 0 }, { 0, -200 }, { 60, -400 } } })
vehicle.create({ example = "train", position = { 0, 0, -180 } })
```

### vehicle.switch_rails

`vehicle.switch_rails(track: EntityId, open: boolean?): boolean`

Manœuvre les aiguillages qui mènent à une voie : vers elle (true), tout droit (false), ou l'inverse de maintenant sans valeur. Renvoie leur nouvelle position.

```lua
local ligne = vehicle.rails({ points = { { 0, 0 }, { 0, -800 } } })
local garage = vehicle.rails({ siding_of = ligne })
log.info("vers le garage", vehicle.switch_rails(garage, true))
```

### vehicle.repair

`vehicle.repair(vehicle: EntityId, part: string?): {string}`

Répare une pièce, ou tout le véhicule et son plein, et renvoie les pièces réparées. Pièces de l'atelier (« moteur ») ou de carrosserie, en anglais ou en français : hood, door_fl, « portière avant gauche », « vitres », body pour la tôle.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
vehicle.repair(auto, "moteur")
log.info(#vehicle.repair(auto), "pièces remises à neuf")
```

### vehicle.damage

`vehicle.damage(vehicle: EntityId): {intact: boolean, unbreakable: string?, dents: {{face: string, depth_cm: number, width_cm: number, height_cm: number, at: {number}}}, broken: {string}, hanging: {string}, fallen: {string}, cracks: number, engine: string, driving_percent: {front: number, rear: number, left: number, right: number}, known_parts: {string}, on_ground: {{id: EntityId, part: string, position: {number}}}, shell: {enabled: boolean, material: string, stiffness: number, hold: number, glass: boolean, fire: boolean, fire_seconds: number, debris_seconds: number}}`

Carrosserie d'un véhicule : enfoncements (cm), vitres et feux cassés, pièces qui pendent ou tombées, moteur (none, smoke, fire, burnt) et effet sur la conduite (%).

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
vehicle.crash(auto, { side = "left", speed_kmh = 40 })
for _, choc in vehicle.damage(auto).dents do
    log.info(choc.face, choc.depth_cm, "cm")
end
```

### vehicle.crash

`vehicle.crash(vehicle: EntityId, args: {side: string?, point: {number}?, direction: {number}?, speed_kmh: number?, energy_kj: number?, width: number?, trial: string?}?): {speed_kmh: number, energy_kj: number, face: string, depth_cm: number, broken: {string}, hanging: {string}, fallen: {string}, engine: string, jolt_kmh: number, driving_percent: {front: number, rear: number, left: number, right: number}, black_box: {[string]: any}?, trial: {trial: string, about: string, ok: boolean, rows: {{name: string, unit: string, value: number, expected: number, range: {number}, ok: boolean}}}?}`

Frappe un véhicule comme un vrai choc, sans le déplacer, et renvoie ce qui a cassé. side : front, rear, left, right, roof, front_left, front_right, rear_left, rear_right ; width : 4 m un mur, 0.3 un poteau. trial, seul, sur une voiture neuve : essai normalisé (wall_50, wall_56, pole_front_40, pole_side_32) comparé à de vrais essais. Chaque choc, vrai ou d'essai, envoie aussi le message « vehicle_damage ».

```lua
function on_start(self: EntityId)
    message.on("vehicle_damage", "choc")
    local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
    vehicle.crash(auto, { side = "front", speed_kmh = 60, width = 0.3 })
end
function choc(self: EntityId, info: any, auto: EntityId?)
    log.info("véhicule", auto, "moteur", info.engine, "pièces tombées", #info.fallen)
end
```

### vehicle.black_box

`vehicle.black_box(vehicle: EntityId): {{tick: number, push: {number}, fixed: boolean, speed_kmh: number, change_kmh: number, peak_g: number, peak_ms: number, pulse_ms: number, stop_ms: number, rebound: number, force_kn: number, depth_cm: {number}, lost_kj: number, sheet_kj: number, rub_kj: number, parts_kj: number, decel_g: {number}, crush_cm: {number}}}`

Boîte noire d'un véhicule : ses quatre derniers chocs, du plus ancien au plus récent, le plus violent toujours gardé. Pic de décélération (g) et son moment, durée, rebond, force, enfoncement le plus grand puis restant, énergies ; decel_g et crush_cm sont les courbes, un point tous les 2 ms depuis le contact. Une réparation complète la vide.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
vehicle.crash(auto, { speed_kmh = 50 })
for _, choc in vehicle.black_box(auto) do
    log.info(choc.speed_kmh, "km/h", choc.peak_g, "g à", choc.peak_ms, "ms")
end
```

### vehicle.shell

`vehicle.shell(vehicle: EntityId, settings: {enabled: boolean?, material: string?, stiffness: number?, hold: number?, glass: boolean?, fire: boolean?, fire_seconds: number?, debris_seconds: number?})`

Règle la casse d'un véhicule : matière et raideur de la tôle (3 : blindée, 0.3 : tôle de cinéma), tenue des pièces, verre, feu, durée des pièces au sol. Un réglage absent ne change pas.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
vehicle.shell(auto, { material = "aluminium_alloy", stiffness = 3, fire = false })
```

### vehicle.naval

`vehicle.naval(vehicle: EntityId): {draft_m: number?, freeboard_m: number?, metacentre_m: number?, capsize_deg: number?, displacement_m3: number, crush_depth_m: number?, dive_trim_deg: number?, depth_m: number?, flooded_kg: number, ballast_percent: number, air_percent: number, compartments: {{volume_m3: number, water_percent: number, hole_cm2: number}}}`

Bateau ou sous-marin : tirant d'eau, stabilité, profondeur, eau embarquée et état de chaque compartiment.

```lua
local sousmarin = vehicle.create({ example = "sous-marin", position = { 20, 0, 0 } })
log.info("cède à", vehicle.naval(sousmarin).crush_depth_m, "m")
```

### vehicle.leak

`vehicle.leak(vehicle: EntityId, args: {compartment: number?, hole_cm2: number?, water_percent: number?})`

Perce la coque (0 bouche le trou), remplit ou vide un compartiment : 0 à l'avant, tous sans numéro.

```lua
local canot = vehicle.create({ example = "bateau", position = { 20, 0, 0 } })
vehicle.leak(canot, { compartment = 0, hole_cm2 = 40 })
vehicle.leak(canot, { hole_cm2 = 0, water_percent = 0 })
```

### vehicle.sonar

`vehicle.sonar(vehicle: EntityId, mode: string?): {mode: string, under_water: boolean, sound_speed_ms: number, below_m: number, reach_m: number, contacts: {{id: EntityId, name: string?, bearing_deg: number, margin_db: number, range_m: number?, depth_m: number?, echo_s: number?, closing_ms: number?}}, heard_by: {EntityId}}`

Sonar du véhicule : "active" (par défaut) émet et mesure la distance, mais se fait entendre ; "passive" n'écoute que les bruits et ne donne qu'une direction.

```lua
local sousmarin: EntityId?

function on_start(self: EntityId)
    entity.create({ Transform3d = { translation = { 500, 0, 0 } }, Water = { size = { 400, 400 }, depth = 60 } })
    sousmarin = vehicle.create({ example = "sous-marin", position = { 500, 0, 0 } })
    vehicle.create({ example = "bateau", position = { 560, 0, -90 } })
end

function on_tick(self: EntityId, dt: number)
    if sousmarin then
        for _, echo in vehicle.sonar(sousmarin, "active").contacts do
            log.info(echo.name, "à", echo.range_m, "m")
        end
    end
end
```

### vehicle.equip

`vehicle.equip(vehicle: EntityId, settings: {doors: any?, windows: any?, hood: number?, trunk: number?, wipers: string?, rear_wiper: boolean?, parking_brake: boolean?, aids: boolean?, gearbox: string?, gear: number?, engine: boolean?, horn: boolean?, switches: {[string]: boolean}?, knobs: {[string]: number}?, cutaway: boolean?, slow_motion: number?, press: string?})`

Ouvre, règle ou commande une voiture ; un champ absent ne change pas. doors et windows : un nombre de 0 (fermé) à 1 pour toutes, ou { fl = 1 } (fl, fr, rl, rr). wipers : auto (au capteur de pluie, par défaut), off, pause, slow, fast. gearbox : automatic ou manual, puis gear : -1 marche arrière, 0 point mort, 1 à 8. cutaway : carrosserie transparente ; slow_motion : 0.01 montre le moteur cent fois plus lent. horn = true klaxonne jusqu'à horn = false. press enfonce un bouton du modèle et fait ce qu'il commande.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
vehicle.equip(auto, { windows = { fl = 1 }, trunk = 1 })
vehicle.equip(auto, { gearbox = "manual", gear = 1 })
```

### vehicle.equipment

`vehicle.equipment(vehicle: EntityId): {doors: {number}, windows: {number}, hood: number, trunk: number, wipers: string, rear_wiper: boolean, parking_brake: boolean, aids: boolean, gearbox: string, gear: number, engine: boolean, horn: boolean, switches: {string}, knobs: {[string]: number}, cutaway: boolean, slow_motion: number, controls: {string}, mechanics: boolean, gears: number?}`

Équipement d'une voiture : ouvertures, boîte, boutons enfoncés (switches), et noms des boutons de son modèle (controls). mechanics : son moteur est modélisé pièce par pièce.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
log.info(vehicle.equipment(auto).gearbox, #vehicle.equipment(auto).controls, "boutons")
```

### vehicle.show_mechanics

`vehicle.show_mechanics(vehicle: EntityId, settings: {view: string?, gear: number?, slow_motion: number?, focus: string?, exploded: number?, section: boolean?, transparent: boolean?, hood: number?, labels: boolean?, flow: boolean?, bench: boolean?, cylinders: number?, layout: string?, gears: {number}?, gearbox: string?, remove: any?, refit: any?, replace: {[string]: string}?, faults: {dead_cylinders: {number}?, belt: boolean?, timing: boolean?, mount: boolean?, gear: number?}?, repair: boolean?})`

Montre et règle la mécanique d'une voiture : moteur, boîte, différentiel, échappement et roulements calculés d'après ses réglages. view : closed, hood, transparent, section ou exploded ; focus : engine, gearbox, differential, exhaust, bearings ou all ; gear : -1 à 8 ; labels : noms des pièces ; flow : trajet du couple. cylinders (1 à 16) et layout (en_ligne, v, a_plat, electrique) choisissent le moteur, gears la boîte. remove et refit démontent et remontent une pièce (refit "all" : toutes), replace la remplace par un modèle .glb. faults : pannes qui changent l'image, le bruit et la conduite ; repair remet tout à neuf.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
vehicle.show_mechanics(auto, { view = "exploded", gear = 3, slow_motion = 0.02 })
vehicle.show_mechanics(auto, { faults = { dead_cylinders = { 3 } } })
```

### vehicle.mechanics

`vehicle.mechanics(vehicle: EntityId, parts: string?): {engine: any, gearbox: any, rpm: {crankshaft: number, camshaft: number, input: number, countershaft: number, output: number, wheels: {number}}, health: {running: boolean, torque_percent: number, power_steering: boolean, driveline: boolean, mounts: boolean}, view: any, faults: any, removed: {string}, replaced: {[string]: string}, part_names: {[string]: {string}}?, parts: {{name: string, group: string, state: string, rpm: number?}}?}`

État de la mécanique d'une voiture : cylindrée et ordre d'allumage, dents et démultiplications, vitesse de chaque arbre (tr/min), pannes et noms des pièces. parts : engine, gearbox, differential, exhaust, bearings ou all, donne l'état de chaque pièce (ok, removed, replaced, dead, broken) et sa vitesse.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
local etat = vehicle.mechanics(auto, "engine")
log.info(etat.rpm.crankshaft, "tr/min")
for _, piece in etat.parts or {} do
    if piece.state ~= "ok" then
        log.info(piece.name, piece.state)
    end
end
```

### vehicle.set_engine

`vehicle.set_engine(vehicle: EntityId, settings: {describe: string?, block: string?, change: any?, power_kw: number?, celsius: number?})`

Pose un moteur complet dans une voiture, un camion ou une moto : pièce 3D, puissance, poids et bruit. describe : une phrase, ex. « un V8 6,2 L avec double sortie sport » ; block : un moteur tout prêt (v8-sport, six-a-plat, moto-v2, camion-six…) ; change : pièce par pièce (cylinders, bank_angle, firing_order, supercharger, wear, exhaust = { muffler_l, outlets… }), la puissance est recalculée ; power_kw l'impose ; celsius : température, il chauffe en tournant.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
vehicle.set_engine(auto, { describe = "un V8 6,2 L avec double sortie sport" })
vehicle.set_engine(auto, { change = { supercharger = 1, exhaust = { muffler_l = 0 } } })
```

### vehicle.engine

`vehicle.engine(vehicle: EntityId): {engine: string, power_kw: number, power_ch: number, power_rpm: number, torque_nm: number, torque_rpm: number, engine_mass: number, firing_order: {number}?, bank_angle: number?, celsius: number, settings: any, sound: {{rpm: number, firing_hz: number, heard_hz: number, level_db: number}}, note: string?}`

Moteur d'un véhicule : nom, puissance, couple, poids, ordre d'allumage, température, réglages et pièces de l'échappement. Mesure aussi son bruit, ce qui prend quelques dizaines de millisecondes : à appeler une fois, pas à chaque tick.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
local moteur = vehicle.engine(auto)
log.info(moteur.engine, moteur.power_ch, "ch")
```

### vehicle.wheels

`vehicle.wheels(vehicle: EntityId): {{wheel: string, load_n: number, rest_n: number, travel_mm: number, slip_angle_deg: number, slip_percent: number, speed_kmh: number, angle_deg: number, grip_used_percent: number}}`

Ce que fait chaque roue d'une voiture réaliste, dans l'ordre avant gauche, avant droite, arrière gauche, arrière droite : charge sur le sol (N, et au repos), débattement (mm), dérive et braquage (degrés), glissement (%, -100 quand elle bloque), vitesse et part de l'adhérence utilisée.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
for _, roue in vehicle.wheels(auto) do
    log.info(roue.wheel, roue.load_n, "N")
end
```

### vehicle.compare

`vehicle.compare(vehicle: EntityId): {ok: boolean, lines: {{trial: string, what: string, unit: string, measured: number, expected: number, low: number, high: number?, ok: boolean}}}`

Refait les essais de la vidéo de référence avec cette voiture, sans toucher à la scène, et rend le tableau : accélération, passages de rapport, freinage, braquage, virage et dos-d'âne. Quelques millisecondes : à appeler une fois, pas à chaque tick.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
for _, ligne in vehicle.compare(auto).lines do
    if not ligne.ok then
        log.info(ligne.what, ligne.measured, "au lieu de", ligne.expected, ligne.unit)
    end
end
```

### vehicle.control_at

`vehicle.control_at(vehicle: EntityId, eye: {number}, direction: {number}): string?`

Bouton du modèle que l'on regarde, ou portière dont on regarde la poignée, à portée de main ; nil sinon. À donner ensuite à vehicle.equip par press.

```lua
local auto = vehicle.create({ example = "berline", position = { 20, 0, 0 } })
-- Un modèle dont les boutons s'appellent button_… (démo « Piste d'essai »).
entity.set(auto, "Model3d", { model = "models/voitures/cevenne.glb" })
local p = entity.get(auto, "Transform3d").translation
local bouton = vehicle.control_at(auto, { p[1], p[2] + 0.6, p[3] + 0.1 }, { 0, -0.39, -0.56 })
if bouton then
    vehicle.equip(auto, { press = bouton })
end
```

## destruction

Casse et corps mous : murs, vitres, caisses, objets déformables.

### destruction.object

`destruction.object(args: {id: EntityId?, kind: string?, name: string?, position: {number}?, size: {number}?, yaw: number?, material: string?, finish: string?, pieces: number?, shell: number?, anchors: string?, strength: number?, joint: number?, grain: string?, seed: number?, movable: boolean?, repair: boolean?}): EntityId`

Crée un objet cassable (wall, pane, floor, crate, vase, block), rend cassable un objet existant ou le répare. Sa résistance est celle de sa matière réelle.

```lua
local mur = destruction.object({ kind = "wall", position = { 0, 0, -5 }, size = { 4, 2.5, 0.2 } })
destruction.object({ id = mur, pieces = 80 })
```

### destruction.hit

`destruction.hit(args: {id: EntityId, point: {number}?, direction: {number}?, speed: number?, mass: number?, radius: number?, material: string?, by: EntityId?}): boolean`

Frappe un objet cassable au prochain tick ; renvoie vrai s'il va céder.

```lua
local vase = destruction.object({ kind = "vase", position = { 0, 1, 0 } })
if destruction.hit({ id = vase, speed = 12, mass = 1 }) then
    log.info("cassé !")
end
```

### destruction.soft

`destruction.soft(args: {id: EntityId?, name: string?, shape: string?, size: {number}?, position: {number}?, material: string?, young: number?, poisson: number?, density: number?, friction: number?, damping: number?, strength: number?, cells: number?, pinned: boolean?}): EntityId`

Crée un objet mou (box, ball, capsule, cylinder) ou rend mou un objet existant. Il se déforme selon la rigidité réelle de sa matière, ou young (MPa).

```lua
local gelee = destruction.soft({ shape = "box", size = { 0.6, 0.6, 0.6 }, position = { 0, 2, 0 }, young = 0.03 })
log.info("gelée", gelee)
```

### destruction.bench

`destruction.bench(args: {id: EntityId?, of: EntityId?, name: string?, position: {number}?, yaw: number?, duration: number?, run: boolean?, progress: number?, material: string?, trial: string?, size: {number}?, notch: number?, rebar: number?, grain: number?, mass: number?, speed: number?}): EntityId`

Pose une machine d'essai qui casse une matière, courbe en direct (trial : tension, compression, bending, impact), ou relance celle de id.

```lua
local machine = destruction.bench({ material = "pin", trial = "bending", position = { 0, 0, -3 } })
destruction.bench({ id = machine, trial = "impact" })
```

### destruction.test

`destruction.test(args: {of: EntityId?, material: string?, trial: string?, size: {number}?, notch: number?, rebar: number?, grain: number?, mass: number?, speed: number?}): any`

Essaie une matière par le calcul seul : courbe, force, contrainte et écart avec la valeur mesurée (expected).

```lua
local essai = destruction.test({ material = "chêne", trial = "bending" })
log.info(essai.stress, "MPa", essai.verdict)
```

### destruction.state

`destruction.state(args: {id: EntityId?}): {breakable: {any}, broken: {any}, soft: {any}, benches: {any}, breaks: {any}, problems: {any}, totals: any}`

Résistance des objets cassables, morceaux des objets brisés, forme des objets mous, dernières cassures.

```lua
for _, objet in destruction.state({}).broken do
    log.info(objet.id, objet.loose, "morceaux tombés")
end
```

### destruction.settings

`destruction.settings(args: {max_debris: number?, max_pieces: number?, network_kb: number?}): EntityId`

Limite les débris gardés, les morceaux par objet et le débit par joueur.

```lua
destruction.settings({ max_debris = 400 })
```

## soil

Sable, neige et boue : sols, dunes, traces, force du sol, essais.

### soil.ground

`soil.ground(args: {id: EntityId?, name: string?, position: {number}?, size: {number}?, soil: string?, depth: number?, cell: number?, mounds: {any}?, reset: boolean?}): EntityId`

Pose une étendue de sable, de neige ou de boue où l'on s'enfonce (soil : sand, snow, mud), ou change celle de id.

```lua
local neige = soil.ground({ soil = "snow", size = { 20, 20 } })
soil.ground({ id = neige, reset = true })
```

### soil.shape

`soil.shape(args: {shape: string, position: {number}, soil: string?, radius: {number}?, height: number?, liters: number?, yaw: number?, leave: boolean?}): EntityId`

Façonne un sol meuble : dune, hole (un trou) ou heap (un tas versé).

```lua
soil.shape({ shape = "dune", position = { 0, 0, -6 } })
```

### soil.state

`soil.state(args: {id: EntityId?, points: {{number}}?}): {grounds: {any}, points: {any}, felt: {any}}`

Masse, relief et traces des sols meubles, surface à chaque point, et force reçue par tout ce qui les touche.

```lua
local etat = soil.state({ points = { { 0, 0, 0 } } })
local ici = etat.points[1]
if ici then
    log.info(ici.height)
end
```

### soil.felt

`soil.felt(args: {id: EntityId}): {id: EntityId, by: string, soil: string, force: number, peak_force: number?, sink: number, speed: number, pace: number?, drag: number?}?`

Ce que le sol meuble rend à une entité : force (N), enfoncement (m), vitesse (m/s) et part de l'allure gardée (pace). Rien si elle ne touche ni sable, ni neige, ni boue.

```lua
for _, trace in soil.state({}).felt do
    local sol = soil.felt({ id = trace.id })
    if sol and sol.sink > 0.1 then
        log.info("enfoncé", sol.soil, sol.force)
    end
end
```

### soil.bench

`soil.bench(args: {id: EntityId?, of: EntityId?, name: string?, position: {number}?, yaw: number?, trial: string?, soil: string?, load: number?, slope: number?, speed: number?, at: number?}): EntityId`

Pose un banc où un essai se rejoue en vrais grains (trial : cylinder, step, wheel, slope), ou change celui de id.

```lua
local banc = soil.bench({ trial = "step", soil = "snow", position = { 0, 0, -2 } })
soil.bench({ id = banc, soil = "mud" })
```

### soil.trial

`soil.trial(args: {of: EntityId?, trial: string?, soil: string?, load: number?, slope: number?}): any`

Résultat d'un essai de sable, de neige ou de boue : forces, enfoncement, écart avec la valeur attendue. Le premier appel lance le calcul et rend progress (0 à 1) ; rappeler jusqu'à verdict.

```lua
local essai = soil.trial({ trial = "step", soil = "sand", load = 80 })
if essai.verdict then
    log.info(essai.verdict)
end
```

## detail

Budget de temps : limiter une simulation, voir ce qui est allégé.

### detail.settings

`detail.settings(args: {frame_ms: number?, game_ms: number?, system: string?, ms: number?, everything: boolean?}): {settings: any, pools: {any}, systems: {any}, others: {any}, tick_stages: {any}, eased: any, missed: {string}}`

Limite le temps d'une image (frame_ms), des règles du jeu (game_ms) ou d'une famille de simulations (system et ms) ; 0 retire la limite. eased dit ce qui est allégé et l'erreur que cela coûte.

```lua
local etat = detail.settings({ system = "physics", ms = 3 })
log.info("allégé :", etat.eased)
```

### detail.state

`detail.state(args: {}): {settings: any, pools: {any}, systems: {any}, others: {any}, tick_stages: {any}, eased: any, missed: {string}}`

Coût, niveau et erreur de chaque simulation à détail variable, et ce qui est allégé faute de temps.

```lua
for _, systeme in detail.state({}).systems do
    log.info(systeme.label, systeme.planned_ms, "ms")
end
```

## space

Vaisseaux spatiaux : orbites, amarrage, passagers.

### space.system

`space.system(args: {preset: string?, home: string?, latitude: number?, longitude: number?, warp: number?}): EntityId`

Règle le ciel : "terre", "terre_lune" ou "petite" planète, lieu du centre du monde, temps accéléré en solo.

```lua
space.system({ preset = "terre_lune", warp = 1 })
```

### space.ship

`space.ship(args: {id: EntityId?, kind: string?, name: string?, position: {number}?, orbit: {altitude: number, inclination: number?, ahead: number?}?, plan: {[string]: any}?, cabin: {[string]: any}?}): EntityId`

Crée ou modifie un vaisseau : "rocket", "shuttle" (pilotage facile), "lander" ou "station", au sol ou en orbite.

```lua
local fusee = space.ship({ kind = "rocket", position = { 0, 0, 30 } })
log.info("fusée", fusee)
```

### space.fly

`space.fly(args: {id: EntityId, goal: string?, altitude: number?, target: EntityId?, at: {number}?, throttle: number?, slide: {number}?, turn: {number}?, hold: string?, heading: {number}?, separate: boolean?, keys: {string}?}): EntityId`

Pilote un vaisseau : but de l'ordinateur de bord ("orbit", "dock", "land" au point de départ ou à `at`, "undock", "stop") ou commandes à la main.

```lua
local fusee = space.ship({ kind = "rocket" })
space.fly({ id = fusee, goal = "orbit", altitude = 400000 })
```

### space.board

`space.board(who: EntityId, ship: EntityId, at: {number}?): EntityId`

Fait monter une entité à bord ; elle y marche normalement, en vol aussi.

```lua
function on_start(self: EntityId)
    local navette = space.ship({ kind = "shuttle" })
    space.board(self, navette)
end
```

### space.pilot

`space.pilot(who: EntityId, on: boolean?): EntityId`

Donne les commandes du vaisseau à quelqu'un déjà à bord, ou les lui retire avec false. Un joueur connecté pilote alors au clavier, à la manette ou au doigt.

```lua
function on_start(self: EntityId)
    local navette = space.ship({ kind = "shuttle" })
    space.board(self, navette)
    space.pilot(self)
    space.pilot(self, false)
end
```

### space.leave

`space.leave(who: EntityId): EntityId`

Fait descendre une entité au pied de son vaisseau posé.

```lua
function on_start(self: EntityId)
    local navette = space.ship({ kind = "shuttle" })
    space.board(self, navette)
    space.leave(self)
end
```

### space.aboard

`space.aboard(who: EntityId): EntityId?`

Vaisseau à bord duquel se trouve une entité, ou nil.

```lua
function on_start(self: EntityId)
    local navette = space.ship({ kind = "shuttle" })
    space.board(self, navette)
    if space.aboard(self) then
        log.info("à bord")
    end
end
```

### space.state

`space.state(ship: EntityId): {[string]: any}`

Mesures d'un vaisseau : altitude, speed, orbit, fuel, delta_v, landed, docked_to, computer, helm (pilote)…

```lua
local fusee = space.ship({ kind = "rocket" })
log.info("altitude", space.state(fusee).altitude)
```

## structure

Bâtiments qui portent une charge et s'effondrent, explosions, débris.

### structure.object

`structure.object(args: {id: EntityId?, kind: string?, name: string?, position: {number}?, size: {number}?, yaw: number?, material: string?, finish: string?, rebar: number?, tie: number?, resting: boolean?, load: number?, strength: number?, joint: number?, shell: number?, floors: number?, bays: {number}?, bay: number?, storey: number?, cast: boolean?, repair: boolean?}): {EntityId}`

Crée un élément porteur (post, beam, slab, wall) ou un immeuble (building), rend porteuses les constructions des joueurs (pieces) ou un objet existant, ou répare. Renvoie les éléments touchés.

```lua
local poteau = structure.object({ kind = "post", position = { 0, 0, -5 } })[1]
structure.object({ id = poteau, load = 20000 })
```

### structure.clear

`structure.clear(args: {id: EntityId?, position: {number}?, radius: number?}): number`

Déblaie les morceaux détachés et les éléments tombés d'une zone, d'un objet ou de la scène ; renvoie leur nombre.

```lua
local retires = structure.clear({ position = { 0, 0, 0 }, radius = 8 })
log.info(retires, "débris déblayés")
```

### structure.state

`structure.state(args: {id: EntityId?}): {totals: any, most_loaded: {any}, fallen: {EntityId}, broken: {EntityId}, breaks: {any}, problems: {any}}`

Part de la résistance employée par chaque élément (used, 1 = rupture), éléments tombés et brisés, dernières ruptures.

```lua
for _, piece in structure.state({}).most_loaded do
    log.info(piece.name, piece.used)
end
```

## wind

Vent réel : force, abris, ventilateurs, drapeaux.

### wind.set

`wind.set(args: {beaufort: number?, from: string?, speed: number?, x: number?, z: number?, gusts: number?, ground: string?}): EntityId`

Règle le vent : force de 0 à 12 (Beaufort) et point cardinal d'où il vient, ou vitesse en m/s.

```lua
wind.set({ beaufort = 7, from = "ouest", ground = "plaine" })
```

### wind.source

`wind.source(args: {id: EntityId?, name: string?, kind: string?, position: {number}?, direction: {number}?, radius: number?, speed: number?, height: number?, on: boolean?}): EntityId`

Crée ou modifie un vent local : "fan" (ventilateur), "rotor" (hélicoptère) ou "tornado".

```lua
local ventilo = wind.source({ kind = "fan", position = { 0, 1, 0 }, direction = { 0, 0, 1 }, speed = 12 })
wind.source({ id = ventilo, on = false })
```

### wind.cloth

`wind.cloth(args: {id: EntityId?, name: string?, position: {number}?, yaw: number?, size: {number}?, pins: string?, fabric: string?, density: number?, stretch: number?, bend: number?, colors: {{number}}?}): EntityId`

Crée ou modifie un tissu dans le vent : "side" (drapeau), "top" (rideau) ou "corners" (voile) ; fabric : jersey, toile, polyester, laine, cuir ou soie.

```lua
local drapeau = wind.cloth({ position = { 0, 6, 0 }, size = { 1.8, 1.2 }, colors = { { 0, 0.1, 0.5 }, { 1, 1, 1 }, { 0.8, 0, 0.05 } } })
log.info("drapeau", drapeau)
```

### wind.at

`wind.at(position: {number}): {speed: number, wind: {number}, mean_speed: number, mean_wind: {number}, beaufort: number, exposure: number, storm_outflow: number, height: number, position: {number}, sound: {roar: number, whistle: number, whistle_hz: number, leaves: number}}`

Vent en un point (m/s) ; exposure vaut 1 à découvert et 0 à l'abri, sound donne la force du souffle, du sifflement et du feuillage (0 à 1).

```lua
function on_start(self: EntityId)
    wind.set({ beaufort = 5, from = "nord" })
    timer.after(0.5, "mesurer")
end
function mesurer(self: EntityId)
    log.info("vent", wind.at({ 0, 2, 0 }).speed)
end
```

### wind.push

`wind.push(id: EntityId): {newtons: number, weight: number, force: {number}, wind: {number}, velocity: {number}, id: EntityId}`

Poussée du vent sur un objet, en newtons, avec son poids pour comparer.

```lua
function on_start(self: EntityId)
    wind.set({ beaufort = 10, from = "ouest" })
    timer.after(0.5, "mesurer")
end
function mesurer(self: EntityId)
    local vent = wind.push(self)
    if vent.newtons > vent.weight then
        log.warn("il s'envole")
    end
end
```

## camera

Caméra du jeu.

### camera.get

`camera.get(): CameraView?`

Caméra du jeu, ou nil s'il n'y en a pas encore.

```lua
camera.place({ 0, 5, 10 }, { 0, 0, 0 })
local vue = camera.get()
if vue then log.info("hauteur", vue.position[2]) end
```

### camera.place

`camera.place(position: Vec2 | Vec3, target: Vec3?): EntityId`

Place la caméra (la crée au besoin) et arrête de suivre. En 3D, target = point regardé ; en 2D, position = centre de l'image.

```lua
camera.place({ 0, 5, 10 }, { 0, 1, 0 })
```

### camera.follow

`camera.follow(id: EntityId, options: {offset: (Vec2 | Vec3)?, smooth: number?}?): EntityId`

La caméra suit une entité, en 2D ou en 3D. offset = place par rapport à elle ; smooth = temps de rattrapage en secondes (0 : collée).

```lua
camera.follow(self, { offset = { 0, 4, 8 }, smooth = 0.2 })
```

### camera.stop_follow

`camera.stop_follow()`

La caméra reste où elle est.

```lua
camera.follow(self)
camera.stop_follow()
```

### camera.zoom

`camera.zoom(value: number)`

Angle de vue en degrés (3D) ou hauteur visible en mètres (2D) : plus petit = plus proche.

```lua
camera.place({ 0, 5, 10 }, { 0, 0, 0 })
camera.zoom(35)
```

## cine

Cinématiques : objets, caméra et événements.

### cine.play

`cine.play(path: string, options: {speed: number?, loop: boolean?, restore_camera: boolean?}?): EntityId`

Joue une cinématique .secine : objets, caméra et événements. Une seule à la fois. À la fin, la caméra du jeu reprend sa place (sauf restore_camera = false). Les scripts abonnés reçoivent « cine_event » ({ cine, text, time }) et « cine_end » ({ cine }).

```lua
function on_start(self: EntityId)
    message.on("cine_end", "fini")
    cine.play("cine/intro.secine")
end
function fini(self: EntityId, data: { cine: string })
    log.info(data.cine, "terminée")
end
```

### cine.stop

`cine.stop(): boolean`

Arrête la cinématique en cours et rend la caméra au jeu ; true s'il y en avait une. Pour « passer » une introduction.

```lua
cine.play("cine/intro.secine")
cine.stop()
```

### cine.state

`cine.state(): {cine: string, time: number, status: string, message: string}?`

Cinématique en cours ou finie, ou nil. status : waiting, playing, finished ou error (message dit pourquoi).

```lua
cine.play("cine/intro.secine")
local etat = cine.state()
if etat and etat.status == "playing" then log.info(etat.cine, etat.time) end
```

## trail

Trajets à suivre (Sillage).

### trail.play

`trail.play(id: EntityId, path: string, options: {mode: string?, loop: boolean?, clearance: number?}?)`

Fait suivre un trajet .setrail à une entité 3D. mode : exact (défaut), inputs (rejoue les commandes d'une voiture) ou mixed (contourne les TrailObstacle, à clearance mètres).

```lua
trail.play(self, "trails/ronde.setrail", { loop = true })
```

### trail.stop

`trail.stop(id: EntityId): boolean`

L'entité quitte son trajet et reste où elle est ; false si elle n'en suivait pas.

```lua
trail.play(self, "trails/ronde.setrail")
trail.stop(self)
```

### trail.state

`trail.state(id: EntityId): {path: string, status: string, message: string}?`

Trajet suivi par une entité, ou nil. status : waiting, following, avoiding, rejoining, finished ou error (message dit pourquoi).

```lua
trail.play(self, "trails/ronde.setrail")
local trajet = trail.state(self)
if trajet and trajet.status == "finished" then log.info("arrivé") end
```

## scene

Niveau suivant, recommencer, retour au menu.

### scene.load

`scene.load(path: string, keep: {EntityId}?)`

Passe à une autre scène au tick suivant. keep = entités à emporter (le score, le héros…) ; les autres disparaissent.

```lua
if #scene.list() > 0 then scene.load(scene.list()[1], { self }) end
```

### scene.restart

`scene.restart()`

Recommence la scène en cours depuis le début, au tick suivant.

```lua
if scene.current() then scene.restart() end
```

### scene.speed

`scene.speed(speed: number)`

Vitesse du jeu en solo : 1 normale, 0.5 deux fois plus lente, 0.1 dix fois (de 0.01 à 4). Tout ralentit ensemble, physique comprise, et le résultat reste le même. Sans effet en ligne.

```lua
scene.speed(0.5)
scene.speed(1)
```

### scene.current

`scene.current(): string?`

Scène en cours (« scenes/niveau1.sescene »), ou nil si elle n'est pas enregistrée.

```lua
log.info("scène", scene.current())
```

### scene.list

`scene.list(): {string}`

Scènes du jeu, triées par nom.

```lua
log.info(table.concat(scene.list(), ", "))
```

## light

Luxmètre : mesurer la lumière d'un endroit.

### light.measure

`light.measure(name: string, at: Vec3 | EntityId, normal: Vec3?)`

Demande une mesure de lumière. at = un objet (le luxmètre se pose au milieu de son dessus) ou un point ; avec un point, normal = direction vers laquelle tourner le capteur (vers le haut par défaut). Le relevé se lit avec light.read(name) quelques images plus tard. Pour les réglages et les essais, pas à chaque image.

```lua
light.measure("table", self)
light.measure("sol", { 0, 0.01, 0 })
```

### light.read

`light.read(name: string): LightReading?`

Dernier relevé demandé sous ce nom, ou nil s'il n'est pas prêt.

```lua
local r = light.read("table")
if r then log.info(r.lux, "lux, dont", r.bounce_lux, "par rebonds") end
```

## loading

Écran de chargement et étapes du jeu.

### loading.show

`loading.show()`

Montre l'écran de chargement jusqu'à loading.hide(). Le jeu tourne derrière.

```lua
loading.show()
loading.hide()
```

### loading.step

`loading.step(id: string, done: number, total: number?, text: string?)`

Avancement d'une étape du jeu : « 34 sur 52 ». Sans total, l'écran dit « en cours ». text = nom montré, ou @clé d'une traduction. L'écran attend loading.finish(id).

```lua
loading.step("monde", 3, 10, "Génération du monde")
loading.finish("monde")
```

### loading.finish

`loading.finish(id: string)`

Termine une étape du jeu. Quand il n'en reste plus, la partie commence.

```lua
loading.step("monde", 1)
loading.finish("monde")
```

### loading.hide

`loading.hide()`

Retire l'écran montré par loading.show().

```lua
loading.show()
loading.hide()
```

### loading.active

`loading.active(): boolean`

Vrai tant que l'écran de chargement cache le jeu.

```lua
if not loading.active() then log.info("le joueur voit le jeu") end
```

### loading.progress

`loading.progress(): number`

Avancement de 0 à 1 ; 1 quand rien ne se charge.

```lua
log.info("chargement", loading.progress())
```

## ui

Écrans et menus du jeu.

### ui.open

`ui.open(screen: string, replace: boolean?, player: EntityId?)`

Ouvre un écran .seui par-dessus les autres, ou à la place de l'écran courant. Depuis le serveur, donner le joueur : l'écran s'ouvre chez lui, et net.on("ui.action", …) dit quels boutons il presse.

```lua
ui.open("pause")
for _, joueur in net.players() do
    ui.open("shop", false, joueur.entity)
end
```

### ui.close

`ui.close(player: EntityId?): boolean`

Ferme l'écran du dessus ; faux s'il n'y en avait pas. Depuis le serveur, donner le joueur.

```lua
ui.open("pause")
ui.close()
```

### ui.current

`ui.current(): string?`

Nom de l'écran du dessus, ou nil.

```lua
ui.open("pause")
log.info("écran", ui.current())
```

### ui.screens

`ui.screens(): {string}`

Noms des écrans du jeu.

```lua
log.info(table.concat(ui.screens(), ", "))
```

### ui.get

`ui.get(key: string): UiValue`

Valeur d'un élément de l'écran du dessus, ou dernière valeur choisie par le joueur.

```lua
ui.open("options.audio")
log.info("volume", ui.get("options.audio.master"))
```

### ui.set

`ui.set(key: string, value: UiValue, player: EntityId?)`

Change la valeur d'un élément de l'écran du dessus. Depuis le serveur, donner le joueur.

```lua
ui.open("options.audio")
ui.set("options.audio.master", 50)
```

### ui.subtitle

`ui.subtitle(text: string, speaker: string?, seconds: number?)`

Affiche la réplique d'un personnage en sous-titre, si le joueur les a gardés. Sans durée : le temps de la lire.

```lua
ui.subtitle("Le port est fermé.", "Ana")
```

### ui.caption

`ui.caption(text: string, seconds: number?)`

Décrit un son important pour les joueurs qui n'entendent pas : montré si le joueur a demandé les légendes des sons.

```lua
ui.caption("Une porte grince à gauche")
```

## nav

Déplacement des personnages.

### nav.build

`nav.build(half_size: number, center: Vec3?)`

Prépare le terrain de marche sur un carré (demi-taille en mètres). Inutile pour un petit monde : nav.go_to le fait tout seul.

```lua
nav.build(60)
```

### nav.go_to

`nav.go_to(id: EntityId, target: Vec3, speed: number?)`

Envoie une entité à un endroit en contournant les obstacles (NavObstacle) ; on_arrive est appelé à la fin.

```lua
function on_start(self: EntityId)
    nav.go_to(self, { 3, 0, 3 }, 6)
end
function on_arrive(self: EntityId, reached: boolean)
    log.info("arrivé :", reached)
end
```

### nav.stop

`nav.stop(id: EntityId)`

Arrête une entité là où elle est.

```lua
nav.go_to(self, { 5, 0, 5 })
nav.stop(self)
```

### nav.state

`nav.state(id: EntityId): "idle" | "moving" | "waiting" | "arrived" | "unreachable"`

Où en est le trajet d'une entité.

```lua
nav.go_to(self, { 5, 0, 5 })
log.info("trajet", nav.state(self))
```

### nav.path

`nav.path(from: Vec3, to: Vec3): {Vec3}?`

Points de passage d'un chemin, ou nil s'il n'y en a pas.

```lua
local chemin = nav.path({ 0, 0, 0 }, { 8, 0, 4 })
if chemin then log.info(#chemin, "points") end
```

### nav.nearest

`nav.nearest(point: Vec3, radius: number?): Vec3?`

Point où l'on peut marcher le plus proche (10 m autour par défaut), ou nil.

```lua
local p = nav.nearest({ 2, 0, 2 })
if p then log.info("libre en", p[1], p[3]) end
```

### nav.random_point

`nav.random_point(center: Vec3, radius: number): Vec3?`

Point au hasard où l'on peut marcher, ou nil s'il n'y en a pas.

```lua
local p = nav.random_point({ 0, 0, 0 }, 15)
if p then nav.go_to(self, p) end
```

## senses

Vue, ouïe et mémoire des PNJ.

### senses.give

`senses.give(id: EntityId, range: number?, angle: number?, detects: {string}?)`

Donne la vue et l'ouïe à une entité, ou règle les siennes : portée en mètres (25), angle de vue en degrés (120), composants guettés ({ "Player" }).

```lua
senses.give(self, 30, 110)
```

### senses.mood

`senses.mood(id: EntityId): "calm" | "curious" | "alert" | "searching"`

État d'esprit : calme, curieux (a entendu un bruit), en alerte (voit sa cible) ou en pleine recherche.

```lua
if senses.mood(self) == "alert" then log.info("intrus !") end
```

### senses.perceived

`senses.perceived(id: EntityId): { entity: EntityId?, by: "sight" | "hearing", kind: string, position: Vec3, age: number, visible: boolean, certainty: number }?`

Ce qui occupe l'entité : dernière position connue, ancienneté en secondes, visible ou non, certitude de 0 à 1. nil si tout est calme.

```lua
local cible = senses.perceived(self)
if cible then log.info("vu il y a", cible.age, "s") end
```

### senses.all

`senses.all(id: EntityId): {{ entity: EntityId?, by: "sight" | "hearing", kind: string, position: Vec3, age: number, visible: boolean }}`

Tous ses souvenirs, le plus important d'abord.

```lua
for _, souvenir in senses.all(self) do
    log.info(souvenir.by, souvenir.age)
end
```

### senses.place

`senses.place(id: EntityId, name: "@perceived" | "@search" | "@home" | "@patrol"): Vec3?`

Un lieu calculé par les sens : dernière position de la cible, prochain endroit à fouiller, poste de départ ou point de ronde. nil s'il n'y en a pas.

```lua
local ou_chercher = senses.place(self, "@search")
if ou_chercher then nav.go_to(self, ou_chercher, 3) end
```

### senses.can_see

`senses.can_see(id: EntityId, other: EntityId): boolean`

L'entité peut-elle voir cette autre entité en ce moment : portée, angle et obstacles compris.

```lua
local joueur = world.query("Player")[1]
if joueur and senses.can_see(self, joueur) then log.info("je te vois") end
```

### senses.noise

`senses.noise(position: Vec2 | Vec3, loudness: number?, kind: string?, source: EntityId?)`

Fait un bruit que les PNJ peuvent entendre, sans rien jouer. Niveau en décibels à 1 m : pas 50, conversation 60 (défaut), cri 85, coup de feu 140.

```lua
senses.noise({ 4, 0, 2 }, 85, "cri", self)
```

### senses.forget

`senses.forget(id: EntityId)`

L'entité oublie tout ce qu'elle a perçu et redevient calme.

```lua
senses.forget(self)
```

## net

Messages entre le serveur et les joueurs.

### net.on

`net.on(name: string, callback: string)`

S'abonne aux messages reçus par le réseau : la fonction reçoit (self, donnée, joueur) ; joueur vaut nil chez le client.

```lua
function on_start(self: EntityId)
    net.on("tirer", "tir_recu")
    net.to_server("tirer", { puissance = 3 })
end
function tir_recu(self: EntityId, data: { puissance: number }, player: EntityId?)
    log.info("tir", data.puissance)
end
```

### net.off

`net.off(name: string, callback: string?): number`

Se désabonne d'un message réseau ; renvoie le nombre d'abonnements retirés.

```lua
function on_start(self: EntityId)
    net.on("tirer", "tir_recu")
    net.off("tirer")
end
function tir_recu(self: EntityId) end
```

### net.role

`net.role(): "local" | "server" | "client"`

Où tourne le script : serveur, joueur connecté, ou les deux à la fois en solo.

```lua
if net.role() ~= "client" then log.info("ici on décide") end
```

### net.players

`net.players(): {NetPlayer}`

Joueurs connectés (côté serveur).

```lua
for _, joueur in net.players() do
    log.info(joueur.name)
end
```

### net.send

`net.send(player: EntityId, name: string, data: any?)`

Le serveur envoie un message aux scripts d'un joueur (reçu par net.on).

```lua
for _, joueur in net.players() do
    net.send(joueur.entity, "bienvenue", { texte = "Salut " .. joueur.name })
end
```

### net.broadcast

`net.broadcast(name: string, data: any?)`

Le serveur envoie un message aux scripts de tous les joueurs.

```lua
net.broadcast("manche", { numero = 2 })
```

### net.to_server

`net.to_server(name: string, data: any?)`

Un joueur envoie une demande au serveur, qui la vérifie avant de décider.

```lua
net.to_server("ouvrir", { coffre = 12 })
```

### net.id

`net.id(id: EntityId): number?`

Numéro réseau d'une entité, le même chez tous : à mettre dans un message au lieu de son numéro local.

```lua
local numero = net.id(self)
if numero then net.broadcast("cible", numero) end
```

### net.entity

`net.entity(net_id: number): EntityId?`

Entité locale qui porte ce numéro réseau, ou nil.

```lua
local numero = net.id(self)
if numero then log.info("c'est", net.entity(numero)) end
```

## save

Parties enregistrées.

### save.write

`save.write(slot: string, title: string?, data: any?)`

Enregistre la partie : toute la scène, l'état des scripts et `data`, au tick suivant. L'emplacement s'écrit en minuscules, chiffres, « - » et « _ ».

```lua
save.write("partie-1", "Forêt, niveau 12", { pieces = 40 })
```

### save.load

`save.load(slot: string): boolean`

Reprend une partie au tick suivant ; faux si l'emplacement est vide. Les scripts abonnés reçoivent ensuite le message « save_loaded » avec les données de save.write.

```lua
function on_start(self: EntityId)
    message.on("save_loaded", "reprise")
    if not save.load("partie-1") then
        log.info("nouvelle partie")
    end
end
function reprise(self: EntityId, data: any)
    log.info("partie reprise", data)
end
```

### save.list

`save.list(): {SaveInfo}`

Parties enregistrées, la plus récente d'abord.

```lua
for _, partie in save.list() do
    log.info(partie.slot, partie.title, partie.played)
end
```

### save.delete

`save.delete(slot: string): boolean`

Efface une partie de ce PC ; faux si l'emplacement est vide. Une copie en ligne se supprime depuis l'écran des parties.

```lua
save.delete("partie-1")
```

### save.data

`save.data(): any`

Données de la dernière partie enregistrée ou reprise, ou nil.

```lua
function on_start(self: EntityId)
    save.write("partie-1", "Forêt", { pieces = 40 })
    timer.after(0.5, "relire")
end
function relire(self: EntityId)
    local data = save.data()
    if data then
        log.info("pièces", data.pieces)
    end
end
```

## stats

Niveaux suivis par le créateur du jeu.

### stats.level

`stats.level(name: string)`

Le joueur entre dans un niveau. Le créateur voit alors où les joueurs s'arrêtent, si le joueur a accepté l'envoi. Sans appel, le niveau est le nom de la scène.

```lua
stats.level("foret")
```

### stats.level_done

`stats.level_done()`

Le joueur a fini le niveau en cours.

```lua
stats.level("foret")
stats.level_done()
```

## input

Actions du joueur (input.toml).

### input.key_down

`input.key_down(key: string): boolean`

Touche enfoncée, par son nom en minuscules ("w", "space"…) ; la rangée des chiffres : "digit1" à "digit0", même sur AZERTY.

```lua
if input.key_down("space") then log.info("saut") end
```

### input.mouse_position

`input.mouse_position(): Vec2?`

Point du monde 2D sous la souris ou le doigt, pour viser ; nil en 3D, sur un serveur, ou tant que la souris n'a pas bougé.

```lua
local cible = input.mouse_position()
if cible then log.info("visée", cible[1], cible[2]) end
```

### input.pressed

`input.pressed(action: string, player: number?): boolean`

Action de input.toml enfoncée (joueur 1 par défaut).

```lua
local nom = input.actions()[1]
if input.pressed(nom) then log.info(nom) end
```

### input.just_pressed

`input.just_pressed(action: string, player: number?): boolean`

Action enfoncée pendant ce tick.

```lua
local nom = input.actions()[1]
if input.just_pressed(nom) then log.info(nom) end
```

### input.just_released

`input.just_released(action: string, player: number?): boolean`

Action relâchée pendant ce tick.

```lua
local nom = input.actions()[1]
if input.just_released(nom) then log.info(nom) end
```

### input.value

`input.value(action: string, player: number?): number`

Valeur analogique d'une action (0 à 1).

```lua
local nom = input.actions()[1]
log.info(nom, input.value(nom))
```

### input.axis

`input.axis(negative: string, positive: string, player: number?): number`

Axe de -1 à 1 à partir de deux actions.

```lua
local noms = input.actions()
log.info("direction", input.axis(noms[1], noms[2]))
```

### input.motion

`input.motion(negative: string, positive: string, player: number?): number`

Visée depuis le tick précédent, en degrés (souris ou stick) ; crans pour la molette.

```lua
local noms = input.actions()
log.info("tourne de", input.motion(noms[1], noms[2]))
```

### input.actions

`input.actions(): {string}`

Noms des actions connues (input.toml).

```lua
log.info(table.concat(input.actions(), ", "))
```

### input.context

`input.context(player: number?): string?`

Contexte d'entrées du joueur (à pied, en voiture, menu…), ou nil.

```lua
input.set_context("menu")
log.info("contexte", input.context())
```

### input.set_context

`input.set_context(name: string, player: number?)`

Change le contexte d'entrées du joueur (`[contexts.menu]` de input.toml) : seules ses actions répondent, avec celles valables partout.

```lua
input.set_context("menu")
```

### input.players

`input.players(): number`

Nombre de joueurs sur cet écran.

```lua
log.info(input.players(), "joueur(s)")
```

### input.set_players

`input.set_players(count: number)`

Change le nombre de joueurs sur cet écran (1 à 8).

```lua
input.set_players(2)
```

### input.device

`input.device(player: number?): string`

Appareil du joueur : "keyboard", "gamepad" ou "none".

```lua
if input.device() == "gamepad" then log.info("manette") end
```

### input.rumble

`input.rumble(strong: number, weak: number, seconds: number, player: number?)`

Fait vibrer la manette du joueur (forces de 0 à 1).

```lua
input.rumble(0.8, 0.3, 0.2)
```

### input.capture_mouse

`input.capture_mouse(on: boolean?)`

Cache et garde la souris dans la fenêtre ; sans argument, le contexte décide.

```lua
input.capture_mouse(true)
```

### input.bindings

`input.bindings(action: string): {string}`

Touches actuelles d'une action, à afficher dans un menu.

```lua
local nom = input.actions()[1]
log.info(nom, table.concat(input.bindings(nom), ", "))
```

### input.rebind

`input.rebind(action: string, player: number?)`

Attend la prochaine touche du joueur pour cette action (Échap annule).

```lua
input.rebind(input.actions()[1])
```

### input.rebinding

`input.rebinding(): string?`

Action dont on attend la nouvelle touche, ou nil.

```lua
input.rebind(input.actions()[1])
if input.rebinding() then log.info("Appuie sur une touche") end
```

### input.cancel_rebind

`input.cancel_rebind()`

Abandonne le choix de touche en cours.

```lua
input.cancel_rebind()
```

### input.reset_bindings

`input.reset_bindings()`

Revient aux touches prévues par le jeu.

```lua
input.reset_bindings()
```

### input.mouse_sensitivity

`input.mouse_sensitivity(): number`

Sensibilité de la souris.

```lua
log.info("sensibilité", input.mouse_sensitivity())
```

### input.set_mouse_sensitivity

`input.set_mouse_sensitivity(value: number)`

Règle la sensibilité de la souris (0 à 10).

```lua
input.set_mouse_sensitivity(1.5)
```

### input.touches

`input.touches(): { { id: number, x: number, y: number } }`

Doigts posés sur l'écran, places de 0 à 1 depuis le coin en haut à gauche. Pour jouer, lier plutôt un geste à une action (« Touch:Tap », « Touch:SwipeLeft »…).

```lua
for _, doigt in input.touches() do log.info(doigt.id, doigt.x, doigt.y) end
```

### input.has_gyro

`input.has_gyro(): boolean`

L'appareil a un gyroscope pour viser.

```lua
if input.has_gyro() then log.info("viser en tournant le téléphone") end
```

### input.touch_settings

`input.touch_settings(): { [string]: any }`

Réglages tactiles du joueur : scale, opacity, left_handed, look_sensitivity, invert_look_y, gyro (off, on, touching), gyro_sensitivity, places. Vide sans commandes tactiles.

```lua
log.info("taille des boutons", input.touch_settings().scale)
```

### input.set_touch_settings

`input.set_touch_settings(changes: { [string]: any })`

Change des réglages tactiles, gardés chez le joueur. `gyro = "touching"` vise au gyroscope tant qu'un doigt tient la zone de visée.

```lua
input.set_touch_settings({ scale = 1.2, gyro = "touching" })
```

### input.edit_touch

`input.edit_touch(editing: boolean)`

Laisse le joueur déplacer ses boutons du doigt (true), puis garde leur place et reprend le jeu (false).

```lua
input.edit_touch(false)
```

## audio

Sons et musique.

### audio.play

`audio.play(bus: string, sound: string)`

Joue un son sur un bus : "music", "effects", "ui", "voice", "ambience", "radio" ou un bus du jeu.

```lua
audio.play("effects", "audio/bounce.ogg")
```

### audio.music

`audio.music(sound: string)`

Lance une musique en boucle.

```lua
audio.music("audio/theme.ogg")
```

### audio.music_state

`audio.music_state(state: string, hold: number?)`

Demande un état de musique (ex. "combat"), gardé quelques secondes.

```lua
audio.music_state("combat", 5)
```

### audio.release_music_state

`audio.release_music_state(state: string)`

Relâche un état de musique.

```lua
audio.release_music_state("combat")
```

### audio.stop_music

`audio.stop_music()`

Arrête la musique.

```lua
audio.stop_music()
```

### audio.set_volume

`audio.set_volume(bus: string, volume: number)`

Volume d'un bus (0 à 1).

```lua
audio.set_volume("music", 0.5)
```

### audio.volume

`audio.volume(bus: string): number`

Volume actuel d'un bus.

```lua
log.info("musique", audio.volume("music"))
```

### audio.buses

`audio.buses(): {string}`

Noms des bus du jeu.

```lua
log.info(table.concat(audio.buses(), ", "))
```

### audio.set_mix

`audio.set_mix(mix: string?, fade: number?)`

Passe à un mixage ("game", "menu", "pause", "cinematic"…) ; nil revient à celui par défaut.

```lua
audio.set_mix("pause", 0.5)
```

### audio.mix

`audio.mix(): string?`

Mixage demandé, ou nil.

```lua
audio.set_mix("pause")
log.info("mixage", audio.mix() or "par défaut")
```

### audio.set_listening

`audio.set_listening(mode: string)`

Écoute du joueur : "headphones" (son en relief tout autour de la tête), "speakers" (gauche et droite) ou "auto" (d'après le périphérique branché).

```lua
audio.set_listening("headphones")
```

## i18n

Traductions.

### i18n.t

`i18n.t(key: string, args: {[string]: any}?): string`

Texte traduit, avec ses {arguments}.

```lua
log.info(i18n.t("score", { points = 3 }))
```

### i18n.language

`i18n.language(): string`

Langue courante.

```lua
log.info(i18n.language())
```

### i18n.languages

`i18n.languages(): {string}`

Langues chargées.

```lua
log.info(table.concat(i18n.languages(), ", "))
```

### i18n.set_language

`i18n.set_language(language: string)`

Change de langue.

```lua
i18n.set_language(i18n.languages()[1])
```

## anim

Animation des personnages.

### anim.set_param

`anim.set_param(id: EntityId, name: string, value: number | boolean)`

Change un paramètre du graphe d'animation (AnimGraph).

```lua
entity.set(self, "AnimGraph", { graph = "anim/locomotion.seanimgraph" })
anim.set_param(self, "speed", 1.5)
```

### anim.trigger

`anim.trigger(id: EntityId, name: string)`

Déclenche une transition du graphe d'animation.

```lua
entity.set(self, "AnimGraph", { graph = "anim/locomotion.seanimgraph" })
anim.trigger(self, "jump")
```

### anim.play_emote

`anim.play_emote(id: EntityId, clip: string, mask: {string}?)`

Joue une émote ; mask = os racines animés (tout le corps par défaut).

```lua
anim.play_emote(self, "wave", { "spine" })
```

### anim.ragdoll

`anim.ragdoll(id: EntityId, impulse: {x: number?, y: number?, z: number?}?)`

Fait tomber le personnage, poussé par une vitesse en m/s.

```lua
anim.ragdoll(self, { y = 2, z = -3 })
```

### anim.push

`anim.push(id: EntityId, velocity: {x: number?, y: number?, z: number?}?, bone: string?)`

Pousse le personnage : il titube, se rattrape ou tombe, puis se relève.

```lua
anim.push(self, { x = 1.5 })
```

### anim.trip

`anim.trip(id: EntityId, direction: {x: number?, y: number?, z: number?}?)`

Fait un croc-en-jambe dans une direction.

```lua
anim.trip(self, { z = 2 })
```

### anim.ragdoll_state

`anim.ragdoll_state(id: EntityId): "standing" | "stumbling" | "falling" | "down" | "getting_up"`

Équilibre du personnage.

```lua
if anim.ragdoll_state(self) == "down" then log.info("à terre") end
```

### anim.start_interaction

`anim.start_interaction(a: EntityId, b: EntityId, clip: string?)`

Lance une interaction entre deux personnages (poignée de main par défaut).

```lua
local ami = entity.create({ Name = "Ami", Transform3d = { translation = { 1, 0, 0 } } })
anim.start_interaction(self, ami)
```

### anim.look_at

`anim.look_at(id: EntityId, target: EntityId | {x: number, y: number, z: number})`

Regarde une entité (suivie quand elle bouge) ou un point du monde. anim.release(id, "gaze") arrête.

```lua
anim.look_at(self, { x = 0, y = 1.5, z = -4 })
```

### anim.reach

`anim.reach(id: EntityId, target: EntityId | {x: number, y: number, z: number}, hand: ("right" | "left")?)`

Pose la main sur une entité ou un point du monde ; la plus proche par défaut. Elle lâche hors de portée.

```lua
anim.reach(self, { x = 0.2, y = 1.1, z = -0.4 }, "right")
```

### anim.hold

`anim.hold(id: EntityId, item: EntityId, bone: string?)`

Met une entité dans la main droite, ou sur un autre os ("main_gauche", "tete", "torse").

```lua
local torche = entity.create({ Name = "Torche", Transform3d = { translation = { 0, 0, 0 } } })
anim.hold(self, torche)
```

### anim.release

`anim.release(id: EntityId, what: ("hands" | "gaze" | "items")?)`

Retire les mains posées, le regard ou les objets tenus ; tout si what est absent.

```lua
anim.release(self, "hands")
```

### anim.stride

`anim.stride(id: EntityId, on: boolean?)`

Le personnage marche, court, tourne et monte les marches comme une vraie personne : il suffit de le déplacer. false rend la main aux clips.

```lua
anim.stride(self)
```

### anim.gait

`anim.gait(id: EntityId, on: boolean?): {kind: "standing" | "walking" | "running", good: boolean, speed: number, cadence: number?, stride: number?, stance: number?, double_support: number?, flight: number, knees: {number}, force_mean: number?, force_peak: number, slip_cm: number, problems: {string}}?`

Mesure la marche du personnage pendant la partie. Le premier appel commence la mesure et rend nil ; false l'arrête.

```lua
function on_tick(self: EntityId)
    local marche = anim.gait(self)
    if marche and not marche.good then
        log.warn(marche.problems[1])
    end
end
```

## log

Console.

### log.info

`log.info(...: any)`

Message dans la console, avec le nom du script.

```lua
log.info("vie", 100)
```

### log.warn

`log.warn(...: any)`

Avertissement dans la console.

```lua
log.warn("presque plus de munitions")
```

### log.error

`log.error(...: any)`

Erreur dans la console, sans arrêter le script.

```lua
log.error("coffre introuvable")
```

## inventory

Inventaires.

### inventory.open

`inventory.open(args: {entity: EntityId, capacity: number?}): {entity: EntityId, capacity: number}`

Donne (ou redimensionne) l'inventaire d'une entité : `capacity` cases (défaut 20). Arguments : entity = ID de l'entité ; capacity = nombre de cases (1 à 500).

```lua
inventory.open({ entity = self, capacity = 30 })
```

### inventory.get

`inventory.get(args: {entity: EntityId}): {entity: EntityId, capacity: number, used: number, weight: number, slots: {ItemStack?}, totals: {[string]: number}}`

Contenu d'un inventaire : cases (null = vide), total par objet, poids. Arguments : entity = ID de l'entité.

```lua
inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
local sac = inventory.get({ entity = self })
log.info("poids", sac.weight)
```

### inventory.count

`inventory.count(args: {entity: EntityId, item: string}): number`

Quantité d'un objet dans un inventaire. Arguments : entity = ID de l'entité ; item = identifiant de l'objet.

```lua
inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
log.info("bois", inventory.count({ entity = self, item = "bois" }))
```

### inventory.has

`inventory.has(args: {entity: EntityId, items: {any}}): boolean`

Vrai si l'inventaire contient tous les objets listés. Arguments : entity = ID de l'entité ; items = [{item, count}].

```lua
inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
if inventory.has({ entity = self, items = { { item = "bois", count = 5 } } }) then
    log.info("assez de bois")
end
```

### inventory.give

`inventory.give(args: {entity: EntityId, item: string, count: number?}): {entity: EntityId, given: {ItemStack}}`

Fait apparaître des objets dans un inventaire (récompense, butin, admin). Refusé s'il manque de la place. Noté au grand livre de l'économie. Arguments : entity = ID de l'entité ; item = identifiant de l'objet ; count = quantité (défaut 1).

```lua
inventory.open({ entity = self })
inventory.give({ entity = self, item = "pomme", count = 3 })
```

### inventory.take

`inventory.take(args: {entity: EntityId, item: string, count: number?}): {entity: EntityId, taken: {ItemStack}}`

Détruit des objets d'un inventaire (consommation, quête). Refusé s'il n'y en a pas assez. Arguments : entity = ID de l'entité ; item = identifiant de l'objet ; count = quantité (défaut 1).

```lua
inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
inventory.take({ entity = self, item = "bois", count = 4 })
```

### inventory.transfer

`inventory.transfer(args: {from: EntityId, to: EntityId, item: string, count: number?}): {from: EntityId, to: EntityId, moved: {ItemStack}}`

Déplace des objets d'un inventaire à un autre (coffre, don), tout ou rien. Arguments : from = ID de l'entité qui donne ; to = ID de l'entité qui reçoit ; item = identifiant de l'objet ; count = quantité (défaut 1).

```lua
inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
local coffre = entity.create({ Name = "Coffre" })
inventory.open({ entity = coffre, capacity = 40 })
inventory.transfer({ from = self, to = coffre, item = "bois", count = 10 })
```

### inventory.move

`inventory.move(args: {entity: EntityId, from_slot: number, to_slot: number}): {entity: EntityId, from_slot: number, to_slot: number}`

Déplace une pile d'une case à une autre (échange, ou fusion si même objet). Cases numérotées à partir de 0. Arguments : entity = ID de l'entité ; from_slot = case de départ ; to_slot = case d'arrivée.

```lua
inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
inventory.move({ entity = self, from_slot = 0, to_slot = 5 })
```

## wallet

Argent.

### wallet.get

`wallet.get(args: {entity: EntityId}): number`

Pièces d'une entité. Arguments : entity = ID de l'entité.

```lua
wallet.grant({ entity = self, coins = 200 })
log.info("pièces", wallet.get({ entity = self }))
```

### wallet.grant

`wallet.grant(args: {entity: EntityId, coins: number}): {entity: EntityId, coins: number}`

Crée des pièces pour une entité (récompense, salaire ; porte-monnaie ajouté si absent). Noté au grand livre. Arguments : entity = ID de l'entité ; coins = montant > 0.

```lua
wallet.grant({ entity = self, coins = 25 })
```

### wallet.burn

`wallet.burn(args: {entity: EntityId, coins: number}): {entity: EntityId, coins: number}`

Détruit des pièces (taxe, amende, frais). Arguments : entity = ID de l'entité ; coins = montant > 0.

```lua
wallet.grant({ entity = self, coins = 200 })
wallet.burn({ entity = self, coins = 5 })
```

### wallet.pay

`wallet.pay(args: {from: EntityId, to: EntityId, coins: number}): {from: EntityId, to: EntityId, coins: number}`

Paiement d'une entité à une autre, refusé si le solde est insuffisant. Arguments : from = ID du payeur ; to = ID du bénéficiaire ; coins = montant > 0.

```lua
wallet.grant({ entity = self, coins = 200 })
local ami = entity.create({ Name = "Ami", Wallet = { coins = 0 } })
wallet.pay({ from = self, to = ami, coins = 30 })
```

## trade

Échanges.

### trade.exchange

`trade.exchange(args: {a: EntityId, b: EntityId, a_items: {any}?, a_coins: number?, b_items: {any}?, b_coins: number?}): {ok: boolean}`

Échange atomique entre deux entités : a donne a_items + a_coins, b donne b_items + b_coins. Tout ou rien : jamais de duplication ni de perte. Arguments : a = ID de la première entité ; b = ID de la seconde entité ; a_items = objets donnés par a, [{item, count}] ; a_coins = pièces données par a ; b_items = objets donnés par b ; b_coins = pièces données par b.

```lua
wallet.grant({ entity = self, coins = 200 })
local ami = entity.create({ Name = "Ami", Wallet = { coins = 0 } })
inventory.open({ entity = self })
inventory.open({ entity = ami })
inventory.give({ entity = ami, item = "pomme", count = 3 })
trade.exchange({ a = self, b = ami, a_coins = 6, b_items = { { item = "pomme", count = 3 } } })
```

## shop

Boutiques.

### shop.open

`shop.open(args: {entity: EntityId, template: string?, entries: {any}?, coins: number?, buy_ratio: number?}): {entity: EntityId, entries: number, coins: number}`

Ouvre une boutique tenue par une entité, depuis un modèle des données (`template`) ou une liste d'articles (`entries` : [{item, stock, price, target}]). Prix dynamiques : rare = cher. Arguments : entity = ID du marchand ; template = modèle de boutique (data_shops) ; entries = articles ; coins = caisse de départ ; buy_ratio = part du prix payée au rachat (0 à 1, défaut 0,6).

```lua
shop.open({ entity = self, template = "bazar" })
```

### shop.get

`shop.get(args: {shop: EntityId}): {coins: number, entries: {{item: string, stock: number, buy_price: number, sell_price: number}}}`

Articles d'une boutique avec stock, prix d'achat et de revente actuels, et caisse. Arguments : shop = ID du marchand.

```lua
shop.open({ entity = self, template = "bazar" })
for _, article in shop.get({ shop = self }).entries do
    log.info(article.item, article.buy_price)
end
```

### shop.buy

`shop.buy(args: {buyer: EntityId, shop: EntityId, item: string, count: number?}): {item: string, count: number, cost: number}`

Achat à une boutique : pièces de l'acheteur → caisse, objets → inventaire de l'acheteur. Arguments : buyer = ID de l'acheteur ; shop = ID du marchand ; item = objet ; count = quantité (défaut 1).

```lua
inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
local marchand = entity.create({ Name = "Marchand" })
shop.open({ entity = marchand, template = "bazar" })
local achat = shop.buy({ buyer = self, shop = marchand, item = "pain", count = 2 })
log.info("payé", achat.cost)
```

### shop.sell

`shop.sell(args: {seller: EntityId, shop: EntityId, item: string, count: number?}): {item: string, count: number, gain: number}`

Revente à une boutique (au prix de rachat). Arguments : seller = ID du vendeur ; shop = ID du marchand ; item = objet ; count = quantité (défaut 1).

```lua
inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
local marchand = entity.create({ Name = "Marchand" })
shop.open({ entity = marchand, template = "bazar" })
inventory.give({ entity = self, item = "bois", count = 5 })
local vente = shop.sell({ seller = self, shop = marchand, item = "bois", count = 5 })
log.info("reçu", vente.gain)
```

## economy

Contrôle de l'économie.

### economy.audit

`economy.audit(args: {[string]: any}?): {items_held: {[string]: number}, coins_held: number, item_mismatches: {[string]: number}, coin_mismatch: number, trades: number}`

Vérifie qu'aucun objet ni aucune pièce n'a été dupliqué ou perdu : compare ce qui existe (inventaires, boutiques, porte-monnaie…) au grand livre (créé − détruit).

```lua
local bilan = economy.audit({})
if bilan.coin_mismatch ~= 0 then log.warn("pièces perdues ou dupliquées") end
```

## craft

Fabrication.

### craft.recipes

`craft.recipes(args: {entity: EntityId?}?): {{id: string, inputs: {ItemStack}, outputs: {ItemStack}, duration: number, station: string?, skill: {skill: string, level: number}?, xp: number?, craftable: number?}}`

Recettes connues (ingrédients, produits, durée, poste) ; avec `entity`, ajoute `craftable` = combien de fois son inventaire permet de la fabriquer. Arguments : entity = ID de l'artisan.

```lua
inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 3 })
for _, recette in craft.recipes({ entity = self }) do
    log.info(recette.id, "possible", recette.craftable, "fois")
end
```

### craft.start

`craft.start(args: {entity: EntityId, recipe: string, times: number?, station: EntityId?}): {recipe: string, times: number, done: boolean, outputs: {ItemStack}?, seconds: number?, queue: number?}`

Fabrique une recette `times` fois : ingrédients consommés tout de suite, produits livrés tout de suite (durée 0) ou au fil du temps (file d'attente). Une recette à poste demande `station` (ID d'une entité CraftingStation à 3 m au plus). Arguments : entity = ID de l'artisan ; recipe = identifiant de la recette ; times = nombre d'exemplaires (défaut 1) ; station = ID du poste de travail.

```lua
inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 2 })
craft.start({ entity = self, recipe = "planches", times = 2 })
```

### craft.queue

`craft.queue(args: {entity: EntityId}): {{recipe: string, remaining: number, times: number}}`

Fabrications en cours d'une entité. Arguments : entity = ID de l'artisan.

```lua
inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 1 })
craft.start({ entity = self, recipe = "planches" })
log.info("en cours", #craft.queue({ entity = self }))
```

### craft.cancel

`craft.cancel(args: {entity: EntityId}): {cancelled: number, refunded: {ItemStack}}`

Annule toutes les fabrications en cours et rend les ingrédients. Arguments : entity = ID de l'artisan.

```lua
inventory.open({ entity = self })
local r = craft.cancel({ entity = self })
log.info("annulées", r.cancelled)
```

## data

Définitions du jeu (objets, recettes, quêtes…).

### data.load

`data.load(args: {path: string}): {path: string, items: number, recipes: number, shops: number}`

Charge (ou recharge) un fichier de définitions JSON relatif au dossier des ressources, ex. inventaire/data/objets.json. Sections : version, items, recipes, shops…. Arguments : path = fichier .json.

```lua
data.load({ path = "inventaire/data/objets.json" })
```

### data.sources

`data.sources(args: {[string]: any}?): {root: string, files: {string}}`

Fichiers de définitions chargés.

```lua
for _, fichier in data.sources({}).files do log.info(fichier) end
```

### data.items

`data.items(args: {tag: string?}?): {{id: string, name: string, description: string?, max_stack: number, value: number, weight: number, tags: {string}?}}`

Objets définis (id, nom, pile max, valeur, poids, étiquettes) ; filtre `tag` facultatif. Arguments : tag = étiquette.

```lua
for _, objet in data.items({ tag = "outil" }) do
    log.info(objet.name, objet.value)
end
```

### data.shops

`data.shops(args: {[string]: any}?): {{id: string, coins: number, entries: {{item: string, stock: number, price: number, target: number}}}}`

Modèles de boutiques définis.

```lua
for _, boutique in data.shops({}) do log.info(boutique.id) end
```

### data.define_item

`data.define_item(args: {file: string, item: {[string]: any}}): {file: string, defined: string}`

Crée ou remplace un objet dans un fichier de définitions (créé s'il manque) ; actif tout de suite. Ex. item = {"id": "pomme", "name": "Pomme", "max_stack": 20, "value": 3, "tags": ["nourriture"]}. Arguments : file = fichier .json relatif aux ressources ; item = définition de l'objet.

```lua
data.define_item({ file = "mon-jeu/data/objets.json", item = { id = "cristal", name = "Cristal", value = 40 } })
```

### data.define_recipe

`data.define_recipe(args: {file: string, recipe: {[string]: any}}): {file: string, defined: string}`

Crée ou remplace une recette. Ex. recipe = {"id": "planches", "inputs": [{"item": "bois", "count": 1}], "outputs": [{"item": "planche", "count": 4}], "duration": 2, "station": "etabli"}. Arguments : file = fichier .json relatif aux ressources ; recipe = définition de la recette.

```lua
data.define_recipe({ file = "mon-jeu/data/objets.json", recipe = {
    id = "charbon", inputs = { { item = "bois", count = 2 } }, outputs = { { item = "pierre", count = 1 } },
} })
```

### data.define_quest

`data.define_quest(args: {file: string, quest: {[string]: any}}): {file: string, defined: string}`

Crée ou remplace une quête. Objectifs : kind = collect (objet), craft (recette), kill (genre d'ennemi, évènement killed {killer, kind}), talk (« dialogue/nœud »), event (genre d'évènement), flag. Embranchement : `excludes` = quêtes incompatibles. Ex. {"id": "loups", "requires": ["arrivee"], "objectives": [{"id": "tuer", "kind": "kill", "target": "loup", "count": 3}], "rewards": {"coins": 20, "xp": [{"skill": "chasse", "xp": 50}]}}. Arguments : file = fichier .json relatif aux ressources ; quest = définition de la quête.

```lua
data.define_quest({ file = "mon-jeu/data/quetes.json", quest = {
    id = "corvee", name = "Corvée de bois",
    objectives = { { id = "bois", kind = "collect", target = "bois", count = 3 } }, rewards = { coins = 10 },
} })
```

### data.define_dialogue

`data.define_dialogue(args: {file: string, dialogue: {[string]: any}}): {file: string, defined: string}`

Crée ou remplace un dialogue : {id, start, nodes: [{id, speaker, text, actions, choices: [{text, next, conditions, actions}]}]}. Conditions : quest_done, not_quest_done, quest_active, quest_available, has_item {item, count}, skill {skill, level}, flag, not_flag. Actions : start_quest, turn_in, set_flag, give_item {item, count}, take_item, give_coins, join_job. Arguments : file = fichier .json relatif aux ressources ; dialogue = définition du dialogue.

```lua
data.define_dialogue({ file = "mon-jeu/data/quetes.json", dialogue = {
    id = "garde", start = "salut", nodes = { { id = "salut", speaker = "Garde", text = "Halte !" } },
} })
```

### data.define_skill

`data.define_skill(args: {file: string, skill: {[string]: any}}): {file: string, defined: string}`

Crée ou remplace une compétence {id, name, max_level, xp_base}. Arguments : file = fichier .json relatif aux ressources ; skill = définition de la compétence.

```lua
data.define_skill({ file = "mon-jeu/data/metiers.json", skill = { id = "peche", name = "Pêche", xp_base = 50 } })
```

### data.define_job

`data.define_job(args: {file: string, job: {[string]: any}}): {file: string, defined: string}`

Crée ou remplace un métier {id, name, skill, min_level, salary, pay_every (s), xp_per_pay}. Arguments : file = fichier .json relatif aux ressources ; job = définition du métier.

```lua
data.define_job({ file = "mon-jeu/data/metiers.json", job = { id = "pecheur", name = "Pêcheur", salary = 6, pay_every = 60 } })
```

## events

Événements de gameplay.

### events.emit

`events.emit(args: {kind: string, data: {[string]: any}?}): {emitted: string}`

Publie un évènement de gameplay (ex. kind = "killed", data = {killer = id, kind = "loup"}) : les quêtes et l'IA le voient. Arguments : kind = genre ; data = détails.

```lua
events.emit({ kind = "killed", data = { killer = self, kind = "loup" } })
```

### events.since

`events.since(args: {since: number?, kind: string?, limit: number?}?): {last: number, events: {{seq: number, tick: number, kind: string, data: any}}}`

Évènements de gameplay (objet fabriqué, échange, achat…) de numéro > `since`. Renvoie `last` à repasser au prochain appel. Arguments : since = dernier numéro déjà lu ; kind = genre d'évènement ; limit = nombre maximal (défaut 100).

```lua
events.emit({ kind = "coffre_ouvert" })
local suite = events.since({ since = 0, kind = "coffre_ouvert" })
log.info(#suite.events, "évènement(s), dernier numéro", suite.last)
```

## quest

Quêtes.

### quest.list

`quest.list(args: {[string]: any}?): {{id: string, name: string, description: string?, requires: {string}?, excludes: {string}?, skill: {skill: string, level: number}?, objectives: {{id: string, kind: string, target: string, count: number, consume: boolean, description: string?}}, rewards: QuestReward, turn_in: boolean}}`

Quêtes définies (objectifs, prérequis, embranchements, récompenses).

```lua
for _, quete in quest.list({}) do log.info(quete.name) end
```

### quest.status

`quest.status(args: {entity: EntityId}): QuestLog`

Journal d'une entité : quêtes en cours avec progression par objectif, terminées, disponibles, drapeaux. Arguments : entity = ID du joueur.

```lua
inventory.open({ entity = self })
quest.accept({ entity = self, quest = "premiers_pas" })
for _, quete in quest.status({ entity = self }).active do
    log.info(quete.quest)
end
```

### quest.accept

`quest.accept(args: {entity: EntityId, quest: string}): QuestLog`

Accepte une quête disponible (prérequis terminés, aucun embranchement exclu choisi, niveau suffisant). Arguments : entity = ID du joueur ; quest = quête.

```lua
quest.accept({ entity = self, quest = "premiers_pas" })
```

### quest.abandon

`quest.abandon(args: {entity: EntityId, quest: string}): {abandoned: string}`

Abandonne une quête en cours. Arguments : entity = ID du joueur ; quest = quête.

```lua
inventory.open({ entity = self })
quest.accept({ entity = self, quest = "premiers_pas" })
quest.abandon({ entity = self, quest = "premiers_pas" })
```

### quest.turn_in

`quest.turn_in(args: {entity: EntityId, quest: string}): {quest: string, rewards: QuestReward}`

Rend une quête dont les objectifs sont atteints (quêtes `turn_in`) : objets consommés, récompenses données. Arguments : entity = ID du joueur ; quest = quête.

```lua
function on_start(self: EntityId)
    inventory.open({ entity = self })
    quest.accept({ entity = self, quest = "premiers_pas" })
    inventory.give({ entity = self, item = "bois", count = 5 })
    timer.after(0.5, "rendre")
end
function rendre(self: EntityId)
    quest.turn_in({ entity = self, quest = "premiers_pas" })
end
```

### quest.progress

`quest.progress(args: {entity: EntityId, quest: string, objective: string, amount: number?}): QuestLog`

Fait avancer un objectif à la main (scripts : zone atteinte, énigme résolue…). Arguments : entity = ID du joueur ; quest = quête ; objective = objectif ; amount = quantité (défaut 1).

```lua
inventory.open({ entity = self })
quest.accept({ entity = self, quest = "premiers_pas" })
quest.progress({ entity = self, quest = "premiers_pas", objective = "bois", amount = 2 })
```

### quest.set_flag

`quest.set_flag(args: {entity: EntityId, flag: string}): {flag: string}`

Pose un drapeau sur le joueur (objectifs `flag`, conditions de dialogue). Arguments : entity = ID du joueur ; flag = drapeau.

```lua
quest.set_flag({ entity = self, flag = "pont_repare" })
```

## dialogue

Dialogues écrits.

### dialogue.list

`dialogue.list(args: {[string]: any}?): {{id: string, start: string, nodes: {{id: string, speaker: string?, text: string, actions: {any}?, choices: {{text: string, next: string?, conditions: {any}?, actions: {any}?}}?}}}}`

Dialogues définis (nœuds, choix, conditions, actions).

```lua
for _, dialogue in dialogue.list({}) do log.info(dialogue.id) end
```

### dialogue.start

`dialogue.start(args: {entity: EntityId, dialogue: string, npc: EntityId?}): DialogueView`

Commence un dialogue pour un joueur (actions du premier nœud jouées) ; renvoie le texte et les choix proposés. Arguments : entity = ID du joueur ; dialogue = dialogue ; npc = ID du PNJ interlocuteur.

```lua
local vue = dialogue.start({ entity = self, dialogue = "ancien" })
log.info(vue.speaker, vue.text)
```

### dialogue.view

`dialogue.view(args: {entity: EntityId}): DialogueView`

Nœud courant du joueur : orateur, texte, choix proposés (numéro `choice`, conditions déjà filtrées). Arguments : entity = ID du joueur.

```lua
dialogue.start({ entity = self, dialogue = "ancien" })
for _, choix in dialogue.view({ entity = self }).choices do
    log.info(choix.choice, choix.text)
end
```

### dialogue.choose

`dialogue.choose(args: {entity: EntityId, choice: number}): DialogueView`

Prend un choix proposé (numéro `choice` de dialogue.view) : ses actions sont jouées (quête lancée, objet donné…), puis nœud suivant ou fin. Arguments : entity = ID du joueur ; choice = numéro du choix.

```lua
local vue = dialogue.start({ entity = self, dialogue = "ancien" })
dialogue.choose({ entity = self, choice = vue.choices[1].choice })
```

### dialogue.stop

`dialogue.stop(args: {entity: EntityId}): DialogueView`

Interrompt la conversation en cours. Arguments : entity = ID du joueur.

```lua
dialogue.start({ entity = self, dialogue = "ancien" })
dialogue.stop({ entity = self })
```

## skill

Compétences.

### skill.list

`skill.list(args: {[string]: any}?): {{id: string, name: string, max_level: number, xp_base: number}}`

Compétences définies (niveau max, coût en expérience).

```lua
for _, competence in skill.list({}) do log.info(competence.name) end
```

### skill.get

`skill.get(args: {entity: EntityId}): {[string]: {xp: number, level: number}}`

Niveaux et expérience d'une entité, par compétence. Arguments : entity = ID de l'entité.

```lua
skill.add_xp({ entity = self, skill = "recolte", xp = 150 })
log.info("récolte", skill.get({ entity = self }).recolte.level)
```

### skill.add_xp

`skill.add_xp(args: {entity: EntityId, skill: string, xp: number}): {skill: string, level: number}`

Donne de l'expérience dans une compétence ; renvoie le niveau (évènement skill_level_up au passage de niveau). Arguments : entity = ID de l'entité ; skill = compétence ; xp = points d'expérience.

```lua
local r = skill.add_xp({ entity = self, skill = "recolte", xp = 150 })
log.info("niveau", r.level)
```

## job

Métiers.

### job.list

`job.list(args: {[string]: any}?): {{id: string, name: string, skill: string?, min_level: number, salary: number, pay_every: number, xp_per_pay: number}}`

Métiers définis (salaire, fréquence de paie, compétence, niveau minimal).

```lua
for _, metier in job.list({}) do log.info(metier.name, metier.salary) end
```

### job.join

`job.join(args: {entity: EntityId, job: string}): {entity: EntityId, job: string}`

Embauche une entité dans un métier (remplace l'ancien) ; salaire versé automatiquement. Arguments : entity = ID de l'entité ; job = métier.

```lua
job.join({ entity = self, job = "bucheron" })
```

### job.leave

`job.leave(args: {entity: EntityId}): {entity: EntityId, left: string}`

Quitte le métier actuel. Arguments : entity = ID de l'entité.

```lua
job.join({ entity = self, job = "bucheron" })
job.leave({ entity = self })
```

### job.get

`job.get(args: {entity: EntityId}): {job: string, next_pay: number, paychecks: number}?`

Métier actuel d'une entité (null si aucun), paies reçues. Arguments : entity = ID de l'entité.

```lua
job.join({ entity = self, job = "bucheron" })
local metier = job.get({ entity = self })
if metier then log.info(metier.job) end
```

## survival

Survie : faim, récolte, culture, combat.

### survival.spawn_player

`survival.spawn_player(args: {entity: EntityId}): {entity: EntityId}`

Donne des besoins vitaux (santé, faim, soif, endurance à 100) et un inventaire à une entité. Arguments : entity = ID du joueur.

```lua
survival.spawn_player({ entity = self })
```

### survival.status

`survival.status(args: {entity: EntityId}): Vitals`

Besoins vitaux d'une entité (0 à 100) et si elle est morte. Arguments : entity = ID de l'entité.

```lua
survival.spawn_player({ entity = self })
local etat = survival.status({ entity = self })
log.info("soif", etat.thirst)
```

### survival.time

`survival.time(args: {[string]: any}?): {day: number, hour: number, night: boolean, day_length: number}`

Jour, heure (0 à 24), nuit ou non, durée d'un jour.

```lua
local temps = survival.time({})
log.info("jour", temps.day, "heure", temps.hour)
```

### survival.set_time

`survival.set_time(args: {hour: number?, day_length: number?}?): {day: number, hour: number}`

Règle l'heure (`hour`, 0 à 24) et/ou la durée d'un jour en secondes (`day_length`). Arguments : hour = heure ; day_length = durée d'un jour (s).

```lua
survival.set_time({ hour = 21, day_length = 600 })
```

### survival.eat

`survival.eat(args: {entity: EntityId, item: string}): Vitals`

Mange ou boit un objet consommable (section `consumables` des données) : faim, soif, santé, endurance rendues. Arguments : entity = ID du joueur ; item = objet.

```lua
survival.spawn_player({ entity = self })
inventory.give({ entity = self, item = "pomme", count = 1 })
survival.eat({ entity = self, item = "pomme" })
```

### survival.gather

`survival.gather(args: {entity: EntityId, node: EntityId}): {item: string, count: number}`

Récolte une ressource (arbre, rocher, source…) à 3 m au plus ; outil éventuellement requis ; la ressource repousse. Arguments : entity = ID du joueur ; node = ID de la ressource.

```lua
survival.spawn_player({ entity = self })
local arbre = survival.place({ what = "node", kind = "arbre" }).entity
local recolte = survival.gather({ entity = self, node = arbre })
log.info(recolte.item, recolte.count)
```

### survival.plant

`survival.plant(args: {entity: EntityId, crop: string}): {crop: EntityId}`

Plante une culture (consomme sa graine) à la position du joueur ; renvoie l'ID du champ. Arguments : entity = ID du joueur ; crop = culture.

```lua
survival.spawn_player({ entity = self })
inventory.give({ entity = self, item = "graine_ble", count = 1 })
local champ = survival.plant({ entity = self, crop = "ble" }).crop
log.info("champ", champ)
```

### survival.water

`survival.water(args: {entity: EntityId, crop: EntityId}): {crop: EntityId, watered: boolean}`

Arrose une culture (consomme 1 eau) : elle pousse à pleine vitesse 10 min. Arguments : entity = ID du joueur ; crop = ID du champ.

```lua
survival.spawn_player({ entity = self })
inventory.give({ entity = self, item = "graine_ble", count = 1 })
local champ = survival.plant({ entity = self, crop = "ble" }).crop
inventory.give({ entity = self, item = "eau", count = 1 })
survival.water({ entity = self, crop = champ })
```

### survival.harvest

`survival.harvest(args: {entity: EntityId, crop: EntityId}): {harvest: {ItemStack}}`

Récolte une culture mûre (le champ disparaît). Arguments : entity = ID du joueur ; crop = ID du champ.

```lua
survival.spawn_player({ entity = self })
inventory.give({ entity = self, item = "graine_ble", count = 1 })
local champ = survival.plant({ entity = self, crop = "ble" }).crop
entity.patch(champ, "Crop", { growth = 1 }) -- pousse immédiate
survival.harvest({ entity = self, crop = champ })
```

### survival.attack

`survival.attack(args: {entity: EntityId, target: EntityId, damage: number?}): {target: EntityId, killed: boolean, health: number?, drops: {ItemStack}?}`

Frappe une créature (10 dégâts à mains nues, 25 avec une hache ou un arc ; coûte 10 d'endurance). À 0 PV : butin, XP, évènement `killed` (objectifs de quête). Arguments : entity = ID du chasseur ; target = ID de la créature ; damage = dégâts imposés.

```lua
survival.spawn_player({ entity = self })
local lapin = entity.create({ Name = "Lapin", Creature = { kind = "lapin", health = 20 } })
survival.attack({ entity = self, target = lapin })
```

### survival.place

`survival.place(args: {what: string, kind: string, x: number?, y: number?, max: number?, every: number?}): {entity: EntityId}`

Pose dans le monde une ressource récoltable (`what` = node, `kind` = définition) ou un terrier de créatures (`what` = spawner, `max`, `every` s). Arguments : what = node ou spawner ; kind = définition ; x = position X (m) ; y = position Y (m) ; max = spawner : nombre maximal ; every = spawner : secondes entre deux apparitions.

```lua
survival.place({ what = "node", kind = "rocher", x = 4, y = 2 })
```

### survival.revive

`survival.revive(args: {entity: EntityId}): {entity: EntityId, revived: boolean}`

Ranime une entité morte (santé 50). Arguments : entity = ID de l'entité.

```lua
entity.set(self, "Vitals", { health = 0, dead = true })
survival.revive({ entity = self })
```

## estate

Logements et propriétés.

### estate.create

`estate.create(args: {entity: EntityId, price: number?, name: string?}): {estate: EntityId, price: number}`

Fait d'une entité une propriété à vendre par la ville (fermée à clé). Arguments : entity = ID de l'entité (maison, garage…) ; price = prix (défaut 1000) ; name = nom affiché.

```lua
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
```

### estate.get

`estate.get(args: {estate: EntityId}): {name: string, price: number, owner: EntityId?, for_sale: boolean, locked: boolean, keys: {EntityId}?}`

État d'une propriété : propriétaire, prix, à vendre, verrou, clés. Arguments : estate = ID de la propriété.

```lua
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
local maison = estate.get({ estate = villa })
log.info(maison.name, maison.price)
```

### estate.list

`estate.list(args: {owner: EntityId?, for_sale: boolean?}?): {{estate: EntityId, name: string, price: number, owner: EntityId?, for_sale: boolean}}`

Propriétés, filtrées par propriétaire et/ou mise en vente. Arguments : owner = propriétaire ; for_sale = à vendre ?.

```lua
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
for _, maison in estate.list({ for_sale = true }) do log.info(maison.name) end
```

### estate.buy

`estate.buy(args: {buyer: EntityId, estate: EntityId}): {estate: EntityId, price: number}`

Achète une propriété à vendre : le prix va au vendeur (ou sort de l'économie si la ville vend) ; les anciennes clés sont annulées. Arguments : buyer = acheteur ; estate = propriété.

```lua
wallet.grant({ entity = self, coins = 200 })
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
estate.buy({ buyer = self, estate = villa })
```

### estate.sell

`estate.sell(args: {owner: EntityId, estate: EntityId, price: number?, for_sale: boolean?}): {estate: EntityId, price: number, for_sale: boolean}`

Met en vente (ou retire de la vente) sa propriété, au prix voulu. Arguments : owner = propriétaire ; estate = propriété ; price = prix ; for_sale = à vendre (défaut vrai).

```lua
wallet.grant({ entity = self, coins = 200 })
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
estate.buy({ buyer = self, estate = villa })
estate.sell({ owner = self, estate = villa, price = 400 })
```

### estate.lock

`estate.lock(args: {entity: EntityId, estate: EntityId, locked: boolean?}): {estate: EntityId, locked: boolean}`

Verrouille (ou déverrouille avec locked = false) ; il faut la clé et être à 3 m. Arguments : entity = qui ; estate = propriété ; locked = défaut vrai.

```lua
wallet.grant({ entity = self, coins = 200 })
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
estate.buy({ buyer = self, estate = villa })
estate.lock({ entity = self, estate = villa, locked = false })
```

### estate.give_key

`estate.give_key(args: {owner: EntityId, estate: EntityId, to: EntityId, give: boolean?}): {estate: EntityId, keys: {EntityId}}`

Donne (ou reprend avec give = false) un double des clés. Arguments : owner = propriétaire ; estate = propriété ; to = bénéficiaire ; give = défaut vrai.

```lua
wallet.grant({ entity = self, coins = 200 })
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
estate.buy({ buyer = self, estate = villa })
local ami = entity.create({ Name = "Ami" })
estate.give_key({ owner = self, estate = villa, to = ami })
```

### estate.enter

`estate.enter(args: {entity: EntityId, estate: EntityId, force: boolean?}): {estate: EntityId, entered: boolean, forced: boolean}`

Entre dans une propriété (clé nécessaire si fermée ; force = true : perquisition, police seulement). Arguments : entity = qui ; estate = propriété ; force = entrer de force.

```lua
wallet.grant({ entity = self, coins = 200 })
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
estate.buy({ buyer = self, estate = villa })
estate.enter({ entity = self, estate = villa })
```

## phone

Téléphones.

### phone.give

`phone.give(args: {entity: EntityId}): {number: string}`

Donne un téléphone (numéro 555-XXXX) ; renvoie le numéro. Arguments : entity = ID.

```lua
local numero = phone.give({ entity = self }).number
log.info("numéro", numero)
```

### phone.get

`phone.get(args: {entity: EntityId, last: number?}): {number: string, messages: number, inbox: {{from: string, text: string, tick: number}}}`

Numéro et derniers messages reçus. Arguments : entity = ID ; last = nombre de messages (défaut 10).

```lua
local numero = phone.give({ entity = self }).number
phone.sms({ entity = self, to = numero, text = "Penser au pain" })
for _, sms in phone.get({ entity = self, last = 5 }).inbox do
    log.info(sms.from, sms.text)
end
```

### phone.sms

`phone.sms(args: {entity: EntityId, to: string, text: string}): {to: EntityId, delivered: boolean}`

Envoie un SMS (280 caractères au plus) à un numéro. Arguments : entity = expéditeur ; to = numéro du destinataire ; text = message.

```lua
local ami = entity.create({ Name = "Ami" })
phone.give({ entity = self })
local numero = phone.give({ entity = ami }).number
phone.sms({ entity = self, to = numero, text = "Rendez-vous à midi" })
```

### phone.emergency

`phone.emergency(args: {entity: EntityId, service: string, suspect: EntityId?, text: string?}): {call: number}`

Appelle les secours (service = police ou medic), avec un suspect éventuel : l'appel arrive à la centrale. Arguments : entity = appelant ; service = police ou medic ; suspect = suspect signalé ; text = message.

```lua
phone.give({ entity = self })
local appel = phone.emergency({ entity = self, service = "police", text = "Vitrine brisée" }).call
log.info("appel numéro", appel)
```

## dispatch

Appels d'urgence.

### dispatch.list

`dispatch.list(args: {service: string?, status: string?}?): {calls: {{id: number, service: string, caller: EntityId, suspect: EntityId?, text: string, status: string, responder: EntityId?, tick: number}}, closed_total: number}`

Appels de la centrale (status = open par défaut, accepted, closed ou all). Arguments : service = police ou medic ; status = open, accepted, closed, all.

```lua
phone.give({ entity = self })
local appel = phone.emergency({ entity = self, service = "police", text = "Vitrine brisée" }).call
for _, urgence in dispatch.list({ service = "police" }).calls do
    log.info(urgence.id, urgence.text)
end
```

### dispatch.accept

`dispatch.accept(args: {responder: EntityId, call: number}): {id: number, service: string, caller: EntityId, suspect: EntityId?, text: string, status: string, responder: EntityId?, tick: number}`

Prend un appel ouvert (policier pour police, médecin pour medic). Arguments : responder = agent ; call = numéro d'appel.

```lua
phone.give({ entity = self })
local appel = phone.emergency({ entity = self, service = "police", text = "Vitrine brisée" }).call
local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
dispatch.accept({ responder = agent, call = appel })
```

### dispatch.close

`dispatch.close(args: {responder: EntityId, call: number}): {call: number, closed: boolean}`

Termine un appel qu'on a pris. Arguments : responder = agent ; call = numéro d'appel.

```lua
phone.give({ entity = self })
local appel = phone.emergency({ entity = self, service = "police", text = "Vitrine brisée" }).call
local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
dispatch.accept({ responder = agent, call = appel })
dispatch.close({ responder = agent, call = appel })
```

## police

Police.

### police.fine

`police.fine(args: {officer: EntityId, target: EntityId, amount: number?, reason: string?}): {target: EntityId, amount: number}`

Amende (policier, à 3 m) : les pièces sortent de l'économie, notée au casier. Arguments : officer = policier ; target = personne ; amount = montant (défaut 50) ; reason = motif.

```lua
wallet.grant({ entity = self, coins = 200 })
local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
police.fine({ officer = agent, target = self, amount = 80, reason = "Excès de vitesse" })
```

### police.arrest

`police.arrest(args: {officer: EntityId, target: EntityId, seconds: number?}): {target: EntityId, jailed_for: number}`

Met en prison (policier, à 3 m) pour `seconds` (1 à 1800) : plus d'achat ni d'entrée dans une propriété. Arguments : officer = policier ; target = personne ; seconds = durée (défaut 120).

```lua
local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
police.arrest({ officer = agent, target = self, seconds = 60 })
```

### police.release

`police.release(args: {officer: EntityId, target: EntityId}): {target: EntityId, released: boolean}`

Libère une personne. Arguments : officer = policier ; target = personne.

```lua
local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
police.arrest({ officer = agent, target = self, seconds = 60 })
police.release({ officer = agent, target = self })
```

### police.record

`police.record(args: {entity: EntityId}): {fines: number, arrests: number, jailed_for: number}`

Casier : amendes, arrestations, prison restante. Arguments : entity = personne.

```lua
local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
police.arrest({ officer = agent, target = self, seconds = 60 })
log.info("arrestations", police.record({ entity = self }).arrests)
```

## medic

Médecins.

### medic.revive

`medic.revive(args: {medic: EntityId, target: EntityId, fee: number?}): {target: EntityId, revived: boolean, fee: number}`

Réanime une personne inconsciente (médecin, à 3 m) ; facture `fee` (défaut 20) payée au médecin si possible. Arguments : medic = médecin ; target = patient ; fee = facture.

```lua
skill.add_xp({ entity = self, skill = "medecine", xp = 5000 })
job.join({ entity = self, job = "medecin" })
local blesse = entity.create({ Name = "Blessé", Vitals = { health = 0, dead = true } })
medic.revive({ medic = self, target = blesse })
```

### medic.heal

`medic.heal(args: {medic: EntityId, target: EntityId, amount: number?}): {target: EntityId, health: number}`

Soigne (médecin, à 3 m) : santé + amount (défaut 30). Arguments : medic = médecin ; target = patient ; amount = soin.

```lua
skill.add_xp({ entity = self, skill = "medecine", xp = 5000 })
job.join({ entity = self, job = "medecin" })
local blesse = entity.create({ Name = "Blessé", Vitals = { health = 40 } })
medic.heal({ medic = self, target = blesse, amount = 50 })
```

## life

Simulation de vie.

### life.spawn

`life.spawn(args: {entity: EntityId, autonomy: boolean?}): {entity: EntityId}`

Fait d'une entité un personnage : besoins (faim, énergie, hygiène, distraction, social à 80), humeur, relations ; autonome par défaut. Arguments : entity = ID ; autonomy = décide seul (défaut vrai).

```lua
life.spawn({ entity = self })
```

### life.status

`life.status(args: {entity: EntityId}): {needs: {[string]: number}, mood: number, label: string, moodlets: {{id: string, value: number, hours: number}}, activity: {activity: string, object: EntityId?, hours_left: number}?, relations: number}`

Besoins, humeur (-100 à 100, libellé), humeurs passagères, activité en cours, nombre de relations. Arguments : entity = ID.

```lua
life.spawn({ entity = self, autonomy = false })
local etat = life.status({ entity = self })
log.info("faim", etat.needs.hunger)
```

### life.definitions

`life.definitions(args: {[string]: any}?): {activities: {{id: string, hours: number, gains: {[string]: number}, needs_object: boolean, moodlet: string?}}, interactions: {{id: string, friendship: number, romance: number, gains: {[string]: number}, min_friendship: number, min_mood: number, moodlet: string?, rejected_moodlet: string?}}, moodlets: {{id: string, value: number, hours: number}}}`

Activités, interactions et humeurs passagères définies (données `activities`, `interactions`, `moodlets`).

```lua
for _, activite in life.definitions({}).activities do log.info(activite.id) end
```

### life.start

`life.start(args: {entity: EntityId, activity: string, object: EntityId?}): {entity: EntityId, activity: string, hours: number}`

Lance une activité (dormir, manger…) ; certaines demandent un objet (`object`) libre à 3 m. Arguments : entity = personnage ; activity = activité ; object = objet utilisé.

```lua
life.spawn({ entity = self, autonomy = false })
life.start({ entity = self, activity = "lire" })
```

### life.stop

`life.stop(args: {entity: EntityId}): {entity: EntityId, stopped: string}`

Interrompt l'activité en cours (libère l'objet). Arguments : entity = personnage.

```lua
life.spawn({ entity = self, autonomy = false })
life.start({ entity = self, activity = "lire" })
life.stop({ entity = self })
```

### life.interact

`life.interact(args: {entity: EntityId, target: EntityId, interaction: string}): {accepted: boolean, relation: {friendship: number, romance: number, interactions: number}?}`

Interaction sociale (discuter, plaisanter, flirter, se disputer…) : acceptée selon l'amitié et l'humeur de la cible ; change amitié, amour, besoins, humeurs. Arguments : entity = initiateur ; target = cible ; interaction = interaction.

```lua
life.spawn({ entity = self, autonomy = false })
local leo = entity.create({ Name = "Léo" })
life.spawn({ entity = leo, autonomy = false })
local r = life.interact({ entity = self, target = leo, interaction = "discuter" })
log.info("accepté", r.accepted)
```

### life.relations

`life.relations(args: {entity: EntityId}): {[string]: {friendship: number, romance: number, interactions: number}}`

Relations d'un personnage : amitié (-100 à 100), amour (0 à 100), nombre d'interactions, par ID. Arguments : entity = personnage.

```lua
life.spawn({ entity = self, autonomy = false })
local leo = entity.create({ Name = "Léo" })
life.spawn({ entity = leo, autonomy = false })
life.interact({ entity = self, target = leo, interaction = "discuter" })
for autre, lien in life.relations({ entity = self }) do
    log.info(autre, lien.friendship)
end
```

### life.make_object

`life.make_object(args: {entity: EntityId, activities: {any}, capacity: number?}): {entity: EntityId, activities: {string}, capacity: number}`

Fait d'une entité un objet utilisable (lit, frigo, douche…) pour des activités, avec une capacité. Arguments : entity = ID ; activities = activités proposées ; capacity = utilisateurs simultanés (défaut 1).

```lua
local lit = entity.create({ Name = "Lit" })
life.make_object({ entity = lit, activities = { "dormir" } })
```

### life.add_moodlet

`life.add_moodlet(args: {entity: EntityId, moodlet: string}): {entity: EntityId, moodlet: string}`

Donne une humeur passagère définie dans les données. Arguments : entity = personnage ; moodlet = humeur passagère.

```lua
life.spawn({ entity = self, autonomy = false })
life.add_moodlet({ entity = self, moodlet = "bien_repose" })
```

### life.set_autonomy

`life.set_autonomy(args: {entity: EntityId, enabled: boolean?}): {entity: EntityId, autonomy: boolean}`

Active ou coupe l'autonomie d'un personnage. Arguments : entity = personnage ; enabled = défaut vrai.

```lua
life.spawn({ entity = self, autonomy = false })
life.set_autonomy({ entity = self, enabled = true })
```

## crowd

Foules : files d'attente, groupes, abris au combat, évitement.

### crowd.queue

`crowd.queue(args: {entity: EntityId?, x: number?, y: number?, z: number?, yaw: number?, name: string?, spacing: number?, serve_s: number?, places: number?, exit: {any}?}?): {queue: EntityId}`

Crée une file d'attente (guichet, comptoir, arrêt de bus), ou en pose une sur une entité. La file part derrière la tête et se replie contre un mur. Ensuite : crowd.join. Arguments : entity = ID d'une entité existante ; x = position X de la tête de file ; y = hauteur du sol ; z = position Z ; yaw = où regarde la tête, en degrés (0 : vers −Z ; la file part à l'opposé) ; name = nom (défaut « file ») ; spacing = écart entre deux personnes (défaut 1,1 m) ; serve_s = temps pour servir une personne (défaut 5 s ; 0 : attendre crowd.serve) ; places = places (défaut 30) ; exit = [x, y, z] où aller une fois servi (défaut : reprendre sa route).

```lua
local file = crowd.queue({ x = 4, z = 2, serve_s = 3, name = "guichet" }).queue
crowd.join({ queue = file, entities = { self } })
```

### crowd.join

`crowd.join(args: {queue: EntityId, entities: {any}}): {queue: EntityId, joined: number}`

Envoie des PNJ faire la queue : ils prennent place dans l'ordre d'arrivée, avancent, sont servis (on_served) puis reprennent leur route. Arguments : queue = ID de la file ; entities = IDs des PNJ.

```lua
local file = crowd.queue({ x = 4, z = 2 }).queue
crowd.join({ queue = file, entities = { self } })
```

### crowd.serve

`crowd.serve(args: {queue: EntityId}): {served: EntityId?, total: number}`

Sert tout de suite la personne en tête de la file. Arguments : queue = ID de la file.

```lua
local file = crowd.queue({ x = 4, z = 2, serve_s = 0 }).queue
local suivant = crowd.serve({ queue = file })
if suivant.served then log.info("servi", suivant.served) end
```

### crowd.line

`crowd.line(args: {queue: EntityId}): {waiting: {EntityId}, coming: {EntityId}, served: number}`

État d'une file : personnes dans l'ordre, celles qui arrivent, nombre de servis. Arguments : queue = ID de la file.

```lua
local file = crowd.queue({ x = 4, z = 2 }).queue
log.info("personnes en attente", #crowd.line({ queue = file }).waiting)
```

### crowd.group

`crowd.group(args: {entities: {any}, abreast: number?, gap: number?}): {leader: EntityId, members: number}`

Fait marcher des PNJ ensemble : le premier mène, les autres l'entourent, passent en file dans un passage étroit, et il attend les retardataires. Diriger le chef suffit. Arguments : entities = IDs, le chef d'abord ; abreast = personnes de front (défaut 3) ; gap = écart entre deux membres (défaut 0,9 m).

```lua
local ami = entity.create({ Transform3d = { translation = { 1, 0, 0 } } })
crowd.group({ entities = { self, ami }, abreast = 2 })
```

### crowd.take_cover

`crowd.take_cover(args: {entities: {any}, from: {any}, radius: number?, hide_s: number?, peek_s: number?}): {entities: number}`

Met des PNJ à l'abri d'adversaires, derrière un mur, une caisse ou un talus. Ils se cachent, se montrent par moments (l'instant de tirer) et changent de place si on les contourne. Arguments : entities = IDs des PNJ ; from = IDs des adversaires ; radius = distance maximale de l'abri (défaut 20 m) ; hide_s = temps caché entre deux sorties (défaut 3 s) ; peek_s = durée d'une sortie (défaut 1,5 s ; 0 : ne jamais se montrer).

```lua
local ennemi = entity.create({ Transform3d = { translation = { 12, 0, 0 } } })
crowd.take_cover({ entities = { self }, from = { ennemi } })
```

### crowd.find_cover

`crowd.find_cover(args: {entity: EntityId, from: {any}, radius: number?}): {found: boolean, position: Vec3?, peek: Vec3?, low: boolean?}`

Cherche le meilleur abri autour d'une entité, face à des adversaires, sans la déplacer. Arguments : entity = ID de celui qui se cache ; from = IDs des adversaires ; radius = distance maximale (défaut 20 m).

```lua
local ennemi = entity.create({ Transform3d = { translation = { 12, 0, 0 } } })
nav.build(20)
local abri = crowd.find_cover({ entity = self, from = { ennemi } })
if abri.found then nav.go_to(self, abri.position) end
```

### crowd.leave

`crowd.leave(args: {entities: {any}}): {left: number}`

Libère des PNJ : ils quittent leur file, leur groupe et leur abri, et reprennent leur allure. Arguments : entities = IDs des PNJ.

```lua
crowd.group({ entities = { self } })
crowd.leave({ entities = { self } })
```

### crowd.style

`crowd.style(args: {avoidance: boolean?, horizon: number?, body_radius: number?, keep_side: number?}?): {avoidance: boolean, horizon: number, body_radius: number, keep_side: number}`

Règle la façon dont les foules s'évitent, pour tout le monde. Sans argument : valeurs d'origine. Arguments : avoidance = s'écarter avant de se toucher (défaut vrai) ; horizon = secondes d'avance (défaut 2) ; body_radius = rayon d'un corps (défaut 0,25 m) ; keep_side = côté tenu face à quelqu'un : 1 à droite, -1 à gauche, 0 aucun (défaut 1).

```lua
crowd.style({ keep_side = -1 }) -- on se croise par la gauche
```

### crowd.venue

`crowd.venue(args: {kind: string?, x: number?, z: number?, width: number?, depth: number?, rows: number?, exits: number?, exit_width: number?}?): {kind: string, exits: {EntityId}, blocks: number, min: {number}, max: {number}}`

Construit un lieu à remplir : une salle fermée (`room`) ou un stade avec ses gradins (`stadium`), sol, murs et sorties compris. Ensuite : crowd.fill, puis crowd.alarm. Arguments : kind = « room » (défaut) ou « stadium » ; x = centre X ; z = centre Z ; width = largeur de la salle, ou du terrain du stade (m, défaut 25 ou 40) ; depth = profondeur (m, défaut 25 ou 24) ; rows = rangées de gradins (stade, défaut 10) ; exits = sorties, réparties sur les côtés (défaut 4) ; exit_width = largeur d'une sortie (m, défaut 1,2).

```lua
local salle = crowd.venue({ kind = "room", width = 12, depth = 12, exits = 2 })
crowd.fill({ count = 40 })
crowd.alarm()
```

### crowd.exit

`crowd.exit(args: {exit: EntityId?, x: number?, y: number?, z: number?, yaw: number?, width: number?, state: string?, main: boolean?, rally: {any}?}?): {exit: EntityId, width: number, state: string, main: boolean}`

Pose une sortie au milieu d'une ouverture, ou change une sortie : largeur, ouverte, fermée (tout le monde le sait) ou bloquée (on le découvre en arrivant devant). Arguments : exit = ID d'une sortie à changer ; x = position X du milieu de l'ouverture ; y = hauteur du sol ; z = position Z ; yaw = degrés ; 0 : le passage s'étend le long de X ; width = largeur du passage (m) ; state = « open », « closed » ou « blocked » ; main = connue de tous (l'entrée principale) ; rally = [x, y, z] où vont les gens une fois dehors.

```lua
local porte = crowd.exit({ x = 6, z = 0, yaw = 90, width = 1.6 }).exit
crowd.exit({ exit = porte, state = "blocked" }) -- on le découvre en arrivant devant
```

### crowd.fill

`crowd.fill(args: {count: number?, min: {any}?, max: {any}?, guides: number?, seed: number?}?): {people: number, asked: number, guides: number, tiers: boolean, first: EntityId?, last: EntityId?}`

Remplit un lieu de gens qui prennent de la place, se touchent et se poussent. Sans zone : entre les sorties, les gradins d'abord. Chacun connaît une sortie, le plus souvent la plus proche. Arguments : count = nombre de personnes (défaut 500, au plus 5000) ; min = [x, z] un coin de la zone ; max = [x, z] l'autre coin ; guides = guides en orange : ils montrent la bonne sortie (défaut 0) ; seed = tirage (défaut 1).

```lua
crowd.venue({ width = 12, depth = 12, exits = 2 })
local foule = crowd.fill({ count = 40, guides = 1 })
log.info("installés", foule.people)
```

### crowd.alarm

`crowd.alarm(args: {active: boolean?, hurry: number?, reaction: number?}?): {alarm: EntityId, active: boolean, people: number}`

Déclenche l'alarme : chacun réagit, choisit une sortie et y va. Rien d'autre à régler. `active = false` l'arrête. Arguments : active = défaut vrai ; hurry = empressement : 0 calme, 0,3 pressé (défaut), 1 panique ; reaction = temps de réaction moyen (s, défaut 4).

```lua
crowd.venue({ width = 12, depth = 12, exits = 2 })
crowd.fill({ count = 40 })
crowd.alarm({ hurry = 0.3 }) -- 0 calme, 1 panique
```

### crowd.evacuation

`crowd.evacuation(args: {[string]: any}?): {active: boolean, elapsed_s: number, people: number, inside: number, out: number, half_s: number?, most_s: number?, total_s: number?, falls: number, hurt: number, exits: {{exit: EntityId, width: number, state: string, out: number}}, densest: {[string]: any}?, hardest: {[string]: any}?, dense_m2: number, risky_m2: number, harmful_m2: number, note: string}`

Où en est l'évacuation : temps écoulé, gens dehors, temps de sortie de la moitié, de 95 % et de tous, débit de chaque sortie, chutes, blessés, endroit le plus serré. Repère de jeu, pas une étude de sécurité.

```lua
local bilan = crowd.evacuation()
if bilan.total_s then log.info("tout le monde est dehors en", bilan.total_s, "secondes") end
```

### crowd.map

`crowd.map(args: {level: string?, limit: number?}?): {cells: {{position: Vec3, density: number, pressure: number, peak_density: number, peak_pressure: number, level: string}}, total: number, note: string}`

Carte de la foule, mètre carré par mètre carré : densité et pression, maintenant et au pire, des plus dangereux aux moins serrés. Arguments : level = niveau minimal : « dense » (défaut), « risky », « harmful » ou « free » ; limit = cases au plus (défaut 100).

```lua
for _, case in crowd.map({ level = "risky", limit = 10 }).cells do
    log.info("dangereux", case.position[1], case.position[3], case.peak_density)
end
```

## lives

Vies des habitants : logement, travail, souvenirs, rumeurs, alertes.

### lives.town

`lives.town(args: {residents: number?, x: number?, y: number?, z: number?, seed: number?, name: string?, buildings: boolean?, ground: boolean?}?): {town: EntityId, residents: number, places: {[string]: number}, first_place: EntityId, first_resident: EntityId, side: number}`

Crée une ville vivante : maisons, commerces, école, places, refuge, et des familles qui y habitent, y travaillent et se connaissent (5000 habitants au plus). Même graine, même ville. Arguments : residents = habitants (défaut 40) ; x = centre X ; y = hauteur du sol ; z = centre Z ; seed = graine (défaut 1) ; name = nom de la ville ; buildings = murs et modèles 3D (défaut vrai) ; ground = dalle de sol sous la ville (défaut vrai).

```lua
local ville = lives.town({ residents = 12, seed = 7, name = "Valbrume" })
log.info("habitants", ville.residents, "maisons", ville.places.home)
```

### lives.place

`lives.place(args: {kind: string, name: string, entity: EntityId?, x: number?, y: number?, z: number?, capacity: number?, job: string?, open: number?, close: number?, covered: boolean?}): {place: EntityId, kind: string}`

Fait d'une entité un lieu de vie, ou en crée un à (x, y, z) : `home`, `work`, `leisure` ou `shelter`. Arguments : kind = home, work, leisure ou shelter ; name = nom avec son article, ex. « la bijouterie » ; entity = ID d'une entité existante ; x = position X ; y = position Y ; z = position Z ; capacity = lits ou postes (défaut 4) ; job = métier exercé ici ; open = heure d'ouverture (défaut 8 au travail, 0 ailleurs) ; close = heure de fermeture (défaut 18 au travail, 24 ailleurs) ; covered = à l'abri de la pluie (défaut vrai).

```lua
local forge = lives.place({ kind = "work", name = "la forge", x = 6, z = 4, capacity = 2, job = "forgeron" })
log.info("forge", forge.place)
```

### lives.settle

`lives.settle(args: {entity: EntityId, home: EntityId?, work: EntityId?, job: string?, brain: string?}): {resident: EntityId, home: EntityId?, work: EntityId?, job: string}`

Fait d'une entité un habitant (sens, mémoire, relations, dialogue, cerveau `habitant`), ou change son logement, son travail ou son métier. Arguments : entity = ID ; home = ID du logement ; work = ID du lieu de travail ; job = métier (défaut : celui du lieu de travail) ; brain = cerveau (défaut `habitant`).

```lua
local maison = lives.place({ kind = "home", name = "chez Alma", x = -6, z = 2 }).place
local forge = lives.place({ kind = "work", name = "la forge", x = 6, z = 4, job = "forgeron" }).place
lives.settle({ entity = self, home = maison, work = forge })
```

### lives.tie

`lives.tie(args: {a: EntityId, b: EntityId, tie: string}): {a: EntityId, b: EntityId, tie: string}`

Relie deux habitants, dans les deux sens : `b` est l'ami, le conjoint, l'enfant, le parent ou la fratrie de `a`. Arguments : a = habitant ; b = l'autre ; tie = ami, conjoint, enfant, parent ou fratrie.

```lua
local ville = lives.town({ residents = 4, buildings = false })
lives.settle({ entity = self })
lives.tie({ a = self, b = ville.first_resident, tie = "ami" })
```

### lives.report

`lives.report(args: {kind: string, who: EntityId?, victim: EntityId?, what: string?, x: number?, y: number?, z: number?, gravity: number?, secret: boolean?}): {fact: number, witnesses: {EntityId}}`

Signale ce qui vient de se passer (vol, aide, cadeau, mort…). Les habitants qui le voient s'en souviennent, en parlent autour d'eux et changent d'avis sur l'auteur. Arguments : kind = theft, assault, murder, death, help, gift, fire, outage ou other ; who = ID de l'auteur ; victim = ID de la victime ou du bénéficiaire ; what = objet, ex. « un collier » ; pour other, la phrase ; x = position X (défaut : celle de l'auteur) ; y = position Y ; z = position Z ; gravity = gravité de 1 à 10 ; secret = personne ne l'a vu (défaut faux).

```lua
local ville = lives.town({ residents = 4, buildings = false })
local vol = lives.report({ kind = "theft", victim = ville.first_resident, what = "un collier" })
log.info("témoins", #vol.witnesses)
```

### lives.tell

`lives.tell(args: {to: EntityId, fact: number, from: EntityId?}): {fact: number, to: EntityId, learned: boolean}`

Fait raconter un fait à un habitant par un autre (ou par un joueur). Arguments : to = ID de celui qui écoute ; fact = numéro du fait ; from = ID de celui qui raconte.

```lua
local ville = lives.town({ residents = 4, buildings = false })
local vol = lives.report({ kind = "theft", what = "un collier", x = 200, secret = true })
lives.tell({ to = ville.first_resident, fact = vol.fact })
```

### lives.alert

`lives.alert(args: {kind: string, place: EntityId?, x: number?, y: number?, z: number?, radius: number?, hours: number?}): {alert: number, fact: number}`

Déclenche un incendie (`fire` : les habitants fuient, les lieux touchés brûlent) ou une panne (`outage` : les lieux touchés ferment). Arguments : kind = fire ou outage ; place = ID d'un lieu touché (sinon x, y, z) ; x = position X ; y = position Y ; z = position Z ; radius = rayon en mètres (défaut 8) ; hours = durée en heures de jeu (défaut : jusqu'à lives.end_alert).

```lua
local ville = lives.town({ residents = 4, buildings = false })
lives.alert({ kind = "fire", place = ville.first_place, radius = 10, hours = 2 })
```

### lives.end_alert

`lives.end_alert(args: {alert: number}): {alert: number}`

Termine une alerte : le feu s'éteint et ceux qui ont perdu leur toit se relogent, ou le courant revient. Arguments : alert = numéro de l'alerte.

```lua
local ville = lives.town({ residents = 4, buildings = false })
local panne = lives.alert({ kind = "outage", x = 0, z = 0, radius = 100 })
lives.end_alert({ alert = panne.alert })
```

### lives.repair

`lives.repair(args: {place: EntityId}): {place: EntityId, name: string}`

Répare un lieu détruit : il rouvre. Arguments : place = ID du lieu.

```lua
local ville = lives.town({ residents = 4, buildings = false })
local feu = lives.alert({ kind = "fire", place = ville.first_place })
lives.end_alert({ alert = feu.alert })
lives.repair({ place = ville.first_place })
```

### lives.status

`lives.status(args: {entity: EntityId}): {id: EntityId, name: string, job: string, position: Vec3?, home: any, work: any, lost_home: any, family: {{id: EntityId, name: string, tie: string}}, friends: {{id: EntityId, name: string}}, needs: {[string]: number}, doing: string, doing_text: string, dead: boolean, grieving: boolean, opinions: {{id: EntityId, name: string, opinion: number}}, memories: {string}, known_facts: {any}}`

Vie d'un habitant : logement, travail, proches, besoins, activité, opinions et souvenirs en clair. Arguments : entity = ID.

```lua
local ville = lives.town({ residents = 4, buildings = false })
local vie = lives.status({ entity = ville.first_resident })
log.info(vie.name, vie.doing_text)
```

### lives.overview

`lives.overview(args: {[string]: any}?): {town: string, day: number, hour: number, residents: number, dead: number, homeless: number, doing: {[string]: number}, places: {[string]: number}, damaged: {any}, alerts: {any}, facts: number, latest: {any}, engine: any}`

Vue d'ensemble : habitants par activité, sans-abri, lieux par état, alertes, derniers faits, activité du moteur.

```lua
local ville = lives.overview({})
log.info(ville.residents, "habitants,", ville.homeless, "sans toit")
```

### lives.facts

`lives.facts(args: {kind: string?, limit: number?}?): {facts: {{fact: number, kind: string, who: EntityId?, who_name: string, victim: EntityId?, victim_name: string, what: string, place: EntityId?, place_name: string, position: Vec3, gravity: number, day: number, hour: number, known_by: number}}, total: number}`

Chronique de la ville, du plus récent au plus ancien, avec le nombre d'habitants au courant. Arguments : kind = seulement ce genre de fait ; limit = nombre de faits (défaut 20).

```lua
lives.report({ kind = "other", what = "une étoile filante est passée", x = 0 })
for _, fait in lives.facts({ limit = 5 }).facts do
    log.info(fait.kind, fait.what, "su par", fait.known_by)
end
```

### lives.who_knows

`lives.who_knows(args: {fact: number, radius: number?, limit: number?}): {fact: {fact: number, kind: string, who: EntityId?, who_name: string, victim: EntityId?, victim_name: string, what: string, place: EntityId?, place_name: string, position: Vec3, gravity: number, day: number, hour: number}, residents: number, known_by: number, neighbours: number, neighbours_aware: number, sources: {[string]: number}, who: {{id: EntityId, name: string?, via: any, knows_who: boolean, certainty: number}}}`

Qui est au courant d'un fait, d'où il le tient, et quelle part du voisinage. Arguments : fact = numéro du fait ; radius = rayon du voisinage, en mètres (défaut 40) ; limit = habitants listés (défaut 50).

```lua
local ville = lives.town({ residents = 4, buildings = false })
local vol = lives.report({ kind = "theft", victim = ville.first_resident, what = "un collier" })
log.info("au courant", lives.who_knows({ fact = vol.fact }).known_by)
```

### lives.reputation

`lives.reputation(args: {entity: EntityId}): {entity: EntityId, name: string, known_by: number, liked_by: number, distrusted_by: number, average: number}`

Ce que la ville pense de quelqu'un : moyenne de -100 à 100, et combien l'apprécient ou s'en méfient. Arguments : entity = ID.

```lua
log.info("réputation", lives.reputation({ entity = self }).average)
```

### lives.recall

`lives.recall(args: {entity: EntityId, listener: EntityId?, limit: number?}): {entity: EntityId, memories: {{kind: string, sentence: string, days_ago: number}}}`

Phrases exactes qu'un habitant peut raconter à quelqu'un, la plus marquante d'abord. Arguments : entity = ID ; listener = ID de celui qui écoute ; limit = nombre de phrases (défaut 5).

```lua
local ville = lives.town({ residents = 4, buildings = false })
lives.report({ kind = "theft", victim = ville.first_resident, what = "un collier" })
for _, souvenir in lives.recall({ entity = ville.first_resident }).memories do
    log.info(souvenir.sentence)
end
```

## season

Saisons : date, climat, prévisions, neige et glace.

### season.set

`season.set(args: {climate: string?, month: number?, day: number?, year_minutes: number?, latitude: number?, temperature: number?, rain: number?, weather: boolean?, active_radius: number?, seed: number?}?): {environment: EntityId, date: string, season: string, year_minutes: number, latitude: number, temperature: number, rain: number}`

Fait vivre les saisons : date, climat, vitesse du temps. Au premier appel, crée tout avec des valeurs qui marchent (climat tempéré, 15 avril) ; ensuite, ne change que ce qui est donné. Soleil, neige, glace, plantes et animaux suivent la date. Arguments : climate = temperate, oceanic, continental, mediterranean, mountain, boreal ou tropical ; month = mois, de 1 à 12 ; day = jour du mois (défaut 1 si le mois est donné) ; year_minutes = minutes réelles pour une année entière (ex. 30) ; 0 : date figée ; défaut 8760, soit un jour en 24 minutes ; latitude = de -66 à 66 ; négative au sud ; temperature = moyenne de l'année (°C) ; rain = pluie d'une année (mm) ; weather = le climat choisit aussi la météo (défaut vrai) ; faux : seules les pluies de la scène arrosent ; active_radius = distance aux joueurs où les plantes vivent chaque jour (défaut 300 m) ; plus loin, elles rattrapent au retour ; seed = graine du temps qu'il fait.

```lua
-- Une année entière passe en deux heures de jeu.
season.set({ climate = "temperate", month = 4, year_minutes = 120 })
```

### season.state

`season.state(args: {[string]: any}?): {date: string, year: number, season: string, year_minutes: number, daylight_hours: number, temperature: {low: number, mean: number, high: number}, rain_mm: number, snow_cm: number, runoff_mm: number, ice: {{water: EntityId, thickness_cm: number, walkable: boolean}}, plants: number, zones: number, zones_waiting: number, animals: number}`

Date, saison, temps du jour, neige au sol, glace des lacs, nombre de plantes et d'animaux.

```lua
season.set({ month = 1 })
local jour = season.state()
log.info(jour.date, jour.temperature.mean, "°C")
```

### season.skip

`season.skip(args: {days: number}): {date: string, season: string}`

Avance la date d'un coup : plantes, animaux, neige et glace rattrapent le temps passé, comme s'il s'était écoulé. Arguments : days = jours à passer (365 : un an ; 3650 au plus).

```lua
season.set({ month = 5 })
log.info("trois mois plus tard :", season.skip({ days = 90 }).date)
```

### season.forecast

`season.forecast(args: {days: number?}?): {days: {{date: string, low: number, high: number, rain_mm: number, snow: boolean}}}`

Temps des prochains jours : températures, pluie ou neige. Arguments : days = nombre de jours (défaut 7, 60 au plus).

```lua
season.set({ month = 5 })
for _, jour in season.forecast({ days = 3 }).days do
    log.info(jour.date, jour.low, jour.high, jour.rain_mm)
end
```

### season.stop

`season.stop(args: {[string]: any}?): {season: string}`

Arrête les saisons : la scène garde sa saison actuelle, figée.

```lua
season.set({ month = 5 })
season.stop()
```

## plants

Plantes vivantes : forêts, champs, arrosage, récolte, coupe.

### plants.create

`plants.create(args: {kind: string?, x: number?, y: number?, z: number?, width: number?, length: number?, species: {any}?, density: number?, soil: string?, irrigation: number?, maturity: number?, rows: number?, regrows: boolean?, seed: number?, name: string?}?): {entity: EntityId, plants: number, species: {string}, zones: number}`

Crée une forêt, un champ, un verger, une prairie ou un potager vivants : une seule entité, jusqu'à des millions de plantes. Elles germent, poussent, fleurissent, donnent, jaunissent et meurent selon l'eau, la lumière, la température et le sol. Lancer les saisons avec season.set. Arguments : kind = forest (défaut), field, orchard, meadow, garden ; x = centre X ; y = hauteur (défaut : le sol) ; z = centre Z ; width = taille sur X (m) ; length = taille sur Z (m) ; species = espèces, ex. ["oak", "birch"] (défaut selon kind et climat ; liste : plants.species) ; density = multiplie la densité habituelle (défaut 1) ; soil = sand, loam (défaut), clay ou rocky ; irrigation = arrosage par jour (mm, défaut 0) ; maturity = âge au départ : 0 semis, 1 adulte (défaut selon kind) ; rows = écart entre les rangs (m) ; 0 : naturel ; regrows = repousse seule après une coupe ou un incendie (défaut : vrai, sauf champ et potager) ; seed = graine des emplacements ; name = nom de l'entité.

```lua
local foret = plants.create({ kind = "forest", width = 120 })
log.info(foret.plants, "plantes")
```

### plants.set

`plants.set(args: {entity: EntityId, irrigation: number?, soil: string?, regrows: boolean?, draw_distance: number?}): {irrigation: number, soil: string, regrows: boolean, draw_distance: number}`

Change l'arrosage, le sol, la repousse ou la distance d'affichage d'une plantation. Arguments : entity = ID de la plantation ; irrigation = arrosage par jour (mm) ; soil = sand, loam, clay ou rocky ; regrows = repousse seule ; draw_distance = distance d'affichage (m).

```lua
local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
plants.set({ entity = champ.entity, irrigation = 5 })
```

### plants.state

`plants.state(args: {entity: EntityId, x: number?, z: number?, radius: number?}): {entity: EntityId, species: {{species: string, label: string, plants: number, height_m: number, green: number, stage: string, product: string, harvest_kg: number}}, soil_water_percent: number, snow_cm: number, dead_leaves_g_m2: number, grass_g_m2: number, irrigation: number, fire: {burning_m2: number, burnt_percent: number, power_mw: number, killed: number, crowns: boolean}?, fire_risk: {burns_percent: number, speed_m_min: number, flame_m: number, crowns: boolean, air_c: number, humidity_percent: number}, zones: number}`

Santé d'une plantation, à jour : par espèce, nombre, taille, étape (seed, growing, flowering, ripe, leafy, autumn, bare, dry), récolte possible ; eau du sol, neige, feuilles mortes. Arguments : entity = ID de la plantation ; x = limiter autour de ce point (X) ; z = limiter autour de ce point (Z) ; radius = rayon (m).

```lua
local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
for _, plante in plants.state({ entity = champ.entity }).species do
    log.info(plante.label, plante.stage)
end
```

### plants.water

`plants.water(args: {entity: EntityId, mm: number?, x: number?, z: number?, radius: number?}): {litres: number, zones: number}`

Arrose une plantation, en entier ou autour d'un point. Arguments : entity = ID de la plantation ; mm = eau versée (1 mm = 1 litre par m² ; défaut 20) ; x = centre X ; z = centre Z ; radius = rayon (m).

```lua
local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
plants.water({ entity = champ.entity, mm = 15 })
```

### plants.harvest

`plants.harvest(args: {entity: EntityId, x: number?, z: number?, radius: number?}): {products: {[string]: number}, total_kg: number}`

Récolte ce qui est mûr, en entier ou autour d'un point, et rend les kilos par produit. Les plantes d'un an sont coupées, les arbres restent. Arguments : entity = ID de la plantation ; x = centre X ; z = centre Z ; radius = rayon (m).

```lua
season.set({ month = 5 })
local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
season.skip({ days = 120 })
log.info("récolte :", plants.harvest({ entity = champ.entity }).total_kg, "kg")
```

### plants.cut

`plants.cut(args: {entity: EntityId, species: string?, x: number?, z: number?, radius: number?}): {plants: number, wood_kg: number}`

Coupe des plantes, en entier ou autour d'un point. Une forêt ou une prairie repousse aux printemps suivants. Rend le nombre et le bois (kg). Arguments : entity = ID de la plantation ; species = seulement cette espèce ; x = centre X ; z = centre Z ; radius = rayon (m).

```lua
local foret = plants.create({ kind = "forest", width = 60 })
log.info("bois :", plants.cut({ entity = foret.entity }).wood_kg, "kg")
```

### plants.burn

`plants.burn(args: {entity: EntityId, x: number?, z: number?, radius: number?}): {burnt: number}`

Brûle une plantation, en entier ou autour d'un point : certaines espèces résistent, le reste repousse aux printemps suivants. Arguments : entity = ID de la plantation ; x = centre X ; z = centre Z ; radius = rayon (m).

```lua
local foret = plants.create({ kind = "forest", width = 60 })
plants.burn({ entity = foret.entity, x = 0, z = 0, radius = 15 })
```

### plants.ignite

`plants.ignite(args: {entity: EntityId, x: number?, z: number?, radius: number?}): {cells: number, fire_risk: {burns_percent: number, speed_m_min: number, flame_m: number, crowns: boolean, air_c: number, humidity_percent: number}}`

Met vraiment le feu : l'incendie avance seul selon l'herbe, les feuilles mortes, l'humidité, le vent et la pente, gagne les cimes des conifères, et s'arrête devant un terrain sans plantes, l'eau, la neige ou la pluie. plants.state donne fire et fire_risk. Le jeu doit tourner. Arguments : entity = ID de la plantation ; x = départ X (défaut : le centre) ; z = départ Z ; radius = rayon du départ (m, défaut 3).

```lua
local prairie = plants.create({ kind = "meadow", width = 120 })
local depart = plants.ignite({ entity = prairie.entity, x = 0, z = 0 })
log.info("le feu avancerait de", depart.fire_risk.speed_m_min, "m par minute")
```

### plants.extinguish

`plants.extinguish(args: {entity: EntityId, x: number?, z: number?, radius: number?}): {cells: number}`

Éteint l'incendie d'une plantation, en entier ou autour d'un point. Un jet d'eau (spray.create) l'éteint aussi, comme en vrai. Arguments : entity = ID de la plantation ; x = centre X ; z = centre Z ; radius = rayon (m).

```lua
local prairie = plants.create({ kind = "meadow", width = 120 })
plants.ignite({ entity = prairie.entity })
plants.extinguish({ entity = prairie.entity })
```

### plants.sow

`plants.sow(args: {entity: EntityId, species: {any}?, density: number?}): {plants: number, species: {string}}`

Ressème une plantation à la date du jour : mêmes espèces, ou d'autres. Ce qui poussait est retourné. Arguments : entity = ID de la plantation ; species = espèces, ex. ["corn"] ; density = multiplie la densité habituelle (défaut 1).

```lua
local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
plants.sow({ entity = champ.entity, species = { "wheat" } })
```

### plants.species

`plants.species(args: {[string]: any}?): {species: {{name: string, label: string, lives: string, height_m: number, per_m2: number, years_to_grow: number, frost_c: number, drought_days: number, product: string}}}`

Liste des espèces : nom, taille, densité, besoins en eau, gel supporté, produit.

```lua
for _, espece in plants.species().species do
    log.info(espece.name, espece.label)
end
```

## trees

Arbres : une phrase, coups de hache, chute, bûches, repousse.

### trees.grow

`trees.grow(args: {phrase: string?, x: number?, y: number?, z: number?, yaw: number?, seed: number?, species: string?, age: number?, season: string?, health: number?, snow: number?, wind: number?, height: number?, regrows: boolean?, name: string?}?): {entity: EntityId, species: string, label: string, age: number, season: string, health: number, snow_cm: number, seed: number, height: number, trunk_cm: number, published: {height: {number}, trunk_cm: {number}, source: string}, stage: string, stage_label: string, cut: number, blows_left: number, wood: number, regrows_in_s: number?}`

Fait pousser un arbre à partir d'une phrase, en français ou en anglais : « un vieux sapin enneigé », « a windswept young oak in autumn ». Espèce, âge, saison, santé, neige et vent se lisent dans la phrase ; tout ce qui manque a une valeur crédible. Même phrase et même graine : même arbre. Il bouge au vent, se coupe, tombe et repousse sans autre réglage. Arguments : phrase = ce qu'on veut, en mots ; x = place X ; y = hauteur (défaut : le sol) ; z = place Z ; yaw = orientation (degrés) ; seed = graine : une autre donne un autre arbre de la même famille ; species = espèce, à la place de celle de la phrase (liste : trees.species) ; age = âge (années) ; season = spring, summer, autumn ou winter ; health = santé, de 0 (mort) à 1 ; snow = neige sur les branches (cm, 0 à 100) ; wind = force du vent qui l'a penché, de 0 à 1 ; height = hauteur imposée (m) ; défaut : celle de l'espèce à cet âge ; regrows = la souche repousse (défaut vrai) ; name = nom de l'entité.

```lua
local arbre = trees.grow({ phrase = "un vieux sapin enneigé", x = 4, z = 2 })
log.info(arbre.label, arbre.height, "m")
```

### trees.change

`trees.change(args: {entity: EntityId, phrase: string?, seed: number?, species: string?, age: number?, season: string?, health: number?, snow: number?, wind: number?, height: number?, regrows: boolean?}): {entity: EntityId, species: string, label: string, age: number, season: string, health: number, snow_cm: number, seed: number, height: number, trunk_cm: number, published: {height: {number}, trunk_cm: {number}, source: string}, stage: string, stage_label: string, cut: number, blows_left: number, wood: number, regrows_in_s: number?}`

Change un arbre déjà posé : une nouvelle phrase, ou seulement ce qui est donné (saison, neige, âge…). Il redevient entier et debout. Arguments : entity = ID de l'arbre ; phrase = ce qu'on veut, en mots ; seed = graine : une autre donne un autre arbre de la même famille ; species = espèce, à la place de celle de la phrase (liste : trees.species) ; age = âge (années) ; season = spring, summer, autumn ou winter ; health = santé, de 0 (mort) à 1 ; snow = neige sur les branches (cm, 0 à 100) ; wind = force du vent qui l'a penché, de 0 à 1 ; height = hauteur imposée (m) ; défaut : celle de l'espèce à cet âge ; regrows = la souche repousse (défaut vrai).

```lua
local arbre = trees.grow({ phrase = "un chêne" })
trees.change({ entity = arbre.entity, season = "autumn" })
```

### trees.state

`trees.state(args: {entity: EntityId?}?): {entity: EntityId?, count: number?, trees: {{entity: EntityId, species: string, stage: string, position: {number}}}?, species: string?, label: string?, age: number?, season: string?, health: number?, snow_cm: number?, seed: number?, height: number?, trunk_cm: number?, published: {height: {number}, trunk_cm: {number}, source: string}?, stage: string?, stage_label: string?, cut: number?, blows_left: number?, wood: number?, regrows_in_s: number?}`

Un arbre en détail : espèce, âge, hauteur, tronc, stade (standing, falling, lying, stump, log), part déjà coupée, bois, temps avant la repousse. Sans `entity`, la liste des arbres de la scène. Arguments : entity = ID de l'arbre.

```lua
local arbre = trees.grow({ phrase = "un bouleau" })
log.info(trees.state({ entity = arbre.entity }).stage_label)
```

### trees.species

`trees.species(args: {[string]: any}?): {species: {{name: string, label: string, evergreen: boolean, sizes: {{age: number, height: {number}, trunk_cm: {number}}}, source: string}}}`

Espèces connues, avec leur taille publiée à trois âges et la source.

```lua
for _, espece in trees.species().species do
    log.info(espece.name, espece.label)
end
```

### trees.strike

`trees.strike(args: {entity: EntityId?, x: number?, z: number?, reach: number?, height: number?, damage: number?, by: EntityId?}?): {entity: EntityId, summary: string, cut: number, piece: EntityId?, wood: number}`

Un coup de hache. Debout, l'arbre s'entaille là où il est frappé et tombe de ce côté quand le bois cède ; couché, il se débite en bûches ; une bûche se fend et rend du bois. Sans `entity`, frappe l'arbre le plus proche de (x, z). Arguments : entity = ID de l'arbre, du tronc couché ou de la bûche ; x = où se tient celui qui frappe (X) ; z = où se tient celui qui frappe (Z) ; reach = portée sans `entity` (m, défaut 2.5) ; height = hauteur du coup (m, défaut 1) ; damage = force du coup (défaut 25, un coup de hache) ; by = ID de celui qui frappe.

```lua
local arbre = trees.grow({ phrase = "un pin" })
local coup = trees.strike({ entity = arbre.entity, x = 3, z = 0 })
log.info(coup.summary)
```

### trees.fell

`trees.fell(args: {entity: EntityId, side: number?, height: number?}): {entity: EntityId, summary: string, cut: number, piece: EntityId?, wood: number}`

Abat un arbre d'un coup : entaille, chute et souche. Arguments : entity = ID de l'arbre ; side = côté où il tombe (degrés, 0 : -Z, 90 : +X ; défaut 90) ; height = hauteur de coupe (m, défaut 0.6).

```lua
local arbre = trees.grow({ phrase = "un sapin" })
local tronc = trees.fell({ entity = arbre.entity, side = 90 }).piece
```

### trees.saw

`trees.saw(args: {entity: EntityId, length: number?, all: boolean?}): {logs: {EntityId}, left: boolean}`

Débite un arbre couché : une bûche par appel, ou tout le tronc avec `all`. Arguments : entity = ID du tronc couché ; length = longueur des bûches (m, défaut 2) ; all = tout débiter (défaut faux).

```lua
function on_start(self: EntityId)
    local arbre = trees.grow({ phrase = "un jeune pin", x = 6 })
    trees.fell({ entity = arbre.entity })
    timer.after(15, "debiter")
end
-- Le temps qu'il tombe et se couche.
function debiter(self: EntityId)
    for _, arbre in trees.state().trees or {} do
        if arbre.stage == "lying" then
            trees.saw({ entity = arbre.entity, length = 2, all = true })
        end
    end
end
```

### trees.shake

`trees.shake(args: {entity: EntityId}): {entity: EntityId, fallen_cm: number}`

Secoue un arbre : la neige de ses branches tombe. Arguments : entity = ID de l'arbre.

```lua
local arbre = trees.grow({ phrase = "un sapin enneigé" })
trees.shake({ entity = arbre.entity })
```

### trees.forest

`trees.forest(args: {phrases: {any}, count: number, x: number?, z: number?, width: number?, length: number?, variants: number?, seed: number?}): {fields: {{entity: EntityId, phrase: string, species: string}}, count: number}`

Plante une forêt décorative, jusqu'à des millions d'arbres : un champ par phrase, chacun avec plusieurs arbres différents. Pour une forêt qui vit et change avec les saisons : plants.create. Arguments : phrases = arbres voulus, ex. ["un vieux sapin", "un bouleau"] ; count = nombre total d'arbres ; x = centre X ; z = centre Z ; width = taille sur X (m, défaut 200) ; length = taille sur Z (m, défaut 200) ; variants = arbres différents par phrase (défaut 8, 16 au plus) ; seed = graine des emplacements.

```lua
trees.forest({ phrases = { "un vieux sapin", "un bouleau" }, count = 20000, width = 800, length = 800 })
```

## animals

Troupeaux et animaux sauvages.

### animals.add

`animals.add(args: {species: string, x: number?, y: number?, z: number?, count: number?, range: number?, winter_x: number?, winter_z: number?, seed: number?, name: string?}): {entity: EntityId, species: string, count: number}`

Ajoute un groupe d'animaux sauvages ou d'élevage. Il broute les plantations, a des petits au printemps, souffre du froid et de la faim, migre s'il a un quartier d'hiver ; les loups chassent les autres groupes. Les animaux apparaissent autour des joueurs. Arguments : species = deer, sheep, cow, horse, rabbit, wolf ou goose ; x = centre X du domaine ; y = hauteur (défaut : le sol) ; z = centre Z du domaine ; count = animaux (défaut 12) ; range = rayon du domaine (défaut 400 m) ; winter_x = quartier d'hiver, X : le groupe y passe la mauvaise saison ; winter_z = quartier d'hiver, Z ; seed = graine ; name = nom du groupe.

```lua
animals.add({ species = "deer", count = 12 })
```

### animals.state

`animals.state(args: {entity: EntityId?}?): {groups: {{entity: EntityId, species: string, breed: string?, doing: string, count: number, young: number, health: number, born: number, died: number, position: Vec3}}}`

État d'un groupe, ou de tous : ce qu'il fait (grazes, listens, flees, hunts), nombre, petits, santé, naissances, morts, position. Arguments : entity = ID d'un groupe (défaut : tous).

```lua
animals.add({ species = "sheep", count = 20 })
for _, groupe in animals.state().groups do
    log.info(groupe.species, groupe.count)
end
```

### animals.hunt

`animals.hunt(args: {entity: EntityId, count: number?}): {killed: number, left: number, meat_kg: number, group: EntityId}`

Tue des animaux : un animal visible (son ID), ou plusieurs d'un groupe. Rend la viande (kg). Arguments : entity = ID d'un animal visible ou d'un groupe ; count = nombre, pour un groupe (défaut 1).

```lua
local cerfs = animals.add({ species = "deer", count = 12 })
log.info("viande :", animals.hunt({ entity = cerfs.entity }).meat_kg, "kg")
```

### animals.species

`animals.species(args: {[string]: any}?): {species: {{name: string, label: string, lifespan_years: number, young_per_year: number, food_kg_per_day: number, cold_c: number, meat_kg: number, hunts: boolean}}}`

Liste des animaux : durée de vie, petits par an, nourriture, froid supporté.

```lua
for _, espece in animals.species().species do
    log.info(espece.name, espece.label)
end
```

### animals.scene

`animals.scene(args: {phrase: string, x: number?, y: number?, z: number?, hunted: boolean?, seed: number?}): {groups: {{entity: EntityId, kind: string, species: string, label: string, count: number, position: Vec3, measures: {[string]: any}, shoulder_m: number?, mass_kg: number?, radius_m: number?}}, mood: string, wood: EntityId?, notes: {string}}`

Crée des animaux depuis une phrase : espèces, nombres, humeur (craintifs, apprivoisés), lieu (à l'orée du bois, au bord de l'eau), espèce inventée par sa taille, sa masse, ses pattes et sa couleur. Ex. « un troupeau de cerfs à l'orée du bois », « une nuée de 2000 étourneaux », « des gloutons rouges de 2 m et 300 kg à six pattes ». Un troupeau broute, écoute et s'enfuit sans autre réglage. Rend aussi les mesures. Arguments : phrase = les animaux voulus, en français ou en anglais ; x = centre X ; y = hauteur (défaut : le sol, le ciel ou l'eau selon l'espèce) ; z = centre Z ; hunted = un rapace ou un gros poisson attaque les nuées et les bancs (défaut non) ; seed = graine.

```lua
local scene = animals.scene({ phrase = "douze moutons au bord de l'eau" })
log.info(scene.groups[1].label, scene.groups[1].count)
```

### animals.check

`animals.check(args: {entity: EntityId?}?): {groups: {{entity: EntityId, species: string, measures: {[string]: any}}}, ok: boolean, not_measured: number}`

Mesure les animaux de la scène, ou d'un groupe, et compare aux valeurs publiées : Froude du passage au trot et au galop, glissement des pieds posés ; pour une nuée, voisins suivis, distance au plus proche, vitesse, collisions. Prend une ou deux secondes. Arguments : entity = ID d'un groupe ou d'une nuée (défaut : tous).

```lua
local cerfs = animals.add({ species = "deer", count = 12 })
local essai = animals.check({ entity = cerfs.entity })
log.info(essai.ok, essai.groups[1].measures.slip_mm.value, "mm")
```

## wear

Usure des objets : rouille, poussière, boue et rayures.

### wear.age

`wear.age(args: {id: EntityId?, ids: {EntityId}?, radius: number?, text: string?, years: number?, place: string?, shelter: string?, scratches: number?}): {objects: {any}}`

Vieillit un objet et ce qui y est attaché ; renvoie son état avant et après.

```lua
local caisse = entity.create({ Transform3d = { translation = { 0, 1, 0 } }, Model3d = { model = "@cube" } })
material.apply({ entity = caisse, material = "steel" })
wear.age({ id = caisse, text = "abandonnée depuis vingt ans au bord de la mer" })
```

### wear.scratch

`wear.scratch(args: {id: EntityId?, ids: {EntityId}?, tool: string?, hardness_mpa: number?, force: number?, side: string?, height: number?, length: number?, from: {number}?, to: {number}?}): {objects: {any}}`

Raye un objet avec un outil ; `mark` est absent si l'objet est trop dur.

```lua
local tole = entity.create({ Transform3d = { translation = { 0, 1, 0 } }, Model3d = { model = "@cube" } })
material.apply({ entity = tole, material = "aluminium" })
wear.scratch({ id = tole, tool = "key", side = "left" })
```

### wear.clean

`wear.clean(args: {id: EntityId?, ids: {EntityId}?, radius: number?, method: string?}): {objects: {any}}`

Nettoie un objet : "jet", "rain", "cloth", "sand" ou "paint".

```lua
local caisse = entity.create({ Transform3d = { translation = { 0, 1, 0 } }, Model3d = { model = "@cube" } })
wear.clean({ id = caisse, method = "jet" })
```

### wear.dirty

`wear.dirty(args: {id: EntityId?, ids: {EntityId}?, radius: number?, with: string?, amount: number?}): {objects: {any}}`

Salit un objet de boue ("mud") ou de poussière ("dust"), en g/m².

```lua
local caisse = entity.create({ Transform3d = { translation = { 0, 1, 0 } }, Model3d = { model = "@cube" } })
wear.dirty({ id = caisse, with = "mud", amount = 300 })
```

### wear.state

`wear.state(args: {id: EntityId?}): {objects: {any}, settings: {[string]: any}, time_runs: boolean}`

Rouille, poussière, boue, rayures et résistance restante des objets usés.

```lua
for _, objet in wear.state({}).objects do
    log.info(objet.id, objet.wear.tarnished, objet.wear.strength)
end
```

### wear.settings

`wear.settings(args: {on: boolean?, speed: number?, place: string?, effects: boolean?}): {on: boolean, speed: number, place: string, effects: boolean}`

Lit ou change les réglages de l'usure de toute la scène.

```lua
wear.settings({ speed = 365, place = "coast" })
```

## face

Visages : émotions, paroles et muscles.

### face.say

`face.say(id: EntityId, text: string, emotion: string?, lang: string?): number`

Fait dire une réplique à un personnage : bouche, sourcils et regard suivent le texte. Sans « emotion », le visage suit les mots. Renvoie la durée en secondes.

```lua
local seconds = face.say(self, "Je n'aurais jamais dû partir.", "avec colère puis regrette")
```

### face.feel

`face.feel(id: EntityId, emotions: string, seconds: number?)`

Donne une émotion au visage : joie, tristesse, peur, colère, surprise, dégoût, gêne, fatigue ; « un peu », « et » pour mélanger, « puis » pour enchaîner. Elle monte et retombe d'elle-même.

```lua
face.feel(self, "surprise puis joie", 5)
```

### face.calm

`face.calm(id: EntityId)`

Laisse retomber toutes les émotions d'un personnage.

```lua
face.calm(self)
```

### face.set

`face.set(id: EntityId, muscles: {[string]: number})`

Règle des muscles du visage, de 0 à 1, en plus des émotions : « sourire », « sourcil_bas_g »… 0 relâche. Les autres gardent leur réglage.

```lua
face.set(self, { sourire_g = 0.6 })
```

## mmo

Classes et combat de groupe.

### mmo.set_class

`mmo.set_class(args: {entity: EntityId, class: string}): {entity: EntityId, class: string, health: number}`

Donne une classe (données `classes` : points de vie, dégâts, soins, provocation) ; hors donjon. Arguments : entity = joueur ; class = classe.

```lua
mmo.set_class({ entity = self, class = "guerrier" })
```

### mmo.attack

`mmo.attack(args: {entity: EntityId, target: EntityId}): {target: EntityId, killed: boolean, health: number?}`

Frappe un monstre de son instance (recharge 1 s, menace = dégâts) ; à 0 PV : butin à un membre au hasard, rencontre suivante, récompense à la fin. Arguments : entity = joueur ; target = monstre.

```lua
inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
local coup = mmo.attack({ entity = self, target = donjon.monsters[1] })
if coup.killed then log.info("vaincu") end
```

### mmo.heal

`mmo.heal(args: {entity: EntityId, target: EntityId}): {target: EntityId, health: number}`

Soigne un membre de son instance (classes qui soignent ; recharge 1 s). Arguments : entity = soigneur ; target = membre.

```lua
inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "soigneur" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
mmo.heal({ entity = self, target = self })
```

### mmo.taunt

`mmo.taunt(args: {entity: EntityId, target: EntityId}): {target: EntityId, taunted: boolean}`

Provoque un monstre : il frappe ce joueur (classes qui provoquent). Arguments : entity = tank ; target = monstre.

```lua
inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "tank" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
mmo.taunt({ entity = self, target = donjon.monsters[1] })
```

## party

Groupes.

### party.create

`party.create(args: {leader: EntityId, raid: boolean?}): {party: EntityId, raid: boolean}`

Crée un groupe (5) ou un raid (40, raid = true) dont l'entité est le chef. Arguments : leader = chef ; raid = raid de 40.

```lua
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
log.info("groupe", groupe)
```

### party.join

`party.join(args: {entity: EntityId, party: EntityId}): {party: EntityId, members: number}`

Rejoint un groupe ou un raid. Arguments : entity = joueur ; party = groupe.

```lua
mmo.set_class({ entity = self, class = "guerrier" })
local ami = entity.create({ Name = "Ami" })
mmo.set_class({ entity = ami, class = "mage" })
local groupe = party.create({ leader = self }).party
party.join({ entity = ami, party = groupe })
```

### party.leave

`party.leave(args: {entity: EntityId}): {entity: EntityId, left: EntityId}`

Quitte son groupe (hors donjon) ; un groupe vide disparaît. Arguments : entity = joueur.

```lua
mmo.set_class({ entity = self, class = "guerrier" })
party.create({ leader = self })
party.leave({ entity = self })
```

### party.get

`party.get(args: {party: EntityId}): {leader: EntityId, members: {EntityId}, raid: boolean}`

Chef, membres, raid ou groupe. Arguments : party = groupe.

```lua
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
log.info(#party.get({ party = groupe }).members, "membre(s)")
```

## dungeon

Donjons.

### dungeon.enter

`dungeon.enter(args: {party: EntityId, dungeon: string}): {instance: EntityId, monsters: {EntityId}}`

Le groupe entre dans une nouvelle instance du donjon (taille du groupe vérifiée) ; renvoie l'instance et les monstres de la 1re rencontre. Arguments : party = groupe ; dungeon = donjon (données `dungeons`).

```lua
inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
log.info(#donjon.monsters, "monstre(s)")
```

### dungeon.status

`dungeon.status(args: {instance: EntityId}): {dungeon: string, state: string, stage: number, wipes: number, monsters: {{id: EntityId, kind: string, health: number}}, members: {{id: EntityId, class: string, health: number, max: number}}}`

État d'une instance : rencontre, monstres (PV), membres (PV), échecs, running/completed/failed. Arguments : instance = instance.

```lua
inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
local etat = dungeon.status({ instance = donjon.instance })
log.info(etat.state, "rencontre", etat.stage)
```

### dungeon.leave

`dungeon.leave(args: {entity: EntityId}): {entity: EntityId, left: EntityId}`

Quitte le donjon ; le dernier sorti ferme l'instance. Arguments : entity = joueur.

```lua
inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
dungeon.leave({ entity = self })
```

## auction

Hôtel des ventes.

### auction.list

`auction.list(args: {seller: EntityId, item: string, count: number, price: number, hours: number?}): {listing: number, deposit: number}`

Met en vente un lot à l'hôtel des ventes (objets gardés, dépôt de 5 % détruit, durée `hours`, 24 par défaut). Arguments : seller = vendeur ; item = objet ; count = quantité ; price = prix du lot ; hours = durée (heures de jeu réelles).

```lua
inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
inventory.give({ entity = self, item = "bois", count = 10 })
local offre = auction.list({ seller = self, item = "bois", count = 10, price = 30 })
log.info("offre", offre.listing)
```

### auction.search

`auction.search(args: {item: string?, max_price: number?, limit: number?}?): {listings: {{id: number, seller: EntityId, item: string, count: number, price: number, expires: number, expired: boolean}}, total: number, sales: number}`

Offres en cours, les moins chères à l'unité d'abord. Arguments : item = objet ; max_price = prix maximal ; limit = nombre (défaut 20).

```lua
inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
inventory.give({ entity = self, item = "bois", count = 10 })
local offre = auction.list({ seller = self, item = "bois", count = 10, price = 30 })
for _, lot in auction.search({ item = "bois", max_price = 50 }).listings do
    log.info(lot.count, lot.price)
end
```

### auction.buy

`auction.buy(args: {buyer: EntityId, listing: number}): {listing: number, item: string, count: number, price: number}`

Achète une offre : pièces au vendeur, objets à l'acheteur, tout ou rien. Arguments : buyer = acheteur ; listing = offre.

```lua
inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
inventory.give({ entity = self, item = "bois", count = 10 })
local offre = auction.list({ seller = self, item = "bois", count = 10, price = 30 })
local ami = entity.create({ Name = "Ami", Wallet = { coins = 100 } })
inventory.open({ entity = ami })
auction.buy({ buyer = ami, listing = offre.listing })
```

### auction.cancel

`auction.cancel(args: {seller: EntityId, listing: number}): {listing: number, returned: number}`

Retire son offre (ou récupère une offre expirée) : les objets reviennent, le dépôt est perdu. Arguments : seller = vendeur ; listing = offre.

```lua
inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
inventory.give({ entity = self, item = "bois", count = 10 })
local offre = auction.list({ seller = self, item = "bois", count = 10, price = 30 })
auction.cancel({ seller = self, listing = offre.listing })
```

## npc

Personnages non joueurs.

### npc.spawn

`npc.spawn(args: {entity: EntityId, brain: string, persona: string?}): {entity: EntityId, brain: string}`

Fait d'une entité un PNJ avec un cerveau (`npc_brains` : bt, utility ou goap) ; `persona` en fait un PNJ conversationnel avec mémoire. Arguments : entity = ID ; brain = cerveau ; persona = personnalité pour le LLM.

```lua
npc.spawn({ entity = self, brain = "garde", persona = "Garde fatigué, méfiant." })
```

### npc.spawn_many

`npc.spawn_many(args: {brain: string, count: number, x: number?, y: number?, radius: number?}): {brain: string, count: number, first: EntityId?}`

Crée `count` PNJ (20 000 au plus) d'un cerveau, répartis dans un disque (x, y, radius), variables de départ variées (±20). Arguments : brain = cerveau ; count = nombre ; x = centre X ; y = centre Y ; radius = rayon (m, défaut 50).

```lua
npc.spawn_many({ brain = "villageois", count = 20, radius = 15 })
```

### npc.status

`npc.status(args: {npc: EntityId}): {brain: string, vars: {[string]: number}, action: string?, plan: {string}, lod: number, target: Vec2?, position: (Vec2 | Vec3)?, mood: string?, done: number}`

Cerveau, variables, action, plan GOAP, niveau de détail, position, actions terminées. Arguments : npc = PNJ.

```lua
npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
local etat = npc.status({ npc = self })
log.info(etat.brain, etat.action)
```

### npc.set_var

`npc.set_var(args: {npc: EntityId, var: string, value: number}): {npc: EntityId, var: string, value: number}`

Pose une variable (0 à 100) et force une nouvelle réflexion. Arguments : npc = PNJ ; var = variable ; value = valeur.

```lua
npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
npc.set_var({ npc = self, var = "faim", value = 80 })
```

### npc.observe

`npc.observe(args: {entity: EntityId, enabled: boolean?}): {entity: EntityId}`

Marque une entité (joueur, caméra) comme observateur : les PNJ proches passent au niveau de détail 0. Arguments : entity = ID ; enabled = défaut vrai.

```lua
npc.observe({ entity = self })
```

### npc.place

`npc.place(args: {tag: string, x: number?, y: number?, z: number?}): {entity: EntityId, tag: string}`

Crée un lieu étiqueté (taverne, forge, lit…) où les actions `goto` envoient les PNJ. Arguments : tag = étiquette ; x = X ; y = Y ; z = Z, pour un monde 3D.

```lua
npc.place({ tag = "taverne", x = 12, y = -4 })
```

### npc.stats

`npc.stats(args: {[string]: any}?): {npcs: number, lod: {number}, thinks: number, done_by_brain: {[string]: number}, done_by_action: {[string]: number}}`

Simulation des PNJ : nombre, répartition par niveau de détail, réflexions, actions terminées par cerveau et par action.

```lua
log.info("PNJ simulés", npc.stats({}).npcs)
```

### npc.remember

`npc.remember(args: {npc: EntityId, text: string, importance: number?}): {npc: EntityId, memories: number}`

Ajoute un souvenir à un PNJ (importance 1 à 10). Arguments : npc = PNJ ; text = souvenir ; importance = 1 à 10 (défaut 5).

```lua
npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
npc.remember({ npc = self, text = "Un voleur a fui vers le moulin", importance = 8 })
```

### npc.memories

`npc.memories(args: {npc: EntityId, query: string?, limit: number?}): {persona: string, memories: {{text: string, importance: number, tick: number}}}`

Personnalité et souvenirs les plus pertinents pour `query` (mots communs, importance, récence). Arguments : npc = PNJ ; query = sujet ; limit = nombre (défaut 8).

```lua
npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
npc.remember({ npc = self, text = "Un voleur a fui vers le moulin" })
for _, souvenir in npc.memories({ npc = self, query = "moulin" }).memories do
    log.info(souvenir.text)
end
```

### npc.talk

`npc.talk(args: {npc: EntityId, text: string, speaker: string?}): {npc: EntityId, prompt: string, memories_used: number}`

Parle à un PNJ : il s'en souvient et renvoie le prompt (personnalité, activité, souvenirs) pour que l'IA rédige la réponse, à donner ensuite à npc_say. Arguments : npc = PNJ ; text = ce qu'on lui dit ; speaker = qui parle.

```lua
npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
local demande = npc.talk({ npc = self, speaker = "Ana", text = "Il reste du pain ?" })
log.info(demande.prompt)
```

### npc.say

`npc.say(args: {npc: EntityId, text: string, emotion: string?}): {npc: EntityId, said: string, seconds: number?}`

Le PNJ prononce la réplique rédigée par l'IA (évènement npc_said) et s'en souvient. Arguments : npc = PNJ ; text = réplique ; emotion = jeu du visage (« avec colère puis regrette ») ; absent : d'après les mots.

```lua
npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
npc.say({ npc = self, text = "Il sort du four !" })
```

## director

Directeur d'ambiance.

### director.status

`director.status(args: {[string]: any}?): {tension: number, fired: number, paused: boolean, last_fired: {[string]: number}, events: {string}}`

Directeur IA : tension (0 à 100), évènements déclenchés, pause, évènements possibles (`director_events`).

```lua
log.info("tension", director.status({}).tension)
```

### director.set

`director.set(args: {tension: number?, paused: boolean?}?): {tension: number, paused: boolean}`

Règle la tension et/ou met le directeur en pause. Arguments : tension = 0 à 100 ; paused = pause.

```lua
director.set({ tension = 60 })
```

### director.trigger

`director.trigger(args: {event: string}): {event: string, npcs: number, tension: number}`

Déclenche tout de suite un évènement du directeur (effet sur les PNJ compris). Arguments : event = évènement.

```lua
director.trigger({ event = "orage" })
```

## brain

Mini IA.

### brain.decide

`brain.decide(id: EntityId | {entity: EntityId}): {brain: string, choices: {[string]: string}, values: {[string]: number}, tick: number, decisions: number}`

Dernière décision de la mini IA d'une entité (composant Brain). Le cerveau réfléchit côté moteur, le script lit et agit.

```lua
entity.set(self, "Brain", { brain = "mini-vie/data/villageois.sebrain" })
local decision = brain.decide(self)
for choix, valeur in decision.choices do
    log.info(choix, valeur)
end
```

### brain.reload

`brain.reload(args: {prefix: string?}?): {reloaded: {{path: string, sha256: string}}, errors: {string}}`

Relit sur le disque les mini IA dont le chemin commence par prefix (toutes par défaut).

```lua
local r = brain.reload({ prefix = "mini-vie/" })
for _, erreur in r.errors do log.warn(erreur) end
```

## living

Mini vies.

### living.setup

`living.setup(args: {min: Vec2, max: Vec2, cell: number?}): {walkable_cells: number, tiles: number}`

Prépare les chemins de la zone (x, z) où se promènent les mini vies. cell = précision en mètres (1 par défaut).

```lua
local zone_prete = living.setup({ min = { -20, -20 }, max = { 20, 20 } })
log.info("cases", zone_prete.walkable_cells)
```

### living.place

`living.place(args: {entity: EntityId, satisfies: {string}, gain: number?, radius: number?}): boolean`

Fait d'une entité un lieu qui satisfait des besoins. gain = points par minute, radius = portée en mètres.

```lua
local taverne = entity.create({ Name = "Taverne", Transform3d = { translation = { 8, 0, 0 } } })
living.place({ entity = taverne, satisfies = { "faim", "social" }, radius = 5 })
```

### living.spawn

`living.spawn(args: {entity: EntityId, brain: string, speed: number?, needs: {[string]: number}?}): boolean`

Donne à une entité une vie autonome : besoins, mini IA et déplacements.

```lua
living.setup({ min = { -20, -20 }, max = { 20, 20 } })
living.spawn({ entity = self, brain = "mini-vie/data/villageois.sebrain", needs = { faim = 40 } })
```

## talk

Dialogues générés.

### talk.ask

`talk.ask(args: {npc: EntityId, player: EntityId, text: string}): {source: string, text: string, proposed: any, accepted: any?, reason: string, first_sentence_s: number, words_per_s: number, model: string, tier: string}`

Pose une question à un PNJ (composant TalkNpc) et renvoie sa réponse. source = "ecrit" quand une réplique écrite est utilisée.

```lua
local client = entity.create({ Name = "Client" })
talk.configure({ enabled = false }) -- répliques écrites seulement
entity.set(self, "TalkNpc", { written = { "Bonjour, voyageur." } })
local reponse = talk.ask({ npc = self, player = client, text = "Bonjour !" })
log.info(reponse.text)
```

### talk.reload

`talk.reload(args: {prefix: string?}?): {reloaded: {string}}`

Relit sur le disque les modèles de dialogue dont le chemin commence par prefix (tous par défaut).

```lua
log.info(#talk.reload({ prefix = "talk/" }).reloaded, "modèle(s) relu(s)")
```

### talk.configure

`talk.configure(args: {micro_model: string?, min_words_per_s: number?, enabled: boolean?, tier: string?}): {micro_model: string, tier: string}`

Règle les dialogues générés. tier : "auto", "petit", "micro" ou "ecrit" (répliques écrites seulement).

```lua
local reglages = talk.configure({ tier = "auto", min_words_per_s = 15 })
log.info(reglages.tier)
```

## math

Calculs.

### math.abs

`math.abs(x: number): number`

Valeur absolue.

```lua
log.info(math.abs(-3))
```

### math.floor

`math.floor(x: number): number`

Arrondi à l'entier inférieur.

```lua
log.info(math.floor(2.7))
```

### math.ceil

`math.ceil(x: number): number`

Arrondi à l'entier supérieur.

```lua
log.info(math.ceil(2.1))
```

### math.round

`math.round(x: number): number`

Arrondi à l'entier le plus proche.

```lua
log.info(math.round(2.5))
```

### math.clamp

`math.clamp(x: number, min: number, max: number): number`

Garde x entre min et max.

```lua
log.info(math.clamp(120, 0, 100))
```

### math.lerp

`math.lerp(a: number, b: number, t: number): number`

Valeur entre a (t = 0) et b (t = 1).

```lua
log.info(math.lerp(0, 10, 0.25))
```

### math.map

`math.map(x: number, inmin: number, inmax: number, outmin: number, outmax: number): number`

Ramène x d'un intervalle à un autre.

```lua
log.info(math.map(5, 0, 10, 0, 100))
```

### math.min

`math.min(x: number, ...: number): number`

Plus petit nombre.

```lua
log.info(math.min(4, 2, 9))
```

### math.max

`math.max(x: number, ...: number): number`

Plus grand nombre.

```lua
log.info(math.max(4, 2, 9))
```

### math.random

`math.random(m: number?, n: number?): number`

Nombre au hasard entre 0 et 1, entre 1 et m, ou entre m et n.

```lua
log.info("dé", math.random(1, 6))
```

### math.randomseed

`math.randomseed(seed: number)`

Fixe le tirage au hasard, pour obtenir la même suite.

```lua
math.randomseed(42)
log.info(math.random(1, 6))
```

### math.noise

`math.noise(x: number, y: number?, z: number?): number`

Bruit de Perlin, entre -1 et 1 environ : reliefs, tremblements.

```lua
log.info(math.noise(0.3, 0.7))
```

### math.sign

`math.sign(x: number): number`

Signe : -1, 0 ou 1.

```lua
log.info(math.sign(-8))
```

### math.sqrt

`math.sqrt(x: number): number`

Racine carrée.

```lua
log.info(math.sqrt(9))
```

### math.pow

`math.pow(x: number, y: number): number`

x puissance y.

```lua
log.info(math.pow(2, 8))
```

### math.exp

`math.exp(x: number): number`

Exponentielle.

```lua
log.info(math.exp(1))
```

### math.log

`math.log(x: number, base: number?): number`

Logarithme (naturel par défaut).

```lua
log.info(math.log(8, 2))
```

### math.log10

`math.log10(x: number): number`

Logarithme en base 10.

```lua
log.info(math.log10(1000))
```

### math.sin

`math.sin(x: number): number`

Sinus (radians).

```lua
log.info(math.sin(math.pi / 2))
```

### math.cos

`math.cos(x: number): number`

Cosinus (radians).

```lua
log.info(math.cos(0))
```

### math.tan

`math.tan(x: number): number`

Tangente (radians).

```lua
log.info(math.tan(0.5))
```

### math.asin

`math.asin(x: number): number`

Arc sinus, en radians.

```lua
log.info(math.asin(1))
```

### math.acos

`math.acos(x: number): number`

Arc cosinus, en radians.

```lua
log.info(math.acos(0))
```

### math.atan

`math.atan(x: number): number`

Arc tangente, en radians.

```lua
log.info(math.atan(1))
```

### math.atan2

`math.atan2(y: number, x: number): number`

Angle du vecteur (x, y), en radians.

```lua
log.info(math.deg(math.atan2(1, 1)))
```

### math.sinh

`math.sinh(x: number): number`

Sinus hyperbolique.

```lua
log.info(math.sinh(1))
```

### math.cosh

`math.cosh(x: number): number`

Cosinus hyperbolique.

```lua
log.info(math.cosh(1))
```

### math.tanh

`math.tanh(x: number): number`

Tangente hyperbolique.

```lua
log.info(math.tanh(1))
```

### math.deg

`math.deg(x: number): number`

Radians vers degrés.

```lua
log.info(math.deg(math.pi))
```

### math.rad

`math.rad(x: number): number`

Degrés vers radians.

```lua
log.info(math.rad(180))
```

### math.fmod

`math.fmod(x: number, y: number): number`

Reste de la division, du signe de x.

```lua
log.info(math.fmod(-7, 3))
```

### math.modf

`math.modf(x: number): (number, number)`

Partie entière et partie décimale.

```lua
log.info(math.modf(3.25))
```

### math.frexp

`math.frexp(x: number): (number, number)`

Mantisse et exposant : x = m × 2^e.

```lua
log.info(math.frexp(8))
```

### math.ldexp

`math.ldexp(m: number, e: number): number`

Multiplie m par 2 puissance e.

```lua
log.info(math.ldexp(0.5, 4))
```

### math.isnan

`math.isnan(x: number): boolean`

Vrai si le résultat d'un calcul n'est pas un nombre (0 / 0).

```lua
log.info(math.isnan(0 / 0))
```

### math.isinf

`math.isinf(x: number): boolean`

Vrai si le nombre est infini.

```lua
log.info(math.isinf(math.huge))
```

### math.isfinite

`math.isfinite(x: number): boolean`

Vrai si le nombre n'est ni infini ni invalide.

```lua
log.info(math.isfinite(12))
```

### math.pi

`math.pi: number`

Le nombre π, environ 3,14.

```lua
log.info(math.pi)
```

### math.tau

`math.tau: number`

2π : un tour complet en radians.

```lua
log.info(math.tau)
```

### math.e

`math.e: number`

Base des logarithmes naturels.

```lua
log.info(math.e)
```

### math.phi

`math.phi: number`

Nombre d'or.

```lua
log.info(math.phi)
```

### math.sqrt2

`math.sqrt2: number`

Racine carrée de 2.

```lua
log.info(math.sqrt2)
```

### math.huge

`math.huge: number`

Le nombre infini.

```lua
local plus_proche = math.huge
log.info(plus_proche > 1000)
```

### math.nan

`math.nan: number`

Résultat invalide (différent de lui-même).

```lua
log.info(math.isnan(math.nan))
```

## string

Textes.

### string.format

`string.format(format: string, ...: any): string`

Met en forme : %d entier, %.2f décimales, %s texte.

```lua
log.info(string.format("%s : %.1f m", "distance", 12.345))
```

### string.len

`string.len(s: string): number`

Longueur en octets (voir utf8.len pour les accents).

```lua
log.info(string.len("porte"))
```

### string.sub

`string.sub(s: string, i: number, j: number?): string`

Morceau du texte, du rang i au rang j.

```lua
log.info(string.sub("bonjour", 1, 3))
```

### string.upper

`string.upper(s: string): string`

Majuscules (lettres sans accent).

```lua
log.info(string.upper("go"))
```

### string.lower

`string.lower(s: string): string`

Minuscules (lettres sans accent).

```lua
log.info(string.lower("GO"))
```

### string.rep

`string.rep(s: string, n: number): string`

Répète un texte.

```lua
log.info(string.rep("=", 10))
```

### string.reverse

`string.reverse(s: string): string`

Texte à l'envers.

```lua
log.info(string.reverse("abc"))
```

### string.split

`string.split(s: string, separator: string?): {string}`

Découpe un texte (à chaque virgule par défaut).

```lua
for _, mot in string.split("bois pierre", " ") do
    log.info(mot)
end
```

### string.find

`string.find(s: string, pattern: string, init: number?, plain: boolean?): (number?, ...any)`

Début et fin d'un motif, ou nil.

```lua
log.info(string.find("clé rouge", "rouge", 1, true))
```

### string.match

`string.match(s: string, pattern: string, init: number?): (...any)`

Texte capturé par un motif, ou nil.

```lua
log.info(string.match("niveau 12", "%d+"))
```

### string.gmatch

`string.gmatch(s: string, pattern: string): (...any) -> ...any`

Parcourt toutes les occurrences d'un motif.

```lua
for nombre in string.gmatch("3 et 14", "%d+") do
    log.info(nombre)
end
```

### string.gsub

`string.gsub(s: string, pattern: string, replacement: any, max: number?): (string, number)`

Remplace un motif ; renvoie le texte et le nombre de remplacements.

```lua
log.info(string.gsub("a-b-c", "-", " "))
```

### string.byte

`string.byte(s: string, i: number?, j: number?): (...number)`

Code des octets.

```lua
log.info(string.byte("A"))
```

### string.char

`string.char(...: number): string`

Texte à partir de codes d'octets.

```lua
log.info(string.char(72, 105))
```

### string.pack

`string.pack(format: string, ...: any): string`

Range des valeurs dans un texte binaire.

```lua
log.info(#string.pack("i4", 42))
```

### string.unpack

`string.unpack(format: string, data: string, init: number?): (...any)`

Relit un texte binaire.

```lua
log.info(string.unpack("i4", string.pack("i4", 42)))
```

### string.packsize

`string.packsize(format: string): number`

Taille d'un format binaire, en octets.

```lua
log.info(string.packsize("i4"))
```

## table

Listes et tables.

### table.insert

`table.insert(t: {any}, ...: any)`

Ajoute à la fin, ou à un rang donné : table.insert(t, 1, valeur).

```lua
local sac = { "bois" }
table.insert(sac, "pierre")
log.info(#sac)
```

### table.remove

`table.remove(t: {any}, i: number?): any`

Retire et renvoie un élément (le dernier par défaut).

```lua
local sac = { "bois", "pierre" }
log.info(table.remove(sac))
```

### table.sort

`table.sort(t: {any}, compare: ((any, any) -> boolean)?)`

Trie la liste sur place.

```lua
local scores = { 3, 9, 5 }
table.sort(scores, function(a, b) return a > b end)
log.info(scores[1])
```

### table.concat

`table.concat(t: {string | number}, separator: string?, i: number?, j: number?): string`

Assemble une liste en un texte.

```lua
log.info(table.concat({ "a", "b" }, ", "))
```

### table.find

`table.find(t: {any}, value: any, init: number?): number?`

Rang d'une valeur, ou nil.

```lua
log.info(table.find({ "bois", "pierre" }, "pierre"))
```

### table.clear

`table.clear(t: any)`

Vide la table.

```lua
local sac = { 1, 2 }
table.clear(sac)
log.info(#sac)
```

### table.clone

`table.clone(t: any): any`

Copie de la table (les tables qu'elle contient restent partagées).

```lua
local copie = table.clone({ vie = 10 })
log.info(copie.vie)
```

### table.create

`table.create(count: number, value: any?): {any}`

Liste de n éléments identiques.

```lua
log.info(#table.create(3, 0))
```

### table.move

`table.move(t: {any}, from: number, to: number, at: number, target: {any}?): {any}`

Copie une partie d'une liste à un autre rang.

```lua
log.info(table.concat(table.move({ 1, 2, 3 }, 2, 3, 1, {}), " "))
```

### table.pack

`table.pack(...: any): {[any]: any}`

Range ses arguments dans une table (n = leur nombre).

```lua
log.info(table.pack("a", "b").n)
```

### table.unpack

`table.unpack(t: {any}, i: number?, j: number?): (...any)`

Renvoie les éléments d'une liste, un par un.

```lua
log.info(table.unpack({ 3, 4 }))
```

### table.freeze

`table.freeze(t: any): any`

Interdit toute modification de la table.

```lua
local reglages = table.freeze({ vitesse = 4 })
log.info(reglages.vitesse)
```

### table.isfrozen

`table.isfrozen(t: any): boolean`

Vrai si la table est gelée.

```lua
log.info(table.isfrozen(table.freeze({})))
```

## utf8

Caractères accentués et symboles.

### utf8.len

`utf8.len(s: string, i: number?, j: number?): number?`

Nombre de caractères, accents compris.

```lua
log.info(utf8.len("été"))
```

### utf8.char

`utf8.char(...: number): string`

Caractères à partir de codes Unicode.

```lua
log.info(utf8.char(233))
```

### utf8.codepoint

`utf8.codepoint(s: string, i: number?, j: number?): (...number)`

Codes Unicode des caractères.

```lua
log.info(utf8.codepoint("é"))
```

### utf8.codes

`utf8.codes(s: string): (...any)`

Parcourt les caractères : position et code.

```lua
for position, code in utf8.codes("été") do
    log.info(position, utf8.char(code))
end
```

### utf8.offset

`utf8.offset(s: string, n: number, i: number?): number?`

Position en octets du n-ième caractère.

```lua
log.info(utf8.offset("été", 2))
```

### utf8.charpattern

`utf8.charpattern: string`

Motif qui reconnaît un caractère, pour string.gmatch.

```lua
for lettre in string.gmatch("né", utf8.charpattern) do
    log.info(lettre)
end
```

## bit32

Opérations sur les bits.

### bit32.band

`bit32.band(...: number): number`

ET binaire.

```lua
log.info(bit32.band(6, 3))
```

### bit32.bor

`bit32.bor(...: number): number`

OU binaire.

```lua
log.info(bit32.bor(4, 1))
```

### bit32.bxor

`bit32.bxor(...: number): number`

OU exclusif binaire.

```lua
log.info(bit32.bxor(6, 3))
```

### bit32.bnot

`bit32.bnot(x: number): number`

Inverse tous les bits.

```lua
log.info(bit32.bnot(0))
```

### bit32.btest

`bit32.btest(...: number): boolean`

Vrai si les nombres ont un bit en commun.

```lua
log.info(bit32.btest(6, 2))
```

### bit32.lshift

`bit32.lshift(x: number, n: number): number`

Décalage à gauche.

```lua
log.info(bit32.lshift(1, 4))
```

### bit32.rshift

`bit32.rshift(x: number, n: number): number`

Décalage à droite.

```lua
log.info(bit32.rshift(16, 4))
```

### bit32.arshift

`bit32.arshift(x: number, n: number): number`

Décalage à droite qui garde le signe.

```lua
log.info(bit32.arshift(0x80000000, 4))
```

### bit32.lrotate

`bit32.lrotate(x: number, n: number): number`

Rotation à gauche.

```lua
log.info(bit32.lrotate(1, 33))
```

### bit32.rrotate

`bit32.rrotate(x: number, n: number): number`

Rotation à droite.

```lua
log.info(bit32.rrotate(1, 1))
```

### bit32.extract

`bit32.extract(x: number, field: number, width: number?): number`

Lit quelques bits à partir d'une position.

```lua
log.info(bit32.extract(0xF0, 4, 4))
```

### bit32.replace

`bit32.replace(x: number, value: number, field: number, width: number?): number`

Remplace quelques bits.

```lua
log.info(bit32.replace(0, 5, 4, 4))
```

### bit32.countlz

`bit32.countlz(x: number): number`

Nombre de zéros à gauche.

```lua
log.info(bit32.countlz(1))
```

### bit32.countrz

`bit32.countrz(x: number): number`

Nombre de zéros à droite.

```lua
log.info(bit32.countrz(8))
```

### bit32.byteswap

`bit32.byteswap(x: number): number`

Inverse l'ordre des octets.

```lua
log.info(bit32.byteswap(1))
```

## globales

Fonctions globales.

### print

`print(...: any)`

Écrit dans la console, comme log.info.

```lua
print("bonjour", self)
```

### warn

`warn(...: any)`

Avertissement dans la console, comme log.warn.

```lua
warn("presque plus de munitions")
```

### type

`type(value: any): string`

Type d'une valeur : "number", "string", "table"…

```lua
log.info(type(12))
```

### typeof

`typeof(value: any): string`

Comme type, plus précis pour les valeurs du moteur.

```lua
log.info(typeof("a"))
```

### tostring

`tostring(value: any): string`

Convertit en texte.

```lua
log.info(tostring(3.5) .. " m")
```

### tonumber

`tonumber(value: any, base: number?): number?`

Convertit en nombre, ou nil si le texte n'en est pas un.

```lua
log.info(tonumber("42"), tonumber("ff", 16))
```

### pairs

`pairs(t: any): (...any)`

Parcourt toutes les clés d'une table, dans un ordre quelconque.

```lua
for nom, points in pairs({ ana = 3, bob = 5 }) do
    log.info(nom, points)
end
```

### ipairs

`ipairs(t: {any}): (...any)`

Parcourt une liste dans l'ordre.

```lua
for rang, nom in ipairs({ "ana", "bob" }) do
    log.info(rang, nom)
end
```

### next

`next(t: any, key: any?): (...any)`

Clé et valeur suivantes ; nil si la table est vide.

```lua
if next({}) == nil then log.info("vide", next({ 4 })) end
```

### select

`select(i: number | "#", ...: any): (...any)`

Arguments à partir du rang i, ou leur nombre avec "#".

```lua
log.info(select("#", "a", "b"), select(2, "a", "b"))
```

### pcall

`pcall(f: (...any) -> ...any, ...: any): (...any)`

Appelle une fonction et rattrape son erreur : renvoie vrai et le résultat, ou faux et l'erreur.

```lua
local ok, erreur = pcall(function()
    entity.get(999999, "Name")
end)
if not ok then log.info("rattrapé :", erreur) end
```

### xpcall

`xpcall(f: (...any) -> ...any, handler: (any) -> any, ...: any): (...any)`

Comme pcall, avec une fonction qui reçoit l'erreur.

```lua
log.info(xpcall(function() error("raté") end, function(e) return "erreur : " .. tostring(e) end))
```

### error

`error(message: any, level: number?)`

Arrête la fonction avec une erreur.

```lua
local ok = pcall(function() error("munitions épuisées") end)
log.info(ok)
```

### assert

`assert(value: any, message: string?, ...: any): (...any)`

Arrête la fonction si la valeur est fausse ou nil ; sinon la renvoie.

```lua
local vie = assert(tonumber("10"), "nombre attendu")
log.info(vie)
```

### unpack

`unpack(t: {any}, i: number?, j: number?): (...any)`

Renvoie les éléments d'une liste, un par un.

```lua
local x, y = unpack({ 3, 4 })
log.info(x, y)
```

### setmetatable

`setmetatable(t: any, meta: any?): any`

Donne une métatable à une table (valeurs par défaut, opérateurs).

```lua
local stats = setmetatable({ force = 3 }, { __index = { force = 1, vie = 10 } })
log.info(stats.force, stats.vie)
```

### getmetatable

`getmetatable(t: any): any`

Métatable d'une table, ou nil.

```lua
local t = setmetatable({}, { nom = "modèle" })
log.info(getmetatable(t).nom)
```

### rawget

`rawget(t: any, key: any): any`

Lit une clé sans passer par la métatable.

```lua
log.info(rawget({ vie = 10 }, "vie"))
```

### rawset

`rawset(t: any, key: any, value: any): any`

Écrit une clé sans passer par la métatable.

```lua
local t = rawset({}, "vie", 10)
log.info(t.vie)
```

### rawequal

`rawequal(a: any, b: any): boolean`

Compare sans passer par la métatable.

```lua
log.info(rawequal(1, 1))
```

### rawlen

`rawlen(t: any): number`

Longueur sans passer par la métatable.

```lua
log.info(rawlen({ 1, 2, 3 }))
```
