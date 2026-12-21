# Multijoueur

SimpleEngine est conçu pour les jeux en ligne **massifs à rythme lent** : jusqu'à **1000 joueurs par serveur**, et davantage avec le sharding.

## Le modèle

- **Serveur autoritaire** : le serveur (programme `server`, sans fenêtre) exécute toute la logique à **20 ticks par seconde** (10 pour les entités lointaines). Il décide seul des résultats.
- **Client** : il affiche, **prédit** le déplacement du joueur local (pas de latence ressentie) et **interpole** les autres. Pas de rollback.
- **Transport** : UDP via `renet2`.

## Économiser la bande passante

- **Zones d'intérêt** (AOI) par grille de ~50 m : chaque joueur ne reçoit que les cellules voisines.
- **Deltas** : seuls les changements sont envoyés.
- **Quantification** : positions sur 16 bits, priorité par distance.
- Objectif : **moins de 20 Ko/s par joueur**. Mesuré : 4 Ko/s avec 1000 bots, 8 Ko/s dans une foule serrée.

Les composants envoyés aux clients sont **marqués explicitement** (registre de réplication) : rien ne part sur le réseau par accident.

## Persistance

Les joueurs et le monde sont sauvegardés dans **PostgreSQL** par lots, et à chaque déconnexion. Un joueur coupé se **reconnecte par jeton** et retrouve sa position.

## Au-delà de 1000 joueurs

- **Sharding** : plusieurs serveurs se partagent la carte ; un joueur passe d'une zone à l'autre sans le voir.
- **File d'attente** et liste de serveurs, comptes.
- **Voix et chat de proximité**, canaux radio et téléphone.

## Sécurité et exploitation

- **Anti-triche** : 12 types de triche détectés (test `crates/server/tests/anticheat.rs`).
- **Administration web** (joueurs, bannissements, métriques), outils RGPD.
- Voir [Déployer un serveur](Deployer-un-serveur).

## Tester avec des bots

```bash
server --headless --bots 200     # 200 joueurs simulés dès le démarrage
```

L'outil MCP `spawn_bots(n)` ajoute n joueurs simulés ; `server_metrics` donne le temps par tick et la bande passante.
