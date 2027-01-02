"""Suite de editeur_dx12.py : quel moteur graphique et quel compilateur ont vraiment servi ? Puis un passage sûr d'être sans DXC."""

import os
import re
import shutil
import subprocess

import editeur_dx12 as x


def suite(p, moteur, dll, ou, dossier, temoin, dire):
    dx12 = True
    dire("\n## Journaux du premier essai\n")
    for j in sorted(ou.glob("journal-*/editeur.log")):
        texte = j.read_text(encoding="utf-8", errors="replace")
        lignes = [l.strip() for l in texte.splitlines() if re.search(r"GPU|Vulkan|Dx12|DirectX|dxc|fxc", l, re.I)]
        dx12 = dx12 and bool(re.search("Dx12", texte))
        dire(f"- {j.parent.name} ({len(texte.splitlines())} lignes) :")
        for l in lignes[:12] or ["rien sur la carte ; début du journal : " + " | ".join(texte.splitlines()[:6])]:
            dire(f"  - {l[:400]}")
    dire("\n## dxcompiler.dll ailleurs sur le PC\n")
    r = subprocess.run(["where.exe", "dxcompiler.dll"], capture_output=True, text=True, errors="replace")
    dire("- where.exe : " + ((r.stdout.strip() or "rien trouvé").replace("\n", " ; ")))
    (moteur / "bin" / "dxcompiler.dll").unlink(missing_ok=True)
    if not dx12:
        dire("\nAu moins un journal ne dit pas Dx12 : un passage court avec la DLL, pour voir ce qui est chargé.")
        shutil.copy2(dll, moteur / "bin" / "dxcompiler.dll")
        x.passage(p, "controle-dx12", moteur, ou, dossier, temoin, dire)
        return
    os.environ["WGPU_DX12_COMPILER"] = "fxc"
    shutil.rmtree(ou / "maison-fxc-", ignore_errors=True)
    x.passage(p, "fxc-force", moteur, ou, dossier, temoin, dire)


x.main(suite)
