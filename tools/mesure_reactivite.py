#!/usr/bin/env python3
"""Mesure, dans une vraie fenêtre, le temps entre un geste de souris et l'image qui le montre.

    python tools/mesure_reactivite.py <client> <projet.seproj> <dossier de résultats> [options]

Le jeu s'ouvre une fois par réglage. Le script envoie des gestes de souris au système, puis lit
l'écran en boucle : il note quand la vue commence à tourner et quand elle a fini. La
mesure ne demande rien au moteur : elle voit ce que voit le joueur, l'affichage du système compris.
Windows (SendInput, GDI) et Linux (X11, XTest), sans rien à installer. Ne pas toucher la souris.
"""

import argparse
import csv
import ctypes
import os
import random
import statistics
import subprocess
import sys
import time
from pathlib import Path

# nom : (arguments du client, variables d'environnement)
SETTINGS = {
    "avant": ([], {"SE_LIVE_LOOK": "off"}),
    "regard-immediat": ([], {}),
    "images-creees": (["--created-frames", "on"], {}),
}


class WindowsScreen:
    def __init__(self, x, y, w, h):
        from ctypes import wintypes as t

        self.u, self.g, self.box = ctypes.windll.user32, ctypes.windll.gdi32, (x, y, w, h)
        for f in (self.u.GetDC, self.g.CreateCompatibleDC, self.g.CreateDIBSection, self.g.SelectObject):
            f.restype = ctypes.c_void_p
        self.u.SetProcessDPIAware()

        class Header(ctypes.Structure):
            _fields_ = [("size", t.DWORD), ("w", t.LONG), ("h", t.LONG), ("planes", t.WORD),
                        ("bits", t.WORD), ("rest", t.DWORD * 6)]

        head = Header(40, w, -h, 1, 32)
        self.screen = ctypes.c_void_p(self.u.GetDC(None))
        self.dc = ctypes.c_void_p(self.g.CreateCompatibleDC(self.screen))
        self.bits = ctypes.c_void_p()
        bitmap = self.g.CreateDIBSection(self.dc, ctypes.byref(head), 0, ctypes.byref(self.bits), None, 0)
        self.g.SelectObject(self.dc, ctypes.c_void_p(bitmap))

        class Mouse(ctypes.Structure):
            # Windows 64 bits aligne la suite sur 8 octets, et refuse sans rien dire une autre taille.
            _fields_ = [("type", t.DWORD), ("align", t.DWORD), ("dx", t.LONG), ("dy", t.LONG), ("data", t.DWORD),
                        ("flags", t.DWORD), ("time", t.DWORD), ("extra", ctypes.c_size_t)]

        self.Mouse = Mouse
        # Un clic au milieu : Windows ne donne pas la souris à une fenêtre ouverte par un script.
        self.u.SetCursorPos(x + w // 2, y + h // 2)
        for flags in (0x0002, 0x0004):
            self.send(0, flags)
        time.sleep(1)

    def grab(self):
        x, y, w, h = self.box
        self.g.BitBlt(self.dc, 0, 0, w, h, self.screen, x, y, 0x00CC0020)
        self.g.GdiFlush()
        return ctypes.string_at(self.bits, w * h * 4)

    def move(self, dx):
        self.send(dx, 0x2001)  # relatif, sans regrouper

    def send(self, dx, flags):
        event = self.Mouse(0, 0, dx, 0, 0, flags, 0, 0)
        if self.u.SendInput(1, ctypes.byref(event), ctypes.sizeof(event)) != 1:
            raise OSError("Windows a refusé le geste de souris")


class X11Screen:
    class Image(ctypes.Structure):
        _fields_ = [("w", ctypes.c_int), ("h", ctypes.c_int), ("x", ctypes.c_int),
                    ("format", ctypes.c_int), ("data", ctypes.c_void_p)]

    def __init__(self, x, y, w, h):
        self.x, self.t, self.box = ctypes.CDLL("libX11.so.6"), ctypes.CDLL("libXtst.so.6"), (x, y, w, h)
        self.x.XOpenDisplay.restype = ctypes.c_void_p
        self.x.XGetImage.restype = ctypes.POINTER(self.Image)
        self.d = ctypes.c_void_p(self.x.XOpenDisplay(None))
        self.x.XDefaultRootWindow.restype = ctypes.c_ulong
        self.root = ctypes.c_ulong(self.x.XDefaultRootWindow(self.d))
        # Sans gestionnaire de fenêtres, personne ne donne le clavier et la souris au jeu.
        self.t.XTestFakeMotionEvent(self.d, -1, x + w // 2, y + h // 2, ctypes.c_ulong(0))
        self.x.XSync(self.d, 0)
        root, child = ctypes.c_ulong(), ctypes.c_ulong()
        n = [ctypes.c_int() for _ in range(5)]
        self.x.XQueryPointer(self.d, self.root, ctypes.byref(root), ctypes.byref(child), *map(ctypes.byref, n))
        if child.value:
            self.x.XSetInputFocus(self.d, child, 1, ctypes.c_ulong(0))
            self.x.XFlush(self.d)
            time.sleep(1)

    def grab(self):
        x, y, w, h = self.box
        image = self.x.XGetImage(self.d, self.root, x, y, w, h, ctypes.c_ulong(0xFFFFFF), 2)
        data = ctypes.string_at(image.contents.data, w * h * 4)
        self.x.XDestroyImage(image)
        return data

    def move(self, dx):
        self.t.XTestFakeRelativeMotionEvent(self.d, dx, 0, ctypes.c_ulong(0))
        self.x.XFlush(self.d)


def columns(image, w, h):
    """Luminosité (vert) moyenne de chaque colonne : suffit pour suivre une vue qui tourne."""
    rows = [image[y * w * 4 + 1:(y + 1) * w * 4:4] for y in range(0, h, 2)]
    return [sum(c) / len(rows) for c in zip(*rows)]


def shift(a, b):
    """Décalage horizontal (pixels) qui superpose le mieux deux profils de colonnes."""
    n, best = len(a), (1e9, 0)
    for s in range(-n // 3, n // 3 + 1):
        x, y = (a[s:], b) if s >= 0 else (a, b[-s:])
        m = min(len(x), len(y))
        best = min(best, (sum(abs(x[i] - y[i]) for i in range(m)) / m + abs(s) * 1e-6, s))
    return best[1]


def gesture(screen, dx, seconds):
    """(vue qui part, vue arrivée), en ms ; None si la vue n'a pas tourné.

    On suit le déplacement du décor, pas les couleurs : le lissage des bords finit de se poser
    plusieurs images après la fin de la rotation."""
    _, _, w, h = screen.box
    before = screen.grab()
    start = time.perf_counter()
    screen.move(dx)
    seen, last = [], before
    while (now := time.perf_counter() - start) < seconds:
        image = screen.grab()
        if image != last:
            seen.append((now * 1000, image))
            last = image
        time.sleep(0.0003)
    end = columns(last, w, h)
    total = shift(columns(before, w, h), end)
    if abs(total) < 5:
        return None
    left = [(t, abs(shift(columns(image, w, h), end))) for t, image in seen]
    first = next(t for t, d in left if d < abs(total) * 0.9)
    done = next(t for t, d in left if d <= max(1, abs(total) * 0.05))
    return first, done


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    p.add_argument("client")
    p.add_argument("project")
    p.add_argument("out", type=Path)
    p.add_argument("--gestures", type=int, default=40, help="gestes par réglage (défaut 40)")
    p.add_argument("--warmup", type=float, default=8, help="secondes avant le premier geste (défaut 8)")
    p.add_argument("--size", default="1280x720", help="taille de la fenêtre (défaut 1280x720)")
    p.add_argument("--move", type=int, default=40, help="longueur d'un geste, en points de souris")
    p.add_argument("--settle", type=float, default=0.3, help="secondes observées après un geste")
    p.add_argument("--only", help="réglages à mesurer, séparés par des virgules")
    p.add_argument("--args", default="", help="options ajoutées au client, ex. \"--fps-limit 60\"")
    a = p.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    w, h = map(int, a.size.split("x"))
    # Une bande au milieu de la fenêtre : assez pour voir tourner, vite lue.
    box = (w // 2 - w // 4, h // 2 - 20, w // 2, 40)
    make = WindowsScreen if sys.platform == "win32" else X11Screen
    names = a.only.split(",") if a.only else list(SETTINGS)
    rows, table = [], []
    for name in names:
        extra, env = SETTINGS[name]
        life = a.warmup + a.gestures * (a.settle + 0.12) + 4
        log = (a.out / f"{name}.log").open("w", encoding="utf-8")
        if sys.platform == "win32":
            # Le jeu garde la souris là où elle est en s'ouvrant : il la faut déjà dans sa fenêtre.
            ctypes.windll.user32.SetProcessDPIAware()
            ctypes.windll.user32.SetCursorPos(w // 2, h // 2)
        game = subprocess.Popen(
            [a.client, "--project", a.project, "--seconds", str(int(life)), "--position", "0,0",
             "--window-size", a.size, *extra, *a.args.split()],
            env={**os.environ, **env}, stdout=log, stderr=log)
        time.sleep(a.warmup)
        screen, results, rng = make(*box), [], random.Random(1)
        for i in range(a.gestures):
            if game.poll() is not None:
                break
            found = gesture(screen, a.move if i % 2 else -a.move, a.settle)
            if found:
                results.append(found)
                rows.append([name, i, *(f"{v:.1f}" for v in found)])
            time.sleep(rng.uniform(0.02, 0.12))  # un geste tombe n'importe où dans un tick
        game.wait(timeout=60)
        log.close()
        if len(results) < a.gestures // 2:
            print(f"{name} : {len(results)} gestes vus sur {a.gestures}, la fenêtre a-t-elle la souris ? "
                  f"Journal : {log.name}")
            continue
        first, done = ([r[i] for r in results] for i in (0, 1))
        p90 = statistics.quantiles(done, n=10)[8]
        table.append(f"| {name} | {len(results)} | {statistics.median(first):.0f} | "
                     f"{statistics.median(done):.0f} | {p90:.0f} |")
        print(table[-1], flush=True)
    with (a.out / "gestes.csv").open("w", newline="", encoding="utf-8") as f:
        csv.writer(f).writerows([["reglage", "geste", "vue_part_ms", "vue_arrivee_ms"], *rows])
    (a.out / "reactivite.md").write_text("\n".join([
        "| Réglage | Gestes | La vue part (ms, médiane) | Vue arrivée (ms, médiane) | Vue arrivée (ms, 9 sur 10) |",
        "|---|---|---|---|---|", *table, ""]), encoding="utf-8")


if __name__ == "__main__":
    main()
