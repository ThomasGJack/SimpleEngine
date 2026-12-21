# Fuzzing : décodeurs réseau et fichiers

Un fuzzer envoie des millions d'entrées abîmées à un décodeur et cherche un plantage. Il sert ici
aux données qui viennent de l'extérieur : paquets du réseau, scènes et mods téléchargés. C'est un
outil de test : rien de tout cela n'entre dans un jeu.

Les cibles vivent dans `fuzz/`, hors du workspace, avec leur propre `Cargo.lock`.

| Cible | Ce qu'elle vérifie |
|---|---|
| `net_server` | Tout message d'un client est décodé ou refusé sans plantage ; un message accepté survit à un aller-retour |
| `net_client` | Même chose pour ce que le client reçoit : messages du serveur, instantanés, deltas |
| `sescene` | Une scène acceptée se charge, tourne quelques ticks, s'enregistre et se rouvre |
| `semod` | Un `.semod` abîmé ou hostile est refusé sans plantage et sans écrire hors de son dossier |

## Lancer

Sous Linux (ou WSL), avec la version nightly de Rust, que `cargo-fuzz` exige :

```
rustup toolchain install nightly
cargo install cargo-fuzz
cargo +nightly fuzz run sescene -- -max_total_time=3600 -rss_limit_mb=3000
```

Une heure par cible sans plantage est le critère de la phase 107. À relancer après un changement
du protocole, du format de scène ou du chargeur de mods.

## Quand une cible plante

1. Le fichier fautif est dans `fuzz/artifacts/<cible>/`. Le rejouer :
   `cargo +nightly fuzz run <cible> fuzz/artifacts/<cible>/<fichier>`.
2. Le réduire : `cargo +nightly fuzz tmin <cible> <fichier>`.
3. Écrire un test ordinaire dans le crate fautif avec cette entrée, puis corriger. Le test reste :
   la CI n'exécute pas le fuzzer.

Premier bug trouvé ainsi : une scène où une position était devenue infinie ou « pas un nombre »
s'enregistrait avec `null` à la place, et ne se rouvrait plus.
