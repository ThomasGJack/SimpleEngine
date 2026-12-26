"""Phase 200 : lecture des caractères chinois et japonais, pour savoir quelle bouche faire.

    pip install pypinyin                          # MIT
    npm pack unicode-kanji-readings joyo-kanji    # MIT, à extraire chacun dans un dossier
    python3 tools/visages/lectures.py <dossier unicode-kanji-readings> <fichier liste joyo-kanji>

Écrit `hanzi.txt` (syllabe, puis tous les caractères qui se lisent ainsi) et `kanji.txt` (kanji, une
lecture chinoise, les lectures japonaises) dans `crates/character/src/speech/`. Les lectures viennent
de la base Unihan (licence Unicode v3).
"""

import json
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

from pypinyin import Style, pinyin

OUT = Path(__file__).resolve().parents[2] / "crates/character/src/speech"
BY = "Écrit par tools/visages/lectures.py"


def hanzi():
    by = defaultdict(list)
    for c in range(0x4E00, 0xA000):
        read = pinyin(chr(c), style=Style.NORMAL, errors="ignore")
        if read:
            by[read[0][0].replace("ü", "v")].append(chr(c))
    lines = [f"# {BY} : syllabe, puis ses caractères (Unihan, licence Unicode v3)."]
    lines += [f"{k} {''.join(v)}" for k, v in sorted(by.items())]
    (OUT / "hanzi.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


def kanji(readings, joyo):
    js = f"""
const r = await import({json.dumps(str(Path(readings).resolve() / 'index.mjs'))});
const list = {json.dumps(Path(joyo).read_text(encoding='utf-8'), ensure_ascii=True)};
const all = [...new Set([...list].filter(c => c >= '\\u4e00' && c <= '\\u9fff'))].sort();
console.log(JSON.stringify(all.map(c => [c, r.getKanjiReadings(c.codePointAt(0))])));
"""
    done = subprocess.run(["node", "--input-type=module"], input=js, text=True, check=True, capture_output=True)
    lines = [f"# {BY} : kanji, lecture chinoise, lectures japonaises (Unihan, licence Unicode v3)."]
    for c, r in json.loads(done.stdout):
        if r:
            lines.append(" ".join([c, (r["on"] or ["-"])[0], *r["kun"][:4]]))
    (OUT / "kanji.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


hanzi()
kanji(sys.argv[1], sys.argv[2])
