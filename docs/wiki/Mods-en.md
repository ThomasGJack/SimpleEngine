# Mods (Greffe)

A game made with SimpleEngine can accept **mods** if its creator wants it. Mods are **off by default**: the game creator chooses what is moddable, the player chooses what to install, and in multiplayer the server enforces its own mods. *Version française : [Mods](Mods).*

## For the game creator

1. Open what is moddable in the `[mods]` section of the `.seproj` (the editor's "Mods" panel or the MCP tool `mod_set_moddable`):

```toml
[mods]
enabled = true
components = ["Name", "Sprite", "Transform"]   # components a mod may add or change
data = ["donnees/*.json"]                      # patchable data
replaceable = ["voitures/*.png"]               # replaceable assets
hooks = ["on_vehicle_spawn"]                   # open Luau hooks
permissions = ["entities", "ui"]               # API tables granted to mod scripts
total_conversion = false                       # total conversions refused by default
```

2. The build exports a **mod kit** (`game/modkit/`: open data and assets, component schemas, hook list, generated docs) that the editor opens with `--modkit`.

## For modders

A mod is a folder or a `.semod` archive:

```
author.my_mod/
  mod.toml            # id, name, version (semver), license, compatibility, dependencies, permissions
  assets/             # adds or replaces files (replaceable ones only)
  patches/            # donnees/vehicules.json.patch (JSON Merge Patch) or .jsonpatch (JSON Patch)
  server/ client/ shared/   # Luau scripts
  i18n/fr.json, i18n/en.json
```

- **Patches**: JSON Merge Patch; arrays of objects are merged by `id` (`"_remove": true` removes an item).
- **Scripts**: Luau sandbox; `export(name, fn)` / `exports["author.mod"].name()` between mods, `events.on/emit` (namespace = mod id), `hooks.on("on_vehicle_spawn", fn)`, `mod.set/get` for data (stored in the ECS under `<id>:Name`). Touching an API table that was not granted stops the mod; 3 crashes disable it.
- **Load order**: dependencies only. Two unrelated mods changing the same key block the launch with a message naming both.

### With AI (MCP)

| Tool | Purpose |
|---|---|
| `mod_create` | Creates the skeleton (`donnees` data, `script` or `asset`) |
| `mod_check` | Manifest, compatibility, permissions, dependency graph, applying it on the game |
| `mod_test` | Runs the server scripts headless: errors, crashes, created entities, ms per tick |
| `mod_translate` | Lists keys to translate, then writes the texts translated by the AI |
| `mod_publish` | Signs (the author's key stays outside the mod), publishes to the depot, creates a modpack and its short code |

## For players

- `client --mods FOLDER` or the `mods/` folder next to the game; `--no-mods` to play without.
- **Profiles**: `--profile NAME` keeps a separate set of mods (`profils/<name>/mods/` in the player's data).
- **Modpacks**: `--depot FOLDER --modpack CODE` installs every mod of a modpack from its short code (8 characters; dashes and lower case accepted).
- **Updates**: `--mods-update` updates the profile's mods and prints the changelog.
- **Safe mode**: if a launch with mods crashes, the next one starts without mods.

## Multiplayer

The server enforces its mods (`[mods]` section of the `.seserver`): players see "moddé" (modded) or "vanilla" and the download size, the client downloads the mods by hash (`--mods-url`), and the server refuses a missing, modified or killed mod with a message naming it. By default only signed mods are accepted; optional client mods go through a whitelist, and none are allowed in ranked games.

## The se.simplegames.fr portal

The portal publishes mods after an automatic analysis and a **human review**. It has modder profiles, comments, ratings, bug tracking, badges and game jams. A mod reported three times goes back to review; adult content is hidden by default. SimpleEngine takes **no commission**; a mod can be paid only if the game creator allows it. In game: `client --portal URL --install author.mod`.

## Native mods (DLL)

A mod may ship a native library (`[native]` section of `mod.toml`). This code is **outside the sandbox**: it is installed by hand only, the game asks the player before loading it (and asks again if the mod changes), and servers with anti-cheat refuse it.

## In-game browser and Steam Workshop

The main menu has a **Mods** button: browse the depot (`--depot`) or the portal (`--portal`), filter by tag, sort, and install or uninstall in one click (applies on next launch). Mods you subscribe to on the **Steam Workshop** are installed at startup into the active profile if they are signed. To publish: `client --project game.seproj --workshop-publish my_mod.semod`.
