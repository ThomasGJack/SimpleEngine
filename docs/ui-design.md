# Design de l'UI — thème Forge Doux

Référence visuelle de **toute** l'interface : éditeur (egui) et UI en jeu (`se_ui`).
Couvre les phases 56 (UI en jeu complète) et 57 (ergonomie de l'éditeur) de `docs/roadmap-archive.md`.

- Captures des maquettes : `docs/ui/maquettes/*.png`

## 1. Jetons de design

| Jeton | Valeur | Usage |
|---|---|---|
| `bg` | `#18191c` | Fond de l'application |
| `panel` | `#232428` | Panneaux, fenêtres |
| `panel_header` | `#2a2b30` | En-têtes, menus déroulants, boutons secondaires |
| `border` | `#383a41` | Bordures 1 px, pistes de curseurs, interrupteurs éteints |
| `text` | `#e6e6e8` | Texte principal |
| `text_muted` | `#a3a6ae` | Libellés, en-têtes de section |
| `text_disabled` | `#6b6e76` | Contrôles désactivés |
| `accent` | `#f08a3c` | Action principale, focus, sélection, onglet actif |
| `on_accent` | `#1c1d20` | Texte sur l'accent |
| `selection` | accent à 16 % | Ligne sélectionnée, survol de menu |
| `ok` / `warn` / `error` | `#7bd88f` / `#f2c14e` / `#ff7b72` | États |
| `viewport` | `#15161a` | Fond du viewport |
| `scrim` | noir à 55-72 % | Fond derrière pause, options, inventaire |

Formes : panneaux 10 px, contrôles 6 px, boutons en jeu 14 px, panneaux détachés de 6 px.
Focus : anneau accent 2 px décalé de 2 px (3 px en jeu).
Polices : Manrope (UI), JetBrains Mono (valeurs, chemins, journaux).
Tailles : éditeur 13 px (texte) / 12 px (en-têtes MAJ) ; jeu 15-16 px (libellés), 22-26 px (titres d'écran), 40-52 px (titre du jeu), en résolution virtuelle 1280 × 720.

## 2. Composants

Chaque composant de l'UI en jeu a un **identifiant stable** (`ecran.groupe.nom`, ex. `options.audio.master`) que l'IA lit et pilote par MCP.

| Composant | Type MCP | Valeur lue / écrite | Manette |
|---|---|---|---|
| Bouton (primaire, secondaire, fantôme, danger, icône) | `Button` | — (`ui_click`) | A |
| Interrupteur | `Toggle` | `true` / `false` | A bascule |
| Case à cocher, bouton radio | `Toggle` / `Choice` | `true` / `false`, index | A |
| Curseur (simple, crans, plage) | `Slider` | nombre (min, max, pas) | ← → |
| Sélecteur ‹ valeur › (carrousel) | `Choice` | index ou libellé | ← → |
| Liste déroulante | `Select` | clé de l'option | A ouvre, ↑ ↓ |
| Onglets (souligné, segmenté, latéral) | `Tabs` | index | LB / RB |
| Champ texte, nombre, vecteur | `TextInput` | texte | A ouvre le clavier |
| Barre de valeur (vie, endurance) | `ValueBar` | nombre (liaison ECS) | — |
| Emplacement / grille d'inventaire | `Slot` / `SlotGrid` | objet + quantité | A prendre / poser |
| Menu radial | `Radial` | index | stick droit |
| Liste (serveurs, boutique) | `List` | index sélectionné | ↑ ↓ |
| Notification, infobulle, badge, barre de progression | `Toast` / `Label` / `Progress` | texte, nombre | — |
| Fenêtre de confirmation | `Dialog` | bouton choisi | A / B |

Les indications de touches (A, B, X, Y, LB, RB, Échap…) suivent le dernier périphérique utilisé.

## 3. Écrans de l'UI en jeu (`se_ui`)

| Écran | Capture | Contenu |
|---|---|---|
| Menu principal | `JeuMenuPrincipal.png` | Continuer, Nouvelle partie, Multijoueur, Options, Crédits, Quitter ; nouveautés ; dernier serveur |
| Navigateur de serveurs | `JeuServeurs.png` | Onglets Internet / Favoris / Historique / Réseau local, recherche, filtres, liste (joueurs, ping, langue), connexion directe |
| Chargement | `JeuChargement.png` | Étapes de connexion, téléchargement des ressources, astuce, barre de progression |
| Pause | `JeuPause.png` | Reprendre, Options, Contrôles, Joueurs, Signaler, Retour au menu, Quitter ; infos serveur |
| Options · Graphismes | `JeuOptionsGraphismes.png` | Mode d'affichage, résolution, VSync, limite d'images, préréglage, échelle de rendu, ombres, distance, lissage ; aperçu |
| Options · Audio | `JeuOptionsAudio.png` | Volumes général / musique / effets / interface / voix, chat vocal, périphérique |
| Options · Contrôles | `JeuOptionsControles.png` | Réassignation clavier + manette (écoute, conflits), sensibilité, inversion, vibrations |
| Options · Accessibilité | `JeuOptionsAccessibilite.png` | Taille du texte, échelle UI, contraste, daltonisme, animations réduites, sous-titres, narration, langue, opacité du HUD |
| HUD | `JeuHud.png` | Vie, endurance, faim, soif, effets, boussole, minimap, heure/météo, quête, notifications, invite d'interaction, chat, barre d'objets, argent, voix |
| Inventaire | `JeuInventaire.png` | Équipement, grille glisser-déposer, poids, coffre, fiche d'objet et actions |
| Menu radial + chat | `JeuChatRadial.png` | 8 secteurs, chat à onglets, auto-complétion des commandes |
| Carte + téléphone | `JeuCarteTelephone.png` | Carte, marqueurs, itinéraire, légende ; téléphone RP (applications) |
| Dialogue + boutique | `JeuDialogueBoutique.png` | Dialogue PNJ à choix (choix liés à une compétence), boutique achat/vente, quantité |
| Mort + annonce | `JeuMort.png` | Écran d'inconscience, réapparition, appel des secours, annonce de redémarrage |

## 4. Écrans de l'éditeur (egui)

| Écran | Capture | Contenu |
|---|---|---|
| Vue principale | `EdPrincipal.png` | Barre de menus + pastille MCP, barre d'outils (outils, aimantation, Lecture, palette, Build), Hiérarchie filtrable, Viewport avec gizmo, dock Console / Journal IA / Assets / Profileur, Inspecteur à sections repliables, barre d'état |
| Tous les menus | `EdMenus.png` | Fichier, Édition, Scène (+ sous-menu Créer), Ressources, IA, Fenêtre, Aide ; clics droits viewport et assets |
| Palette de commandes | `EdPalette.png` | Ctrl K : commandes, entités, assets et outils MCP ; raccourcis sans souris |
| Paramètres · IA et MCP | `EdParametres.png` | Serveur, adresse, jeton, confirmations, stdio, clients et permissions `read` / `scenes` / `scripts` / `run` |
| Navigateur d'assets | `EdAssets.png` | Dossiers, filtres, grille / liste, aperçu, métadonnées, « utilisé par », import |
| Éditeur visuel d'UI | `EdEditeurUi.png` | Palette de widgets, arbre, canevas 1280 × 720, propriétés (id MCP, liaison ECS, mise en page taffy, navigation manette) |
| Projets et build | `EdProjets.png` | Projets récents, modèles, création ; panneau Build (cible, Steam App ID 480, progression) |

## 5. Pilotage par l'IA (étape 2)

Outils MCP implémentés (`crates/mcp/src/ui.rs`, un outil = une action, chaque écriture de fichier passe par `Command`) :

| Outil | Rôle | Permission |
|---|---|---|
| `ui_list` | Écrans et widgets visibles : id, type, valeur, focus | `read` |
| `ui_get` | Valeur et propriétés d'un widget | `read` |
| `ui_set` | Change la valeur d'un widget (curseur, interrupteur, liste…) | `run` |
| `ui_click` | Active un bouton ou un élément de liste | `run` |
| `ui_input` | Envoie des entrées comme une manette : `up`, `down`, `left`, `right`, `accept`, `back` | `run` |
| `ui_type` | Écrit dans un champ de texte, dans toutes les écritures ; `composing` : brouillon d'un clavier japonais ; `submit` : Entrée | `run` |
| `ui_open` | Ouvre un écran (modes `open`, `replace`, `reset`, `back`) | `run` |
| `ui_get_screen` | Renvoie le JSON `.seui` d'un écran | `read` |
| `ui_list_templates` | Liste les modèles d'écrans livrés avec le moteur | `read` |
| `ui_import_template` | Importe un modèle en un appel (ex. `options` = 4 écrans reliés), touches générées depuis `input.toml` ; annulable | `scenes` |
| `ui_write_screen` | Crée ou remplace un écran `.seui` (validé, annulable, `confirm` pour écraser), visible tout de suite | `scenes` |
| `ui_get_theme`, `ui_set_theme` | Lit ou change le thème de tous les écrans ; signale les textes peu lisibles | `read`, `scenes` |
| `ui_set_transition` | Choisit l'apparition d'un écran | `scenes` |
| `ui_add_minimap` | Ajoute ou règle la minimap, et la grande carte avec `full_map` | `scenes` |
| `add_map_marker` | Montre une entité sur les cartes | `scenes` |
| `get_map_view` | Centre, cap, portée et repères des cartes à l'écran | `read` |
| `add_world_panel` | Pose un écran dans la scène 3D | `scenes` |
| `show_subtitle` | Affiche une réplique ou la légende d'un son | `run` |

Erreur type : « widget `options.audio.mast` introuvable ; widgets de l'écran `options.audio` : master, music, sfx, ui, voice ».

## 6. Implémentation (étape 2)

### Format `.seui`

Un écran = un fichier JSON dans `assets/ui/<nom>.seui` :

```json
{ "version": 1, "name": "pause", "overlay": true, "focus": "pause.resume", "back": "back",
  "root": { "type": "panel", "children": [
    { "type": "button", "id": "pause.resume", "text": "Reprendre", "action": "back" },
    { "type": "button", "id": "pause.options", "text": "Options", "action": "open:options.graphics" },
    { "type": "slider", "id": "volume", "key": "audio.master", "min": 0, "max": 100 } ] } }
```

- Types : `panel`, `text`, `button`, `toggle`, `slider`, `choice`, `input`, `bar`, `gauge`, `slot`, `slots`, `image`, `setting`, `hints`, `radial`, `minimap`, `map`.
- `minimap` et `map` (phase 144) : `value` = mètres du centre au bord (0 = monde entier), `follow` = nom de l'entité suivie (défaut : le joueur), `rotate`, `shape` (`round` ou `square`). Dans le même écran, `<écran>.zoom` (curseur en %) agrandit la carte et `<écran>.layer.<famille>` (interrupteur) masque une famille de repères. Un clic pose le repère du joueur ; l'action `map_clear` l'enlève.
- `gauge` : cadran rond (`start`, `sweep`, `thickness`, `step`, `unit`, `red`, `needle`). `visible_if` cache n'importe quel nœud. Détails et exemples : `docs/wiki/Formats-de-fichiers.md`.
- `transition` : `fade` (défaut), `none`, `slide_up`, `slide_down`, `slide_left`, `slide_right`, `zoom`, ou `{"kind": "zoom", "seconds": 0.3}`.
- Textes (phase 143) : `"text": "@menu.play"` prend la traduction de la clé dans la langue du jeu ; `"rich": true` lit `[b]gras[/b]`, `[u]souligné[/u]`, `[color=#f2782a]couleur[/color]` et `[icon=ui/piece.png]` (`[[` pour un crochet). En arabe et en hébreu, l'écran est affiché en miroir.
- `input` : champ de texte d'une ligne. `text` = indication grisée, `value` = texte de départ, `max` = nombre de lettres, `action` = lancée par Entrée.
- Couleurs : `#rrggbb`, jeton du thème (`accent`, `panel`, `muted`…), opacité `accent@40`.
- Actions : `back`, `open:<écran>` (sous-menu), `replace:<écran>`, `reset:<écran>`, `none`, sinon événement `action` envoyé au jeu (ex. `quit`). Actions du client : `quit`, `online`, `host`, `menu` (voir `crates/client/src/online_menu.rs`).
- Valeurs gardées d'une partie à l'autre, dans le dossier du joueur : `player.name`, `online.address`, `race.car`, `race.color` et `options.*` (`crates/client/src/menu_memory.rs`). `bind` accepte aussi le nom d'une valeur d'écran, ex. `"bind": "online.lan"`.
- Liaisons : `"bind": "Joueur.Data.health"` lit la valeur dans l'ECS à chaque image (le HUD suit le jeu, l'état reste dans l'ECS).
- `scene:niveau2` ouvre une scène du projet et `scene_restart` recommence la scène en cours ; les menus se ferment.
- `pause: true` : le jeu solo s'arrête (scripts, minuteries, physique) tant que l'écran est ouvert. Sans effet en ligne.
- `hud: true` : l'écran accompagne le jeu (score, jauges). Clavier, manette et boutons tactiles restent au héros ; ses propres boutons répondent au doigt et à la souris. Un écran sans bouton se comporte ainsi d'office.
- `overlay: true` : l'écran se dessine par-dessus le précédent (pause sur le HUD, inventaire…).

### Thème d'un jeu (`ui/theme.toml`)

```toml
version = 1
base = "midnight"        # forge, light, midnight, parchment, arcade
panel_radius = 8
[colors]
accent = "#4fd1c5"
```

Tout est facultatif sauf `version`. Le jeu relit le fichier à chaud ; un thème invalide est signalé et l'ancien reste.

### Écran posé dans la scène 3D

Le composant `WorldPanel` montre un `.seui` dans la scène : `screen`, `size` (mètres), `height` (hauteur en pixels virtuels ; plus petit = contenu plus gros), `billboard` (tourné vers la caméra), `range`, `interactive`. Mêmes liaisons et mêmes actions que les autres écrans. Un mur le cache, à l'image comme au clic.

### Modèles prêts à l'emploi

Le moteur livre des écrans tout faits (`crates/ui/templates/`) que l'IA importe au lieu de tout recréer :

- `options` : menu d'options complet (graphismes, audio, contrôles, accessibilité), onglets reliés.
- `options.graphics` : préréglage de qualité Bas / Moyen / Élevé / Ultra qui règle d'un coup ombres, échelle de rendu et distance d'affichage (champ `presets` du `.seui`).
- `options.controls` : une ligne par action d'`input.toml` (touche clavier + bouton manette, réassignation), au plus 9 ; l'IA peut choisir les actions et leurs libellés.

Exemple : `ui_import_template {"template": "options", "actions": [{"action": "jump", "label": "Sauter"}]}`, puis `ui_get_screen` / `ui_write_screen` pour adapter les textes.

Préréglages dans un `.seui` : `"presets": {"options.graphics.preset": {"Bas": {"options.graphics.shadows": "Désactivées", "options.graphics.view": 150}}}`.

### Où le voir

- Jeu : `cargo run -p client -- --ui main` (ou `--ui hud`) ; démo complète : `cargo run -p client --example ui_showcase`.
- Éditeur : onglet « Éditeur d'UI » (aperçu vivant, clic sur un widget, propriétés, JSON, enregistrement annulable).
- Captures réelles : `docs/ui/moteur/`.

### Raccourcis de l'éditeur (phase 57)

Ctrl+K ou Ctrl+P : palette de commandes (commandes, entités, scènes, sprites). Q/W/E/R (AZERTY A/Z/E/R) : sélectionner, déplacer, tourner, échelle. Flèches : décaler la sélection. Ctrl+1…8 : panneaux. Ctrl+D : dupliquer. F : cadrer la sélection, Maj+F : cadrer la scène. F1 : liste des raccourcis. F5 / Maj+F5 / F6 / F7 : Play, Stop, Pause, Step.

### Limites connues

Minimap et carte statiques, options d'accessibilité pas encore appliquées, un seul thème, panneaux détachés flottants dans la fenêtre principale (pas encore de vraies fenêtres multi-écrans).
