# Connecter une IA

À la fin de cette page, ton IA travaille dans l'éditeur avec toi : tu lui parles, elle place les objets, écrit les scripts et essaie le jeu. Tout ce qu'elle fait s'annule.

L'éditeur contient le même guide, qui fait presque tout à ta place : menu **Aide > Brancher une IA**, ou l'étiquette **Brancher une IA** en haut à droite.

La connexion reste sur ton ordinateur : ni ton réseau ni Internet ne peuvent joindre l'éditeur. Ton IA envoie ce qu'elle lit à son service habituel, sauf si elle tourne chez toi, comme avec LM Studio.

## 1. Choisis ton logiciel

L'éditeur cherche ces logiciels sur ton ordinateur et dit lesquels sont installés.

| Logiciel | Pour qui |
|---|---|
| Claude Desktop | L'application Claude. Le plus simple pour débuter. |
| Claude Code | Claude dans un terminal ou un éditeur de code. |
| Codex | L'agent d'OpenAI : application, terminal, extension. |
| Gemini CLI | Gemini, de Google, dans un terminal. |
| Cursor | L'éditeur de code avec une IA intégrée. |
| VS Code | L'éditeur de code, avec Copilot en mode agent. |
| LM Studio | Une IA qui tourne sur ton ordinateur. |
| Autre logiciel | Tout logiciel compatible MCP, le protocole ouvert qui permet à une IA d'utiliser un programme. |

## 2. Accepte le branchement

L'assistant montre le texte exact qu'il va ajouter aux réglages du logiciel, et dans quel fichier. Rien n'est écrit avant que tu coches **J'accepte ce changement** et que tu cliques sur **Brancher**. Le reste du fichier ne change pas, et une copie de l'ancien est gardée à côté, avec `avant-simpleengine` dans son nom.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/wiki/images/brancher-une-ia.jpg" alt="Fenêtre Brancher une IA : la commande montrée, la case pour accepter et le bouton Brancher" width="720"></p>

Tu préfères le faire à la main ? Clique sur **Copier et autoriser**, puis colle le texte dans ce fichier :

| Logiciel | Où coller |
|---|---|
| Claude Desktop | **Settings > Developer > Edit Config**, fichier `claude_desktop_config.json` |
| Claude Code | un terminal : c'est une commande, à valider avec Entrée |
| Codex | `~/.codex/config.toml` |
| Gemini CLI | `~/.gemini/settings.json` |
| Cursor | `~/.cursor/mcp.json` |
| VS Code | palette de commandes, **MCP: Open User Configuration** |
| LM Studio | onglet **Program**, **Install > Edit mcp.json** |

Le texte copié depuis l'éditeur contient déjà le bon chemin. Il ressemble à ceci :

```json
{
  "mcpServers": {
    "simpleengine": {
      "command": "C:\\Program Files\\SimpleEngine\\editor.exe",
      "args": ["--mcp-lien", "claude-desktop"]
    }
  }
}
```

Il ne contient aucun mot de passe : tu peux le montrer sans risque.

## 3. Vérifie que ça marche

Clique sur **Essayer la connexion**. L'éditeur lance le branchement comme le fera ton logiciel, et se pose une vraie question. En cas d'échec, il dit pourquoi et quoi faire.

## 4. Ouvre ton logiciel et parle-lui

| Logiciel | À faire une fois branché |
|---|---|
| Claude Desktop | Quitte complètement Claude (sous Windows, clic droit sur son icône près de l'horloge, puis Quitter), et rouvre-le. |
| Claude Code | Ouvre une nouvelle conversation dans Claude Code. La commande /mcp doit afficher simpleengine. |
| Codex | Ferme Codex et rouvre-le. Dans le terminal, « codex mcp list » doit afficher simpleengine. |
| Gemini CLI | Relance Gemini. La commande /mcp doit afficher simpleengine. S'il reste déconnecté, Gemini demande d'abord de faire confiance au dossier : gemini trust. |
| VS Code | Ouvre le chat, choisis le mode Agent, puis accepte de démarrer simpleengine si VS Code le demande. |
| Cursor | Ferme Cursor et rouvre-le. Dans ses réglages, simpleengine doit être activé dans la liste des serveurs MCP. |
| LM Studio | Dans LM Studio, active mcp/simpleengine pour ta conversation. Choisis un modèle qui sait utiliser des outils. |
| Autre logiciel | Colle ce texte dans les réglages MCP du logiciel (transport stdio), puis relance-le. |

Puis envoie-lui cette première phrase :

> Avec SimpleEngine, regarde la scène ouverte dans l'éditeur, ajoute trois plateformes que le héros peut atteindre en sautant, puis montre-moi une capture.

Les objets apparaissent dans la vue pendant qu'elle travaille. Le panneau **Journal IA** garde la liste de tout ce qu'elle a fait, et Ctrl+Z l'annule.

Pour t'entraîner, l'éditeur a un parcours guidé : **Aide > Apprendre et chercher de l'aide**, puis **Créer en parlant à une IA**.

## Ça ne marche pas ?

| Ce que tu vois | Quoi faire |
|---|---|
| Mon IA dit qu'elle ne voit pas SimpleEngine | Le logiciel lit ses réglages à son démarrage. Ferme-le complètement et rouvre-le. Commence ensuite une nouvelle conversation. |
| Mon IA dit que l'éditeur est fermé | Ouvre SimpleEngine et un projet, puis redemande. L'IA travaille dans l'éditeur ouvert. |
| Mon IA dit que l'accès est refusé | Ce logiciel n'est plus autorisé. Rouvre cette fenêtre, choisis-le et refais le branchement. |
| Ça marchait, et plus depuis une mise à jour | SimpleEngine a pu changer de dossier. La liste des logiciels affiche « À refaire » : rebranche-le. |
| Mon IA s'arrête ou mélange tout | Demande une seule chose à la fois. Avec une IA qui tourne sur ton ordinateur, choisis un modèle qui sait utiliser des outils et donne-lui plus de contexte. |
| Le résultat ne me plaît pas | Dans l'éditeur, Ctrl+Z annule ce que l'IA vient de faire, action par action. |

Si rien n'y fait, vois [Ça ne marche pas](Ca-ne-marche-pas).

## Retirer l'accès

Rouvre l'assistant, choisis le logiciel et clique sur **Débrancher**. Il perd l'accès tout de suite. Pour couper toutes les IA d'un coup : **Paramètres > IA (MCP)**, décoche **Serveur MCP activé**, puis **Enregistrer et appliquer**.

## Pour aller plus loin

Le reste de cette page s'adresse à ceux qui veulent régler la connexion eux-mêmes.

### Comment ça marche

Le logiciel d'IA lance l'éditeur avec `--mcp-lien`, sans fenêtre, et lui parle par son entrée et sa sortie texte (transport stdio). Ce petit programme trouve l'éditeur ouvert et lui transmet les demandes sur `127.0.0.1`. Il lit lui-même son autorisation dans le fichier `mcp.toml` de ton dossier personnel, que toi seul peux ouvrir. Il suit l'éditeur quel que soit le projet et le port.

La plupart des logiciels reçoivent une trentaine d'outils essentiels, plus `tool_help` et `use_tool` pour atteindre tous les autres. Ajoute `--mcp-tous-les-outils` aux arguments pour tout lister d'un coup, comme pour Claude Code.

### Se connecter en HTTP

| | Valeur |
|---|---|
| Adresse | `http://127.0.0.1:7878/mcp` |
| Transport | HTTP « Streamable » |
| Authentification | en-tête `Authorization: Bearer JETON` |
| Réglages | éditeur, menu **Paramètres > IA (MCP)…** |

Le jeton est un mot de passe de 64 caractères : dans les réglages, section **Clients autorisés**, clique sur **Copier**. Il est rangé dans un fichier `mcp.toml`, le même pour tous tes projets, que tu les ouvres par l'écran d'accueil ou par un double-clic :

| Système | Fichier |
|---|---|
| Windows | `%LOCALAPPDATA%\SimpleEngine\editeur\mcp.toml` |
| Linux | `~/.local/share/simpleengine/editeur/mcp.toml` |
| macOS | `~/Library/Application Support/SimpleEngine/editeur/mcp.toml` |

Pour donner à un éditeur sa propre configuration, lance-le avec `--mcp-config FICHIER`. Un ancien fichier `<projet>/.simpleengine/mcp.toml` n'est plus lu par l'éditeur.

> [!WARNING]
> Ne publie jamais `mcp.toml`. Les projets créés par l'éditeur ont un `.gitignore` qui écarte le dossier `.simpleengine/`. En cas de fuite, clique sur **Régénérer**, puis sur **Enregistrer et appliquer**.

Un connecteur ajouté sur le site claude.ai ne convient pas : il part des serveurs d'Anthropic, qui ne peuvent pas joindre ton ordinateur.

### Sans l'éditeur : stdio et serveur de jeu

Le programme `client`, qui affiche le jeu, peut aussi être lancé par l'assistant, en stdio et sans pont. L'IA pilote alors cette fenêtre de jeu, pas l'éditeur : les outils propres à l'éditeur, comme `create_project` ou `open_project`, manquent.

```json
{
  "mcpServers": {
    "simpleengine-jeu": {
      "command": "C:\\SimpleEngine\\target\\release\\client.exe",
      "args": [
        "--mcp-stdio", "claude-code",
        "--mcp-config", "C:\\Jeux\\MonJeu\\.simpleengine\\mcp.toml",
        "--project", "C:\\Jeux\\MonJeu\\MonJeu.seproj"
      ]
    }
  }
}
```

`claude-code` est le nom d'un client inscrit dans `mcp.toml` ; ses permissions s'appliquent, et le jeton n'est pas demandé. Donne des chemins complets et adapte-les à ton ordinateur.

| Programme | HTTP | Port par défaut |
|---|---|---|
| Éditeur | démarre tout seul | 7878 |
| `client --mcp` | sur demande | 7878, à changer avec `--mcp-port` si l'éditeur est ouvert |
| `server --mcp` | sur demande | celui de `mcp.toml` + 1, donc 7879 |

`client` et `server` lisent `.simpleengine/mcp.toml` dans le dossier où tu les lances, sauf avec `--mcp-config`. Pour un serveur de jeu, utilise le mode HTTP. Un jeu exporté ne contient aucun serveur MCP.

### Messages techniques

| Ce que tu vois | Cause et solution |
|---|---|
| Connexion refusée | L'éditeur est fermé ou le MCP arrêté. Lance l'éditeur avant l'assistant. |
| « jeton MCP manquant » (401) | L'en-tête `Authorization` n'est pas envoyé. Vérifie l'orthographe et le mot `Bearer`. |
| « jeton MCP inconnu » (401) | Le jeton vient d'un autre `mcp.toml`, ou il a été régénéré. Recopie-le depuis les réglages. |
| « port MCP 127.0.0.1:7878 indisponible » | Un autre éditeur ou un jeu lancé avec `--mcp` occupe le port. Ferme-le, ou change **Port** ici et dans l'assistant. |
| « permission « scripts » requise… » | Coche la permission manquante dans **Clients autorisés**, puis enregistre. |
| « client MCP « … » absent de la configuration » | Le nom donné à `--mcp-stdio` n'est pas dans `mcp.toml`. Le message liste les noms connus. |
| L'appel échoue après 30 secondes | L'action peut encore aboutir : regarde l'éditeur avant de la redemander. Une fenêtre figée ou un jeu arrêté dans le débogueur donnent le même message. |

**Suite :** [Ton premier jeu avec l'IA](Premier-jeu-avec-l-IA) · [Ce que l'IA peut faire](IA-et-MCP) · [Liste des outils](Outils-MCP)
