## Ce que change cette PR

<!-- En une ou deux phrases : quoi et pourquoi. Lien vers l'issue si elle existe (ex. « Corrige #12 »). -->

## Phase de la roadmap

<!-- Ex. « Phase 62 » ou « hors roadmap (correctif) ». -->

## Comment tester

<!-- Commandes à lancer, scène à ouvrir, ce qu'on doit voir. -->

## Vérifications

<!-- Documentation ou traduction seulement : laisse ce qui parle de cargo vide. Sinon, tester la partie modifiée suffit (cargo test -p <paquet>), GitHub fait le reste. -->

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `INDEX.md` mis à jour si un module ou une fonction publique a été ajouté ou déplacé
- [ ] `CHANGELOG.md` complété dans la section « Non publié »
- [ ] Aucune nouvelle dépendance, ou nouvelle dépendance justifiée ci-dessous
- [ ] Aucun secret (clé, jeton, mot de passe, `.env`)

## Captures d'écran

<!-- Pour tout changement visible : avant / après. -->
