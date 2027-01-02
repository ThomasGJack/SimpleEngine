# Le dépôt SimpleEngine : branches, protection, releases

Ce guide explique comment le dépôt GitHub est organisé, qui peut fusionner, et comment sortir une version avec son installeur.

## Branches

| Branche | Rôle | Qui écrit dessus |
|---|---|---|
| `main` | La version stable du moteur. Chaque commit de `main` compile et passe les tests. | **Personne directement** : uniquement par pull request fusionnée par le mainteneur |
| `feat/<sujet>` | Une nouvelle fonctionnalité | Contributeurs |
| `fix/<sujet>` | Un correctif | Contributeurs |
| `docs/<sujet>` | Documentation, wiki | Contributeurs |
| `phase-<n>-<sujet>` | Travail d'une phase de la roadmap, préparé avec un assistant IA | Le mainteneur et son assistant IA |

Un contributeur extérieur n'a pas le droit d'écrire dans le dépôt : il fait un **fork**, pousse sa branche dans son fork et ouvre une pull request vers `main`.

## Protéger `main`

Ces réglages se font une fois, sur github.com, par le propriétaire du dépôt.

1. Ouvre **Settings → Rules → Rulesets** ([lien direct](https://github.com/ThomasGJack/SimpleEngine/settings/rules)) puis **New ruleset → New branch ruleset**.
2. **Ruleset name** : `Protection de main`. **Enforcement status** : `Active`.
3. **Bypass list** → **Add bypass** → coche **Repository admin** (c'est toi). Laisse « Always allow ».
4. **Target branches** → **Add target** → **Include default branch**.
5. Coche les règles :
   - **Restrict deletions** (personne ne peut supprimer `main`) ;
   - **Block force pushes** (personne ne peut réécrire l'historique) ;
   - **Require a pull request before merging**, avec **Required approvals : 1**, **Dismiss stale pull request approvals when new commits are pushed** et **Require review from Code Owners** (le fichier `.github/CODEOWNERS` te désigne pour tout le dépôt) ;
   - **Require status checks to pass**, puis **Add checks** : `Format` et `Clippy et tests` (ils apparaissent après la première exécution du workflow CI).
6. **Create**.

Résultat :

- personne ne peut pousser directement sur `main`, ni la supprimer, ni réécrire son historique ;
- une pull request ne peut être fusionnée que si la CI est verte **et** que tu l'as approuvée ;
- toi seul (administrateur, dans la liste de contournement) peux cliquer **Merge pull request**, y compris sur tes propres PR.

> **État (20/12/2026)** : le ruleset est actif (suppression et force-push bloqués, PR obligatoire avec 1 approbation et revue des Code Owners, contournement réservé à l'admin). Les checks de CI ne sont pas encore exigés : ajoute-les quand GitHub Actions tournera de nouveau.
>
> **Qui fusionne.** Seuls toi et Claude, que tu y autorises, fusionnez dans `main`. Les PR de Claude sont publiées sous ton compte GitHub : elles profitent donc du même contournement administrateur que toi. Une PR ouverte par quelqu'un d'autre ne peut être fusionnée qu'après ton approbation et une CI verte.

Réglages conseillés dans **Settings → General → Pull Requests** : coche **Automatically delete head branches** (les branches fusionnées disparaissent) et garde **Allow merge commits**.

## Commits et pull requests

- Messages de commit en français, à l'impératif ou au présent : « Installeur : ajoute la réparation ».
- Une PR = un sujet. Elle suit le modèle `.github/pull_request_template.md` et complète la section **Non publié** de `CHANGELOG.md`.
- La CI (`.github/workflows/ci.yml`) vérifie le format, clippy et les tests.

## Tenir la feuille de route à jour

`ROADMAP.md` dit ce qui est terminé (cases cochées), `tools/roadmap/en-cours.toml` dit en mots simples ce qui reste sur chaque phase ouverte. Après avoir changé l'un ou l'autre :

```bash
python3 tools/roadmap/tableau.py             # récrit les résumés de ROADMAP.md et des deux README
python3 tools/roadmap/tableau.py --publier   # met à jour le tableau GitHub Projects
```

La seconde commande demande `gh` avec le droit « project » (`gh auth refresh -s project`). Elle met à jour le [tableau public](https://github.com/users/ThomasGJack/projects/2) ; s'il n'existe plus, elle en crée un, privé.

## Sortir une version

1. Dans `CHANGELOG.md`, renomme **Non publié** en `## [X.Y.Z] - AAAA-MM-JJ` et rouvre une section **Non publié** vide au-dessus.
   Écris aussi les notes de la release, courtes, en français puis en anglais, dans `docs/versions/X.Y.Z.md`. La première ligne est une phrase simple, sans titre, lien ni gras : l'accueil des versions déjà installées l'affiche telle quelle. Sans ce fichier, la section du journal est publiée telle quelle, et GitHub refuse plus de 125 000 caractères.
2. Mets `version = "X.Y.Z"` dans `[workspace.package]` de `Cargo.toml`, puis lance `./scripts/figer-version.sh` et commite ce qu'il crée.
3. Fusionne ces changements dans `main` par une PR.
4. Crée le tag et pousse-le :
   ```bash
   git checkout main && git pull
   git tag -a vX.Y.Z -m "SimpleEngine X.Y.Z"
   git push origin vX.Y.Z
   ```
   Pour une préversion : `vX.Y.Z-beta.1` (la release est marquée « Pre-release » et n'apparaît que sur le canal Préversion du hub).
5. Le workflow **Release** (`.github/workflows/release.yml`) prépare en deux heures environ la release, en brouillon (visible du mainteneur seul), avec :

| Fichier | Contenu |
|---|---|
| `SimpleEngine-Setup-X.Y.Z-windows-x64.exe` | L'installeur Windows (made by SimpleGames) |
| `SimpleEngine-X.Y.Z-windows-x64.zip` | La version portable Windows (sert aussi aux mises à jour du hub) |
| `SimpleEngine-Setup-X.Y.Z-linux-x64` et `SimpleEngine-X.Y.Z-linux-x64.zip` | Les mêmes pour Linux |
| `SimpleEngine-X.Y.Z-sources.zip` | Le code source exact de la version |
| `SHA256SUMS.txt` | Les empreintes de tous les fichiers (vérifiées par l'installeur) |

Les programmes Linux se lancent à partir d'Ubuntu 22.04 et Debian 12 (glibc 2.35) ; le workflow le vérifie. Pour refaire seulement les fichiers Linux d'une release, lance-le à la main avec le tag et la case « Linux seulement ».

GitHub ajoute aussi ses propres archives « Source code (zip / tar.gz) ».

6. Télécharge l'installeur du brouillon et essaie-le : installation, ouverture de l'éditeur, un projet de la version précédente. Si tout passe, publie le brouillon (**Edit**, puis **Publish release**).

Essayer l'installeur Windows **avant** de poser le tag : lance à la main le workflow **Build Windows (distribution)** sur la branche, avec une préversion dans le champ « installeur » (`0.2.1-essai.1`), et `se-interne` dans « installeur_machine » pour le compiler sur le PC fixe. Il fabrique l'installeur, sans le runtime Android, et l'essaie sur une machine neuve (`scripts/essai-installeur.ps1`). Tout reste dans les artefacts de l'exécution pendant 7 jours : ni tag, ni release.

Essayer de la même façon l'installeur du **brouillon** : même workflow, avec la version dans « installeur » (`0.2.1`) et le numéro de l'exécution de `release.yml` dans « installeur_de ». Il l'installe sur une machine neuve, met à jour la version publiée et désinstalle, en quatre minutes environ.

Une étiquette posée sur un commit « [skip ci] » ne lance rien : démarrer alors `release.yml` à la main, avec l'étiquette.

Fabriquer l'installeur à la main, sans GitHub : `.\scripts\package-installer.ps1` (Windows) ou `./scripts/package-installer.sh` (Linux). Le résultat est dans `dist/`.

## Le wiki

Les pages du [wiki](https://github.com/ThomasGJack/SimpleEngine/wiki) sont écrites dans le dépôt, dossier `docs/wiki/` : elles se relisent et se corrigent par pull request comme le code. Pour les publier :

1. **La première fois seulement** : ouvre l'onglet **Wiki** du dépôt et clique **Create the first page** (n'importe quel contenu, il sera remplacé). Sur un dépôt privé, le wiki demande un compte payant : il devient gratuit dès que le dépôt est public.
2. Une fois par PC, configure git pour pouvoir pousser sur le wiki :
   ```
   git config --global credential.helper manager
   git config --global user.name "ThomasGJack"
   git config --global user.email "229807672+ThomasGJack@users.noreply.github.com"
   ```
3. Lance `.\scripts\publish-wiki.ps1` (Windows) ou `./scripts/publish-wiki.sh` : les pages sont copiées dans le dépôt `SimpleEngine.wiki.git` et poussées. Le script s'arrête avec un message clair si le commit ou le push échoue.

Conseil : dans **Settings → General → Features → Wikis**, garde **Restrict editing to collaborators only** coché. Ainsi personne ne modifie le wiki directement : les contributions passent par `docs/wiki/` et une pull request que tu relis.

## Signature du binaire

Décision (2026-12-20) : **pas de signature de code** pour l'instant (coût d'un certificat : 100 à 300 € par an). Le README et le wiki expliquent comment passer l'avertissement et vérifier l'empreinte SHA-256.

Sans signature de code, Windows SmartScreen affiche « Windows a protégé votre ordinateur » au premier lancement de l'installeur (bouton **Informations complémentaires → Exécuter quand même**). Pour le supprimer, il faudra un certificat de signature de code (ou le programme gratuit SignPath pour les projets libres) et une étape `signtool` dans le workflow de release.
