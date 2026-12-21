# Politique de sécurité

## Versions suivies

| Version | Correctifs de sécurité |
|---|---|
| Dernière version publiée (voir [Releases](https://github.com/ThomasGJack/SimpleEngine/releases)) | ✅ |
| Branche `main` | ✅ |
| Versions plus anciennes | ❌ (mets à jour via l'installeur) |

## Signaler une faille

**N'ouvre pas d'issue publique pour une faille de sécurité.**

Utilise le signalement privé de GitHub : onglet **Security** du dépôt, puis **Report a vulnerability** ([lien direct](https://github.com/ThomasGJack/SimpleEngine/security/advisories/new)).

Indique :

- la partie concernée (serveur de jeu, serveur MCP, console d'administration, installeur, scripts Luau…) ;
- comment reproduire le problème ;
- l'impact possible (accès à distance, triche, fuite de données…).

Tu reçois une première réponse sous 7 jours. Une fois le correctif publié, la faille est rendue publique avec ton nom si tu le souhaites.

## Points sensibles connus

- Le serveur MCP n'écoute que sur `127.0.0.1` et demande un jeton : une faille qui l'exposerait au réseau est prioritaire.
- Le serveur de jeu est autoritaire : un client qui arrive à décider d'un résultat (dégâts, inventaire, argent) est une faille.
- Les scripts Luau tournent dans une sandbox sans accès fichiers, réseau ou OS : toute sortie de la sandbox est une faille.
- L'installeur vérifie l'empreinte SHA-256 de chaque fichier : un contournement de cette vérification est une faille.
