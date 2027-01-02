"""L'éditeur en DirectX 12 sur une vraie carte, avec et sans DXC. Lancé par la file (« scripts »), un seul argument : le dossier.

Rien n'est installé ni réglé dans Windows : moteur, DLL, projet et réglages restent sous E:/se-bancs/dx12."""

import hashlib
import io
import os
import re
import shutil
import subprocess
import sys
import time
import types
import urllib.request
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import essais_pc as e

MOTEUR = "44ef2932c70d78f49cc5bb60a4380adb180e17e0"
DXC = ("https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.dxc/1.9.2609.5/microsoft.direct3d.dxc.1.9.2609.5.nupkg",
       "73cfa082245918c2cc1ec6740250eb7377e83a757b3b3a3e16e0d71535bfbfc3")
LIMITE = 660  # secondes par appel : le premier rendu a dix minutes
PERDUE = re.compile(r"device is lost|device lost|GPU a été perdu|DEVICE_(REMOVED|HUNG)", re.I)


def preparer(ou):
    moteur = ou / "moteur"
    if not moteur.exists():
        a = e.artefact(MOTEUR, "moteur")
        if a is None:
            sys.exit("moteur compilé introuvable ou expiré")
        provisoire = ou / "moteur.part"
        shutil.rmtree(provisoire, ignore_errors=True)
        zipfile.ZipFile(io.BytesIO(e.api(a["archive_download_url"], brut=True))).extractall(provisoire)
        provisoire.rename(moteur)
    dll = ou / "dxcompiler.dll"
    if not dll.exists():
        paquet = urllib.request.urlopen(DXC[0], timeout=120).read()
        if hashlib.sha256(paquet).hexdigest() != DXC[1]:
            sys.exit("paquet DXC : empreinte inattendue, rien n'est utilisé")
        dll.write_bytes(zipfile.ZipFile(io.BytesIO(paquet)).read("build/native/bin/x64/dxcompiler.dll"))
    return next(moteur.rglob("bin/editor.exe")).parent.parent, dll


def passage(p, nom, moteur, ou, dossier, temoin, dire):
    """Ouvre l'éditeur, joue les étapes. Rend faux si la carte a été perdue."""
    maison, sortie = ou / f"maison-{nom[:4]}", ou / f"journal-{nom}"
    images = dossier / "images" / nom
    for x in (sortie, images):
        x.mkdir(parents=True, exist_ok=True)
    copie = ou / f"circuit-{nom}"
    shutil.rmtree(copie, ignore_errors=True)
    shutil.copytree(temoin, copie)
    dire(f"\n## {nom}\n")
    debut, ed = time.time(), None
    try:
        ed = p.Editeur(moteur, sortie, maison)
        dire(f"- éditeur prêt : {time.time() - debut:.1f} s")
        prises = 0
        for outil, a in [("open_project", {"path": str(copie), "discard": True}), ("screenshot", {}), ("screenshot", {}), ("run", {}),
                         ("pause", {}), ("step", {"n": 40}), ("screenshot", {}), ("stop", {})]:
            prises += outil == "screenshot"
            quoi, t = f"{outil} {prises}" if outil == "screenshot" else outil, time.time()
            try:
                ed.outil(outil, image=images / f"{outil}-{prises}.png", **a)
                dire(f"- {quoi} : {time.time() - t:.1f} s")
            except Exception as x:
                dire(f"- {quoi} RATÉ après {time.time() - t:.1f} s : {type(x).__name__} {str(x)[:300]}")
                time.sleep(15)  # laisse à un plantage le temps de finir
                break
    except Exception as x:
        dire(f"- ouverture RATÉE après {time.time() - debut:.1f} s : {type(x).__name__} {str(x)[:600]}")
    finally:
        for q in p.lances:  # seulement ce que cet essai a lancé
            code = q.poll()
            if code is None and os.name == "nt":
                vus = subprocess.run(["tasklist", "/m", "/fi", f"PID eq {q.pid}"], capture_output=True, text=True, errors="replace").stdout
                vus = sorted({x.lower() for x in re.findall(r"[\w.-]+\.dll", vus)})
                dire("- DLL chargées : " + ", ".join(x for x in vus if re.search("dxc|dxil|d3dcompiler|d3d12|vulkan|nvoglv", x)))
            dire("- encore ouvert à la fin, fermé par l'essai" if code is None else f"- code de sortie : {hex(code & 0xFFFFFFFF)}")
            if code is None:
                q.kill()
                q.wait()
        p.lances.clear()
    journal = (sortie / "editeur.log").read_text(encoding="utf-8", errors="replace") if (sortie / "editeur.log").exists() else ""
    lignes = [x for x in journal.splitlines() if "[gpu]" in x.lower() or "GPU" in x or PERDUE.search(x) or "panic" in x.lower()]
    dire("\n```\n" + "\n".join(x[:300] for x in lignes[:60]) + "\n```")
    return not PERDUE.search(journal)


def main(suite=None):
    dossier = Path(sys.argv[1])
    dossier.mkdir(parents=True, exist_ok=True)
    ou = e.RACINE / "dx12"
    ou.mkdir(parents=True, exist_ok=True)
    moteur, dll = preparer(ou)
    sources = Path(e.source(MOTEUR))
    for secret in [k for k in os.environ if k.startswith(("GH_", "GITHUB_", "ACTIONS_", "RUNNER_"))]:
        del os.environ[secret]
    os.environ["WGPU_BACKEND"] = "dx12"
    sys.path.insert(0, str(sources / "tools/parcours"))
    try:
        import PIL  # noqa: F401
    except ImportError:  # le parcours s'en sert pour filmer l'écran, pas ici : rien à installer
        sys.modules["PIL"] = types.ModuleType("PIL")
        sys.modules["PIL"].ImageGrab = None
    import parcours as p

    # Le parcours coupe un appel après 180 s et l'ouverture après 90 s : trop court pour ce qu'on cherche.
    ouvreur, attend = urllib.request.build_opener, p.attend

    def patient(*a):
        o = ouvreur(*a)
        vrai = o.open
        o.open = lambda *b, **k: vrai(*b, **{**k, "timeout": LIMITE})
        return o

    p.urllib.request.build_opener = patient
    p.attend = lambda quoi, duree: attend(quoi, max(duree, LIMITE))

    lignes = [f"# Éditeur en DirectX 12 sur la RTX\n\nMoteur {MOTEUR[:12]}, projet circuit 0.2.3."]

    def dire(x):
        x = re.sub(r"(?i)([a-z]:[\\/]+users[\\/]+)[^\\/\s\"']+", r"\1…", x)
        print(x, flush=True)
        lignes.append(x)
        (dossier / "resultats.md").write_text("\n".join(lignes) + "\n", encoding="utf-8")

    temoin = sources / "tests/temoins/0.2.3/examples/circuit"
    if suite:
        return suite(p, moteur, dll, ou, dossier, temoin, dire)
    for x in ou.glob("maison-*"):  # réglages et cache de shaders de cet essai : chaque première ouverture part de zéro
        shutil.rmtree(x, ignore_errors=True)
    pose = moteur / "bin" / "dxcompiler.dll"
    for nom in ("avec-dxc", "avec-dxc-deuxieme-ouverture", "sans-dxc"):
        if nom.startswith("avec"):
            shutil.copy2(dll, pose)
        else:
            pose.unlink(missing_ok=True)
        if not passage(p, nom, moteur, ou, dossier, temoin, dire):
            dire("\nCarte graphique perdue : essai arrêté là.")
            break


if __name__ == "__main__":
    main()
