# Tableau de fidélité

Le moteur comparé à ses références : l'écart et le coût, mesurés avec les mêmes réglages. Page écrite par `scripts/fidelite` ; ne pas la modifier à la main.

Moteur 0.2.2, version `6e294906`, mode complet, windows x86_64, NVIDIA GeForce RTX 5070 Ti (Vulkan, DiscreteGpu). 1 ligne(s) rouge(s) sur 252 mesures, 64 pas encore branchées.

| Sujet | Verdict | En une phrase |
|---|---|---|
| [Lumière](#lumiere) | **proche** | Proche : 1 mesure sur 80 à regarder, d'abord « Pièce à fenêtre, caméra immobile : écart à l'image exacte » (écart de 1 fois la tolérance). 3 références pas encore branchées. |
| [Lois de la physique](#physique) | **fidèle** | Fidèle : les 22 mesures sont dans leur tolérance. |
| [Dix essais de physique](#essais) | **fidèle** | Fidèle : les 35 mesures sont dans leur tolérance. |
| [Simulation à détail variable](#detail) | **fidèle** | Fidèle : les 12 mesures sont dans leur tolérance. |
| [Voiture](#voiture) | **fidèle** | Fidèle : les 5 mesures sont dans leur tolérance. 7 références pas encore branchées. |
| [Moteur de voiture](#moteur) | **fidèle** | Fidèle : les 3 mesures sont dans leur tolérance. 10 références pas encore branchées. |
| [Sons du monde et relief](#sons) | **fidèle** | Fidèle : les 21 mesures sont dans leur tolérance. 1 référence pas encore branchée. |
| [Liquides](#liquides) | **fidèle** | Fidèle : les 6 mesures sont dans leur tolérance. |
| [Casser comme en laboratoire](#casse) | **fidèle** | Fidèle : les 30 mesures sont dans leur tolérance. |
| [Choc de voiture](#choc) | **pas mesuré** | Pas encore branché : phase 187. |
| [Sable, neige et boue](#grains) | **pas mesuré** | Pas encore branché : phase 188. |
| [Tissu](#tissu) | **pas mesuré** | Pas encore branché : phase 189. |
| [Marche et course](#marche) | **fidèle** | Fidèle : les 19 mesures sont dans leur tolérance. |
| [Corps qui tombe](#corps) | **pas mesuré** | Pas encore branché : phase 181. |
| [Feu](#feu) | **pas mesuré** | Pas encore branché : phase 191. |
| [Images gardées](#images) | **fidèle** | Fidèle : les 16 mesures sont dans leur tolérance. |
| [Vitesse](#vitesse) | **fidèle** | Fidèle : les 3 mesures sont dans leur tolérance. |

<a id="lumiere"></a>

## Lumière

Proche : 1 mesure sur 80 à regarder, d'abord « Pièce à fenêtre, caméra immobile : écart à l'image exacte » (écart de 1 fois la tolérance). 3 références pas encore branchées.

Fiche : `docs/lumiere.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Pièce noire, caméra immobile : écart à l'image exacte (qualité high) | 0 | 0,000739 | 0,000739 | 1,48 % | 5,39 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce noire, caméra immobile : écart à l'image exacte (qualité low) | 0 | 0,951 | 0,951 | 1901 % | 0,344 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce noire, caméra immobile : écart à l'image exacte (qualité medium) | 0 | 0,133 | 0,133 | 267 % | 1,13 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce noire, caméra immobile : écart à l'image exacte (qualité ultra) | 0 | 0,000001 | 0,000001 | 0,00151 % | 5,62 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce noire, caméra en mouvement : écart à l'image exacte (qualité high) | 0 | 0,000589 | 0,000589 | 0,785 % | 5,39 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce noire, caméra en mouvement : écart à l'image exacte (qualité low) | 0 | 0,951 | 0,951 | 1268 % | 0,344 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce noire, caméra en mouvement : écart à l'image exacte (qualité medium) | 0 | 0,133 | 0,133 | 178 % | 1,13 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce noire, caméra en mouvement : écart à l'image exacte (qualité ultra) | 0 | 0 | 0 | 0 % | 5,62 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce fermée, caméra immobile : écart à l'image exacte (qualité high) | 0 | 0,141 | 0,141 | 282 % | 4,36 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce fermée, caméra immobile : écart à l'image exacte (qualité low) | 0 | 0,793 | 0,793 | 1586 % | 0,338 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce fermée, caméra immobile : écart à l'image exacte (qualité medium) | 0 | 0,178 | 0,178 | 356 % | 1,14 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce fermée, caméra immobile : écart à l'image exacte (qualité ultra) | 0 | 0,0299 | 0,0299 | 59,8 % | 10,4 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce fermée, caméra en mouvement : écart à l'image exacte (qualité high) | 0 | 0,145 | 0,145 | 194 % | 4,36 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce fermée, caméra en mouvement : écart à l'image exacte (qualité low) | 0 | 0,793 | 0,793 | 1057 % | 0,338 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce fermée, caméra en mouvement : écart à l'image exacte (qualité medium) | 0 | 0,175 | 0,175 | 234 % | 1,14 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce fermée, caméra en mouvement : écart à l'image exacte (qualité ultra) | 0 | 0,0393 | 0,0393 | 52,5 % | 10,4 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce à fenêtre, caméra immobile : écart à l'image exacte (qualité high) | 0 | 0,111 | 0,111 | 222 % | 4,53 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce à fenêtre, caméra immobile : écart à l'image exacte (qualité low) | 0 | 0,642 | 0,642 | 1284 % | 0,497 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce à fenêtre, caméra immobile : écart à l'image exacte (qualité medium) | 0 | 0,167 | 0,167 | 335 % | 1,25 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce à fenêtre, caméra immobile : écart à l'image exacte (qualité ultra) | 0 | 0,0501 | 0,0501 | 100 % | 8,44 ms par image | 🔴 hors tolérance | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce à fenêtre, caméra en mouvement : écart à l'image exacte (qualité high) | 0 | 0,118 | 0,118 | 157 % | 4,53 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce à fenêtre, caméra en mouvement : écart à l'image exacte (qualité low) | 0 | 0,642 | 0,642 | 856 % | 0,497 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce à fenêtre, caméra en mouvement : écart à l'image exacte (qualité medium) | 0 | 0,168 | 0,168 | 224 % | 1,25 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce à fenêtre, caméra en mouvement : écart à l'image exacte (qualité ultra) | 0 | 0,0559 | 0,0559 | 74,6 % | 8,44 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Miroir, caméra immobile : écart à l'image exacte (qualité high) | 0 | 0,0455 | 0,0455 | 90,9 % | 5,97 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Miroir, caméra immobile : écart à l'image exacte (qualité low) | 0 | 0,212 | 0,212 | 425 % | 0,342 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Miroir, caméra immobile : écart à l'image exacte (qualité medium) | 0 | 0,107 | 0,107 | 214 % | 1,2 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Miroir, caméra immobile : écart à l'image exacte (qualité ultra) | 0 | 0,0204 | 0,0204 | 40,9 % | 6,68 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Miroir, caméra en mouvement : écart à l'image exacte (qualité high) | 0 | 0,0456 | 0,0456 | 60,8 % | 5,97 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Miroir, caméra en mouvement : écart à l'image exacte (qualité low) | 0 | 0,212 | 0,212 | 283 % | 0,342 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Miroir, caméra en mouvement : écart à l'image exacte (qualité medium) | 0 | 0,107 | 0,107 | 143 % | 1,2 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Miroir, caméra en mouvement : écart à l'image exacte (qualité ultra) | 0 | 0,0287 | 0,0287 | 38,2 % | 6,68 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Métaux rugueux, caméra immobile : écart à l'image exacte (qualité high) | 0 | 0,0699 | 0,0699 | 140 % | 7,76 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Métaux rugueux, caméra immobile : écart à l'image exacte (qualité low) | 0 | 0,185 | 0,185 | 370 % | 0,419 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Métaux rugueux, caméra immobile : écart à l'image exacte (qualité medium) | 0 | 0,138 | 0,138 | 276 % | 1,78 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Métaux rugueux, caméra immobile : écart à l'image exacte (qualité ultra) | 0 | 0,0339 | 0,0339 | 67,7 % | 7,03 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Métaux rugueux, caméra en mouvement : écart à l'image exacte (qualité high) | 0 | 0,07 | 0,07 | 93,3 % | 7,76 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Métaux rugueux, caméra en mouvement : écart à l'image exacte (qualité low) | 0 | 0,185 | 0,185 | 247 % | 0,419 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Métaux rugueux, caméra en mouvement : écart à l'image exacte (qualité medium) | 0 | 0,139 | 0,139 | 185 % | 1,78 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Métaux rugueux, caméra en mouvement : écart à l'image exacte (qualité ultra) | 0 | 0,0442 | 0,0442 | 58,9 % | 7,03 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Verre, caméra immobile : écart à l'image exacte (qualité high) | 0 | 0,135 | 0,135 | 270 % | 6,95 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Verre, caméra immobile : écart à l'image exacte (qualité low) | 0 | 0,267 | 0,267 | 535 % | 0,59 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Verre, caméra immobile : écart à l'image exacte (qualité medium) | 0 | 0,143 | 0,143 | 285 % | 1,92 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Verre, caméra immobile : écart à l'image exacte (qualité ultra) | 0 | 0,0323 | 0,0323 | 64,7 % | 11,1 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Verre, caméra en mouvement : écart à l'image exacte (qualité high) | 0 | 0,136 | 0,136 | 181 % | 6,95 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Verre, caméra en mouvement : écart à l'image exacte (qualité low) | 0 | 0,267 | 0,267 | 357 % | 0,59 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Verre, caméra en mouvement : écart à l'image exacte (qualité medium) | 0 | 0,143 | 0,143 | 191 % | 1,92 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Verre, caméra en mouvement : écart à l'image exacte (qualité ultra) | 0 | 0,0459 | 0,0459 | 61,2 % | 11,1 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Dehors au soleil, caméra immobile : écart à l'image exacte (qualité high) | 0 | 0,0632 | 0,0632 | 126 % | 3,94 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Dehors au soleil, caméra immobile : écart à l'image exacte (qualité low) | 0 | 0,254 | 0,254 | 507 % | 0,474 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Dehors au soleil, caméra immobile : écart à l'image exacte (qualité medium) | 0 | 0,115 | 0,115 | 231 % | 1,35 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Dehors au soleil, caméra immobile : écart à l'image exacte (qualité ultra) | 0 | 0,036 | 0,036 | 72 % | 6,04 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Dehors au soleil, caméra en mouvement : écart à l'image exacte (qualité high) | 0 | 0,0634 | 0,0634 | 84,6 % | 3,94 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Dehors au soleil, caméra en mouvement : écart à l'image exacte (qualité low) | 0 | 0,254 | 0,254 | 338 % | 0,474 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Dehors au soleil, caméra en mouvement : écart à l'image exacte (qualité medium) | 0 | 0,117 | 0,117 | 156 % | 1,35 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Dehors au soleil, caméra en mouvement : écart à l'image exacte (qualité ultra) | 0 | 0,057 | 0,057 | 76,1 % | 6,04 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Salle aux lampes, caméra immobile : écart à l'image exacte (qualité high) | 0 | 0,115 | 0,115 | 230 % | 9,28 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Salle aux lampes, caméra immobile : écart à l'image exacte (qualité low) | 0 | 0,451 | 0,451 | 902 % | 0,711 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Salle aux lampes, caméra immobile : écart à l'image exacte (qualité medium) | 0 | 0,183 | 0,183 | 365 % | 1,69 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Salle aux lampes, caméra immobile : écart à l'image exacte (qualité ultra) | 0 | 0,0498 | 0,0498 | 99,5 % | 12,5 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Salle aux lampes, caméra en mouvement : écart à l'image exacte (qualité high) | 0 | 0,116 | 0,116 | 155 % | 9,28 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Salle aux lampes, caméra en mouvement : écart à l'image exacte (qualité low) | 0 | 0,451 | 0,451 | 601 % | 0,711 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Salle aux lampes, caméra en mouvement : écart à l'image exacte (qualité medium) | 0 | 0,185 | 0,185 | 246 % | 1,69 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Salle aux lampes, caméra en mouvement : écart à l'image exacte (qualité ultra) | 0 | 0,0461 | 0,0461 | 61,5 % | 12,5 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Rue mouillée la nuit, caméra immobile : écart à l'image exacte (qualité high) | 0 | 0,127 | 0,127 | 253 % | 7,73 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Rue mouillée la nuit, caméra immobile : écart à l'image exacte (qualité low) | 0 | 0,459 | 0,459 | 918 % | 0,464 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Rue mouillée la nuit, caméra immobile : écart à l'image exacte (qualité medium) | 0 | 0,307 | 0,307 | 614 % | 1,51 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Rue mouillée la nuit, caméra immobile : écart à l'image exacte (qualité ultra) | 0 | 0,0422 | 0,0422 | 84,3 % | 13,9 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Rue mouillée la nuit, caméra en mouvement : écart à l'image exacte (qualité high) | 0 | 0,151 | 0,151 | 202 % | 7,73 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Rue mouillée la nuit, caméra en mouvement : écart à l'image exacte (qualité low) | 0 | 0,459 | 0,459 | 612 % | 0,464 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Rue mouillée la nuit, caméra en mouvement : écart à l'image exacte (qualité medium) | 0 | 0,304 | 0,304 | 405 % | 1,51 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Rue mouillée la nuit, caméra en mouvement : écart à l'image exacte (qualité ultra) | 0 | 0,0636 | 0,0636 | 84,9 % | 13,9 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Marché de nuit, caméra immobile : écart à l'image exacte (qualité high) | 0 | 0,145 | 0,145 | 289 % | 5,41 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Marché de nuit, caméra immobile : écart à l'image exacte (qualité low) | 0 | 0,172 | 0,172 | 344 % | 0,876 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Marché de nuit, caméra immobile : écart à l'image exacte (qualité medium) | 0 | 0,158 | 0,158 | 315 % | 1,82 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Marché de nuit, caméra immobile : écart à l'image exacte (qualité ultra) | 0 | 0,0436 | 0,0436 | 87,3 % | 13,3 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Marché de nuit, caméra en mouvement : écart à l'image exacte (qualité high) | 0 | 0,145 | 0,145 | 194 % | 5,41 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Marché de nuit, caméra en mouvement : écart à l'image exacte (qualité low) | 0 | 0,172 | 0,172 | 230 % | 0,876 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Marché de nuit, caméra en mouvement : écart à l'image exacte (qualité medium) | 0 | 0,153 | 0,153 | 204 % | 1,82 ms par image | suivi | tracé de chemins du moteur (phase 149), écart FLIP |
| Marché de nuit, caméra en mouvement : écart à l'image exacte (qualité ultra) | 0 | 0,0611 | 0,0611 | 81,4 % | 13,3 ms par image | juste | tracé de chemins du moteur (phase 149), écart FLIP |
| Pièce de référence, jour : coin du plafond | 1021 lux | – | – | – | – | phase 186 | calcul de référence 11, docs/references-calculees/docs/11_lumiere.md |
| Pièce de référence, jour : tapis au soleil | 56894 lux | – | – | – | – | phase 186 | calcul de référence 11, docs/references-calculees/docs/11_lumiere.md |
| Pièce de référence, jour : sous la table | 31,9 lux | – | – | – | – | phase 186 | calcul de référence 11, docs/references-calculees/docs/11_lumiere.md |

<a id="physique"></a>

## Lois de la physique

Fidèle : les 22 mesures sont dans leur tolérance.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Chute de 2 s dans le vide : distance | 19,6 m | 19,6 m | 0,000007 % | 0,000674 % | 0,585 ms par essai | juste | ½ g t² |
| Chute de 2 s dans le vide : vitesse | 19,6 m/s | 19,6 m/s | 0,000008 % | 0,000823 % | 0,585 ms par essai | juste | g t |
| Chute : énergie de mouvement sur énergie de chute | 1 | 1 | 0,00001 % | 0,000972 % | 0,585 ms par essai | juste | conservation de l'énergie |
| Pendule : période | 2,07 s | 2,07 s | 0,0605 % | 6,05 % | 11,5 ms par essai | juste | 2π √(L/g), corrigée de l'amplitude |
| Pendule : énergie après dix battements | 2,3 J | 2,21 J | 3,56 % | 71,2 % | 11,5 ms par essai | juste | conservation de l'énergie |
| Pendule : allongement du fil | 0 m | 0,000003 m | 0,000003 m | 0,0501 % | 11,5 ms par essai | juste | fil sans élasticité |
| Balle lâchée : premier rebond | 0,64 m | 0,64 m | 0,00134 % | 0,134 % | 0,433 ms par essai | juste | e² h |
| Balle lâchée : deuxième rebond | 0,41 m | 0,41 m | 0,00278 % | 0,278 % | 0,433 ms par essai | juste | e⁴ h |
| Pente où une caisse se met à glisser | 26,6 ° | 26,7 ° | 0,358 % | 9,51 % | 8,11 ms par essai | juste | arctan µ (Coulomb) |
| Frottement mesuré pendant la glissade | 0,5 | 0,5 | 0,000012 % | 0,00119 % | 8,11 ms par essai | juste | µ du matériau (Coulomb) |
| Deux boules : quantité de mouvement après le choc | 396 kg·m/s | 396 kg·m/s | 0,000014 % | 0,014 % | 0,499 ms par essai | juste | conservation de la quantité de mouvement |
| Deux boules : vitesse de la première | -1,33 m/s | -1,33 m/s | 0,000019 % | 0,000499 % | 0,499 ms par essai | juste | choc à restitution connue (Newton) |
| Deux boules : vitesse de la seconde | 2,67 m/s | 2,67 m/s | 0,000007 % | 0,000711 % | 0,499 ms par essai | juste | choc à restitution connue (Newton) |
| Deux boules : énergie après le choc | 739 J | 739 J | 0,000009 % | 0,000466 % | 0,499 ms par essai | juste | choc à restitution connue (Newton) |
| Pile de caisses : déplacement au repos | 0 m | 0,000021 m | 0,000021 m | 2,09 % | 46,7 ms par essai | juste | équilibre : une pile posée ne bouge pas |
| Pile de caisses : tremblement | 0 m/s | 0,000037 m/s | 0,000037 m/s | 0,743 % | 46,7 ms par essai | juste | équilibre : vitesse nulle |
| Pile de caisses : enfoncement | 0 m | 0,00221 m | 0,00221 m | 44,2 % | 46,7 ms par essai | juste | deux solides ne se traversent pas |
| Corps articulé en vol : quantité de mouvement | 8,01 kg·m/s | 8,01 kg·m/s | 0,000012 % | 0,0119 % | 5,43 ms par essai | juste | conservation de la quantité de mouvement |
| Corps articulé en vol : dérive du centre de masse | 0 m | 0,000001 m | 0,000001 m | 0,0107 % | 5,43 ms par essai | juste | première loi de Newton |
| Corps articulé en vol : moment cinétique après 5 s | 4,6 kg·m²/s | 4,56 kg·m²/s | 0,916 % | 91,6 % | 5,43 ms par essai | juste | conservation du moment cinétique |
| Corps articulé en vol : énergie après 5 s | 11,4 J | 11,3 J | 1,07 % | 21,5 % | 5,43 ms par essai | juste | conservation de l'énergie |
| Corps articulé en vol : jeu des articulations | 0 m | 0,000012 m | 0,000012 m | 0,243 % | 5,43 ms par essai | juste | articulations rigides |

<a id="essais"></a>

## Dix essais de physique

Fidèle : les 35 mesures sont dans leur tolérance.

Fiche : `docs/reference-physique/README.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Chute de 6 m dans le vide : boule de bowling | 1,11 s | 1,11 s | 0,00262 % | 0,174 % | 23,6 ms par essai | juste | √(2 h / g) |
| Chute de 6 m dans le vide : ballon de plage | 1,11 s | 1,11 s | 0,00262 % | 0,174 % | 23,6 ms par essai | juste | √(2 h / g) |
| Chute de 6 m dans le vide : feuille de papier | 1,11 s | 1,12 s | 1,08 % | 72 % | 23,6 ms par essai | juste | √(2 h / g) |
| Chute de 6 m dans l'air : boule de bowling | 1,11 s | 1,11 s | 0,0189 % | 0,628 % | 23,6 ms par essai | juste | traînée quadratique |
| Chute de 6 m dans l'air : ballon de plage | 1,52 s | 1,52 s | 0,0163 % | 0,743 % | 23,6 ms par essai | juste | traînée quadratique |
| Super balle lâchée de 2,5 m, restitution 0,88 : premier rebond | 1,94 m | 1,94 m | 0,000011 % | 0,000561 % | 11 ms par essai | juste | e² h |
| Basket lâché de 2,5 m, restitution 0,78 : premier rebond | 1,52 m | 1,52 m | 0,000005 % | 0,000267 % | 11 ms par essai | juste | e² h |
| Pétanque lâchée de 2,5 m, restitution 0,35 : premier rebond | 0,306 m | 0,306 m | 0,000002 % | 0,000095 % | 11 ms par essai | juste | e² h |
| Médecine-ball lâché de 2,5 m, restitution 0,15 : premier rebond | 0,0563 m | 0,0563 m | 0,000019 % | 0,000941 % | 11 ms par essai | juste | e² h |
| Saut à 3 m/s, Lune : hauteur | 2,78 m | 2,78 m | 0,000028 % | 0,0014 % | 9,91 ms par essai | juste | v² / 2 g |
| Saut à 3 m/s, Mars : hauteur | 1,21 m | 1,21 m | 0,000012 % | 0,000581 % | 9,91 ms par essai | juste | v² / 2 g |
| Saut à 3 m/s, Terre : hauteur | 0,459 m | 0,459 m | 0,000001 % | 0,00005 % | 9,91 ms par essai | juste | v² / 2 g |
| Saut à 3 m/s, Jupiter : hauteur | 0,182 m | 0,182 m | 0,000003 % | 0,000134 % | 9,91 ms par essai | juste | v² / 2 g |
| Caisse poussée à 250 N pendant 0,6 s, carton : distance | 7,31 m | 7,27 m | 0,565 % | 18,8 % | 7,43 ms par essai | juste | Newton et Coulomb |
| Caisse poussée à 250 N pendant 0,6 s, bois : distance | 1,26 m | 1,25 m | 0,977 % | 32,6 % | 7,43 ms par essai | juste | Newton et Coulomb |
| Caisse poussée à 250 N pendant 0,6 s, acier : distance | 0 m | 0,000009 m | 0,000009 m | 0,882 % | 7,43 ms par essai | juste | Newton et Coulomb |
| Pente de 10° : cube sans frottement | 2,65 s | 2,65 s | 0,0788 % | 6,27 % | 20,2 ms par essai | juste | glissade |
| Pente de 10° : boule pleine | 3,14 s | 3,14 s | 0,0514 % | 4,84 % | 20,2 ms par essai | juste | roulement sans glisser |
| Pente de 10° : cylindre plein | 3,25 s | 3,25 s | 0,06 % | 5,85 % | 20,2 ms par essai | juste | roulement sans glisser |
| Pente de 10° : anneau creux | 3,75 s | 3,75 s | 0,0556 % | 6,26 % | 20,2 ms par essai | juste | roulement sans glisser |
| Tir à 45°, 20 m/s, vide (théorie) : portée | 40,8 m | 40,8 m | 0,000043 % | 0,00214 % | 7,45 ms par essai | juste | v² / g |
| Tir à 45°, 20 m/s, boule acier 5 kg : portée | 40,1 m | 40,1 m | 0,00321 % | 0,16 % | 7,45 ms par essai | juste | traînée quadratique |
| Tir à 45°, 20 m/s, ballon foot 430 g : portée | 29,1 m | 29,1 m | 0,0632 % | 3,16 % | 7,45 ms par essai | juste | traînée quadratique |
| Tir à 45°, 20 m/s, ballon plage 100 g : portée | 4,88 m | 4,9 m | 0,265 % | 13,3 % | 7,45 ms par essai | juste | traînée quadratique |
| Balle 1 kg lancée sur un mur de 15 caisses : caisses emportées | 0 | 0 | 0 | 0 % | 16,2 ms par essai | juste | même essai calculé par un autre solveur |
| Boulet 60 kg lancé sur un mur de 15 caisses : caisses emportées | 14 | 15 | 7,14 % | 25 % | 16,2 ms par essai | juste | même essai calculé par un autre solveur |
| Flottaison, polystyrène : part immergée | 3 % | 3 % | 0,000238 % | 0,000356 % | 94,6 ms par essai | juste | Archimède |
| Flottaison, pin : part immergée | 50 % | 50 % | 0,0345 % | 0,861 % | 94,6 ms par essai | juste | Archimède |
| Flottaison, glace : part immergée | 91,7 % | 91,7 % | 0,042 % | 1,92 % | 94,6 ms par essai | juste | Archimède |
| Flottaison, densité 1 : part immergée | 100 % | 100 % | 0 % | 0 % | 94,6 ms par essai | juste | Archimède |
| Flottaison, acier : part immergée | 100 % | 100 % | 0 % | 0 % | 94,6 ms par essai | juste | Archimède |
| Avion : vitesse au décollage | 30,2 m/s | 30,2 m/s | 0,00234 % | 0,0707 % | 16,3 ms par essai | juste | portance égale au poids |
| Aile : portance maximale (Cz) | 1,55 | 1,55 | 0,00898 % | 0,697 % | 17,6 ms par essai | juste | courbe de portance de l'essai |
| Aile décrochée : portance au-delà de 24° | 0,75 | 0,75 | 0 % | 0 % | 17,6 ms par essai | juste | courbe de portance de l'essai |
| Décrochage : altitude perdue | 50,1 m | 50,2 m | 0,157 % | 3,94 % | 17,6 ms par essai | juste | trajectoire de référence |

<a id="detail"></a>

## Simulation à détail variable

Fidèle : les 12 mesures sont dans leur tolérance.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Balle molle, calcul complet : volume | 0,113 m³ | 0,113 m³ | 0 % | 0 % | 3,14 ms par tick | juste | calcul complet du même objet |
| Balle molle, calcul complet : écart de place finale, en part de la chute | 0 % | 0 % | 0 % | 0 % | 3,14 ms par tick | juste | calcul complet du même objet |
| Balle molle, détail variable : volume | 0,113 m³ | 0,113 m³ | 0,0311 % | 3,11 % | 1,84 ms par tick | juste | calcul complet du même objet |
| Balle molle, détail variable : écart de place finale, en part de la chute | 0 % | 0,155 % | 0,155 % | 15,5 % | 1,84 ms par tick | juste | calcul complet du même objet |
| Balle molle, détail le plus grossier : volume | 0,113 m³ | 0,113 m³ | 0,0256 % | 2,56 % | 0,613 ms par tick | juste | calcul complet du même objet |
| Balle molle, détail le plus grossier : écart de place finale, en part de la chute | 0 % | 0,175 % | 0,175 % | 17,5 % | 0,613 ms par tick | juste | calcul complet du même objet |
| Bloc mou, calcul complet : volume | 0,144 m³ | 0,144 m³ | 0 % | 0 % | 0,87 ms par tick | juste | calcul complet du même objet |
| Bloc mou, calcul complet : écart de place finale, en part de la chute | 0 % | 0 % | 0 % | 0 % | 0,87 ms par tick | juste | calcul complet du même objet |
| Bloc mou, détail variable : volume | 0,144 m³ | 0,144 m³ | 0,000404 % | 0,0404 % | 0,553 ms par tick | juste | calcul complet du même objet |
| Bloc mou, détail variable : écart de place finale, en part de la chute | 0 % | 0,0805 % | 0,0805 % | 8,05 % | 0,553 ms par tick | juste | calcul complet du même objet |
| Bloc mou, détail le plus grossier : volume | 0,144 m³ | 0,144 m³ | 0,00906 % | 0,906 % | 0,345 ms par tick | juste | calcul complet du même objet |
| Bloc mou, détail le plus grossier : écart de place finale, en part de la chute | 0 % | 0,0939 % | 0,0939 % | 9,39 % | 0,345 ms par tick | juste | calcul complet du même objet |

<a id="voiture"></a>

## Voiture

Fidèle : les 5 mesures sont dans leur tolérance. 7 références pas encore branchées.

Fiche : `docs/reference-corps-voiture/README.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Berline, arrêt depuis 100 km/h : distance | 39,3 m | 40 m | 1,81 % | 36,1 % | 5,7 ms par essai | juste | v² / 2 µ g, freins et pneus du préréglage (banc de la phase 118) |
| Berline, virage à la limite : accélération | 0,963 g | 0,9 g | 6,53 % | 65,3 % | 5,7 ms par essai | juste | équilibre de Coulomb : µ g, transfert de charge et appui compris (banc de la phase 118) |
| Berline, virage à la limite à 100 km/h : rayon | 77,3 m | 82,7 m | 6,99 % | 69,9 % | 5,7 ms par essai | juste | v² / a (banc de la phase 118) |
| Sportive, arrêt depuis 100 km/h : distance | 34,2 m | 34,8 m | 1,62 % | 32,5 % | 3,62 ms par essai | juste | v² / 2 µ g, freins et pneus du préréglage (banc de la phase 118) |
| Sportive, virage à la limite : accélération | 1,11 g | 1,02 g | 8,19 % | 81,9 % | 3,62 ms par essai | juste | équilibre de Coulomb : µ g, transfert de charge et appui compris (banc de la phase 118) |
| Berline de la vidéo, à l'arrêt : charge d'une roue avant | 3300 N | – | – | – | – | phase 182 | vidéo du mainteneur, valeur affichée |
| Berline de la vidéo, à l'arrêt : charge d'une roue arrière | 2850 N | – | – | – | – | phase 182 | vidéo du mainteneur, valeur affichée |
| Berline de la vidéo : décélération au freinage | 1 g | – | – | – | – | phase 182 | vidéo du mainteneur, valeur affichée |
| Berline de la vidéo : plongée au freinage | 2,7 ° | – | – | – | – | phase 182 | vidéo du mainteneur, valeur affichée |
| Berline de la vidéo, 54 km/h à gauche : accélération | 0,81 g | – | – | – | – | phase 182 | vidéo du mainteneur, valeur affichée |
| Berline de la vidéo, 54 km/h à gauche : roulis | 4,3 ° | – | – | – | – | phase 182 | vidéo du mainteneur, valeur affichée |
| Berline de la vidéo : rayon de braquage | 4,5 m | – | – | – | – | phase 182 | vidéo du mainteneur, valeur affichée |

<a id="moteur"></a>

## Moteur de voiture

Fidèle : les 3 mesures sont dans leur tolérance. 10 références pas encore branchées.

Fiche : `docs/references-calculees/docs/17_moteur.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Explosions entendues à 850 tr/min | 28,3 Hz | 28,6 Hz | 0,817 % | 57,9 % | 1,7 ms par seconde de son | juste | régime / 30, quatre cylindres à quatre temps ; pas de mesure du banc : 0,73 Hz |
| Explosions entendues à 3 000 tr/min | 100 Hz | 100 Hz | 0,342 % | 85,4 % | 1,76 ms par seconde de son | juste | régime / 30, quatre cylindres à quatre temps ; pas de mesure du banc : 0,73 Hz |
| Explosions entendues à 6 000 tr/min | 200 Hz | 200 Hz | 0,0244 % | 12,2 % | 1,8 ms par seconde de son | juste | régime / 30, quatre cylindres à quatre temps ; pas de mesure du banc : 0,73 Hz |
| Régime de ralenti | 861 tr/min | – | – | – | – | phase 183 | calcul de référence 17, docs/references-calculees/docs/17_moteur.md |
| Régime au démarreur | 150 à 250 tr/min | – | – | – | – | phase 183 | vidéo du mainteneur |
| Premier coup de gaz : pic | 3540 tr/min | – | – | – | – | phase 183 | calcul de référence 17, docs/references-calculees/docs/17_moteur.md |
| Deuxième coup de gaz : pic | 4215 tr/min | – | – | – | – | phase 183 | calcul de référence 17, docs/references-calculees/docs/17_moteur.md |
| Troisième coup de gaz : pic | 5890 tr/min | – | – | – | – | phase 183 | calcul de référence 17, docs/references-calculees/docs/17_moteur.md |
| Plus forte accélération en 1re | 0,526 g | – | – | – | – | phase 182 | calcul de référence 17, docs/references-calculees/docs/17_moteur.md |
| Plus forte accélération en 2e | 0,318 g | – | – | – | – | phase 182 | calcul de référence 17, docs/references-calculees/docs/17_moteur.md |
| Plus forte accélération en 3e | 0,204 g | – | – | – | – | phase 182 | calcul de référence 17, docs/references-calculees/docs/17_moteur.md |
| Régime en 1re à 32 km/h | 3572 tr/min | – | – | – | – | phase 182 | calcul de référence 17, docs/references-calculees/docs/17_moteur.md |
| De 0 à 100 km/h | 8 s | – | – | – | – | phase 182 | calcul de référence 17, docs/references-calculees/docs/17_moteur.md |

<a id="sons"></a>

## Sons du monde et relief

Fidèle : les 21 mesures sont dans leur tolérance. 1 référence pas encore branchée.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Caisse tombée à plat : vitesse du choc | 4,43 m/s | 4,17 m/s | 5,87 % | 39,2 % | 858 ms par essai | juste | √(2 g h) |
| Barre d'acier de 40 cm : note | 664 Hz | 664 Hz | 0,0078 % | 0,78 % | 858 ms par essai | juste | Euler-Bernoulli, barre libre |
| Barre d'acier de 40 cm : deuxième vibration | 1830 Hz | 1830 Hz | 0 % | 0 % | 858 ms par essai | juste | Euler-Bernoulli, barre libre |
| Bille d'acier : durée du contact | 69,2 µs | 69 µs | 0,267 % | 13,3 % | 858 ms par essai | juste | Hertz |
| Amortissement de l'acier | 0,000462 | 0,000463 | 0,101 % | 0,675 % | 858 ms par essai | juste | facteur de perte du matériau (bibliothèque des matières réelles) |
| Amortissement du verre | 0,0012 | 0,0012 | 0,000804 % | 0,00536 % | 858 ms par essai | juste | facteur de perte du matériau (bibliothèque des matières réelles) |
| Amortissement du chêne | 0,0129 | 0,0129 | 0,106 % | 0,704 % | 858 ms par essai | juste | facteur de perte du matériau (bibliothèque des matières réelles) |
| Amortissement du plexiglas | 0,0305 | 0,0305 | 0,068 % | 0,453 % | 858 ms par essai | juste | facteur de perte du matériau (bibliothèque des matières réelles) |
| Amortissement du caoutchouc | 0,123 | 0,123 | 0,118 % | 0,787 % | 858 ms par essai | juste | facteur de perte du matériau (bibliothèque des matières réelles) |
| Retard d'une oreille à l'autre, pire direction | 580 µs | 631 µs | 8,73 % | 84,5 % | 2503 ms par essai | juste | Woodworth, tête sphérique |
| Écart de niveau entre les oreilles à 500 Hz, pire direction | 1,8 dB | 4,9 dB | 172 % | 77,5 % | 2503 ms par essai | juste | sphère de Duda et Martens |
| Écart de niveau entre les oreilles à 1 000 Hz, pire direction | 2,85 dB | 6,09 dB | 114 % | 81 % | 2503 ms par essai | juste | sphère de Duda et Martens |
| Direction reconnue en tournant la tête | 80 à 100 % | 92,8 % | 0 % | 0 % | 2503 ms par essai | juste | critère de la phase 129 : 80 % au moins |
| Pièce de brique : réverbération, pire bande | 11,8 s | 11,5 s | 2,53 % | 25,3 % | 2503 ms par essai | juste | Sabine |
| Porte de bois fermée : aigus perdus en plus des graves | 6 à 30 dB | 11,8 dB | 0 dB | 0 % | 2503 ms par essai | juste | loi de masse ; critère de la phase 129 : 6 dB au moins |
| Bruit lointain : retard | 0,5 s | 0,5 s | 0,000417 % | 0,209 % | 2503 ms par essai | juste | distance / vitesse du son |
| Source qui passe : fréquence entendue | 1096 Hz | 1096 Hz | 0,000245 % | 0,123 % | 2503 ms par essai | juste | Doppler |
| Plaque de duralumin frappée : écart moyen des notes | 0 à 5 % | 0,942 % | 0 % | 0 % | 0,0075 ms par essai | juste | Ege, Boutillon et David (2009), arXiv:0909.0885, tableau 2 ; critère de la phase 195 |
| Plaque d'acier frappée : écart moyen des notes | 0 à 5 % | 2,63 % | 0 % | 0 % | 0,0043 ms par essai | juste | Free Vibration of Steel Plate Under Free-Free Condition ; critère de la phase 195 |
| Plaque d'aluminium pendue et frappée : écart moyen des notes | 0 à 5 % | 3,06 % | 0 % | 0 % | 0,026 ms par essai | juste | Castro, Zenodo, doi:10.5281/zenodo.7758683, CC BY 4.0 ; critère de la phase 195 |
| Verre à pied frappé : écart moyen des notes | 0 à 5 % | 2,9 % | 0 % | 0 % | 0,0026 ms par essai | juste | Acta Acustica 10 (2026), aacus250111, tableau 1 ; critère de la phase 195 |
| Verre à pied frappé : écart moyen des durées | 0 à 25 % | – | – | – | – | phase 195 | Acta Acustica 10 (2026), aacus250111, tableau 1 ; critère de la phase 195 |

<a id="liquides"></a>

## Liquides

Fidèle : les 6 mesures sont dans leur tolérance.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Barrage rompu : avance du front, pire instant | 1,44 largeurs | 1,63 largeurs | 13,4 % | 79,1 % | 589 ms par seconde simulée | juste | Martin et Moyce, 1952 (mesure) |
| Miel sur une pente : vitesse, pire hauteur | 0,0185 m/s | 0,0194 m/s | 4,37 % | 17,5 % | 1636 ms par seconde simulée | juste | Nusselt |
| Flaque épaisse : rayon, pire instant | 0,0525 m | 0,05 m | 4,76 % | 68 % | 609 ms par seconde simulée | juste | Huppert, 1982 |
| Goutte étirée sans pesanteur : demi-période | 0,131 s | 0,137 s | 5 % | 31,2 % | 334 ms par seconde simulée | juste | Rayleigh |
| Miel et eau versés ensemble, qualité ultra : durée d'une image | 0 ms | 9 ms | 9 ms | 53,9 % | 10,6 ms par image | juste | 60 images par seconde (banc_ecoulement) |
| Miel et eau versés ensemble : images en retard | 0 % | 0,278 % | 0,278 % | 27,8 % | 6,67 ms par image | juste | 60 images par seconde (banc_ecoulement) |

<a id="casse"></a>

## Casser comme en laboratoire

Fidèle : les 30 mesures sont dans leur tolérance.

Fiche : `docs/wiki/Casse-en-laboratoire.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Poutre de béton de 40 mm, entaille de 30 % : résistance | 3,68 MPa | 3,46 MPa | 5,93 % | 39,5 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 40 mm, entaille de 15 % : résistance | 5,38 MPa | 4,95 MPa | 7,94 % | 52,9 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 40 mm, entaille de 7,5 % : résistance | 6,69 MPa | 5,79 MPa | 13,5 % | 90,1 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 93 mm, entaille de 30 % : résistance | 3,04 MPa | 3,01 MPa | 1,14 % | 7,59 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 93 mm, entaille de 15 % : résistance | 4,54 MPa | 4,28 MPa | 5,83 % | 38,9 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 93 mm, entaille de 7,5 % : résistance | 5,49 MPa | 4,98 MPa | 9,28 % | 61,9 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 215 mm, entaille de 30 % : résistance | 2,55 MPa | 2,55 MPa | 0,182 % | 1,21 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 215 mm, entaille de 15 % : résistance | 3,68 MPa | 3,6 MPa | 2,21 % | 14,7 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 215 mm, entaille de 7,5 % : résistance | 4,59 MPa | 4,18 MPa | 8,85 % | 59 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 500 mm, entaille de 30 % : résistance | 1,88 MPa | 2,1 MPa | 11,9 % | 79 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 500 mm, entaille de 15 % : résistance | 2,93 MPa | 3 MPa | 2,26 % | 15,1 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 500 mm, entaille de 7,5 % : résistance | 3,63 MPa | 3,55 MPa | 2,25 % | 15 % | 2,01 ms par essai | juste | Hoover et Bažant (2013), 12 poutres entaillées |
| Poutre de béton de 80 mm, entaille de 25 % : résistance | 3,61 MPa | 3,11 MPa | 13,9 % | 92,5 % | 2,01 ms par essai | juste | García-Álvarez, Gettu et Carol (2012) |
| Poutre de béton de 160 mm, entaille de 25 % : résistance | 2,66 MPa | 2,73 MPa | 2,8 % | 18,7 % | 2,01 ms par essai | juste | García-Álvarez, Gettu et Carol (2012) |
| Poutre de béton de 320 mm, entaille de 25 % : résistance | 2,36 MPa | 2,36 MPa | 0,183 % | 1,22 % | 2,01 ms par essai | juste | García-Álvarez, Gettu et Carol (2012) |
| Énergie prise par une fissure du béton | 72,5 J/m² | 68,4 J/m² | 5,66 % | 56,6 % | 2,01 ms par essai | juste | Hoover et Bažant (2013) |
| Travail avant rupture : pin à encens | 72 kJ/m³ | 70,2 kJ/m³ | 2,57 % | 7,56 % | 2,01 ms par essai | juste | Wood Handbook, tableau 5-3a ; varie de 34 % d'un arbre à l'autre |
| Travail avant rupture : pin des marais | 81 kJ/m³ | 67,1 kJ/m³ | 17,2 % | 50,5 % | 2,01 ms par essai | juste | Wood Handbook, tableau 5-3a ; varie de 34 % d'un arbre à l'autre |
| Travail avant rupture : pin ponderosa | 49 kJ/m³ | 50,6 kJ/m³ | 3,18 % | 9,34 % | 2,01 ms par essai | juste | Wood Handbook, tableau 5-3a ; varie de 34 % d'un arbre à l'autre |
| Travail avant rupture : pin blanc | 47 kJ/m³ | 44,7 kJ/m³ | 4,96 % | 14,6 % | 2,01 ms par essai | juste | Wood Handbook, tableau 5-3a ; varie de 34 % d'un arbre à l'autre |
| Travail avant rupture : chêne rouge | 100 kJ/m³ | 89,9 kJ/m³ | 10,1 % | 29,7 % | 2,01 ms par essai | juste | Wood Handbook, tableau 5-3a ; varie de 34 % d'un arbre à l'autre |
| Travail avant rupture : épicéa de Sitka | 65 kJ/m³ | 53,7 kJ/m³ | 17,5 % | 51,3 % | 2,01 ms par essai | juste | Wood Handbook, tableau 5-3a ; varie de 34 % d'un arbre à l'autre |
| Verre trempé à 100 MPa : morceaux dans 50 × 50 mm | 93 morceaux | 82,7 morceaux | 11,1 % | 55,5 % | 2,01 ms par essai | juste | Mognato et al. (2011) : 4,5·σ − 357 |
| Pin blanc en flexion : résistance | 59 MPa | 59,2 MPa | 0,337 % | 3,37 % | 2,01 ms par essai | juste | résistance mesurée, Wood Handbook |
| Pin blanc en compression : résistance | 33,1 MPa | 32,5 MPa | 1,86 % | 18,6 % | 2,01 ms par essai | juste | résistance mesurée, Wood Handbook |
| Béton en flexion : résistance | 5,25 MPa | 4,58 MPa | 12,8 % | 85,4 % | 2,01 ms par essai | juste | EN 1992-1-1, 3.23 : petite poutre |
| Béton en compression : résistance | 43,5 MPa | 43,4 MPa | 0,264 % | 1,76 % | 2,01 ms par essai | juste | résistance mesurée du béton |
| Verre ordinaire en flexion : résistance | 41 MPa | 41,7 MPa | 1,62 % | 16,2 % | 2,01 ms par essai | juste | résistance mesurée du verre à vitre |
| Verre trempé en flexion : résistance | 171 MPa | 141 MPa | 17,5 % | 87,7 % | 2,01 ms par essai | juste | Mognato et al. (2011) : 1,11·trempe + 60 MPa |
| Acier de construction en traction : résistance | 360 MPa | 361 MPa | 0,202 % | 2,02 % | 2,01 ms par essai | juste | EN 10025-2, S235JR |

<a id="choc"></a>

## Choc de voiture

Fiche : `docs/references-calculees/docs/12_choc.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Mur à 56 km/h : décélération la plus forte | 38 g | – | – | – | – | phase 187 | essais réels de la fiche 12 |
| Mur à 56 km/h : instant du pic | 51 ms | – | – | – | – | phase 187 | essais réels de la fiche 12 |
| Mur à 56 km/h : durée du choc | 98 ms | – | – | – | – | phase 187 | essais réels de la fiche 12 |
| Mur à 56 km/h : restitution | 0,12 | – | – | – | – | phase 187 | essais réels de la fiche 12 |
| Poteau de côté : décélération la plus forte | 17,5 g | – | – | – | – | phase 187 | essais réels de la fiche 12 |
| Poteau de côté : restitution | 0,169 | – | – | – | – | phase 187 | essais réels de la fiche 12 |

<a id="grains"></a>

## Sable, neige et boue

Fiche : `docs/references-calculees/docs/13_sable_neige_boue.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Tas de sable : angle au repos | 34 ° | – | – | – | – | phase 188 | fiche 13, mesures publiées et calcul |
| Colonne de sable effondrée : rayon | 29,3 cm | – | – | – | – | phase 188 | fiche 13, mesures publiées et calcul |
| Colonne de sable effondrée : hauteur | 8,5 cm | – | – | – | – | phase 188 | fiche 13, mesures publiées et calcul |
| Pas dans le sable : force, premier appui | 819 N | – | – | – | – | phase 188 | fiche 13, mesures publiées et calcul |
| Pas dans la neige : force, premier appui | 770 N | – | – | – | – | phase 188 | fiche 13, mesures publiées et calcul |
| Boue de 38 Pa sur 10° : vitesse | 0,845 m/s | – | – | – | – | phase 188 | fiche 13, mesures publiées et calcul |
| Boue de 200 Pa sur 15° : vitesse | 0,754 m/s | – | – | – | – | phase 188 | fiche 13, mesures publiées et calcul |

<a id="tissu"></a>

## Tissu

Fiche : `docs/references-calculees/docs/14_tissu.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Drapeau à 7 m/s : hauteur moyenne du bout | 0,43 m | – | – | – | – | phase 189 | calcul de référence 14 ; moyennes, jamais image par image |
| Drapeau à 14 m/s : hauteur moyenne du bout | 0,48 m | – | – | – | – | phase 189 | calcul de référence 14 ; moyennes, jamais image par image |
| Drapeau à 7 m/s : portée moyenne du bout | 1,4 m | – | – | – | – | phase 189 | calcul de référence 14 ; moyennes, jamais image par image |
| Drapeau à 14 m/s : portée moyenne du bout | 1,41 m | – | – | – | – | phase 189 | calcul de référence 14 ; moyennes, jamais image par image |
| Drapeau à 7 m/s : débattement de côté | 0,6 m | – | – | – | – | phase 189 | calcul de référence 14 ; moyennes, jamais image par image |
| Drapeau à 14 m/s : débattement de côté | 0,73 m | – | – | – | – | phase 189 | calcul de référence 14 ; moyennes, jamais image par image |
| T-shirt en course : hauteur moyenne de l'ourlet du dos | 88,6 cm | – | – | – | – | phase 189 | calcul de référence 14 ; moyennes, jamais image par image |
| T-shirt en course : montée et descente de l'ourlet du dos | 12,1 cm | – | – | – | – | phase 189 | calcul de référence 14 ; moyennes, jamais image par image |
| T-shirt en course : hauteur moyenne de l'ourlet de devant | 85,4 cm | – | – | – | – | phase 189 | calcul de référence 14 ; moyennes, jamais image par image |

<a id="marche"></a>

## Marche et course

Fidèle : les 19 mesures sont dans leur tolérance.

Fiche : `docs/references-calculees/docs/15_marche.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Marche : vitesse | 1,11 m/s | 1,11 m/s | 0,259 % | 8,64 % | 3,47 ms par essai | juste | captures de mouvement de la fiche 15 |
| Marche : cadence | 102 pas/min | 103 pas/min | 0,84 % | 28 % | 3,47 ms par essai | juste | captures de mouvement de la fiche 15 |
| Marche : foulée | 1,31 m | 1,29 m | 1,4 % | 46,7 % | 3,47 ms par essai | juste | captures de mouvement de la fiche 15 |
| Marche : part du cycle en appui | 63 % | 64,3 % | 2,04 % | 25,7 % | 3,47 ms par essai | juste | captures de mouvement de la fiche 15 |
| Marche : flexion du genou en vol | 60 à 72 ° | 66,9 ° | 0 ° | 0 % | 3,47 ms par essai | juste | captures de mouvement de la fiche 15 |
| Course : vitesse | 2,75 m/s | 2,74 m/s | 0,258 % | 8,58 % | 3,85 ms par essai | juste | captures de mouvement de la fiche 15 |
| Course : foulée | 2,26 m | 2,21 m | 2,21 % | 73,6 % | 3,85 ms par essai | juste | captures de mouvement de la fiche 15 |
| Course : part du cycle en appui | 31 % | 33,3 % | 7,53 % | 77,8 % | 3,85 ms par essai | juste | captures de mouvement de la fiche 15 |
| Course : force du sol, en poids du corps | 2,55 | 2,95 | 15,5 % | 87,9 % | 3,85 ms par essai | juste | captures de mouvement de la fiche 15 |
| Trois marches : montée du centre de masse | 0,62 m | 0,616 m | 0,688 % | 22,9 % | 5,39 ms par essai | juste | captures de mouvement de la fiche 15 |
| Course : cadence | 149 pas/min | 149 pas/min | 0,0478 % | 1,59 % | 3,85 ms par essai | juste | captures de mouvement de la fiche 15 |
| Course : flexion du genou en vol | 90 à 106 ° | 102 ° | 0 ° | 0 % | 3,85 ms par essai | juste | captures de mouvement de la fiche 15 |
| Arrêt de course : durée jusqu'à 0,2 m/s | 1,25 s | 1,25 s | 0,0155 % | 0,311 % | 2,42 ms par essai | juste | captures de mouvement de la fiche 15 |
| Arrêt de course : distance | 1,6 m | 1,6 m | 0,132 % | 2,64 % | 2,42 ms par essai | juste | captures de mouvement de la fiche 15 |
| Arrêt de course : pied qui glisse | 0 à 1 cm | 0,0685 cm | 0 cm | 0 % | 2,42 ms par essai | juste | captures de mouvement de la fiche 15 |
| Virage de 91° : allure la plus lente | 0,55 m/s | 0,55 m/s | 0,000013 % | 0,00013 % | 2,34 ms par essai | juste | captures de mouvement de la fiche 15 |
| Escalier : vitesse en montant | 0,31 m/s | 0,31 m/s | 0,00155 % | 0,0309 % | 14,4 ms par essai | juste | captures de mouvement de la fiche 15 |
| Escalier : vitesse en descendant | 0,3 m/s | 0,31 m/s | 3,33 % | 66,6 % | 14,4 ms par essai | juste | captures de mouvement de la fiche 15 |
| Escalier : réception en descente, en poids du corps | 1,57 | 1,86 | 18,2 % | 95,3 % | 14,4 ms par essai | juste | captures de mouvement de la fiche 15 |

<a id="corps"></a>

## Corps qui tombe

Fiche : `docs/reference-corps-voiture/README.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Trébuchement : vitesse du bassin | 2,1 m/s | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Trébuchement : force au sol | 3,4 kN | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Poussée dans le dos : vitesse du bassin | 4,1 m/s | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Poussée dans le dos : force au sol | 7,4 kN | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Perte totale de tonus : vitesse du bassin | 2,3 m/s | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Perte totale de tonus : force au sol | 4,8 kN | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Chute dans l'escalier : vitesse du bassin | 5 m/s | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Chute dans l'escalier : force au sol | 8,6 kN | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Chute à plat de 1,9 m : vitesse du bassin | 5,4 m/s | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Chute à plat de 1,9 m : force au sol | 12,2 kN | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Saut et réception roulée : vitesse du bassin | 4,8 m/s | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Saut et réception roulée : force au sol | 8,6 kN | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Roulade sur pente : vitesse du bassin | 2,9 m/s | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |
| Roulade sur pente : force au sol | 2,7 kN | – | – | – | – | phase 181 | vidéo du mainteneur, valeurs affichées |

<a id="feu"></a>

## Feu

Fiche : `docs/references-calculees/docs/16_feu.md`.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Feu de 60 kW : hauteur de flamme | 0,8 m | – | – | – | – | phase 191 | Heskestad |
| Température à 0,30 m | 873 °C | – | – | – | – | phase 191 | fiche 16 : McCaffrey pour l'axe |
| Température à 0,60 m | 591 °C | – | – | – | – | phase 191 | fiche 16 : McCaffrey pour l'axe |
| Température à 0,90 m | 401 °C | – | – | – | – | phase 191 | fiche 16 : McCaffrey pour l'axe |
| Température à 1,20 m | 272 °C | – | – | – | – | phase 191 | fiche 16 : McCaffrey pour l'axe |
| Température à 1,50 m | 194 °C | – | – | – | – | phase 191 | fiche 16 : McCaffrey pour l'axe |
| Battement de la flamme | 2,4 Hz | – | – | – | – | phase 191 | fiche 16 : McCaffrey pour l'axe |

<a id="images"></a>

## Images gardées

Fidèle : les 16 mesures sont dans leur tolérance.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| Sprites 2D : écart moyen | 0 | 0,00495 | 0,00495 | 24,7 % | 0,00595 ms par image | juste | image validée, crates/client/tests/images/sprites_2d.png |
| Sprites 2D : pixels visiblement différents | 0 % | 0 % | 0 % | 0 % | 0,00595 ms par image | juste | image validée, crates/client/tests/images/sprites_2d.png |
| Donjon 2D : écart moyen | 0 | 0,00777 | 0,00777 | 38,8 % | – | juste | image validée, crates/client/tests/images/donjon_2d.png |
| Donjon 2D : pixels visiblement différents | 0 % | 0 % | 0 % | 0 % | – | juste | image validée, crates/client/tests/images/donjon_2d.png |
| Village : écart moyen | 0 | 0,0047 | 0,0047 | 23,5 % | 0,114 ms par image | juste | image validée, crates/client/tests/images/village.png |
| Village : pixels visiblement différents | 0 % | 0,0104 % | 0,0104 % | 0,521 % | 0,114 ms par image | juste | image validée, crates/client/tests/images/village.png |
| Forêt : écart moyen | 0 | 0,0114 | 0,0114 | 56,9 % | 0,351 ms par image | juste | image validée, crates/client/tests/images/foret.png |
| Forêt : pixels visiblement différents | 0 % | 0,641 % | 0,641 % | 32 % | 0,351 ms par image | juste | image validée, crates/client/tests/images/foret.png |
| Rue la nuit : écart moyen | 0 | 0,0112 | 0,0112 | 56,2 % | 0,603 ms par image | juste | image validée, crates/client/tests/images/rue_nuit.png |
| Rue la nuit : pixels visiblement différents | 0 % | 0,158 % | 0,158 % | 7,9 % | 0,603 ms par image | juste | image validée, crates/client/tests/images/rue_nuit.png |
| Dehors au soleil : écart moyen | 0 | 0,0106 | 0,0106 | 53,1 % | 0,463 ms par image | juste | image validée, crates/client/tests/images/soleil.png |
| Dehors au soleil : pixels visiblement différents | 0 % | 0 % | 0 % | 0 % | 0,463 ms par image | juste | image validée, crates/client/tests/images/soleil.png |
| Métaux : écart moyen | 0 | 0,01 | 0,01 | 50,1 % | 0,614 ms par image | juste | image validée, crates/client/tests/images/metal.png |
| Métaux : pixels visiblement différents | 0 % | 0,00347 % | 0,00347 % | 0,174 % | 0,614 ms par image | juste | image validée, crates/client/tests/images/metal.png |
| Verre : écart moyen | 0 | 0,00994 | 0,00994 | 49,7 % | 0,569 ms par image | juste | image validée, crates/client/tests/images/verre.png |
| Verre : pixels visiblement différents | 0 % | 0 % | 0 % | 0 % | 0,569 ms par image | juste | image validée, crates/client/tests/images/verre.png |

<a id="vitesse"></a>

## Vitesse

Fidèle : les 3 mesures sont dans leur tolérance.

| Essai | Attendu | Mesuré | Écart | Part de la tolérance | Coût | État | Source |
|---|---|---|---|---|---|---|---|
| 1 000 sprites, logique : ralentissement | 0 % | 0 % | 0 % | 0 % | 0,0102 ms par tick | juste | mesure gardée sur cette machine (perf_check) |
| 1 000 sprites, image complète : ralentissement | 0 % | 1,18 % | 1,18 % | 4,74 % | 2,62 ms par image | juste | mesure gardée sur cette machine (perf_check) |
| 1 000 sprites, carte graphique : ralentissement | 0 % | 0,438 % | 0,438 % | 1,75 % | 0,00535 ms par image | juste | mesure gardée sur cette machine (perf_check) |
