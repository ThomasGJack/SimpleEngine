"""Le parcours d'un débutant, sur un vrai bureau : projet neuf, scène, essai, enregistrement,
réouverture, export, puis partie à deux par un code et par le serveur du jeu.

    python tools/parcours/parcours.py MOTEUR SORTIE [--relais serelais] [--ancien PROJET.seproj] [--lent 6]

MOTEUR : dossier rangé comme une installation (`bin/`, `bin/runtime/`, `assets/`…).
SORTIE : images et `bilan.json`. Le code de retour compte les étapes ratées.
Demande Pillow sous Windows ; xdotool, xclip et ImageMagick sous Linux, dans un écran Xvfb.
"""

import argparse
import base64
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

import bureau

EXE = ".exe" if bureau.WINDOWS else ""
bilan, lances = [], []


LENT = 1  # multiplie les attentes, voir --lent


def note(etape, ok, detail=""):
    bilan.append({"etape": etape, "ok": bool(ok), "detail": str(detail)[:600]})
    print(("OK    " if ok else "RATÉ  ") + etape + (f" : {str(detail)[:400]}" if detail else ""), flush=True)
    return ok


def attend(quoi, duree):
    fin = time.time() + duree * LENT
    while time.time() < fin:
        if vu := quoi():
            return vu
        time.sleep(0.5)
    return None


def lance(ordre, journal, dossier, maison=None):
    env = dict(os.environ)
    if maison:
        maison.mkdir(parents=True, exist_ok=True)
        env.update(HOME=str(maison), APPDATA=str(maison), LOCALAPPDATA=str(maison))
        env["SIMPLEENGINE_DATA"] = str(maison / "se")
    p = subprocess.Popen([str(o) for o in ordre], stdout=open(journal, "w"), stderr=subprocess.STDOUT,
                         stdin=subprocess.DEVNULL, cwd=dossier, env=env)
    lances.append(p)
    return p


def lis(journal):
    return Path(journal).read_text(encoding="utf-8", errors="replace")


class Editeur:
    """L'éditeur dans sa fenêtre, commandé par MCP."""

    def __init__(self, moteur, sortie, maison):
        self.journal = sortie / "editeur.log"
        self.p = lance([moteur / "bin" / f"editor{EXE}"], self.journal, moteur, maison)
        trouve = attend(lambda: re.search(r"(http://127[^ ]+/mcp)", lis(self.journal)) or self.p.poll() is not None, 90)
        if not trouve or trouve is True:
            raise RuntimeError("éditeur absent : " + lis(self.journal)[-1500:])
        self.url, self.numero, self.session = trouve.group(1), 0, None
        fiche = next(maison.rglob("mcp.toml")).read_text(encoding="utf-8")
        bloc = next((b for b in fiche.split("[[") if "claude-code" in b), fiche)
        self.jeton = re.search(r'token\s*=\s*"([^"]+)"', bloc).group(1)
        self.envoie("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                                   "clientInfo": {"name": "parcours", "version": "1"}})
        self.envoie("notifications/initialized", None)

    def envoie(self, methode, params):
        corps = {"jsonrpc": "2.0", "method": methode}
        if params is not None:
            self.numero += 1
            corps.update(params=params, id=self.numero)
        tetes = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream",
                 "Authorization": "Bearer " + self.jeton}
        if self.session:
            tetes["Mcp-Session-Id"] = self.session
        ouvre = urllib.request.build_opener(urllib.request.ProxyHandler({})).open
        r = ouvre(urllib.request.Request(self.url, json.dumps(corps).encode(), tetes), timeout=180 * LENT)
        self.session = r.headers.get("Mcp-Session-Id") or self.session
        if params is None:
            return r.read()
        if "event-stream" in (r.headers.get("Content-Type") or ""):
            for ligne in r:
                ligne = ligne.decode().strip()
                if ligne.startswith("data:") and ligne[5:].strip():
                    recu = json.loads(ligne[5:])
                    if recu.get("id") == self.numero:
                        return recu
        return json.loads(r.read())

    def outil(self, nom, image=None, **args):
        r = self.envoie("tools/call", {"name": nom, "arguments": args})
        if "error" in r:
            raise RuntimeError(f"{nom} : {r['error']}")
        contenu = r["result"].get("content", [])
        texte = "\n".join(c.get("text", "") for c in contenu if c["type"] == "text")
        if r["result"].get("isError"):
            raise RuntimeError(f"{nom} : {texte}")
        for c in contenu:
            if c["type"] == "image" and image:
                Path(image).write_bytes(base64.b64decode(c["data"]))
        return texte


def cree(ed, projets, sortie, modele):
    """Projet neuf, rempli, essayé, enregistré et rouvert. Rend son dossier."""
    nom = f"Mon été {modele}"
    ed.outil("create_project", name=nom, template=modele, folder=str(projets), discard=True)
    dossier = projets / nom
    ed.outil("create_scene", name="mon-niveau", start_scene=False)
    trois = modele.endswith("3d")
    for k in range(3):
        ed.outil("create_entity", name=f"Caisse {k}", components=(
            {"Transform3d": {"translation": [k * 2, 1, 0]}, "Model3d": {"model": "@cube"}} if trois else
            {"Transform": {"translation": [k * 2, 1]}, "Sprite": {"image": "@white", "color": "#ff8800"}}))
    ed.outil("undo")
    ed.outil("redo")
    ed.outil("write_script", path="tourne.luau",
             content="--!strict\nlocal n = 0\nfunction on_tick(dt: number)\n  n += 1\n  if n == 10 then print(\"vivant\") end\nend\n")
    ed.outil("set_component", id="Caisse 0", name="Script", value={"path": "tourne.luau"})
    ed.outil("run")
    ed.outil("pause")
    ed.outil("step", n=30)
    note(f"{modele} : script écrit et joué", "vivant" in ed.outil("get_logs"))
    ed.outil("screenshot", image=sortie / f"editeur-{modele}.png")
    ed.outil("stop")
    avant = ed.outil("query_entities")
    ed.outil("save_scene")
    scenes = list(dossier.rglob("mon-niveau.sescene"))
    note(f"{modele} : scène enregistrée", scenes and "Caisse 2" in scenes[0].read_text(encoding="utf-8"), scenes)
    ed.outil("load_scene", path=scenes[0].relative_to(dossier / "assets").as_posix())
    sans_id = lambda t: re.sub(r'"id": ?\d+', "", t)
    note(f"{modele} : rouverte à l'identique", sans_id(avant) == sans_id(ed.outil("query_entities")))
    ed.outil("open_project", path=str(dossier), discard=True)
    bureau.ecran(sortie / f"bureau-{modele}.png")
    return dossier


def exporte(ed, dossier):
    debut = time.time()
    ed.outil("build_game", confirm=True)
    fini = lambda: (lambda r: r if '"done"' in r or '"failed"' in r or '"error"' in r else None)(ed.outil("build_status"))
    r = attend(fini, 300) or "rien après 300 s"
    jeu = next(iter(sorted((dossier / "dist").glob("*/game"))), None)
    note(f"{dossier.name} : exporté", '"done"' in r and jeu, f"{time.time() - debut:.0f} s ; {r[:300] if not jeu else jeu}")
    return jeu


class Joueur:
    """Un jeu exporté, ouvert comme par un double clic, avec son dossier de joueur à lui."""

    def __init__(self, jeu, titre, nom, sortie, autres=()):
        self.titre, self.nom, self.sortie, self.autres = titre, nom, sortie, list(autres)
        self.journal = sortie / f"jeu-{nom}.log"
        programme = next(p for p in jeu.iterdir() if p.is_file() and (
            p.suffix == ".exe" if bureau.WINDOWS else os.access(p, os.X_OK) and not p.suffix))
        self.p = lance([programme], self.journal, jeu, sortie.parent / f"maison-{nom}")
        self.ouvert = attend(lambda: "première image" in lis(self.journal) or self.p.poll() is not None, 150)
        time.sleep(4)

    def texte(self):
        return "\n".join(l for l in lis(self.journal).splitlines() if "ALSA" not in l)

    def fenetre(self):
        prises = [a.derniere for a in self.autres if getattr(a, "derniere", None)]
        libres = attend(lambda: [h for h in bureau.fenetres(self.titre) if h not in prises], 30)
        if not libres:
            raise RuntimeError(f"{self.nom} : fenêtre absente : {self.texte()[-800:]}")
        self.derniere = libres[0]
        return self.derniere

    def image(self, nom):
        bureau.capture(self.fenetre(), self.sortie / f"{nom}.png")

    def clic(self, x, y):
        bureau.clic(self.fenetre(), x, y)

    def attend(self, mot, duree=120):
        return attend(lambda: mot in self.texte(), duree)

    def erreurs(self):
        mauvais = re.compile(r"panicked|erreur|error|abîmé|invalide|impossible", re.I)
        return [l for l in self.texte().splitlines() if mauvais.search(l)][:6]

    def quitte(self):
        for h in bureau.fenetres(self.titre):
            if h == getattr(self, "derniere", None):
                bureau.tue(bureau.processus(h))
        if self.p.poll() is None:
            self.p.kill()
        time.sleep(1)


def joue_seul(jeu, titre, nom, sortie):
    j = Joueur(jeu, titre, nom, sortie)
    try:
        note(f"{nom} : le jeu exporté s'ouvre", "première image" in j.texte(), j.texte()[-400:])
        j.image(f"{nom}-1")
        bureau.touche(j.fenetre(), "Right", 3)
        j.image(f"{nom}-2")
        a, b = ((sortie / f"{nom}-{i}.png").read_bytes() for i in (1, 2))
        note(f"{nom} : il répond au clavier", a != b)
        note(f"{nom} : aucune erreur écrite", not j.erreurs(), j.erreurs())
    finally:
        j.quitte()


def ecrit_adresse(jeu, adresse):
    fiche = jeu / "multijoueur.toml"
    texte = re.sub(r"(?m)^connect.*$", f'connect = "{adresse}:5000"', fiche.read_text(encoding="utf-8"))
    fiche.write_text(texte, encoding="utf-8")


def entre_amis(jeu, titre, sortie, relais):
    ecrit_adresse(jeu, "127.0.0.1")
    avant = {p for p in jeu.rglob("*")}
    hote = Joueur(jeu, titre, "hote", sortie)
    ami = None
    try:
        hote.image("amis-1-accueil")
        hote.clic(640, 301)
        note("amis : l'hôte ouvre sa partie", hote.attend("connecté"), hote.texte()[-500:])
        hote.attend("| RTT", 90)
        time.sleep(6)
        hote.image("amis-2-code")
        # « Copier le lien » est un peu plus bas quand la première phrase prend deux lignes.
        hote.clic(503, 352)
        time.sleep(3)
        lien = bureau.colle()
        code = re.search(r"[A-Z0-9]{6}", lien)
        note("amis : « Copier le lien » copie le lien", lien.startswith("simpleengine://") and code, lien.split("#")[0])
        ami = Joueur(jeu, titre, "ami", sortie, [hote])
        ami.clic(640, 404)
        time.sleep(1)
        bureau.controle(ami.fenetre(), "V")
        time.sleep(2)
        ami.image("amis-3-lien-colle")
        ami.clic(640, 455)
        note("amis : l'ami entre avec le lien collé", ami.attend("connecté"), ami.texte()[-500:])
        ami.attend("| RTT", 90)
        note("amis : l'hôte le voit arriver", hote.attend("a rejoint la partie", 30))
        time.sleep(8)
        bureau.touche(ami.fenetre(), "Right", 2)
        ami.image("amis-4-ami")
        hote.image("amis-5-hote")
        # Copie de la partie chez l'ami, puis l'hôte disparaît sans prévenir.
        time.sleep(5)
        hote.quitte()
        hote.derniere = None
        note("amis : l'hôte parti, la partie continue chez l'ami", ami.attend("la partie continue chez vous", 60), ami.texte()[-600:])
        time.sleep(15)
        ami.image("amis-6-reprise")
        ecrits = sorted(str(p.relative_to(jeu)) for p in set(jeu.rglob("*")) - avant)
        note("amis : rien d'écrit dans le dossier du jeu", not ecrits, ecrits)
        if relais:
            note("amis : le relais a servi", '"handovers":1' in lis(relais).replace(" ", ""), lis(relais)[-300:])
    finally:
        for j in (hote, ami):
            j and j.quitte()


def serveur_du_jeu(jeu, titre, sortie):
    """Le dossier « serveur » et le fichier d'adresse, comme le dit LISEZ-MOI.txt."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        try:
            s.connect(("192.0.2.1", 9))
            adresse = s.getsockname()[0]
        except OSError:
            adresse = socket.gethostbyname(socket.gethostname())
    ecrit_adresse(jeu, adresse)
    dossier = jeu.parent / "serveur"
    ordre = ["cmd", "/c", dossier / "Lancer le serveur.bat"] if bureau.WINDOWS else [dossier / "lancer-serveur.sh"]
    journal = sortie / "serveur.log"
    lance(ordre, journal, dossier, sortie.parent / "maison-serveur")
    note("serveur : il démarre", attend(lambda: "tick" in lis(journal) or "entités répliquées" in lis(journal), 60), lis(journal)[-500:])
    joueurs = []
    try:
        for nom in ("un", "deux"):
            j = Joueur(jeu, titre, nom, sortie, joueurs)
            joueurs.append(j)
            if nom == "un":
                j.image("serveur-1-accueil")
            j.clic(640, 510)
            note(f"serveur : le joueur {nom} entre par le bouton", j.attend("connecté"), j.texte()[-500:])
            j.attend("| RTT", 90)
            j.fenetre()
        joueurs[1].image("serveur-2-a-deux")
        note("serveur : deux joueurs", attend(lambda: "2 joueurs" in lis(journal), 30), lis(journal)[-300:])
    finally:
        for j in joueurs:
            j.quitte()


def ancien(ed, projet, sortie):
    """Un projet d'une version publiée s'ouvre sans qu'un fichier change, se joue et s'enregistre."""
    lu = lambda: {p: p.read_bytes() for p in projet.parent.rglob("*") if p.is_file() and not any(
        x.startswith(".") for x in p.relative_to(projet.parent).parts)}
    avant = lu()
    ed.outil("open_project", path=str(projet.parent), discard=True)
    note("ancien projet : ouvert sans rien changer", avant == lu())
    ed.outil("run")
    ed.outil("pause")
    ed.outil("step", n=40)
    ed.outil("screenshot", image=sortie / "ancien-projet.png")
    ed.outil("stop")
    ed.outil("save_scene")
    note("ancien projet : joué et enregistré", True)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("moteur", type=Path)
    a.add_argument("sortie", type=Path)
    a.add_argument("--relais", type=Path)
    a.add_argument("--ancien", type=Path)
    a.add_argument("--jeu", type=Path, help="jeu en ligne déjà exporté (dossier « game ») : seule la partie à deux est rejouée")
    a.add_argument("--lent", type=int, default=1, help="attentes multipliées, pour une machine sans carte graphique (ex. 6)")
    o = a.parse_args()
    global LENT
    LENT = o.lent
    moteur, sortie = o.moteur.resolve(), o.sortie.resolve() / "resultats"
    sortie.mkdir(parents=True, exist_ok=True)
    projets = o.sortie.resolve() / "Mes jeux"
    projets.mkdir(exist_ok=True)
    relais = adresse = None
    if o.relais:
        relais = sortie / "relais.log"
        lance([o.relais.resolve(), "--port", "4700", "--bind", "127.0.0.1", "--name", "127.0.0.1"], relais, o.sortie)
        adresse = attend(lambda: re.search(r"serelais://[^\"\s]+", lis(relais)), 20).group(0)

    def etape(nom, quoi, *args):
        try:
            return quoi(*args)
        except Exception as e:  # une étape ratée n'empêche pas les suivantes
            note(nom, False, f"{type(e).__name__} : {e}")
            try:
                bureau.ecran(sortie / f"rate-{len(bilan)}.png")
            except Exception as autre:
                print("capture impossible :", autre)

    try:
        ed = None if o.jeu else etape("éditeur", Editeur, moteur, sortie, o.sortie.resolve() / "maison")
        jeux = {"amis": o.jeu.resolve()} if o.jeu else {}
        if ed:
            if o.ancien:
                copie = o.sortie.resolve() / "ancien"
                shutil.copytree(o.ancien.resolve().parent, copie, dirs_exist_ok=True)
                etape("ancien projet", ancien, ed, copie / o.ancien.name, sortie)
            for modele in ("plateforme-2d", "collecte-3d"):
                dossier = etape(f"{modele} : création", cree, ed, projets, sortie, modele)
                if dossier:
                    jeux[modele] = etape(f"{modele} : export", exporte, ed, dossier)
                    if jeux[modele]:
                        # Le second export remplace le premier : celui-ci part ailleurs, comme chez un ami.
                        seul = o.sortie.resolve() / f"recu-{modele}"
                        shutil.copytree(jeux[modele].parent, seul)
                        jeux[modele] = seul / "game"
            deux = projets / "Mon été collecte-3d"
            if deux.is_dir():
                def enligne():
                    ed.outil("make_multiplayer")
                    fiche = next(deux.glob("*.seproj"))
                    texte = fiche.read_text(encoding="utf-8")
                    note("rendu multijoueur, avec un relais", "relay =" in texte and "friends = true" in texte)
                    if adresse:
                        fiche.write_text(re.sub(r'(?m)^relay = .*$', f'relay = "{adresse}"', texte), encoding="utf-8")
                        ed.outil("open_project", path=str(deux), discard=True)
                    return exporte(ed, deux)
                jeux["amis"] = etape("collecte-3d : export en ligne", enligne)
            note("éditeur : toujours ouvert, sans erreur", ed.p.poll() is None and "panicked" not in lis(ed.journal), lis(ed.journal)[-300:])
            ed.p.terminate()
            ed.p.wait(20)
        for modele in ("plateforme-2d", "collecte-3d"):
            if jeux.get(modele):
                etape(f"{modele} : partie seul", joue_seul, jeux[modele], modele, modele, sortie)
        if jeux.get("amis"):
            etape("amis : partie", entre_amis, jeux["amis"], "collecte-3d", sortie, relais)
            etape("serveur : partie", serveur_du_jeu, jeux["amis"], "collecte-3d", sortie)
    finally:
        for p in lances:
            if p.poll() is None:
                p.kill()
        if bureau.WINDOWS:
            subprocess.run(["taskkill", "/F", "/IM", "server.exe"], capture_output=True)
        else:
            subprocess.run(["pkill", "-f", "server --config assets/serveur.seserver"])
        (sortie / "bilan.json").write_text(json.dumps(bilan, ensure_ascii=False, indent=1), encoding="utf-8")
    rates = [b["etape"] for b in bilan if not b["ok"]]
    print(f"\n{len(bilan) - len(rates)} étapes sur {len(bilan)}" + (", ratées : " + ", ".join(rates) if rates else ""))
    return min(len(rates), 100)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
