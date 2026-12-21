# Intégration continue et temps de build

Phase 103 (Élan 6). Ce guide explique comment la CI tourne, comment la rendre rapide en local
et comment brancher un runner interne.

## Ce que fait la CI

`.github/workflows/ci.yml`, à chaque pull request vers `main` et à chaque push sur `main` :

| Job | Machine | Contenu |
|---|---|---|
| Format | GitHub (ubuntu) | `cargo fmt --all -- --check` |
| Clippy et tests | runner interne ou GitHub (voir plus bas) | `cargo clippy -D warnings`, `cargo nextest run --profile ci`, `cargo test --doc` |

### Pourquoi nextest

Avec `cargo test`, les ~225 binaires de test tournent **l'un après l'autre** : un binaire qui
contient un seul long test occupe un cœur pendant que les autres attendent. Le 21 décembre 2026,
la CI passait 24 de ses 30 minutes à exécuter les tests. `cargo-nextest` lance chaque test dans
son propre processus et remplit tous les cœurs, quels que soient les binaires.

Profil `ci` (`.config/nextest.toml`) : pas d'arrêt au premier échec (tous les tests cassés sont
listés d'un coup), un test bloqué plus de 10 minutes est tué. Les tests de documentation ne
passent pas par nextest : `cargo test --doc` les lance à part.
Les tests qui mesurent un temps (charge du serveur, gain FPS du FSR) tournent seuls, sans autre
test en parallèle (`threads-required`), pour que la charge des voisins ne fausse pas la mesure.

### Dépendances optimisées en debug

`Cargo.toml` : `[profile.dev.package."*"] opt-level = 2`. Les dépendances (rapier, wgpu, naga,
image, Luau…) sont compilées optimisées, une seule fois, puis restent en cache. La compilation
incrémentale de nos crates ne change pas, mais les tests et l'éditeur lancé en debug vont
beaucoup plus vite. Le premier build complet est un peu plus long.

### Cache

Sur les machines GitHub, `Swatinem/rust-cache` garde les dépendances compilées. Seul `main`
écrit le cache ; les PR le relisent, ce qui évite que vingt PR se chassent les unes les autres
dans la limite de 10 Go.

## Runner interne (PC fixe)

Le job « Clippy et tests » peut tourner sur nos propres machines : plus de cœurs, un vrai GPU,
et un dossier `target` qui reste d'un job à l'autre (pas de cache à télécharger, compilation
incrémentale).

- **Choix du runner** : variables de dépôt Actions `SE_RUNNER` (main) et `SE_RUNNER_PR` (PR) (Settings → Secrets and variables
  → Actions → Variables). Valeur `se-interne` = nos runners ; vide ou absente = machines GitHub.
- **Qui y va** : `SE_RUNNER` pour les pushs sur `main`, `SE_RUNNER_PR` pour les PR ouvertes
  depuis ce dépôt. Une PR venant d'un fork tourne toujours chez GitHub (dépôt public). Choix :
  runners internes = 7 à 15 min par job mais deux à la fois ; GitHub = environ 25 min par job
  mais toutes les PR en parallèle.
- **Essai sans changer la variable** : Actions → CI → Run workflow, champ « runner » =
  `se-interne` (ou `gh workflow run CI --ref <branche> -f runner=se-interne`).
- **PC éteint** : les jobs attendent qu'un runner revienne. Vider `SE_RUNNER` renvoie tout chez
  GitHub.

### Installation actuelle sur PC-THOMAS

- Deux runners Windows natifs, `pc-thomas-win-1` et `pc-thomas-win-2`, label `se-interne`,
  dans `E:\actions-runner\1` et `E:\actions-runner\2`, sous le compte de Thomas (son Rust 1.100,
  ses Build Tools Visual Studio, son GPU).
- Démarrage : tâches planifiées « SimpleEngine CI runner 1 » et « 2 » à l'ouverture de session,
  via `E:\actions-runner\start-runner.ps1`, fenêtre cachée, priorité « inférieure à la normale »
  (cargo et les tests en héritent : les jeux restent prioritaires).
- Git Bash est en tête du PATH des runners (les étapes utilisent `shell: bash`).
- Le dossier `target` de chaque runner est `_work\SimpleEngine\se-target`.
- Arrêter : désactiver les deux tâches planifiées, ou fermer les processus `Runner.Listener`.

Plus tard, après un redémarrage (WSL2 installé), des runners Linux dans WSL pourront s'ajouter
avec le même label : même environnement que la CI GitHub, aucune fenêtre sur le bureau.

### Ajouter un runner

1. Settings → Actions → Runners → New self-hosted runner (ou
   `gh api -X POST repos/ThomasGJack/SimpleEngine/actions/runners/registration-token`).
2. `config --unattended --url https://github.com/ThomasGJack/SimpleEngine --token <jeton>
   --name <nom> --labels se-interne --work _work`.
3. Installer Rust (rustup ; `rust-toolchain.toml` choisit 1.100) et
   `cargo install cargo-nextest --locked`. Sous Linux, les paquets listés dans `ci.yml`.

## En local

```
cargo install cargo-nextest --locked   # une fois
./scripts/ci.sh                        # ou .\scripts\ci.ps1 : utilise nextest s'il est là
cargo nextest run -p se_cloth          # les tests d'un seul crate
```
