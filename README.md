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

SimpleEngine est un **logiciel libre et gratuit**, sur le modèle de Blender : licence [GNU GPL v3](LICENSE) avec l'[exception « Jeux libres »](EXCEPTION-JEUX.md). En une phrase : **le moteur appartient à la communauté, tes jeux t'appartiennent.**

En clair (ce résumé n'a pas de valeur juridique, seuls [`LICENSE`](LICENSE) et [`EXCEPTION-JEUX.md`](EXCEPTION-JEUX.md) font foi) :

- ✅ Tu peux créer des jeux et des mini-jeux avec SimpleEngine et **les vendre**, sur toutes les plateformes (Steam et consoles compris), de toutes les façons (achat, abonnement, achats en jeu, pub…), **sans redevance, sans royalties, sans rien à payer**. Que tu sois pro, amateur ou débutant.
- ✅ Le code de ton jeu et tes contenus (scènes, scripts, assets, histoire…) t'appartiennent : tu n'as pas à les publier.
- ✅ Tu peux lire, modifier et améliorer le moteur, le partager, en faire un fork, proposer des issues et des pull requests.
- 🔁 Le moteur reste libre pour toujours : si tu distribues une version modifiée du moteur (seule ou dans ton jeu), tu publies le code source de **tes modifications du moteur** sous la même licence. Ton jeu, lui, reste fermé si tu veux.
- 🔀 Les forks du moteur sont permis, mais ils gardent la mention « Basé sur SimpleEngine » et prennent un autre nom : le nom et le logo SimpleEngine sont réservés au projet officiel ([`TRADEMARK.md`](TRADEMARK.md)).
- 📝 Dans un jeu : mettre dans les crédits ou un fichier de licences « Fait avec SimpleEngine », la ligne `Required Notice:` d'[`EXCEPTION-JEUX.md`](EXCEPTION-JEUX.md) et le lien vers le code source du moteur.

Les éléments de tiers inclus dans le dépôt gardent leur propre licence (par exemple la police Manrope, sous licence OFL : [`assets/fonts/OFL.txt`](assets/fonts/OFL.txt)), tout comme les dépendances Rust.
