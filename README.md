<p align="center"><b>Français</b> · <a href="README.en.md">English</a></p>

<p align="center">
  <img src="assets/branding/png/reseaux/readme_banniere_1600x400.png" alt="SimpleEngine, le moteur de jeu pour tous" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ThomasGJack/SimpleEngine/releases/latest"><img alt="Dernière version" src="https://img.shields.io/github/v/release/ThomasGJack/SimpleEngine?include_prereleases&style=flat-square&color=f08a3c&label=version"></a>
  <a href="https://github.com/ThomasGJack/SimpleEngine/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/ThomasGJack/SimpleEngine/ci.yml?branch=main&style=flat-square&label=CI"></a>
  <a href="LICENSE"><img alt="Licence GPL v3 avec exception pour les jeux" src="https://img.shields.io/badge/licence-GPL%20v3%20%2B%20exception%20jeux-f08a3c?style=flat-square"></a>
  <a href="https://discord.gg/WWAdCtxHwz"><img alt="Discord" src="https://img.shields.io/badge/Discord-rejoindre-5865f2?style=flat-square&logo=discord&logoColor=white"></a>
  <a href="https://m8ven.ai/mcp/thomasgjack-simpleengine-us7ekd?s=readme"><img alt="Note M8ven" src="https://m8ven.ai/badge/mcp/thomasgjack-simpleengine-us7ekd?v=9ce350637e68650927a9087cc20dd58c"></a>
</p>

<p align="center">
  <a href="https://se.simplegames.fr"><b>Site officiel</b></a> ·
  <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Installer-SimpleEngine">Installer</a> ·
  <a href="https://github.com/ThomasGJack/SimpleEngine/wiki">Documentation</a> ·
  <a href="ROADMAP.md">Feuille de route</a> ·
  <a href="https://youtube.com/@JackLania">YouTube</a>
</p>

**SimpleEngine est un moteur de jeu 2D et 3D, libre et gratuit, écrit en Rust.** On y crée un jeu dans un éditeur, en scripts Luau, ou en décrivant ce que l'on veut à un assistant IA qui se sert des mêmes outils. Il s'adresse aux professionnels, aux amateurs et à ceux qui n'ont jamais ouvert un moteur de jeu.

**Vos jeux sont à vous.** Vous pouvez les vendre partout, sans rien nous reverser.

<p align="center">
  <img src="docs/wiki/images/course-desert.jpg" alt="Une course automobile dans le désert, au coucher du soleil" width="100%">
  <br><sub>Un jeu de course créé puis exporté avec SimpleEngine : menu, adversaires et partie en ligne compris.</sub>
</p>

> [!NOTE]
> Le projet est jeune et avance vite. La [version 0.2.2](https://github.com/ThomasGJack/SimpleEngine/releases/latest) à télécharger date du 25 décembre 2026 ; cette page décrit la branche `main`, qui peut avoir un peu d'avance et que tu peux [compiler toi-même](https://github.com/ThomasGJack/SimpleEngine/wiki/Compiler-depuis-les-sources). Les API et les formats peuvent encore changer.

## Ce qu'on peut faire avec

<table>
  <tr>
    <td width="50%" valign="top"><img src="docs/wiki/images/course-ile.webp" alt="Départ d'une course sur une île, avec huit voitures"><br><b>Partir d'un modèle.</b> Plateforme 2D, aventure 3D, arène multijoueur ou jeu de voiture : le projet est jouable dès sa création, et un <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Premiers-pas">tutoriel intégré</a> guide les débutants.</td>
    <td width="50%" valign="top"><img src="docs/images/editeur_reflexion_ia.jpg" alt="L'éditeur explique un script étape par étape"><br><b>Travailler avec une IA.</b> Plus de 700 outils <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/IA-et-MCP">MCP</a> lui permettent de construire une scène, d'écrire un script, de regarder le résultat et de jouer pour le tester. Elle est facultative.</td>
  </tr>
  <tr>
    <td valign="top"><img src="docs/wiki/images/foret-sylve.jpg" alt="Une forêt au feuillage dense"><br><b>Afficher de grands mondes.</b> Éclairage global en temps réel, géométrie virtualisée, lancer de rayons, météo, terrain et villes générés. <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Rendu-2D-et-3D">Voir le rendu</a>.</td>
    <td valign="top"><img src="docs/images/2d_donjon.jpg" alt="Un donjon en 2D éclairé par des torches"><br><b>Faire de la 2D.</b> Éditeur de pixel art, tuiles, lumières et ombres, ou personnages 2D dans un décor 3D.</td>
  </tr>
  <tr>
    <td valign="top"><img src="docs/wiki/images/destruction-mur-anime.webp" alt="Un mur de brique se brise et ses morceaux tombent"><br><b>Simuler des matières.</b> Le chêne, l'acier et le verre ont leur vrai poids et leur vraie résistance : ils flottent, glissent, sonnent et cassent en conséquence. <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Physique-et-matieres">Voir la physique</a>.</td>
    <td valign="top"><img src="docs/wiki/images/foule-1000.jpg" alt="Mille personnages différents"><br><b>Peupler et jouer en ligne.</b> Chaque personnage a son allure et son occupation. En ligne, le serveur décide de tout, le client prédit et lisse. Un script modifié est rechargé sans déconnecter personne. <a href="https://github.com/ThomasGJack/SimpleEngine/wiki/Multijoueur">Voir le multijoueur</a>.</td>
  </tr>
</table>

Et aussi : personnages et animation, PNJ qui voient, entendent et se souviennent, son en relief, interfaces traduites, cinématiques, mods, réalité virtuelle. Le [wiki](https://github.com/ThomasGJack/SimpleEngine/wiki) détaille chaque sujet avec ses limites.

## Démarrer

**Avec l'installeur.** Téléchargez la [dernière version](https://github.com/ThomasGJack/SimpleEngine/releases/latest) pour Windows ou Linux, puis suivez [la page d'installation](https://github.com/ThomasGJack/SimpleEngine/wiki/Installer-SimpleEngine).

**Depuis les sources**, pour tout ce que montre cette page. Il faut [Git](https://git-scm.com), [rustup](https://rustup.rs) et, sous Windows, les Visual Studio Build Tools (C++). Les paquets Linux sont listés [dans le wiki](https://github.com/ThomasGJack/SimpleEngine/wiki/Compiler-depuis-les-sources).

```bash
git clone https://github.com/ThomasGJack/SimpleEngine.git
cd SimpleEngine
cargo run --release -p editor
```

<p align="center"><img src="docs/wiki/images/editeur-projet.jpg" alt="L'éditeur ouvert sur le modèle de jeu de plateforme" width="100%"></p>

L'écran d'accueil propose le tutoriel et les modèles de jeu. Pour confier le travail à un assistant IA, suivez [Connecter une IA](https://github.com/ThomasGJack/SimpleEngine/wiki/Connecter-une-IA).

Un premier script tient en quelques lignes :

```lua
--!strict
-- Une porte qui s'ouvre quand on approche.
function on_enter(self: number)
    entity.patch(self, "Transform3d", { translation = entity.get(self, "Data").open })
end
```

## Mesures

| Ce qui est mesuré | Résultat | Conditions |
|---|---|---|
| 1000 joueurs simulés sur un serveur | 3,97 ms par tick (50 ms disponibles), 4 Ko/s par joueur | robots répartis dans un monde 2D, [`load.rs`](crates/server/tests/load.rs) |
| Un million d'arbres | 72 images/s | puce intégrée Radeon 780M, 1280 × 720, [`forest.rs`](crates/render/examples/forest.rs) |
| 1000 personnages tous différents | 116 images/s | Radeon 780M, 1920 × 1080, [`crowd.rs`](crates/client/examples/crowd.rs) |
| 1000 lumières avec ombres | 230 images/s | GeForce RTX 5070 Ti, 1920 × 1080, [`myriade.rs`](crates/render/examples/myriade.rs) |
| 20 000 corps physiques, dont 5000 en mouvement | 9,33 ms par tick | Ryzen 7 9800X3D, [`banc_physique.rs`](crates/physics/examples/banc_physique.rs) |

La page [Performances](https://github.com/ThomasGJack/SimpleEngine/wiki/Performances) donne les autres chiffres, y compris les moins bons, et explique comment les refaire chez soi.

## Sous le capot

```mermaid
flowchart LR
    ED["Éditeur"] --> CMD["Commandes"]
    IA["Assistant IA"] -- MCP --> CMD
    CMD --> ECS[("Monde du jeu<br/>bevy_ecs")]
    LU["Scripts Luau"] --> CMD
    ECS --> RENDER["Rendu<br/>wgpu"]
    ECS <--> SRV["Serveur autoritaire<br/>20 Hz"]
    SRV --> DB[("PostgreSQL")]
```

L'éditeur, l'IA et les scripts passent par les mêmes commandes ; ce que font l'éditeur et l'IA s'annule avec Ctrl+Z. L'état du jeu vit dans l'ECS, jamais dans les scripts : on peut donc les recharger à tout moment. Les projets sont en JSON et en TOML lisibles, qui se comparent bien dans Git. Pour aller plus loin : [Architecture](https://github.com/ThomasGJack/SimpleEngine/wiki/Architecture), [Technologies](https://github.com/ThomasGJack/SimpleEngine/wiki/Technologies), [`INDEX.md`](INDEX.md) pour se repérer dans le code et [`docs/decisions.md`](docs/decisions.md) pour les choix techniques.

## Feuille de route

La version 0.2, pensée pour les débutants, est sortie. La **feuille de route 3** a commencé le 25 décembre 2026. Son but : le réalisme à la portée d'un débutant, dans un moteur fidèle (comparé à des mesures et des vidéos réelles, avec l'écart écrit), presque gratuit en images par seconde, et juste du premier coup, sans réglage. Elle avance par vagues : A, mesurer et partager le temps de calcul ; B, les bases du réalisme (lumière, corps, liquides, voiture, marche, matières) ; C, ce qui s'appuie dessus ; D, nature, gestes et machines ; E, une petite IA qui apprend du calcul exact ; et, à tout moment, des aides pour les débutants.

En cours : la vague A (tableau de fidélité, une seule porte vers l'ECS et sa mesure, simulation à détail variable, dix essais de physique de référence) et les écrans de chargement. Rien de cela n'est encore dans une version. Une étape n'est cochée que lorsque son critère mesurable est rempli. Tout est dans [`ROADMAP.md`](ROADMAP.md), et les nouveautés dans le [journal des versions](CHANGELOG.md).

## Participer

Il n'est pas nécessaire de savoir coder pour aider. Essayer l'installeur sur sa machine, relire une page, traduire ou raconter ce qui a bloqué est déjà précieux.

- Choisir une [tâche facile](https://github.com/ThomasGJack/SimpleEngine/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22), avec ou [sans code](https://github.com/ThomasGJack/SimpleEngine/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22sans%20code%22)
- Lire le [guide de contribution](CONTRIBUTING.md), écrit pour une première fois
- [Signaler un bug ou proposer une idée](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose)
- Poser une question sur [Discord](https://discord.gg/WWAdCtxHwz)

Une faille de sécurité se signale [en privé](SECURITY.md). Le projet suit un [code de conduite](CODE_OF_CONDUCT.md).

## Licence

SimpleEngine est un logiciel libre, sous licence [GNU GPL v3](LICENSE) avec une [exception pour les jeux](EXCEPTION-JEUX.md).

- **Vos jeux** restent votre propriété. Vous les vendez sur toutes les plateformes, sans redevance et sans publier leur code. Leurs crédits portent la mention « Fait avec SimpleEngine » et la ligne indiquée dans [`EXCEPTION-JEUX.md`](EXCEPTION-JEUX.md).
- **Le moteur** peut être étudié, modifié et redistribué. Une version modifiée que l'on distribue publie ses modifications sous la même licence, et porte [un autre nom](TRADEMARK.md).

Ce résumé n'a pas de valeur juridique, seuls les textes liés font foi. Les éléments de tiers gardent leur licence, dont la police Manrope (OFL) et les [mesures KEMAR](crates/audio/data/LISEZMOI.md) de Bill Gardner et Keith Martin, MIT Media Lab.

<p align="center"><sub>Un projet <a href="https://simplegames.fr">SimpleGames</a></sub></p>
