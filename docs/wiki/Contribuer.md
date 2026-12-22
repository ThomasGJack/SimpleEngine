# Contribuer

Bienvenue ! SimpleEngine est un projet jeune, et une aide d'une demi-heure s'y voit tout de suite. Cette page t'aide à trouver quelque chose à ta mesure, que tu saches programmer ou non.

## Choisir une tâche

| Tu veux… | Commence ici |
|---|---|
| Aider sans programmer : essayer l'installeur, mesurer le moteur sur ta carte graphique, traduire, relire une page | [Tâches sans code](https://github.com/ThomasGJack/SimpleEngine/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22sans%20code%22) |
| Écrire un peu de code | [Bonnes premières tâches](https://github.com/ThomasGJack/SimpleEngine/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22) |
| Signaler un bug, proposer une idée, poser une question | [Ouvrir une issue](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose) : un formulaire te guide |
| Montrer ton jeu ou discuter | [Discord](https://discord.gg/WWAdCtxHwz) |

Une *issue* est une fiche de travail sur GitHub. Quand tu en choisis une, écris un commentaire pour dire que tu t'en occupes, sans attendre de réponse. Si tu changes d'avis, dis-le simplement : quelqu'un d'autre la reprendra.

*English speakers are welcome: issues and pull requests can be written in English.*

> [!WARNING]
> Une faille de sécurité ne se publie pas dans une issue. Signale-la [en privé](https://github.com/ThomasGJack/SimpleEngine/security/advisories/new).

## Corriger une page ou une traduction

Un navigateur suffit, il n'y a rien à installer.

1. Ouvre le fichier sur GitHub. Les pages de ce wiki sont dans [`docs/wiki/`](https://github.com/ThomasGJack/SimpleEngine/tree/main/docs/wiki).
2. Clique sur le crayon, en haut à droite. GitHub crée ta copie du projet.
3. Fais ta modification et regarde le résultat dans l'onglet **Preview**.
4. Clique sur **Commit changes**, puis sur **Create pull request**.

Une *pull request* est une proposition de modification. Tant qu'elle n'est pas acceptée, rien ne change dans le projet : tu ne peux donc rien casser.

La page [API Luau](API-Luau) est produite par le moteur. Pour corriger un de ses textes, modifie sa description dans le code, ou signale l'erreur dans une issue.

## Modifier le code

Installe les outils comme indiqué dans [Compiler depuis les sources](Compiler-depuis-les-sources), crée une branche et lance l'éditeur avec `cargo run -p editor`.

Pour trouver ton chemin, cherche un mot de ta tâche dans [`INDEX.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/INDEX.md) : ce fichier dit où se trouve chaque partie du moteur. La page [Architecture](Architecture) donne la vue d'ensemble.

Avant d'envoyer, vérifie seulement la partie que tu as modifiée. Pour le dossier `crates/i18n`, par exemple :

```bash
cargo fmt --all
cargo clippy -p se_i18n --all-targets -- -D warnings
cargo test -p se_i18n
```

GitHub fait la vérification complète à ta place.

Quelques habitudes du projet :

- les commentaires, la documentation et les messages de commit sont en français, les noms dans le code en anglais ;
- une erreur dit ce qui manque et ce qui existe ;
- le code n'utilise ni `unwrap()` ni `expect()` en dehors des tests ;
- une nouvelle bibliothèque se justifie dans la pull request ;
- un module ou une fonction publique ajoutés sont inscrits dans `INDEX.md`, et chaque changement dans la section « Non publié » de `CHANGELOG.md`.

Pour un changement important, ouvre d'abord une issue. En discuter avant évite de coder quelque chose qui ne sera pas retenu.

## Après l'envoi

Pour ta première pull request, GitHub attend l'accord du mainteneur avant de lancer les vérifications : c'est normal si rien ne démarre tout de suite. Le mainteneur relit ensuite ton travail, demande parfois des changements et décide de la fusion.

Ton travail est publié sous la licence du projet, et tu en restes l'auteur. Tu accordes aussi au propriétaire du projet le droit de l'utiliser sous d'autres conditions : lis la partie « Licence des contributions » avant d'envoyer.

Suite : le [guide de contribution complet](https://github.com/ThomasGJack/SimpleEngine/blob/main/CONTRIBUTING.md), le [code de conduite](https://github.com/ThomasGJack/SimpleEngine/blob/main/CODE_OF_CONDUCT.md) ou l'[architecture du moteur](Architecture).
