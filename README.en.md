<p align="center"><a href="README.md">Français</a> · <b>English</b></p>

<p align="center">
  <a href="https://se.simplegames.fr"><img src="docs/images/vitrine/banniere-en.jpg" alt="SimpleEngine, the game engine for everyone" width="100%"></a>
</p>

<p align="center">
  <a href="https://github.com/ThomasGJack/SimpleEngine/releases/latest"><img src="docs/images/vitrine/bouton-telecharger-en.png" height="44" alt="Download"></a>
  <a href="https://github.com/ThomasGJack/SimpleEngine/wiki"><img src="docs/images/vitrine/bouton-documentation.png" height="44" alt="Documentation"></a>
  <a href="https://se.simplegames.fr/en/"><img src="docs/images/vitrine/bouton-site-en.png" height="44" alt="Website"></a>
  <a href="https://discord.gg/WWAdCtxHwz"><img src="docs/images/vitrine/bouton-discord.png" height="44" alt="Discord"></a>
</p>

**SimpleEngine is a free, open source 2D and 3D game engine written in Rust.** You can build a game in a visual editor, with Luau scripts, or by telling an AI assistant what you want and letting it use the same tools. It is meant for professionals, hobbyists, and people who have never opened a game engine before.

**Your games are yours.** Sell them anywhere, and owe us nothing.

<p align="center">
  <a href="https://github.com/ThomasGJack/SimpleEngine/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ThomasGJack/SimpleEngine?include_prereleases&style=flat-square&color=f08a3c&label=release"></a>
  <a href="https://github.com/ThomasGJack/SimpleEngine/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/ThomasGJack/SimpleEngine/ci.yml?branch=main&style=flat-square&label=CI"></a>
  <a href="LICENSE"><img alt="GPL v3 license with the Free games exception" src="https://img.shields.io/badge/license-GPL%20v3%20%2B%20games%20exception-f08a3c?style=flat-square"></a>
  <a href="https://m8ven.ai/mcp/thomasgjack-simpleengine-us7ekd?s=readme"><img alt="M8ven Score" src="https://m8ven.ai/badge/mcp/thomasgjack-simpleengine-us7ekd?v=9ce350637e68650927a9087cc20dd58c"></a>
</p>

> [!NOTE]
> The project is young and moving fast. [Version 0.2.2](https://github.com/ThomasGJack/SimpleEngine/releases/latest), the one you can download, dates from December 25, 2026. This page describes the `main` branch, which may be slightly ahead and which you can [build yourself](https://github.com/ThomasGJack/SimpleEngine/wiki/Compiler-depuis-les-sources). APIs and file formats may still change.

> [!IMPORTANT]
> SimpleEngine is developed in French. For now, the editor, the roadmap, almost all of the wiki and the other documents linked from this page are only available in French. Names in the code are in English, and questions, issues and pull requests in English are welcome.

## What you can do with it

<table>
  <tr>
    <td width="50%" valign="top"><img src="docs/images/vitrine/modeles.jpg" alt="Start of a race in a mountain setting" width="100%"><br><b>Start from a template.</b> 2D platformer, 3D adventure, multiplayer arena or car game: the project is playable as soon as you create it, and a <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Premiers-pas">built-in tutorial</a> guides beginners.</td>
    <td width="50%" valign="top"><img src="docs/images/vitrine/ia.jpg" alt="The editor explaining a script step by step" width="100%"><br><b>Work with an AI.</b> More than 700 <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/IA-et-MCP">MCP</a> tools let it build a scene, write a script, look at the result and play the game to test it. Using one is optional.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><img src="docs/images/vitrine/lac.webp" alt="A village by a mountain lake at sunset" width="100%"><br><b>Render large worlds.</b> Dynamic global illumination, virtualized geometry, ray tracing, weather, and generated terrain and cities. <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Rendu-2D-et-3D">More about rendering</a>.</td>
    <td width="50%" valign="top"><img src="docs/images/vitrine/jeux-2d.jpg" alt="A pixel art snowball fight" width="100%"><br><b>Make 2D games.</b> Pixel art editor, tiles, lights and shadows, or 2D characters in a 3D setting. Shown here: a small online game made with the engine.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><img src="docs/images/vitrine/voiture.webp" alt="A muddy estate car driving on a dirt track" width="100%"><br><b>Drive.</b> Tyres, suspension, engine and bodywork are computed part by part. The car gets dirty, bends and breaks down. <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Voitures-realistes">More about cars</a>.</td>
    <td width="50%" valign="top"><img src="docs/images/vitrine/matieres.jpg" alt="A curtain catching fire after a short circuit" width="100%"><br><b>Simulate real materials.</b> Oak, steel and glass have their true weight and strength. An overloaded wire heats up, melts and sets the curtain on fire. <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Physique-et-matieres">More about physics</a>.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><img src="docs/images/vitrine/en-ligne.jpg" alt="Players in a busy town" width="100%"><br><b>Play online.</b> The server decides everything while the client predicts and smooths. Edited scripts hot reload without disconnecting anyone. <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Multijoueur">More about multiplayer</a>.</td>
    <td width="50%" valign="top"><img src="docs/images/vitrine/editeur.jpg" alt="The editor with a platformer open" width="100%"><br><b>Do it all in the editor.</b> A simple mode to get started, a full mode for the rest, and Ctrl+Z everywhere. <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Editeur">Discover the editor</a>.</td>
  </tr>
</table>

There is also character animation, NPCs that see, hear and remember, spatial audio, translated interfaces, cutscenes, mods and virtual reality. The [wiki](https://github.com/ThomasGJack/SimpleEngine/wiki) covers each topic, including its limits.

## Getting started

**With the installer.** Download the [latest release](https://github.com/ThomasGJack/SimpleEngine/releases/latest) for Windows or Linux, then follow the [installation page](https://github.com/ThomasGJack/SimpleEngine/wiki/Installer-SimpleEngine).

**Build from source** to get everything shown on this page. You need [Git](https://git-scm.com), [rustup](https://rustup.rs) and, on Windows, the Visual Studio Build Tools (C++). The Linux packages are listed [in the wiki](https://github.com/ThomasGJack/SimpleEngine/wiki/Compiler-depuis-les-sources).

```bash
git clone https://github.com/ThomasGJack/SimpleEngine.git
cd SimpleEngine
cargo run --release -p editor
```

The welcome screen offers the tutorial and the game templates. To hand the work to an AI assistant, see [Connecting an AI](https://github.com/ThomasGJack/SimpleEngine/wiki/Connecter-une-IA).

A first script takes only a few lines:

```lua
--!strict
-- A door that opens when someone comes near.
function on_enter(self: number)
    entity.patch(self, "Transform3d", { translation = entity.get(self, "Data").open })
end
```

## Benchmarks

| What is measured | Result | Conditions |
|---|---|---|
| 1,000 simulated players on one server | 3.97 ms per tick (50 ms available), 4 kB/s per player | bots spread across a 2D world, [`load.rs`](crates/server/tests/load.rs) |
| One million trees | 72 FPS | Radeon 780M integrated graphics, 1280 × 720, [`forest.rs`](crates/render/examples/forest.rs) |
| 1,000 characters, all different | 116 FPS | Radeon 780M, 1920 × 1080, [`crowd.rs`](crates/client/examples/crowd.rs) |
| 1,000 lights with shadows | 230 FPS | GeForce RTX 5070 Ti, 1920 × 1080, [`myriade.rs`](crates/render/examples/myriade.rs) |
| 20,000 physics bodies, 5,000 of them moving | 9.33 ms per tick | Ryzen 7 9800X3D, [`banc_physique.rs`](crates/physics/examples/banc_physique.rs) |

The [Performance page](https://github.com/ThomasGJack/SimpleEngine/wiki/Performances) has the other figures, including the less flattering ones, and explains how to reproduce them on your own machine.

## Under the hood

```mermaid
flowchart LR
    ED["Editor"] --> CMD["Commands"]
    IA["AI assistant"] -- MCP --> CMD
    CMD --> ECS[("Game world<br/>se_ecs")]
    LU["Luau scripts"] --> CMD
    ECS --> RENDER["Rendering<br/>wgpu"]
    ECS <--> SRV["Authoritative server<br/>20 Hz"]
    SRV --> DB[("PostgreSQL")]
```

The editor, the AI and the scripts all go through the same commands, and anything done by the editor or the AI can be undone with Ctrl+Z. Game state lives in the ECS, never in scripts, so scripts can be reloaded at any time. Projects are stored as readable JSON and TOML that diff well in Git. To go further, see [Architecture](https://github.com/ThomasGJack/SimpleEngine/wiki/Architecture), [Technologies](https://github.com/ThomasGJack/SimpleEngine/wiki/Technologies), [`INDEX.md`](INDEX.md) to find your way around the code, and [`docs/decisions.md`](docs/decisions.md) for the technical choices.

## Roadmap

The goal of the current roadmap is realism within a beginner's reach: every system is compared with real measurements, has to cost as few frames per second as possible, and must be right the first time, with no tuning. A step is only ticked once its measurable criterion is met.

<!-- avancement -->
| Stage | Done | In progress | Next |
|---|:-:|:-:|:-:|
| A. Measure and share the time budget | 2 | 2 | 0 |
| B. Foundations of realism | 3 | 4 | 0 |
| C. Materials, weather and cars | 3 | 7 | 0 |
| D. Nature, gestures and machines | 0 | 0 | 15 |
| E. A small AI that lightens the work | 0 | 0 | 1 |
| Help for beginners | 1 | 0 | 5 |
| F. Creating as a team (0.3) | 0 | 0 | 5 |
<!-- /avancement -->

"In progress" includes work that is written but still needs a measurement or a trial. Each phase has a card with what is left to do on the [roadmap board](https://github.com/users/ThomasGJack/projects/2) (in French). Details are in [`ROADMAP.md`](ROADMAP.md) (in French), and new features in the [changelog](CHANGELOG.md).

## Contribute

You don't need to know how to code to help. Trying the installer on your machine, proofreading a page, translating, or telling us where you got stuck is already valuable.

- Pick a [good first issue](https://github.com/ThomasGJack/SimpleEngine/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22), some of which need [no coding](https://github.com/ThomasGJack/SimpleEngine/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22sans%20code%22)
- Read the [contribution guide](CONTRIBUTING.md), written with first-time contributors in mind
- [Report a bug or suggest an idea](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose)
- Ask a question on [Discord](https://discord.gg/WWAdCtxHwz)

Please report security vulnerabilities [privately](SECURITY.md). The project follows a [code of conduct](CODE_OF_CONDUCT.md).

## License

SimpleEngine is free software under the [GNU GPL v3](LICENSE), with the ["Free games" exception](EXCEPTION-JEUX.md) (in French).

- **Your games** remain your property. You can sell them on any platform, with no royalties and without publishing their code. Their credits state that they are "Made with SimpleEngine" and include the notice given in [`EXCEPTION-JEUX.md`](EXCEPTION-JEUX.md).
- **The engine** can be studied, modified and redistributed. If you distribute a modified version, you must publish your changes under the same license and give it [a different name](TRADEMARK.md).

This summary has no legal value; only the linked texts are binding. Third-party material keeps its own license, including the Manrope font (OFL) and the [KEMAR measurements](crates/audio/data/LISEZMOI.md) by Bill Gardner and Keith Martin, MIT Media Lab.

<p align="center"><sub>A <a href="https://simplegames.fr">SimpleGames</a> project · <a href="https://youtube.com/@JackLania">YouTube</a></sub></p>
