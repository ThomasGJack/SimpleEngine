# Contribuer à SimpleEngine

Merci de vouloir aider ! Il y a de la place pour tout le monde, y compris si tu ne codes pas : essayer le moteur sur ta machine, traduire, écrire de la documentation, créer un petit jeu d'exemple ou corriger un bug.

*English speakers are welcome: issues and pull requests can be written in English.*

## Par où commencer

1. Choisis une tâche dans la liste [« good first issue »](https://github.com/ThomasGJack/SimpleEngine/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22). Celles qui portent aussi l'étiquette [« sans code »](https://github.com/ThomasGJack/SimpleEngine/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22sans%20code%22) ne demandent pas de programmer.
2. Écris un commentaire dans l'issue pour dire que tu t'en occupes. Tu n'as pas à attendre de réponse.
3. Bloqué ? Pose ta question dans l'issue ou sur [Discord](https://discord.gg/WWAdCtxHwz). Il n'y a pas de question bête.

Si tu changes d'avis, dis-le simplement dans l'issue : quelqu'un d'autre pourra la reprendre.

## Ouvrir une issue

Le bouton [**New issue**](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose) propose trois formulaires :

- **Signaler un bug** : ce que tu as fait, ce qui s'est passé, ce que tu attendais, ton système et ta carte graphique.
- **Proposer une idée** : le besoin (quel jeu, quel usage) avant la solution.
- **Demander de l'aide** : pour tout le reste.

Vérifie d'abord qu'une issue similaire n'existe pas déjà. Une faille de sécurité se signale [en privé](SECURITY.md).

## Modifier un texte, sans rien installer

Pour la documentation et les traductions, un navigateur suffit :

1. Ouvre le fichier sur GitHub et clique sur le crayon, en haut à droite. GitHub crée ta copie du dépôt (un *fork*).
2. Fais ta modification et regarde l'onglet **Preview**.
3. Clique sur **Commit changes**, puis sur **Create pull request**.

Les pages du wiki sont dans [`docs/wiki/`](docs/wiki). Tu n'as aucune commande à lancer.

## Modifier le code

### Préparer sa machine

- [rustup](https://rustup.rs) : il installe tout seul la bonne version de Rust.
- **Windows** : [Visual Studio Build Tools](https://visualstudio.microsoft.com/fr/visual-cpp-build-tools/), avec « Développement Desktop en C++ ».
- **Linux** (Debian, Ubuntu) : `sudo apt install build-essential libasound2-dev libudev-dev`.

Fais un fork sur GitHub, puis :

```bash
git clone https://github.com/<ton-compte>/SimpleEngine.git
cd SimpleEngine
git switch -c fix/mon-sujet
cargo run -p editor
```

La première compilation est longue. Les suivantes ne refont que ce qui a changé.

### Trouver son chemin

[`INDEX.md`](INDEX.md) dit où se trouve chaque partie du moteur : cherches-y un mot de ta tâche au lieu de tout lire. Les règles d'architecture sont dans [`CLAUDE.md`](CLAUDE.md). Pour un changement important, ou qui touche une phase de [`ROADMAP.md`](ROADMAP.md), ouvre d'abord une issue pour en discuter : ça évite de coder quelque chose qui ne sera pas fusionné.

### Avant d'envoyer

1. Vérifie la partie que tu as modifiée. Pour `crates/i18n`, le paquet s'appelle `se_i18n` (le nom est dans son `Cargo.toml`) :

   ```bash
   cargo fmt --all
   cargo clippy -p se_i18n --all-targets -- -D warnings
   cargo test -p se_i18n
   ```

   La vérification complète (`scripts/ci.sh` ou `scripts/ci.ps1`) prend longtemps : GitHub la fera pour toi.
2. Si tu ajoutes ou déplaces un module ou une fonction publique, mets à jour `INDEX.md`.
3. Ajoute une ligne dans la section **Non publié** de [`CHANGELOG.md`](CHANGELOG.md).

### Ouvrir la pull request

Ouvre-la vers `main` et explique ce qu'elle change et pourquoi. Écris « Corrige #12 » pour la relier à son issue. Tu peux l'ouvrir en brouillon pour avoir un avis avant d'avoir fini.

Branches : `feat/<sujet>`, `fix/<sujet>` ou `docs/<sujet>`. Pour ta première pull request, GitHub attend l'accord du mainteneur avant de lancer les vérifications : c'est normal si rien ne démarre tout de suite.

### Conventions

- Docs, commentaires et messages de commit **en français** ; le code (noms de fonctions, variables, types) **en anglais**.
- Pas de `unwrap()` / `expect()` hors tests : `anyhow` dans les binaires, `thiserror` dans les bibliothèques.
- Les erreurs doivent dire ce qui manque et ce qui existe (ex. « entité 42 introuvable, IDs existants : 1, 2, 7 »).
- Toute nouvelle dépendance doit être signalée et justifiée dans la PR.
- Après un changement de dépendance, refaire la liste des licences livrée avec les jeux : `SE_UPDATE_LICENCES=1 cargo test -p se_build --test licences`.
- Ne jamais committer de secret (clé d'API, jeton, mot de passe, fichier `.env`).

La branche `main` est protégée : la CI doit être verte et seul le propriétaire du projet peut fusionner. Il relit chaque PR et décide de la fusion. Une PR peut être refusée ou demander des changements, ce n'est rien de personnel.

## Licence des contributions

SimpleEngine est un logiciel libre : [GNU GPL v3](LICENSE) (ou ultérieure) avec l'[exception « Jeux libres »](EXCEPTION-JEUX.md). Le moteur reste libre pour toujours, et les jeux créés avec peuvent être vendus sans redevance.

En envoyant une contribution (code, docs, assets, etc.), tu acceptes que :

1. **Ta contribution est publiée sous la même licence** que le projet (GPL v3 ou ultérieure, avec l'exception « Jeux libres »), donc tout le monde peut aussi s'en servir dans ses jeux, y compris des jeux vendus.
2. Tu donnes en plus au propriétaire du projet (Thomas G., SimpleGames) une **licence mondiale, gratuite, permanente et irrévocable** d'utiliser, modifier, distribuer et **relicencier** ta contribution, y compris sous d'autres conditions (par exemple pour ajuster la licence ou l'exception à l'avenir). Tu restes l'auteur de ton travail.
3. Tu as le droit de proposer cette contribution : c'est ton propre travail, ou tu as l'accord de son auteur, et elle ne contient pas de code copié sous une licence incompatible.

Si tu n'es pas d'accord avec ces conditions, merci de ne pas envoyer de contribution, mais les issues restent bienvenues.
