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

## L'API

| Module | Fonctions | Rôle |
|---|---|---|
| `entity` | `get(id, "Composant")`, `set(id, "Composant", valeur)`, `remove`, `create({...})`, `delete`, `exists` | Lire et écrire les composants (chaque écriture est une commande annulable) |
| `entity` (objets attachés) | `attach(enfant, parent, local?)`, `detach(enfant)`, `parent(id)`, `children(id)` | Faire suivre un objet par un autre : une roue suit sa voiture |
| `world` | `query("Composant", ...)`, `tick()` | Parcourir les entités qui ont certains composants |
| `input` | `pressed(action, joueur?)`, `just_pressed`, `just_released`, `value`, `axis(négatif, positif, joueur?)`, `motion(négatif, positif, joueur?)`, `set_context(nom, joueur?)`, `players()`, `set_players(n)`, `rumble(fort, léger, secondes, joueur?)`, `rebind(action)`, `key_down(touche)` | Lire les actions définies dans `input.toml` (clavier, souris, manette) |
| `audio` | `play(bus, son)`, `music(piste)`, `set_volume(bus, v)`, `set_mix(mixage, fondu)` | Sons, musique et mixage (bus `music`, `effects`, `ui`, `voice`, `ambience`, `radio`, ou les vôtres) |
| `i18n` | `t(clé, {arguments})`, `set_language(code)` | Textes traduits (fichiers JSON par langue) |
| `log` | `info`, `warn`, `error` | Écrire dans la console (avec fichier et ligne) |

Les ressources officielles (inventaire, quêtes, économie, survie…) ajoutent leurs propres fonctions : voir le dossier `assets/resources/` du dépôt.

## Types annotés

Annote les fonctions publiques (`function on_tick(self: number, dt: number)`) et commence tes fichiers par `--!strict` : les erreurs de type sont signalées avant même de lancer le jeu, et l'IA comprend mieux ton code.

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
