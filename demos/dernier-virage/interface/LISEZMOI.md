# Interface et caméras

Tout ce que le joueur voit et manipule autour du jeu.

| Écran (`assets/ui/`) | Rôle |
|---|---|
| `course_menu` | Accueil : course solo, voiture, plusieurs joueurs, options |
| `garage` | Modèle et peinture, sur la voiture qui tourne |
| `en_ligne` | Pseudo, héberger, rejoindre une adresse |
| `options.game` | Champ de vision, tremblement, flou, accidents au ralenti, regard, noms des joueurs |
| `options.graphics`, `.audio`, `.controls`, `.accessibility`, `.assist` | Modèles du moteur, avec l'onglet « Jeu » |
| `course_hud` | Course : place, tour, classement, chrono, mini-carte, compte-tours, vitesse, rapport |
| `hud` | Carte libre : mini-carte, puis compteurs au volant, meilleur tour |
| `course_pause`, `pause` | Pause en course ; pause sur la carte libre |
| `joueurs` | Joueurs et leur ping, tant que Tab est tenu |
| `aide_touches` | Touches, à la première partie et depuis la pause |
| `course_resultats` | Classement de fin, rejouer, changer de voiture |

Les écrans sont écrits par `python interface/outils/ecrans.py` : changer ce fichier, pas les `.seui`. Un écran modifié se recharge pendant que le jeu tourne.

Les caméras viennent d'un `PlayerCamera` posé sur la carte libre (`outils/monde.py`). En course, le moteur les fournit. **V** change de vue sur la carte libre, **C** en course, **RB** à la manette : derrière, capot, intérieur, dessus ; à pied : épaule ou yeux.
