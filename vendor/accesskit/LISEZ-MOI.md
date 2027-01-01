# Lecteur d'écran sous Linux pour SimpleEngine

Copies de trois crates, substituées à celles de crates.io par `[patch.crates-io]` du `Cargo.toml`
principal. Elles présentent l'interface d'un jeu et de l'éditeur aux lecteurs d'écran (Orca) par D-Bus.

| Dossier | Original | Licence |
|---|---|---|
| `accesskit_unix` | [AccessKit](https://github.com/AccessKit/accesskit) 0.24.2 | MIT ou Apache 2.0 |
| `accesskit_atspi_common` | [AccessKit](https://github.com/AccessKit/accesskit) 0.21.2 | MIT ou Apache 2.0 |
| `atspi-common` | [atspi](https://github.com/odilia-app/atspi) 0.13.0 | MIT ou Apache 2.0 |

Pourquoi : la faille [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) de zbus
(un programme de la même session pouvait couper le lecteur d'écran) n'est corrigée qu'à partir de
zbus 6.9, et ces crates demandaient zbus 5. Elles sont ici adaptées à **zbus 6 officiel**, 6.12 au moins
depuis [RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740) (un message pouvait couper
le programme du bus ou lui prendre jusqu'à 3 Go de mémoire, corrigé en 6.10) et
[RUSTSEC-2026-0752](https://rustsec.org/advisories/RUSTSEC-2026-0752) (un objet ajouté ou retiré pendant
un appel pouvait bloquer le service pour toujours, corrigé en 6.12).

Règle : les mêmes objets, réponses et événements sur le bus que l'original.

## Ce qui change

| Crate | Avant | Maintenant |
|---|---|---|
| Les trois | zbus 5, `zvariant`, `zbus_names` | zbus 6 seul |
| `accesskit_unix` | Un exécuteur à lui, sur `async-io` ou `tokio` | `zbus::block_on`, sur le même fil dédié ; plus de feature `tokio` |
| `accesskit_unix`, `atspi/bus.rs` | `ObjectServer::at` répondait `true` une fois l'interface posée | zbus 6 répond `None` : la condition est inversée |
| `atspi-common` | Tous les événements, dans les deux sens | Seulement ce qu'un programme envoie (`event_body.rs`), plus les deux proxys utiles d'`atspi-proxies` 0.13.0 (`bus.rs`, `socket.rs`) |
| `atspi-common` | Signatures vérifiées contre les fichiers XML par `zbus-lockstep` | Les mêmes signatures, écrites dans l'essai `signatures_match_the_protocol` |

Vérifié le 27 décembre 2026 avec le vrai service d'accessibilité (`at-spi2-core` 2.52) : arbre, rôles,
états, cadre, clic, cache, événements, coupure puis reprise sont identiques à ceux de l'original.

## Mettre à jour

Dès qu'une version d'`accesskit_unix` accepte zbus 6.12 ou plus (ou 5.19.3), supprimer ce dossier et ses lignes
dans `[patch.crates-io]`. Essais : `cargo test --manifest-path vendor/accesskit/atspi-common/Cargo.toml`.
