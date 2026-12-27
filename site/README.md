# Site officiel : se.simplegames.fr

Site vitrine de SimpleEngine, hébergé sur le dédié SimpleGames (Caddy). Thème **Forge Doux**
(palette de `docs/ui-design.md`, logo et polices de `assets/branding/`).

| Dossier | Contenu |
|---|---|
| `public/` | la page (HTML, CSS, JS sans dépendance), `404.html`, `robots.txt`, `sitemap.xml` |
| `sync/se_sync.py` | lit sur GitHub les releases, les chiffres du dépôt et `ROADMAP.md`, écrit `releases.json`, `depot.json`, `roadmap.json` |
| `deploy/` | `install.sh`, fichier Caddy, minuterie `se-site-sync` (toutes les 15 min) |

Les images (`docs/images`), la vidéo d'intro (`docs/videos`), le logo, les favicons et les polices
sont copiés depuis le dépôt au moment de l'installation : rien n'est dupliqué ici.

## Voir le site en local

```bash
bash site/deploy/install.sh --build /tmp/se-site
python3 site/sync/se_sync.py /tmp/se-site/data      # données en direct (facultatif)
python3 -m http.server -d /tmp/se-site 8765          # http://127.0.0.1:8765
```

## Publier

Depuis une copie du dépôt sur le serveur (ou envoyée par `scp`) :

```bash
sudo bash site/deploy/install.sh
```

Le script ne touche qu'aux fichiers du site (utilisateur `se-site`, `/var/www/se.simplegames.fr`,
`/opt/se-site`, `/var/lib/se-site`, unités `se-site-sync`, `/etc/caddy/sites/se.simplegames.fr.caddy`
validé avant rechargement). La feuille de route et les téléchargements se mettent à jour seuls :
il suffit de pousser `ROADMAP.md` sur `main` ou de publier une release.

Le même fichier Caddy publie aussi, pour le **serveur SE de test** du dédié :
`/test/ws` (WebSocket des joueurs navigateur, vers `127.0.0.1:5001`) et `/toile/` (build web déposé
dans `/var/lib/se-test/toile`). `/demo/` sert la démo Ville RP à télécharger, déposée dans
`/var/lib/se-demo` (archive et empreinte produites par `scripts/paquet-ville-rp.ps1`), et le petit jeu
« Boules de neige » (Windows, Linux, projet pour l'éditeur) avec ses empreintes, dans le même dossier.

## Rapports de l'éditeur

`https://se.simplegames.fr/rapports` reçoit les rapports de plantage et les statistiques que les
personnes acceptent d'envoyer (phase 226). Le service `se-rapports` s'installe à part, avec
`deploy/rapports/install.sh` ; le fichier Caddy du site ouvre seulement les adresses utiles. La page
de l'équipe est `/rapports/equipe`, avec le jeton écrit dans `/root/se-rapports-jeton`. Une
sauvegarde de `/var/lib/se-rapports` ne doit pas vivre plus de 14 jours.

## Jeux publiés depuis l'éditeur

Le service `se-jeux` (phase 214) garde et sert les jeux publiés d'un clic. Il s'installe à part, avec
`deploy/jeux/install.sh`, à une adresse différente du site et dans son propre fichier Caddy. La page
de relecture des jeux publics est `/relecture`, avec la clé écrite dans `/root/se-jeux-moderation`.
Les limites sont dans `/var/lib/se-jeux/service.toml` (20 Go pour tous les jeux).

## Relais des parties entre amis

`se-relais` présente les joueurs l'un à l'autre et transporte la partie quand leurs réseaux
l'exigent (phase 215) : UDP sur le port 4700, et `wss://se.simplegames.fr/relais` pour les
navigateurs. Il s'installe à part, avec `deploy/relais/install.sh`, et se retire avec
`deploy/relais/install.sh --retirer`. Il ne garde que sa clé, `/var/lib/se-relais/serelais.key` :
à sauvegarder, car elle fait partie de l'adresse écrite dans les jeux.
