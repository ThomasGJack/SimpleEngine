# Zones jouables de Dernier Virage

| Dossier | Place | Jeu | Entrée |
|---|---|---|---|
| `casse` | E1 (130, 50) | Briser le plus de cibles en 90 s, au canon et au tir | −X |
| `feu` | E2 (230, 50) | Éteindre le chalet avec les lances | +Z |
| `gaz` | E2 (230, 50), rayon de 13 m environ | Fermer les vannes avant l'explosion | +Z |
| `electricite` | E3 (330, 50) | Garder le hameau éclairé pendant l'orage | voir sa fiche |
| `foule` | O1 (−110, 50) | Retrouver le voleur du marché | +Z |

Moteur demandé : lot 8, à partir de 301bae43 (effets animés en ligne).

Chaque dossier est une ressource (`<nom>.seres`, `server/`, `client/`) et contient sa scène. Pour l'assemblage :

1. Copier les entités de `<nom>.sescene`, sauf celles qui commencent par `essai/`, et les décaler.
2. Refaire les identifiants cités : `Parent`, `Cable`, `GasLink`, `Resident.work`.
3. Charger les ressources avec `--resources demos/dernier-virage/zones`.
4. Copier `ui/atelier_gaz.seui` dans les assets du jeu.
5. Construire un seul navmesh pour toute la carte (voir `foule/CONSTATS.md`).

Aucune zone ne change l'heure ni la météo. `CONSTATS.md`, dans chaque dossier, dit ce qui marche, ce qui manque et ce qui n'a pas été essayé.
