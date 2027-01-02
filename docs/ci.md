# Intégration continue et temps de build

Phase 103 (Élan 6). Ce guide explique comment la CI tourne, comment la rendre rapide en local
et comment brancher un runner interne.

## Ce que fait la CI

`.github/workflows/ci.yml`, à chaque pull request vers `main` qui n'est pas en brouillon, à
chaque push sur `main` et sur demande (« Run workflow ») :

| Job | Machine | Contenu |
|---|---|---|
| Format | GitHub (ubuntu) | `cargo fmt --all -- --check` |
| Clippy | GitHub (ubuntu) | `cargo clippy -D warnings` |
| Essais (part 1 à 10) | dix machines GitHub, ou une seule part sur le runner interne (voir plus bas) | `scripts/ci-essais.sh charge`, `cargo test --doc`, `scripts/ci-essais.sh calme` |
| Clippy et tests | GitHub (ubuntu) | vert seulement si « Clippy » et toutes les parts le sont |

### Pourquoi nextest

Avec `cargo test`, les ~225 binaires de test tournent **l'un après l'autre** : un binaire qui
contient un seul long test occupe un cœur pendant que les autres attendent. Le 21 décembre 2026,
la CI passait 24 de ses 30 minutes à exécuter les tests. `cargo-nextest` lance chaque test dans
son propre processus et remplit tous les cœurs, quels que soient les binaires.

Profil `ci` (`.config/nextest.toml`) : pas d'arrêt au premier échec (tous les tests cassés sont
listés d'un coup), un test bloqué plus de 10 minutes est tué. Les tests de documentation ne
passent pas par nextest : `cargo test --doc` les lance à part.

### Deux passages : seuls les tests chronométrés demandent le calme

`scripts/ci-essais.sh` lance les tests en deux fois :

| Passage | Profil nextest | Contenu | Machine |
|---|---|---|---|
| `charge` | `ci` | tout, sauf les tests chronométrés, sur tous les cœurs | peut servir à autre chose |
| `calme` | `ci-calme` | tests qui mesurent un temps ou jouent une partie en temps réel | **au calme** |

Le premier passage est l'exact contraire du second : un test est forcément dans l'un des deux. La
compilation et le premier passage n'ont pas besoin d'un PC au repos ; on ne demande le calme que
pour l'étape « Tests chronométrés (machine au calme) », la dernière du job.

Ces tests passaient un par un. Mesure du 22 décembre 2026 (4 cœurs, 64 tests serveur et réseau) :
634 s l'un après l'autre, 156 s par quatre, car ils attendent l'horloge et n'occupent en moyenne
qu'un cinquième de cœur. Ils réservent donc deux cœurs chacun, et non plus toute la machine. Ceux
qui la chargent vraiment, ou qui échouent avec des voisins, restent seuls (`threads-required =
"num-test-threads"` dans le profil `ci-calme`).

**Tests ratés, rejoués seuls** (`scripts/ci-essais.sh rejouer`, dernière étape) : chaque test raté dans
l'un des deux passages est rejoué une fois, seul, machine libre. S'il rate encore, la CI est rouge.
S'il réussit, elle passe et GitHub affiche un avertissement avec son nom : ce test dépend de la
charge ou échoue par moments, il est à corriger. Au-delà de dix ratés, rien n'est rejoué. Avant
cela, un seul test gêné par ses voisins coûtait une CI entière : la dernière CI du lot 7 a été
relancée quatre fois, dont deux pour un seul test sur 2593.

**Nouveau test en temps réel** : rien à faire dans `crates/server/tests` et `crates/net/tests`, ils
sont tous chronométrés d'office. Ailleurs, l'ajouter au filtre des tests chronométrés de
`.config/nextest.toml`, aux deux endroits (le script refuse de démarrer s'ils diffèrent). Mieux :
faire avancer le jeu tick par tick sans regarder l'horloge ; le test n'a alors besoin de rien.

La durée de chaque test est gardée avec la CI (artefacts `durees-des-tests-<part>`).

Un essai qui approche de sa limite de dix minutes sur une machine GitHub laisse dans le journal, à l'étape
« Durées des tests », ce que faisait chacun de ses fils (`scripts/ci-guet.sh`) : un gel rare ne se rejoue pas
à la demande.

### Dépendances optimisées en debug

`Cargo.toml` : `[profile.dev.package."*"] opt-level = 2`. Les dépendances (rapier, wgpu, naga,
image, Luau…) sont compilées optimisées, une seule fois, puis restent en cache. La compilation
incrémentale de nos crates ne change pas, mais les tests et l'éditeur lancé en debug vont
beaucoup plus vite. Le premier build complet est un peu plus long.

### Symboles de debug

`Cargo.toml` : `debug = "line-tables-only"` pour nos crates, aucun symbole pour les dépendances.
Les traces d'erreur gardent fichier et ligne, et le build complet des tests ne remplit plus 60 Go.
Pour un débogueur : `CARGO_PROFILE_DEV_DEBUG=full cargo build`.

### Une CI par fusion dans main

Un nouveau push annule la CI précédente d'une PR, jamais celle de `main` : chaque fusion garde
son propre résultat.

Quand `main` reçoit exactement le contenu que la CI de la PR d'intégration vient de réussir, le job
« Clippy et tests » n'est pas refait : il occuperait le PC fixe 30 minutes pour le même résultat.
`scripts/ci-deja-teste.sh` exige que le commit soit une fusion, que son arbre git soit celui de la
PR, que `main` ait déjà été dans la PR et que la CI de cette PR soit réussie, depuis une branche
`chore/integration-lot-*` ou `chore/version-*` de ce dépôt. Une suite complète lancée à la main (« Run
workflow ») sur le dernier commit de la branche compte aussi : si elle est verte, marquer la PR prête ne
refait pas les tests. C'est la voie à prendre quand le PC fixe est occupé (champ « runner » =
`ubuntu-latest`) : dix machines GitHub se partagent alors les tests (voir « Dix parts »).
Une seule condition manquante, et la CI complète tourne. Le format, l'audit des failles et le client
navigateur tournent toujours.

### Dix parts

Jusqu'au 2 janvier 2027, quatre machines compilaient chacune tout le workspace : 37 minutes, dont 9 pour
les dépendances (leur cache n'était jamais écrit) et 18 pour assembler les 770 programmes d'essai, avant
60 minutes d'essais. Les exports Windows, Linux, macOS et Android attendaient la fin. Un lot demandait
2 h 20.

- `scripts/ci-parts.py 3/10` donne à chaque machine ses programmes d'essai ; elle ne compile que
  ceux-là (`SE_PART=3/10 scripts/ci-essais.sh compiler`). La part 1 a les essais écrits dans
  nos bibliothèques. Les autres sont équilibrées par `scripts/ci-durees.txt`, refait avec les lignes
  « DUREE » du journal. Un nouvel essai est réparti tout seul.
- Mesuré au lot 45 : une heure du lancement à la fusion (suite 58 min, exports et Android à côté), pour 4 990
  essais.
- Aucun essai n'est retiré : le job « Clippy » vérifie que chaque fichier est dans une part et une
  seule (`scripts/ci-parts.py --verifier 10`).
- Le job « Cache des essais » garnit le cache des dépendances sur `main` quand `Cargo.lock` change.
- Les exports se lancent à la main en même temps que la suite : « Run workflow » de
  `release-windows.yml`, `release-unix.yml` et `android.yml` sur la branche du lot. Marquer la PR prête
  ne les refait pas si le dernier commit les a déjà réussis. Le lot 44 est passé sans l'émulateur Android,
  qui ne regardait que quelques fichiers, et Arène s'y bloquait : il part maintenant avec tous les lots.

### Briques non Rust

Le moteur est en Rust (phase 148). Le test `native_deps` de `se_build`, lancé avec les autres,
lit tout l'arbre des dépendances (toutes plateformes, toutes features) et échoue si un paquet
qui compile du C ou du C++, se lie à une bibliothèque extérieure ou livre des binaires n'est pas
inscrit dans [`docs/briques-non-rust.toml`](briques-non-rust.toml) avec sa raison. Il refuse
aussi les lignes devenues inutiles. En local : `cargo test -p se_build --test native_deps`.

Une brique ouverte au lancement sans aucun paquet de liaison (`libloading` appelé depuis notre
code) n'est pas vue par ce test : c'est à la relecture de la PR de la repérer.

### Licences des briques embarquées

Le test `licences` de `se_build` relit l'arbre des dépendances de chaque programme distribué (jeux
Windows, Linux, macOS et Android, Steam, serveur, navigateur, démos, moteur installé) et compare
le résultat à `crates/build/data/licences/tiers.json`, d'où vient le `LICENCES.txt` de chaque jeu.
Il échoue si une brique manque à la liste, si son texte de licence est introuvable, ou si sa
licence n'est pas parmi celles acceptées dans `crates/build/data/licences/regles.toml`. Une police,
un code ou des données repris hors de Cargo s'y inscrivent en `[[piece]]`.

Après un changement de dépendance ou de version de Rust, refaire la liste, puis relire le diff :
`SE_UPDATE_LICENCES=1 cargo test -p se_build --test licences`.

### Cache

Les builds Windows, Linux, Steam Deck, macOS et Android recompilaient tout à chaque lot (37 minutes
sous Windows) : une PR ne voit que son propre cache et celui de `main`, et `main` n'en écrivait pas.
Ces workflows tournent donc aussi dans `main` quand `Cargo.lock` change, pour garnir le cache que la PR
du lot suivant relit. `scripts/ci-alleger-target.sh` en retire nos crates, qui changent à chaque lot, et
garde les dépendances.

## Flux de travail : une PR d'intégration, une CI à la fin

Pour ne plus attendre la CI de dizaines de PR en parallèle, le travail passe par **une seule PR
d'intégration ouverte à la fois** (branche `chore/integration-lot-<N>`, PR en brouillon vers
`main`) :

1. **On ajoute tout dans la même PR.** Chaque piste fusionne son travail (optimisations, ajouts,
   suppressions) dans la branche d'intégration, ou pousse une branche courte que l'on y fusionne.
   Les conflits se règlent dans la branche d'intégration, pas dans `main`.
2. **Pas de CI GitHub tant que la PR est en brouillon.** Les workflows `ci.yml`,
   `release-unix.yml` et `release-windows.yml` ignorent les PR en brouillon : un push ne lance
   rien.
3. **On compile et on teste en local** : `scripts/ci.sh` ou `scripts/ci.ps1` (format, clippy,
   nextest, doctests), sur le PC fixe pour les grosses compilations. Seuls les tests du crate
   touché pendant qu'on corrige, le workspace complet avant de déclarer son travail fini.
4. **Quand il n'y a plus rien à ajouter et aucun bug connu**, on lance la CI complète une seule
   fois : marquer la PR « prête » (événement `ready_for_review`) ou, depuis le PC fixe,
   `gh workflow run CI --ref chore/integration-lot-<N> -f runner=se-interne`. Avec
   `SE_RUNNER_PR=se-interne`, le job « Clippy et tests » d'une PR prête tourne sur le PC fixe.
5. **CI verte → fusion** dans `main` par un **commit de fusion** (pas squash), pour garder
   l'historique de chaque piste. On supprime la branche et on ouvre le lot suivant.

Un correctif urgent peut encore passer par sa propre petite PR, marquée prête tout de suite.
Après la fusion, la CI repasse sur `main`, sans refaire les tests si le contenu est exactement
celui de la PR d'intégration (voir « Une CI par fusion dans main »).

## Android

`.github/workflows/android.yml` tourne sur les machines de GitHub : ni les conteneurs ni le PC fixe n'ont le kit Android. Il fabrique l'APK de Pong et du circuit pour `arm64-v8a` et `x86_64`, les fait relire par `aapt2`, `apksigner` et `zipalign`, puis lance la version `x86_64` dans un émulateur (`scripts/essai-android.sh` : toucher, retour à l'accueil, reprise, images par seconde, captures). Les images par seconde d'un émulateur ne disent rien d'un téléphone.

La publication (`release.yml`) compile le runtime Android dans un job à part et le met dans les installeurs. Pour un installeur fabriqué à la main : `sebuild --android-runtime target/android-runtime` avant `scripts/package-installer`, sur une machine qui a le NDK.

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
- **Installeur Windows** : le job « windows » de `release.yml` tourne aussi sur le PC fixe quand
  `SE_RUNNER` est rempli (96 min chez GitHub pour la 0.2.2). Seuls un tag ou un lancement à la main
  démarrent ce workflow, donc jamais une PR ni un fork. La compilation part d'un dossier vide, avec
  le même profil qu'avant, et `sebuild --check` refuse un exécutable qui garde un chemin de la
  machine. L'installeur est ensuite essayé sur une machine Windows neuve de GitHub ; un échec arrête
  la publication. PC éteint : annuler l'exécution, puis relancer `release.yml` à la main avec le tag et
  « runner_windows » = `windows-latest`. Laisser le PC au calme n'est pas nécessaire, mais une mesure en
  cours serait faussée.
- **Vérification Vulkan coupée** (`WGPU_VALIDATION=0`, `WGPU_DEBUG=0` dans `ci.yml`) : le SDK Vulkan
  est installé sur le PC fixe, et wgpu charge sa couche de validation en version de
  développement. Aucun test ne lit ses messages, et elle porte à 7 s la première compilation des
  shaders. Pour chercher une erreur Vulkan : lancer le test à la main, sans ces variables.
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

### Place sur le disque

Une suite complète laisse environ 80 Go de binaires dans le dossier `se-target` du runner. À la
fin de chaque suite, la CI retire ce qui vient de nos crates et garde les dépendances compilées
(`scripts/ci-alleger-target.sh`). Au début de la suivante, elle mesure le dossier : s'il atteint
encore 60 Go (`SE_TARGET_MAX_GB` dans `ci.yml`, suite interrompue par exemple), elle l'allège de
nouveau, et le vide en entier si les dépendances pèsent à elles seules 30 Go. Prévoir 100 Go libres
par runner pendant une suite.

Sur une machine de GitHub, les programmes de test sont compilés sans leurs symboles (un tiers de
moins) : une suite complète n'y tenait plus. L'étape « Place restante » dit ce qui reste.

### Ajouter un runner

1. Settings → Actions → Runners → New self-hosted runner (ou
   `gh api -X POST repos/ThomasGJack/SimpleEngine/actions/runners/registration-token`).
2. `config --unattended --url https://github.com/ThomasGJack/SimpleEngine --token <jeton>
   --name <nom> --labels se-interne --work _work`.
3. Installer Rust (rustup ; `rust-toolchain.toml` choisit 1.100) et
   `cargo install cargo-nextest --locked`. Sous Linux, les paquets listés dans `ci.yml`.

## Temps de compilation et taille des binaires

Profils Cargo (`Cargo.toml`) :

| Profil | Usage | Réglages |
|---|---|---|
| `dev` (défaut) | développement, tests | nos crates sans optimisation (compilation incrémentale rapide), dépendances et crates de calcul (`se_proc`, `se_terrain`, `se_cloth`, `se_brain`) en `opt-level = 2` |
| `release` | `cargo run --release`, installeur du moteur | réglages Cargo par défaut |
| `dist` | runtime d'un jeu distribué (`sebuild`, bouton « Build ») | LTO fin, `codegen-units = 1`, symboles retirés |
| `dist-symbols` | lire la pile d'un crash d'un jeu distribué | comme `dist`, symboles à part (.pdb / .dwp) |

Le runtime distribué se compile sans la feature `mcp` du client : ni le serveur MCP ni ses
dépendances (axum, rmcp, rustls, génération IA…) n'y entrent. Mesure du 21 décembre 2026
(Linux) : 76,3 Mo avec `--release` → 33,1 Mo avec `dist` (−57 %). `build_report.txt` donne
la taille de l'exécutable et du dossier `game/`.

Compilation incrémentale de l'éditeur sur le PC fixe (Ryzen 7 9800X3D, Windows, `cargo build
-p editor` après une modification) :

| Modification dans | link.exe (défaut) | rust-lld |
|---|---|---|
| `crates/editor` | 6,0 s | 5,3 s |
| `crates/gameplay` (plus bas dans l'arbre) | 8,2 s | 8,1 s |

Le critère de la phase 103 (moins de 10 s) est tenu avec le linker par défaut. Pour gagner
encore ~0,7 s par édition de liens sous Windows, chacun peut activer lld chez lui sans toucher
au dépôt : variable `CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=rust-lld` (le premier build
recompile tout). Sous Linux, Rust utilise déjà lld par défaut.

## En local

```
cargo install cargo-nextest --locked   # une fois
./scripts/ci.sh                        # ou .\scripts\ci.ps1 : utilise nextest s'il est là
cargo nextest run -p se_cloth          # les tests d'un seul crate
```
