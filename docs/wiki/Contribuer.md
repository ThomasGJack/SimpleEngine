# Contribuer

SimpleEngine est un projet communautaire : les issues, idées, corrections et pull requests sont les bienvenues.

## Signaler

- **Bug** ou **idée** : [ouvrir une issue](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose) (des formulaires te guident).
- **Faille de sécurité** : [signalement privé](https://github.com/ThomasGJack/SimpleEngine/security/advisories/new), jamais dans une issue publique.

## Proposer du code

1. Fais un **fork** du dépôt.
2. Crée une branche depuis `main` : `feat/<sujet>`, `fix/<sujet>` ou `docs/<sujet>`.
3. Lis [`CLAUDE.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/CLAUDE.md) (règles d'architecture), [`INDEX.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/INDEX.md) (où est quoi) et [`ROADMAP.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/ROADMAP.md) (règles, vagues et phases à venir ; les phases terminées sont dans [`docs/roadmap-archive.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/roadmap-archive.md)).
4. Vérifie avant d'envoyer :
   ```bash
   cargo fmt
   cargo clippy -- -D warnings
   cargo test
   ```
5. Ajoute une ligne dans la section **Non publié** de `CHANGELOG.md`.
6. Ouvre une pull request vers `main` : le modèle se remplit tout seul, la CI vérifie tout.

La branche `main` est protégée : la CI doit être verte et c'est le mainteneur qui relit et fusionne. Détails : [`CONTRIBUTING.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/CONTRIBUTING.md) et [`docs/depot.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/depot.md).

## Conventions

- Docs, commentaires et commits **en français** ; noms dans le code **en anglais**.
- Pas de `unwrap()` / `expect()` hors tests.
- Erreurs lisibles : dire ce qui manque et ce qui existe.
- Toute nouvelle dépendance est signalée et justifiée.

## Améliorer ce wiki

Les pages du wiki vivent dans le dépôt, dossier [`docs/wiki/`](https://github.com/ThomasGJack/SimpleEngine/tree/main/docs/wiki) : propose tes modifications par pull request comme pour le code. Elles sont publiées sur le wiki après fusion.

Merci et bienvenue ! Respecte le [code de conduite](https://github.com/ThomasGJack/SimpleEngine/blob/main/CODE_OF_CONDUCT.md).
