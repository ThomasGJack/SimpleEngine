"""Produit docs/wiki/Outils-MCP.md à partir d'un éditeur ouvert.

Usage : lancer l'éditeur sur un projet, puis
    python3 tools/wiki/outils_mcp.py <fichier mcp.toml de l'éditeur, écrit dans sa console>
Rien à installer : seule la bibliothèque standard de Python est utilisée.
"""

import json
import re
import sys
import tomllib
import unicodedata
import urllib.request
from pathlib import Path

PAGE = Path(__file__).resolve().parents[2] / "docs" / "wiki" / "Outils-MCP.md"
# La phrase sur la version à télécharger est à refaire à chaque version publiée.
INTRO = """# Liste des outils MCP

Voici les outils qu'un assistant IA peut utiliser dans SimpleEngine. Tu n'as pas à les apprendre : décris ce que tu veux, il les trouve avec `find_tools`. Cette liste sert à vérifier qu'une action existe, ou à la demander par son nom.

Elle est produite à partir du moteur de la branche `main` : {total} outils, en {groups} groupes. La version 0.2.3 à télécharger en a 755, en 66 groupes : certains outils de cette page n'arriveront qu'avec la prochaine version. Pour savoir ce que ton éditeur connaît, demande à ton assistant d'appeler `find_tools`. La colonne « Permission » indique ce que l'assistant doit avoir le droit de faire, à régler dans **Paramètres > IA (MCP)…** ([explications](IA-et-MCP#les-permissions)).
"""
OUTRO = """
**Suite :** [Connecter une IA](Connecter-une-IA) · [Ce que l'IA peut faire](IA-et-MCP)
"""


class Client:
    """Client MCP minimal, en HTTP."""

    def __init__(self, url, token):
        self.url, self.session, self.count = url, None, 0
        self.headers = {
            "Authorization": f"Bearer {token}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
        }
        self.request("initialize", {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "outils_mcp", "version": "1"},
        })
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, body):
        headers = dict(self.headers)
        if self.session:
            headers["Mcp-Session-Id"] = self.session
        request = urllib.request.Request(self.url, json.dumps(body).encode(), headers)
        with urllib.request.urlopen(request, timeout=60) as reply:
            self.session = reply.headers.get("Mcp-Session-Id") or self.session
            if "event-stream" not in reply.headers.get("Content-Type", ""):
                return json.loads(reply.read() or b"null")
            for line in reply:
                if line.startswith(b"data:") and line[5:].strip():
                    message = json.loads(line[5:])
                    if message.get("id") == body.get("id"):
                        return message
        return None

    def request(self, method, params):
        self.count += 1
        reply = self.send({"jsonrpc": "2.0", "id": self.count, "method": method, "params": params})
        if not reply or "error" in reply:
            raise SystemExit(f"{method} : réponse inattendue {reply}")
        return reply["result"]

    def tool(self, name, **arguments):
        result = self.request("tools/call", {"name": name, "arguments": arguments})
        return json.loads(result["content"][0]["text"])


def clean(text):
    """Une ligne de tableau : pas de numéro de phase, pas de barre verticale."""
    text = re.sub(r"\s*\((?:[Pp]hase|bloc) [^)]*\)", "", text)
    text = re.sub(r"^Phase \d+(?: \([^)]*\))? : (.)", lambda m: m[1].upper(), text)
    text = re.sub(r",? phase \d+", "", text)
    return " ".join(text.split()).replace("|", "\\|").rstrip(".")


def main():
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    config = tomllib.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
    token = config["clients"][0]["token"]
    client = Client(f"http://127.0.0.1:{config.get('port', 7878)}/mcp", token)
    groups = sorted((g["group"] for g in client.tool("find_tools")["groups"]), key=plain)
    listing = {g: client.tool("find_tools", group=g)["tools"] for g in groups}
    out = [INTRO.format(total=sum(map(len, listing.values())), groups=len(groups))]
    out.append("## Sommaire\n")
    out.append(" · ".join(f"[{title(g)}](#{anchor(title(g))})" for g in groups) + "\n")
    for group, tools in listing.items():
        out.append(f"## {title(group)}\n\n| Outil | Permission | Rôle |\n|---|---|---|")
        for tool in sorted(tools, key=lambda t: t["name"]):
            role = clean(tool["summary"])
            out.append(f"| `{tool['name']}` | {tool['permission']} | {role} |")
        out.append("")
    PAGE.write_text("\n".join(out) + OUTRO, encoding="utf-8", newline="\n")
    print(f"{PAGE} : {sum(map(len, listing.values()))} outils")


def title(group):
    names = {"2d": "2D", "autre": "Projets et exemples"}
    return names.get(group, group[0].upper() + group[1:])


def plain(text):
    """Clé de tri sans accents ni majuscules."""
    return unicodedata.normalize("NFD", title(text)).encode("ascii", "ignore").lower()


def anchor(text):
    return re.sub(r"[^\w\- ]", "", text.lower()).replace(" ", "-")


if __name__ == "__main__":
    main()
