# Plateformes

Cette page dit où ton jeu peut tourner, ce qui a été réellement testé et comment produire chaque version.

| Plateforme | Jeu | Éditeur | Ce qui a été testé |
|---|---|---|---|
| Windows 64 bits | oui | oui | tests complets sur un vrai PC avec carte graphique |
| Linux 64 bits (x86_64) | oui | oui | tests complets, avec un rendu logiciel sans vraie carte graphique |
| macOS 11 ou plus récent, puce Apple | oui | depuis les sources | compilation et lancement sans fenêtre |
| Steam Deck | oui | non prévu | version Linux et réglages simulés, jamais sur un vrai Deck |
| Android 9 ou plus récent (arm64) | oui | non | un vrai téléphone, le Galaxy S22 : 59 images par seconde en 2D, 42 et 53 dans deux jeux 3D ; émulateur pour le reste |
| Navigateur | jeux en ligne | non | client web relié à un serveur |
| iPhone, iPad, consoles | non | non | non pris en charge |

Si tu essaies le moteur sur une machine de la colonne « jamais », ton retour est précieux : [Discord](https://discord.gg/WWAdCtxHwz) ou une issue sur GitHub.

## Produire une version

Dans l'éditeur, trois boutons : **Exporter → Jeu pour ordinateur** pour ton système, **Exporter → Jeu pour navigateur** et **Exporter → Jeu pour Android**. En ligne de commande, depuis les sources du moteur :

```bash
cargo run --release -p se_build --bin sebuild -- mon_jeu.seproj --platform linux --out dist/MonJeu
```

`--platform` accepte `windows`, `linux`, `macos`, `steamdeck` et `android`. Pour un ordinateur, fais chaque version sur le système visé : un build Windows sous Windows, un build Linux sous Linux.

## Windows et Linux

Ce sont les deux systèmes qui ont un installeur de l'éditeur : voir [Installer SimpleEngine](Installer-SimpleEngine). Les jeux produits se lancent sans Rust ni autre outil.

La réalité virtuelle fonctionne sur ces deux systèmes : voir [Réalité virtuelle](Realite-virtuelle).

## macOS

Le build produit une application `.app`. Elle n'est ni signée ni validée par Apple : macOS avertit le joueur à la première ouverture. L'icône est pour l'instant celle du moteur.

## Steam Deck

`--platform steamdeck` prépare la version Linux avec les réglages de la console : plein écran 1280 × 800, textes agrandis d'au moins 1,25 fois, qualité graphique « bas » et 60 images par seconde. Le fichier `steam_deck.txt` du build liste ce qu'il reste à vérifier.

Pour voir ton jeu comme sur la console, depuis ton PC :

```bash
cargo run --release -p client -- --project mon_jeu.seproj --deck
```

L'outil MCP `deck_check` cherche les textes trop petits et les actions sans bouton de manette.

## Android

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/android-pong.jpg" alt="Un jeu de Pong dans l'émulateur Android, avec ses commandes tactiles" width="760"></p>
<p align="center"><em>Capture faite dans l'émulateur Android.</em></p>

**Exporter → Jeu pour Android** produit un fichier `.apk` signé, à ouvrir sur le téléphone. Le mode d'emploi est dans [Publier et vendre son jeu](Publier-et-vendre-son-jeu#android).

Par défaut, l'image est réglée sur la qualité « bas », limitée à 60 images par seconde. Limites actuelles :

- les manettes Bluetooth ne sont pas lues ;
- le format `.aab` demandé par Google Play n'est pas produit ;
- seuls les téléphones 64 bits (arm64) sont acceptés.

Sur un téléphone, la 3D se calcule sur 720 lignes au plus, puis s'agrandit ; les textes et les boutons gardent la finesse de l'écran. La qualité baisse toute seule si le jeu ralentit. Pour choisir vous-même, réglez `render_scale` et `budget` dans les `RenderSettings` de la scène.

Un jeu en ligne marche aussi sur téléphone : un manche pour se déplacer, et des boutons qui changent selon ce qui est à portée. Le joueur peut viser au doigt ou en inclinant l'appareil.

## Navigateur

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/toile_3d_webgpu.jpg" alt="Un jeu en ligne en 3D affiché dans une page web" width="760"></p>

La version web est un client : elle rejoint un serveur. Un jeu solo ne tourne pas encore dans une page.

1. Prépare ton PC, une seule fois :

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
```

2. Ouvre les ports du web dans le `.seserver` :

```toml
[web]
websocket_port = 5001
webtransport_port = 5002
```

3. Clique sur **Exporter → Jeu pour navigateur**, ou demande `build_game` avec `platform: "web"` à ton IA. Les fichiers sont dans `dist/web`.
4. Mets ce dossier sur n'importe quel hébergement de pages web et lance ton serveur. Il affiche la fin d'adresse à ajouter à ta page, qui commence par `index.html?`.

La 3D demande un navigateur avec **WebGPU**, et une page en HTTPS si elle n'est pas sur ton PC. Avec WebGL2 seul, la page n'affiche que la 2D.

> [!NOTE]
> Une page en HTTPS doit joindre le serveur en `wss://`, donc à travers un serveur web qui porte le certificat. Ajoute alors `websocket_tls_proxy = true` dans `[web]` et ouvre la page avec `?ws=wss://mon-site.fr/ws`.

| Dans le navigateur | État |
|---|---|
| Sprites 2D, modèles 3D animés, soleil | oui |
| Ciel, lampes, feux, particules, herbe | oui |
| Sons de la carte, après le premier clic | oui |
| Commandes tactiles | oui |
| Reprise automatique après une coupure de moins de 2 minutes | oui |
| Terrain, eau, panneaux | non |
| Grilles de tuiles, lumières et parallaxe en 2D | non |
| Écrans du jeu (score, pause avec Échap, options), chat écrit avec Entrée | oui |
| Scripts du client, minimap | non |
| Chat vocal | non |

Le navigateur convient donc à une démo ou à un jeu en ligne simple. Pour le reste, propose la version à télécharger.

**Suite :** [Publier et vendre son jeu](Publier-et-vendre-son-jeu) · [Déployer un serveur](Deployer-un-serveur) · [Installer SimpleEngine](Installer-SimpleEngine)
