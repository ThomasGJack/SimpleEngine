# zbus pour SimpleEngine

Copie de [zbus](https://github.com/z-galaxy/zbus) 5.19.0 (licence MIT, voir [`LICENSE`](LICENSE)),
avec une correction. `[patch.crates-io]` du `Cargo.toml` principal la substitue à celle de crates.io.
Elle sert au lecteur d'écran sous Linux (`accesskit_unix`), qui parle au bureau par D-Bus.

Règle : le même comportement que l'original, sauf la faille
[RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724). Chaque endroit modifié porte
un commentaire « SimpleEngine ».

## Ce qui change

| Fichier | Avant | Maintenant |
|---|---|---|
| `src/message/field_code.rs`, `src/message/fields.rs` | Un message avec un champ d'en-tête inconnu arrêtait la lecture : plus aucun message n'arrivait | Le champ est ignoré, comme la spécification D-Bus le demande ; le code 0, interdit, reste refusé |
| `src/message/header.rs` | Un drapeau inconnu avait le même effet | Il est ignoré |
| `Cargo.toml` | Exemples, essais et bancs de l'original | Retirés, leurs fichiers ne sont pas copiés |

L'original n'est corrigé qu'à partir de la version 6.9.0, et `accesskit_unix` 0.24 demande zbus 5.

## Mettre à jour

Dès qu'une version d'`accesskit_unix` accepte zbus 6.9 ou plus, supprimer cette copie et sa ligne dans
`[patch.crates-io]`. Essais : `cargo test --manifest-path vendor/zbus/Cargo.toml --lib simpleengine`.
