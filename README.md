# SimpleEngine

Moteur de jeu vidéo de **SimpleGames**, écrit en Rust, pensé pour être piloté par une IA (via MCP) et pour des jeux **multijoueur massifs** (cible : 1000 joueurs par serveur), en 2D et en 3D.
Genres visés : rythme lent — MMO, survie, RP, simulation de vie.

> Le projet est en développement actif. Les APIs et les formats de fichiers peuvent encore changer.

## Démarrer

Pré-requis : [`rustup`](https://rustup.rs) (Rust stable). Sous Windows, il faut aussi Visual Studio Build Tools (C++), nécessaires pour compiler Luau via `mlua`.

```
cargo build
cargo run -p editor                  # éditeur
cargo run -p client                  # runtime du jeu
cargo run -p server -- --headless    # serveur sans fenêtre
cargo test
```

## Se repérer dans le code

- [`INDEX.md`](INDEX.md) : où se trouve chaque crate, module et fonction importante.
- [`ROADMAP.md`](ROADMAP.md) : les phases du projet et leur critère de validation.
- [`docs/decisions.md`](docs/decisions.md) : les décisions techniques validées.
- [`CLAUDE.md`](CLAUDE.md) : les règles d'architecture (état dans l'ECS, système de commandes, serveur autoritaire…).

## Contribuer

Les issues (bugs, idées, questions) et les pull requests sont les bienvenues. Lis [`CONTRIBUTING.md`](CONTRIBUTING.md) avant de proposer une PR.

## Licence

SimpleEngine est **gratuit** et distribué sous la licence **[PolyForm Noncommercial 1.0.0](LICENSE.md)**.

En clair (ce résumé n'a pas de valeur juridique, seul le texte de [`LICENSE.md`](LICENSE.md) fait foi) :

- ✅ Tu peux lire le code, le télécharger, le compiler, l'utiliser et le modifier **pour un usage non commercial** : apprendre, tester, faire des projets personnels, contribuer au moteur.
- ✅ Tu peux partager le moteur (modifié ou non) gratuitement, à condition de joindre la licence et la ligne `Required Notice:` qui se trouve en haut de `LICENSE.md`.
- ❌ Tu ne peux **pas** le vendre, le revendre, le louer, ni t'en servir dans un produit ou un service commercial (y compris un jeu vendu ou monétisé), sans l'accord écrit du propriétaire.
- 📩 Pour un usage commercial, ouvre une issue pour en discuter.

Ce n'est donc pas une licence « open source » au sens de l'OSI : le code est public et ouvert aux contributions, mais l'usage commercial est réservé.

Les éléments de tiers inclus dans le dépôt gardent leur propre licence (par exemple la police Manrope, sous licence OFL : [`assets/fonts/OFL.txt`](assets/fonts/OFL.txt)), tout comme les dépendances Rust.
