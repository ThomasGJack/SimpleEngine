# Cinématiques et replays

Tu sauras filmer une scène avec des mouvements de caméra, prendre de belles photos, revoir une partie et faire suivre un trajet à une voiture ou à une caméra.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/editeur_cinematique.jpg" alt="L'onglet Cinématique : une timeline avec les clés de la caméra et du soleil, et l'aperçu du village dessous" width="760"></p>

## Faire une cinématique

Une **cinématique** est un fichier `.secine` : des **clés**, c'est-à-dire des valeurs à des instants précis, entre lesquelles le moteur calcule le mouvement. On anime une caméra, mais aussi n'importe quel réglage d'un objet : la position d'une porte, la couleur d'une lampe, la direction du soleil.

> Crée une cinématique de 30 secondes qui survole le village pendant que le soleil se couche, puis exporte-la en vidéo.

L'IA la crée (`cine_create`), pose les clés (`cine_add_key`) et regarde une image à l'instant de son choix (`cine_preview`).

Dans l'éditeur, ouvre l'onglet **Cinématique**. **Nouvelle (30 s)** crée le fichier, **Lire** le joue, et le curseur te place à un instant. L'onglet sert à relire et à exporter ; les clés se posent avec l'IA ou dans le fichier :

```json
{
  "version": 1, "name": "survol", "duration": 30.0, "fps": 24,
  "tracks": [
    { "target": "camera", "component": "Transform3d", "field": "translation",
      "keys": [
        { "t": 0, "value": [11, 7.5, 13] },
        { "t": 30, "value": [-11, 5, 13], "ease": "ease_in_out" }
      ] }
  ],
  "camera": { "look_at": [{ "t": 0, "value": [0, 0.8, 0] }] },
  "events": [{ "t": 12.5, "text": "la porte s'ouvre" }]
}
```

`target` est le nom de l'entité ou son numéro. `ease` adoucit le départ ou l'arrivée ; `constant` fait une coupe franche.

Pour qu'un personnage joue un geste au bon moment, **Placer dans la cinématique**, dans l'onglet Pantin, ajoute son clip à la timeline.

### La jouer dans le jeu

Dans un script, une ligne suffit :

```lua
function on_start(self: EntityId)
    message.on("cine_event", "a_l_instant") -- les « events » du fichier
    message.on("cine_end", "c_est_fini")
    cine.play("cine/survol.secine")
end
```

`cine.play` accepte `{ speed = 0.5, loop = true }`, `cine.stop` l'arrête, et `cine.state` dit où elle en est. Pour une introduction sans script, pose le composant `CinePlayback` sur une entité de la scène : elle démarre avec le jeu. À la fin, la caméra reprend sa place ; `restore_camera = false` la laisse sur le dernier plan.

### Exporter en vidéo

**Exporter** écrit une vidéo `.avi`, image par image, à la taille voulue : elle reste fluide même si ton PC est lent. Si le logiciel [ffmpeg](https://ffmpeg.org) est installé, un `.mp4` plus léger est créé à côté. L'outil correspondant est `cine_export_video`. La vidéo n'a pas de son.

## Mode photo

> Prends une photo du village au ras du sol, contraste fort et légère vignette.

`photo_capture` place une caméra libre et applique des filtres : exposition, contraste, saturation, vignette, grain, noir et blanc. `photo_save` enregistre l'image, jusqu'à 4096 pixels de côté. Dans l'onglet Cinématique, le bouton est **Enregistrer la photo**.

## Revoir une partie

Un **replay** (`.sereplay`) garde l'état du monde à chaque instant.

1. Demande « enregistre les dix prochaines secondes » (`replay_record`), ou clique sur **Enregistrer le replay** après avoir choisi le nombre de ticks. Un tick est un pas de calcul du jeu ; il y en a 20 par seconde.
2. **Aller à cet instant** (`replay_play`) replace la scène comme elle était. Ctrl+Z te ramène au présent.
3. Pour filmer une action sous un autre angle, donne le replay à `cine_export_video` : il se joue pendant que ta caméra bouge, au ralenti avec `speed: 0.5`.

Pour comprendre un bug, préfère une **session** (`session_record`, puis `session_replay`). Elle rejoue les entrées du joueur et indique le premier instant où le résultat diffère.

## Suivre un trajet : Sillage

Sillage enregistre ou génère un trajet `.setrail`, puis le fait suivre à un objet : poursuite, hélicoptère, caméra, passant.

> Fais passer un hélicoptère au-dessus du port en cinq points, à 25 m/s, en boucle.

- `trail_create` trace une courbe souple par des points de passage. L'hélicoptère s'incline dans les virages.
- `trail_record_start` et `trail_record_stop` enregistrent ce que tu conduis.
- `trail_play` rejoue de trois façons : `exact` reproduit chaque position, `inputs` rejoue les commandes d'une voiture dans la physique, `mixed` suit le trajet en contournant les objets qui portent `TrailObstacle`.

Dans un script, `trail.play(self, "trails/ronde.setrail", { loop = true })` lance un trajet, et `trail.stop(self)` l'arrête. Sans script, pose le composant `TrailPlayback` sur l'objet.

## Limites

- En ligne, une cinématique lancée par le serveur déplace les objets pour tout le monde, mais pas la caméra des joueurs.
- Un trajet se suit en 3D.
- Un replay grossit avec le nombre d'objets qui bougent. Garde de courts extraits.

Suite : [Personnages et animation](Personnages-et-animation) · [Éditeur](Editeur) · [Formats de fichiers](Formats-de-fichiers)
