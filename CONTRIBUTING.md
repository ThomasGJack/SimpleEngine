# Contribuer à SimpleEngine

Merci de vouloir aider ! Les contributions sont les bienvenues, que ce soit pour signaler un bug, proposer une idée ou envoyer du code.

## Ouvrir une issue

- **Bug** : dis ce que tu as fait, ce qui s'est passé, ce que tu attendais, ton système (Windows / Linux / macOS, carte graphique) et, si possible, les logs ou une capture d'écran.
- **Idée** : explique le besoin (quel jeu, quel usage) avant la solution.
- **Question** : pas de souci, une issue suffit.

Vérifie d'abord qu'une issue similaire n'existe pas déjà.

## Proposer une pull request

1. Pour un changement important, ouvre d'abord une issue pour en discuter : ça évite de coder quelque chose qui ne sera pas fusionné.
2. Lis [`CLAUDE.md`](CLAUDE.md) (règles d'architecture), [`INDEX.md`](INDEX.md) (où est quoi) et [`ROADMAP.md`](ROADMAP.md) (phase en cours).
3. Fais un fork, puis crée une branche depuis `main` : `feat/<sujet>`, `fix/<sujet>` ou `docs/<sujet>` (voir [`docs/depot.md`](docs/depot.md)). Fais des commits clairs.
4. Avant d'envoyer, vérifie que tout passe :
   ```
   cargo fmt
   cargo clippy -- -D warnings
   cargo test
   ```
   (ou `scripts/ci.sh` / `scripts/ci.ps1`).
5. Si tu ajoutes ou déplaces un module ou une fonction publique, mets à jour `INDEX.md` dans la même PR.
6. Ajoute une ligne dans la section **Non publié** de [`CHANGELOG.md`](CHANGELOG.md).
7. Ouvre la PR vers `main` (le modèle de PR se remplit tout seul) en expliquant ce qu'elle change et pourquoi.

### Conventions

- Docs, commentaires et messages de commit **en français** ; le code (noms de fonctions, variables, types) **en anglais**.
- Pas de `unwrap()` / `expect()` hors tests : `anyhow` dans les binaires, `thiserror` dans les bibliothèques.
- Les erreurs doivent dire ce qui manque et ce qui existe (ex. « entité 42 introuvable, IDs existants : 1, 2, 7 »).
- Toute nouvelle dépendance doit être signalée et justifiée dans la PR.
- Ne jamais committer de secret (clé d'API, jeton, mot de passe, fichier `.env`).

La branche `main` est protégée : la CI doit être verte et seul le propriétaire du projet peut fusionner. Il relit chaque PR et décide de la fusion. Une PR peut être refusée ou demander des changements, ce n'est rien de personnel.

## Licence des contributions

SimpleEngine est un logiciel libre : [GNU GPL v3](LICENSE) (ou ultérieure) avec l'[exception « Jeux libres »](EXCEPTION-JEUX.md). Le moteur reste libre pour toujours, et les jeux créés avec peuvent être vendus sans redevance.

En envoyant une contribution (code, docs, assets, etc.), tu acceptes que :

1. **Ta contribution est publiée sous la même licence** que le projet (GPL v3 ou ultérieure, avec l'exception « Jeux libres »), donc tout le monde peut aussi s'en servir dans ses jeux, y compris des jeux vendus.
2. Tu donnes en plus au propriétaire du projet (Thomas G., SimpleGames) une **licence mondiale, gratuite, permanente et irrévocable** d'utiliser, modifier, distribuer et **relicencier** ta contribution, y compris sous d'autres conditions (par exemple pour ajuster la licence ou l'exception à l'avenir). Tu restes l'auteur de ton travail.
3. Tu as le droit de proposer cette contribution : c'est ton propre travail, ou tu as l'accord de son auteur, et elle ne contient pas de code copié sous une licence incompatible.

Si tu n'es pas d'accord avec ces conditions, merci de ne pas envoyer de contribution, mais les issues restent bienvenues.
