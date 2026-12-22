# Mods

This page shows how to open your game to mods, write one and install one. A **mod** is an addition made by a player: a car, a translation, a rule. *Version française : [Mods](Mods).*

Mods are off by default. The creator decides what can change, players decide what they install and, online, the server enforces its own mods.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/navigateur_mods.jpg" alt="In-game Mods screen: list, sorting, Install and Uninstall buttons" width="760"></p>

## Open your game to mods

In the editor, the **Mods** tab lets you tick what can be changed. An AI does the same with `mod_set_moddable`. The result is stored in the `.seproj`:

```toml
[mods]
enabled = true
components = ["Name", "Sprite", "Transform"]   # components a mod may add or change
data = ["donnees/*.json"]                      # data a mod may patch
replaceable = ["voitures/*.png"]               # images, sounds or models it may replace
hooks = ["on_vehicle_spawn"]                   # moments when a mod script may act
permissions = ["entities", "ui", "hooks"]      # parts of the API granted to scripts
total_conversion = false                       # a mod may not replace the whole game
```

Available permissions: `entities`, `ui`, `audio`, `input`, `render`, `net_events`, `db`, `hooks`, `exports`. Purely visual mods need none of them.

The build adds a **mod kit** to the game, in `game/modkit/`. It only holds what you opened, with its documentation. Modders open it like this:

```bash
cargo run --release -p editor -- --modkit path/to/game/modkit
```

## Write a mod

A mod is a folder, or a `.semod` archive:

```
alex.yellow-taxi/
  mod.toml                    mod manifest
  assets/                     added or replaced files
  patches/                    data changes
    donnees/vehicules.json.patch
  server/  client/  shared/   Luau scripts
  i18n/en.json                translatable texts
```

The identifier is `author.name`, using lowercase letters, digits and hyphens. A minimal manifest:

```toml
version = 1
id = "alex.yellow-taxi"
name = "Yellow taxi"
mod_version = "1.0.0"
license = "CC-BY-4.0"

[compat]
game = "my-town"           # game identifier, given by the mod kit
game_version = ">=0.1"

[dependencies]
"lib.common-ui" = "^2.0"   # optional

[permissions]
requests = ["entities"]
```

**Change data.** A `.patch` file uses JSON Merge Patch: it only holds what changes. Objects in a list are matched by `id`, and `"_remove": true` removes one. JSON Patch is accepted too, with the `.jsonpatch` extension.

**Add a script.** It runs in a sandbox, with no access to files or the Internet. It can:

- act at a moment opened by the game: `hooks.on("on_vehicle_spawn", fn)`;
- keep a value on an object: `mod.set(e, "Turbo", v)` and `mod.get(e, "Turbo")`;
- offer a function to other mods: `export("name", fn)`, called with `exports["alex.yellow-taxi"].name()`.

A script that uses a permission it was not granted is stopped at once. After three crashes, the mod is disabled.

**Load order.** It follows dependencies. If two unrelated mods change the same value, the game does not start and names both.

### With an AI

"Create a mod that adds a yellow taxi, then check it" is enough.

| Tool | Purpose |
|---|---|
| `mod_create` | creates the folder and the manifest |
| `mod_check` | checks the manifest, compatibility, permissions and conflicts |
| `mod_test` | runs the server scripts without a window and times them |
| `mod_translate` | lists the texts to translate, then writes the translation |
| `mod_publish` | signs the mod and adds it to the project depot; can create a modpack |

Signing uses a key created on the first call and kept outside the mod. Back it up: it proves that later versions come from you.

## Install mods

Put mods in a `mods/` folder next to the game, or use the **Mods** button in the main menu. Changes apply on the next launch. If the game crashes with mods, the following launch runs without them.

| Game option | Effect |
|---|---|
| `--mods FOLDER` | uses another folder |
| `--no-mods` | plays without mods |
| `--profile NAME` | keeps a separate set of mods |
| `--depot FOLDER --modpack CODE` | installs a set from its 8-character code |
| `--depot FOLDER --mods-update` | updates the profile's mods and shows what changed |
| `--portal URL --install author.mod` | installs from an online portal |

A **depot** is a plain folder of mods to share. A **modpack** is a list of mods with their exact versions.

## Multiplayer

The server picks its mods in its `.seserver`:

```toml
[mods]
dir = "mods"            # mods folder, next to the .seserver
verified_only = true    # signed mods only (default)
ranked = false          # true: no personal mods accepted
```

The game downloads them before joining, with `--mods-url`, and checks their hash. They use the TCP port with the same number as the game's UDP port: open both. A player with a missing or modified mod is refused, with a message naming it. `client_whitelist` allows specific personal mods.

## Share online

**Portal.** The `se_portal` program hosts mods with profiles, ratings, comments and bug tracking. Every upload is analysed, then reviewed by a person before it is published. SimpleEngine takes no commission, and a mod can only be paid if the game's creator agrees. The portal is planned at se.simplegames.fr; until then, use a shared folder or your own portal.

**Steam Workshop.** A game built with Steam installs, at startup, the signed mods the player is subscribed to. To publish:

```bash
client --project game.seproj --workshop-publish my-mod.semod
```

## Native mods

A mod may ship a compiled library (`[native]` section). It runs outside the script sandbox, with the same rights as the game on your computer.

> [!WARNING]
> Only install a native mod if you know its author. It has to be copied by hand, and the game asks for your consent, again after every change. Servers with anti-cheat refuse it.

**Next (in French):** [Luau scripts](Scripts-Luau) · [Multiplayer](Multijoueur) · [Publish and sell your game](Publier-et-vendre-son-jeu)
