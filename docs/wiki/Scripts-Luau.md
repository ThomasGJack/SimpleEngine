# Scripts Luau

Les jeux SimpleEngine se scriptent en **Luau**, le Lua typé créé par Roblox : simple à apprendre, rapide, et exécuté dans une **sandbox** (aucun accès aux fichiers, au réseau ou au système). Seule l'API du moteur est disponible.

## La règle d'or

> **L'état vit dans l'ECS, jamais dans le script.** Pas de variable globale qui garde un score, un inventaire ou des points de vie : on les range dans des composants (`Data` pour des données libres). Ainsi un script peut être **rechargé à tout moment** sans rien perdre.

## Attacher un script

Une entité reçoit un composant `Script` qui pointe vers un fichier `.luau`. Le moteur appelle `on_tick(self, dt)` à chaque tick de logique (20 par seconde par défaut), où `self` est l'identifiant de l'entité et `dt` la durée du tick en secondes.

```lua
--!strict
-- Raquette : se déplace verticalement avec les touches de son composant Data.
-- Data = { up = "w", down = "s", speed = 9, limit = 3.6 }

function on_tick(self: number, dt: number)
    local d = entity.get(self, "Data")
    local t = entity.get(self, "Transform")
    local dir = 0
    if input.key_down(d.up) then dir += 1 end
    if input.key_down(d.down) then dir -= 1 end
    if dir == 0 then return end
    local y = math.clamp(t.translation[2] + dir * d.speed * dt, -d.limit, d.limit)
    t.translation = { t.translation[1], y }
    entity.set(self, "Transform", t)
end
```

(Extrait de `examples/pong/assets/scripts/paddle.luau`.)

## Réagir à ce qui se passe

`on_tick` n'est pas toujours nécessaire. Si le script contient une de ces fonctions, le moteur l'appelle au bon moment :

| Fonction | Appelée quand |
|---|---|
| `on_start(self)` | l'entité reçoit ce script (une seule fois, même après un rechargement) |
| `on_enter(self, other)` / `on_exit(self, other)` | `other` entre dans la `Zone` de l'entité, ou en sort |
| `on_contact(self, other)` / `on_contact_end(self, other)` | les colliders se touchent, ou se séparent |
| `on_click(self, button, by)` | on clique sur l'entité (`"left"`, `"right"`, `"middle"`) ; en 3D, il lui faut un `Collider3d` |
| `on_anim_event(self, name, data, clip)` | l'animation de l'entité atteint un événement posé sur sa timeline |
| `on_break(self, by, pieces, position, energy)` | l'entité (composant `Breakable`) vient de se briser |
| `on_hurt(self, damage, by)` | l'entité (composant `Health`) est blessée par un coup |
| `on_see(self, other)` / `on_lose(self, other, position)` | l'entité (composant `Senses`) voit quelqu'un, ou le perd de vue |
| `on_hear(self, kind, position, source)` | elle entend un bruit : un pas, un tir, un son du jeu |
| `on_fire(self, burning, position)` | elle prend feu, ou son feu s'éteint |
| `on_give_up(self)` | elle a cherché sans trouver et abandonne |
| `on_player_join(self, player, name)` / `on_player_leave(self, player, name)` | un joueur arrive sur le serveur, ou part |

Dans un script global (script de ressource), il n'y a pas de `self` : `on_player_join(player, name)`, `on_enter(zone, other)`, `on_click(target, button, by)`…

Le composant **`Zone`** est un volume invisible autour d'une entité. Il ne demande aucune physique : seule compte la position de celui qui entre.

```json
"Zone": { "size": [4, 3, 4], "offset": [0, 0, 0], "detects": ["Player"] }
```

`radius` remplace la boîte par une sphère, `center` fixe la zone dans le monde au lieu de suivre l'entité. Sans `detects`, la zone voit les joueurs (composant `Player`, posé par le serveur ; en solo, l'ajouter au personnage) et les entités à script.

### Une porte automatique

```lua
function on_enter(self: number)
    entity.patch(self, "Transform3d", { translation = entity.get(self, "Data").open })
end
function on_exit(self: number)
    timer.after(2, "close")
end
function close(self: number)
    if zone.count(self) == 0 then entity.patch(self, "Transform3d", { translation = entity.get(self, "Data").closed }) end
end
```

La porte porte une `Zone` au `center` fixe (elle ne bouge pas avec le battant) et `Data = { open = {0, 4.5, 0}, closed = {0, 1.5, 0} }`. Script complet : `assets/scripts/porte_auto.luau`.

Pour une porte qui coulisse au lieu de s'ouvrir d'un coup, on avance un peu à chaque tick :

```lua
function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform3d")
    local goal = if zone.count(self) > 0 then 4.5 else 1.5
    t.translation[2] += math.clamp(goal - t.translation[2], -3 * dt, 3 * dt)
    entity.set(self, "Transform3d", t)
end
```

### Un coup d'épée

Une animation créée dans l'onglet Pantin (ou par l'IA : « il donne un coup d'épée ») peut porter des événements et faire avancer le personnage. L'événement `hit` blesse tout seul les personnages placés devant ; les scripts ajoutent le reste :

```lua
function on_click(self: EntityId)
    anim.play_emote(self, "anim/coup.seclip")
end
function on_anim_event(self: EntityId, name: string, data: any, clip: string)
    if name == "hit" then audio.play("effects", "audio/lame.ogg") end
end
function on_hurt(self: EntityId, damage: number, by: EntityId?)
    if entity.get(self, "Health").current <= 0 then entity.delete(self) end
end
```

### Tenir, toucher, regarder

```lua
function on_click(self: EntityId)
    local epee = entity.create({
        Name = "Épée",
        Transform3d = { translation = { 0, 0, 0 } },
        Model3d = { model = "models/epee.glb" },
    })
    anim.hold(self, epee)                              -- suit la main dans toutes les animations
    anim.look_at(self, { x = 0, y = 1.5, z = -4 })     -- un point, ou une entité qui bouge
    anim.reach(self, { x = 0.2, y = 1.1, z = -0.4 }, "left") -- lâche tout seul hors de portée
    timer.after(3, "lacher")
end
function lacher(self: EntityId)
    anim.release(self, "hands")                        -- "gaze", "items", ou rien pour tout
end
```

Les personnages guidés par la navigation ouvrent déjà seuls les portes battantes par la poignée.

### Tomber et se relever

`anim.push(id, { x = 0, z = -3 })` pousse un personnage : il se rattrape si la poussée est faible, sinon il tombe, bute sur les marches et les meubles, puis se relève seul. `anim.ragdoll_state(id)` dit où il en est. Par MCP, `ragdoll_push` fait la même chose et `ragdoll_settings` règle le tonus, le temps au sol et la masse (`mass`, en kg).

### Un garde qui voit et qui entend

Le composant **`Senses`** donne la vue, l'ouïe et une mémoire à un personnage. Un mur cache ce qui est derrière et étouffe les sons ; une porte ouverte les laisse passer. Quand il perd quelqu'un, le garde se souvient du dernier endroit, y va, fouille autour, puis abandonne. Sa tête se tourne d'elle-même vers ce qu'il voit ou entend ; un regard donné par un script (`anim.look_at`) passe avant.

```lua
--!strict
function on_start(self: EntityId)
    senses.give(self, 20, 110, { "Player" })
end

function on_hear(self: EntityId, kind: string, position: Vec3, source: EntityId?)
    log.info("Qui est là ?", kind)
end

function on_see(self: EntityId, other: EntityId?)
    message.broadcast("alarme", { level = 1 })
end
```

Les pas, les chocs, les coups de feu et les sons joués par `audio.play` sur le bus des effets s'entendent sans rien écrire. Le composant `NoiseMaker` règle le bruit d'un personnage (`steps`, en décibels à un mètre) et `SeeThrough` laisse voir à travers une vitre. `senses.noise` fait un bruit sans jouer de son.

Un PNJ des ressources officielles n'a pas besoin de script : le cerveau `sentinelle` fait sa ronde, enquête, poursuit, cherche et rentre à son poste.

### Une ville qui vit et se souvient

`lives.town` crée des maisons, des commerces et des familles. Chaque habitant a un logement, un travail, des proches et des besoins ; il se souvient et raconte.

```lua
function on_start()
    lives.town({ residents = 60, name = "Valbrume" })
end

-- Le joueur vole un marchand : ceux qui le voient s'en souviendront.
function voler(joueur, marchand)
    lives.report({ kind = "theft", who = joueur, victim = marchand, what = "un collier" })
end
```

Le lendemain, `lives.who_knows` dit qui est au courant, `lives.reputation` ce que la ville pense du joueur, et le marchand en parle de lui-même dans ses dialogues. `lives.alert({ kind = "fire", place = maison, hours = 2 })` met le feu : les habitants fuient, puis se relogent. Un coup porté à un habitant est signalé tout seul.

Pour jouer un habitant avec ton propre cerveau, donne son nom à `lives.settle({ entity = pnj, brain = "mon_cerveau" })` : il reçoit les variables `night`, `evening`, `rain`, `danger`, `grief`, `work_time`, `homeless`, `hunger`, `energy`, `social`, `fun`, et les lieux `@house`, `@work`, `@friend`, `@leisure`, `@safe`, `@shelter`.

### Attendre, et parler aux autres scripts

`timer.after(2, "close")` appelle la fonction `close` dans 2 secondes de jeu. `timer.every(1, "tic")` l'appelle toutes les secondes. Un troisième argument est transmis à la fonction : `timer.after(5, "spawn", { kind = "loup" })` appelle `spawn(self, { kind = "loup" })`.

```lua
-- Lampe : s'abonne une fois, à la création.
function on_start(self: number) message.on("alarme", "blink") end
function blink(self: number, data, from: number?) log.info("alarme de", from, data.level) end

-- Bouton : prévient toutes les lampes.
function on_click(self: number) message.broadcast("alarme", { level = 3 }) end
```

`message.send(id, "alarme", …)` ne prévient qu'une entité. Un message envoyé pendant un tick est reçu au suivant.

On donne toujours le **nom** de la fonction, jamais la fonction elle-même, et cette fonction doit être globale (`function close`, pas `local function close`). C'est ce qui permet de ranger l'attente dans l'ECS : elle continue après un rechargement du script, et elle est sauvegardée avec la scène (composant `ScriptState`).

## L'API

La [référence de l'API](API-Luau) liste chaque fonction avec ses types, une explication et un exemple exécuté par les tests du moteur. Les modules les plus utiles :

| Module | Rôle |
|---|---|
| `entity`, `world` | Lire, écrire et chercher les composants (chaque écriture est une commande annulable) |
| `entity.attach`, `entity.detach`, `entity.parent`, `entity.children` | Faire suivre un objet par un autre : une roue suit sa voiture |
| `timer`, `message`, `zone` | Attendre, parler aux autres scripts, savoir qui est là |
| `physics` | Lancer un rayon, trouver ce qui est autour d'un point, pousser, changer une vitesse ou la gravité, relier deux objets (gond, corde, ressort) et commander leur moteur |
| `material` | Donner une vraie matière à un objet (chêne, acier, béton…) : poids, frottement, son, aspect |
| `scene` | Passer au niveau suivant, recommencer, revenir au menu |
| `camera` | Placer la caméra, lui faire suivre un personnage, zoomer |
| `ui` | Ouvrir et fermer un écran, lire et changer ses valeurs |
| `nav` | Envoyer un personnage quelque part en évitant les obstacles |
| `lives` | Créer une ville vivante, signaler ce qui se passe, lire une vie et ses souvenirs |
| `senses` | Donner la vue et l'ouïe à un personnage, savoir ce qu'il perçoit, faire du bruit |
| `net` | Échanger des messages entre le serveur et les joueurs |
| `input` | Actions de `input.toml` (clavier, souris, manette) de chaque joueur, visée, contextes, touches modifiables, vibrations |
| `audio` | Sons, musique, volumes des bus et mixages (`set_mix`) |
| `i18n`, `log` | Traductions, console |

Les ressources officielles (inventaire, quêtes, économie, survie…) ajoutent leurs propres modules, décrits sur la même page.

Un garde qui poursuit le joueur entré dans sa zone, avec la caméra derrière le joueur :

```lua
--!strict
function on_enter(self: EntityId, other: EntityId)
    camera.follow(other, { offset = { 0, 3, 6 }, smooth = 0.2 })
    nav.go_to(self, entity.get(other, "Transform3d").translation)
end

function on_arrive(self: EntityId, reached: boolean)
    if reached then physics.push(self, { 0, 4, 0 }) end
end
```

### Files d'attente, groupes et abris

Les PNJ s'évitent tout seuls. `crowd.*` leur donne en plus une conduite de groupe :

```lua
-- Une boutique avec une file d'attente
function on_start(self: EntityId)
    crowd.queue({ entity = self, serve_s = 4 })
end

function on_served(self: EntityId, client: EntityId)
    log.info("au suivant !", client)
end
```

`crowd.join` envoie des PNJ dans une file, `crowd.group` les fait marcher ensemble derrière le premier, `crowd.take_cover` les met à l'abri d'un adversaire et `crowd.leave` les libère.

### Serveur et joueurs

`net.to_server` envoie une demande au serveur, `net.send` répond à un joueur et `net.broadcast` prévient tout le monde. Le script qui a appelé `net.on` reçoit le message :

```lua
-- Côté serveur
function on_start(self: EntityId)
    net.on("ouvrir_coffre", "ouvrir")
end

function ouvrir(self: EntityId, data: any, player: EntityId?)
    -- Ne jamais croire le client : le serveur vérifie la distance, la clé, le prix…
    if player then net.send(player, "coffre_ouvert", { pieces = 20 }) end
end
```

`player` est donné par la connexion : un client ne peut pas se faire passer pour un autre. Un joueur peut envoyer 32 messages par tick ; le reste est ignoré. En solo, les mêmes scripts marchent sans rien changer.

### Changer de niveau

Chaque niveau est une scène du dossier `scenes/`. Un script passe de l'une à l'autre :

```lua
function on_enter(self: number, other: number)
    scene.load("niveau2", { other }) -- le héros continue, le reste change
end
```

`scene.restart()` recommence le niveau. Le changement se fait au tick suivant. Les entités de la liste gardent leurs composants et ce qui leur est attaché. En ligne, la scène est celle du serveur et ces deux fonctions répondent par une erreur.

Un bouton de menu peut le faire sans script : dans l'écran `.seui`, donne-lui l'action `scene:niveau2` ou `scene_restart`.

### Mettre le jeu en pause

Ajoute `"pause": true` à ton écran de pause : tant qu'il est ouvert, les scripts, les minuteries et la physique s'arrêtent. Il suffit ensuite de l'ouvrir :

```lua
function on_tick(self: number, dt: number)
    if input.just_pressed("pause") then ui.open("pause") end
end
```

Un bouton dont l'action est `back` reprend la partie. Pour un score ou des jauges, mets plutôt `"hud": true` : l'écran reste affiché et le joueur garde ses commandes. En ligne, un menu n'arrête jamais la partie.

## Types annotés

Annote les fonctions publiques (`function on_tick(self: EntityId, dt: number)`) et commence tes fichiers par `--!strict` : les erreurs de type sont signalées avant même de lancer le jeu, et l'IA comprend mieux ton code.

Pour écrire tes scripts dans VS Code, donne le fichier `assets/types/simpleengine.d.luau` du dépôt à l'extension Luau Language Server (réglage `luau-lsp.types.definitionFiles`) : elle proposera les fonctions du moteur avec leurs types. L'éditeur de SimpleEngine le fait sans réglage.

## Rechargement à chaud et erreurs

- Enregistre un `.luau` : il est rechargé immédiatement, sans redémarrer ni déconnecter les joueurs.
- Une erreur Luau s'affiche dans la **console** de l'éditeur et dans l'outil MCP `get_logs`, avec le **fichier et la ligne**.
- En multijoueur, `restart <ressource>` recharge les scripts d'une ressource sur le serveur et tous les clients.

## Mixer le son

La musique baisse déjà quand on joue un son sur le bus `voice`, et le son ne sature pas, quel que soit le nombre d'effets. Pour changer d'ambiance sonore selon l'état du jeu :

```lua
audio.set_mix("pause", 0.3)  -- game, menu, pause, cinematic, ou un mixage du projet
audio.set_mix(nil)           -- retour au mixage par défaut
```

Un projet ajoute ses bus et ses mixages dans `assets/audio/mixer.toml`, à la main ou en le demandant à l'IA (« ajoute un volume à part pour les pas ») :

```toml
version = 1

[[buses]]
name = "footsteps"
parent = "effects"   # suit aussi le volume des effets
volume = 0.6
```
