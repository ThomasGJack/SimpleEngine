# Ressources et mises à jour à chaud

Comme sur FiveM, un jeu SimpleEngine est un **ensemble de ressources** indépendantes : l'inventaire, les quêtes, la boutique… Chacune peut être ajoutée, retirée ou mise à jour sans toucher aux autres.

## Anatomie d'une ressource

```
resources/
  inventaire/
    inventaire.seres      manifeste (TOML) : nom, version, dépendances
    server/*.luau          scripts exécutés sur le serveur
    client/*.luau          scripts exécutés chez les joueurs
    shared/*.luau          scripts des deux côtés
    assets/                images, sons, modèles
```

Commandes de console : `list`, `start <ressource>`, `stop <ressource>`, `restart <ressource>`.

## Trois niveaux de mise à jour à chaud

| Niveau | Ce qui change | Ce que vivent les joueurs |
|---|---|---|
| **1. Scripts** | Les `.luau` d'une ressource | `restart <ressource>` : rechargement sur le serveur et tous les clients, **aucune déconnexion** |
| **2. Assets** | Images, sons, modèles | Les nouveaux fichiers se téléchargent **en arrière-plan** (différence de manifeste par empreinte), les anciens sont purgés |
| **3. Cœur** | Le moteur ou le protocole réseau | Annonce, sauvegarde du monde et des positions, écran de mise à jour, **reconnexion automatique** par jeton, réapparition selon `respawn_mode = "last_position"` ou `"spawn"` |

Pourquoi ça marche : l'état vit dans l'ECS (et dans PostgreSQL côté serveur), jamais dans les scripts. Recharger un script ne fait rien perdre.

Le handshake réseau porte une **version de protocole** : un client trop ancien reçoit le message « Mets à jour via Steam ».

## Ressources officielles

Le dépôt fournit des ressources prêtes à l'emploi dans `assets/resources/` : `inventaire`, `quetes` (quêtes à embranchements et dialogues), `survie` et `rp` (biens immobiliers, téléphone, police, médecins). Les briques de gameplay (craft, économie, compétences, métiers) sont dans le crate `se_gameplay`.
