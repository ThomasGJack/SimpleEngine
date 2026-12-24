# Constats : personnages, course à pied, corps mous

Essais du 22 décembre 2026, dans un conteneur sans carte graphique : lot 8 avec `feat/course-a-pied`, un serveur, deux clients sans fenêtre, pilotage par MCP.

## Ce qui marche

| Essai | Résultat | Outils MCP |
|---|---|---|
| Huit personnages affichés dans l'éditeur | Corrects, squelette et clips reconnus | `load_scene`, `screenshot` |
| Deux joueurs en ligne, habillés par la ressource `personnages` | Chacun reçoit sa tenue et son graphe d'animation ; aucune correction de position | `query_entities`, `get_component` |
| Animation qui suit l'allure | `walk.speed` suit la marche, de 1,5 à 1,9 m/s | `get_component` (`AnimGraph`) |
| Chute de 6 m | Le corps tombe, reste à terre, se relève ailleurs, puis le joueur reprend la main | `set_component` (`Transform3d`) |
| Explosion de 2 kg de TNT à 4 m | Joueur projeté sur 2,4 m, puis relevé | `gas_blast`, `gas_state` |
| Piéton renversé à 10 m/s | Projeté sur 10 m, puis relevé | `vehicle_spawn`, `set_component` (`VehicleState`) |
| Montée en voiture | `monter`, puis `conduite` | `vehicle_enter`, `vehicle_drive` |
| Choc contre un mur à 21 m/s | Conducteur éjecté, siège libéré | `set_component`, `get_component` (`Seats`) |

## Ce qui manquait ou cassait dans le moteur

| Constat | Message ou effet | État |
|---|---|---|
| Pas de course à pied en ligne | Une seule vitesse de marche | Ajouté, `feat/course-a-pied` |
| Un script de ressource ne connaît pas les composants installés après lui | « composant « AnimGraph » inconnu » | Corrigé, `feat/course-a-pied` |
| Cartes de relief, d'occlusion et de métal d'un `.glb` ignorées | Peau et tissus plats ; un métal de 1 rend tout le corps métallique | Corrigé dans le lot 8 (`1c3efdc4`) ; les modèles s'en servent |
| Une explosion ne touche pas les joueurs | `gas_state` : `hits` vide, car le moteur ne pousse que les corps physiques | Contourné dans `main.luau` ; un mur n'abrite pas encore |
| Premier chargement très long sans carte graphique, moteur en debug | « « screenshot » dure plus de 30 s et peut encore aboutir : vérifier avec query_entities et get_logs avant de recommencer (sinon, fenêtre figée ou pause du débogueur) » | La capture finit par arriver |
| `delete_entity` sans `confirm: true` | Refus | Voulu |

## Défauts connus

- L'animation du joueur local vient du serveur : elle a le retard de la connexion.
- Visages proches les uns des autres, épaules un peu rondes.
- Inès : bord des bandes blanches en escalier et une tache rouge.
- Tariq : casquette abîmée au troisième niveau de détail.
- `recul` : les pieds glissent un peu.
- Un joueur éjecté reste parfois à terre plus longtemps que les autres : son corps roule encore.

## Non essayé

- Dans une vraie fenêtre : course avec Maj, touche F, gestes 1 à 8, vue de l'autre joueur.
- `monter` et `descendre` devant une vraie portière.
- Escalier et pente à pied avec ces modèles.
- Plus de deux joueurs, et un PC avec carte graphique.
