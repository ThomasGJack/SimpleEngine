"""Fenêtres, souris, clavier et captures d'un vrai bureau : Windows, ou Linux avec xdotool."""

import subprocess
import sys
import time

WINDOWS = sys.platform == "win32"
TOUCHES = {"Escape": 0x1B, "Return": 0x0D, "Up": 0x26, "Down": 0x28, "Left": 0x25, "Right": 0x27, "F6": 0x75}


def _lance(*ordre):
    return subprocess.run(ordre, capture_output=True, text=True, errors="replace").stdout


if WINDOWS:
    import ctypes
    from ctypes import wintypes

    from PIL import ImageGrab

    U = ctypes.windll.user32
    U.SetProcessDPIAware()
    U.GetForegroundWindow.restype = wintypes.HWND
    for nom in ("SetForegroundWindow", "ShowWindow", "BringWindowToTop", "GetClientRect", "ClientToScreen", "GetWindowTextW"):
        getattr(U, nom).argtypes = [wintypes.HWND] + {
            "ShowWindow": [ctypes.c_int], "GetClientRect": [ctypes.c_void_p], "ClientToScreen": [ctypes.c_void_p],
            "GetWindowTextW": [wintypes.LPWSTR, ctypes.c_int]}.get(nom, [])

    def fenetres(titre):
        trouvees = []

        @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        def une(h, _):
            texte = ctypes.create_unicode_buffer(300)
            U.GetWindowTextW(h, texte, 300)
            classe = ctypes.create_unicode_buffer(300)
            U.GetClassNameW(wintypes.HWND(h), classe, 300)
            if U.IsWindowVisible(wintypes.HWND(h)) and titre in texte.value and "Console" not in classe.value:
                trouvees.append(h)
            return True

        U.EnumWindows(une, 0)
        return trouvees

    def toutes():
        return [h for h in fenetres("")]

    def devant(h):
        # Alt autorise un programme en arrière-plan à changer la fenêtre active.
        if U.GetForegroundWindow() != h:
            U.keybd_event(0x12, 0, 0, 0)
            U.ShowWindow(h, 9)
            U.BringWindowToTop(h)
            U.SetForegroundWindow(h)
            U.keybd_event(0x12, 0, 2, 0)
            time.sleep(1)

    def cadre(h):
        r, p = wintypes.RECT(), wintypes.POINT(0, 0)
        U.GetClientRect(h, ctypes.byref(r))
        U.ClientToScreen(h, ctypes.byref(p))
        return p.x, p.y, r.right, r.bottom

    def clic(h, x, y):
        devant(h)
        a, b = _point(h, x, y)
        U.SetCursorPos(a, b)
        time.sleep(0.8)
        U.mouse_event(2, 0, 0, 0, 0)
        time.sleep(0.6)
        U.mouse_event(4, 0, 0, 0, 0)

    def _code(touche):
        return TOUCHES.get(touche) or ord(touche.upper())

    def _touche(code, leve):
        # Le code matériel aussi : les jeux lisent la place de la touche, pas la lettre.
        etendue = 1 if code in (0x25, 0x26, 0x27, 0x28) else 0
        U.keybd_event(code, U.MapVirtualKeyW(code, 0), etendue | (2 if leve else 0), 0)

    def touche(h, nom, duree=0.5):
        devant(h)
        _touche(_code(nom), False)
        time.sleep(duree)
        _touche(_code(nom), True)

    def controle(h, lettre):
        devant(h)
        _touche(0x11, False)
        touche(h, lettre, 0.3)
        _touche(0x11, True)

    def capture(h, fichier):
        devant(h)
        time.sleep(1.5)
        x, y, l, t = cadre(h)
        ImageGrab.grab((x, y, x + l, y + t), all_screens=True).save(fichier)

    def ecran(fichier):
        ImageGrab.grab(all_screens=True).save(fichier)

    def colle():
        return _lance("powershell", "-NoProfile", "-Command", "Get-Clipboard").strip()

    def processus(h):
        pid = wintypes.DWORD()
        U.GetWindowThreadProcessId(wintypes.HWND(h), ctypes.byref(pid))
        return pid.value

    def tue(pid):
        _lance("taskkill", "/F", "/PID", str(pid))
else:

    def fenetres(titre):
        return [int(n) for n in _lance("xdotool", "search", "--onlyvisible", "--name", titre).split()]

    def devant(h):
        _lance("xdotool", "windowraise", str(h))
        _lance("xdotool", "windowfocus", str(h))
        time.sleep(0.5)

    def cadre(h):
        v = dict(l.split("=") for l in _lance("xdotool", "getwindowgeometry", "--shell", str(h)).split() if "=" in l)
        return int(v["X"]), int(v["Y"]), int(v["WIDTH"]), int(v["HEIGHT"])

    def clic(h, x, y):
        devant(h)
        a, b = _point(h, x, y)
        _lance("xdotool", "mousemove", str(a), str(b))
        time.sleep(1.2)
        _lance("xdotool", "mousedown", "1")
        time.sleep(1)
        _lance("xdotool", "mouseup", "1")

    def touche(h, nom, duree=1.0):
        devant(h)
        _lance("xdotool", "keydown", nom)
        time.sleep(duree)
        _lance("xdotool", "keyup", nom)

    def controle(h, lettre):
        devant(h)
        _lance("xdotool", "key", "--delay", "400", "ctrl+" + lettre.lower())

    def capture(h, fichier):
        devant(h)
        time.sleep(2)
        _lance("import", "-window", "root", str(fichier))

    def ecran(fichier):
        _lance("import", "-window", "root", str(fichier))

    def colle():
        return _lance("xclip", "-selection", "clipboard", "-o").strip()

    def processus(h):
        return int(_lance("xdotool", "getwindowpid", str(h)).strip())

    def tue(pid):
        _lance("kill", "-9", str(pid))


def _point(h, x, y):
    """Point d'un écran de jeu (1280 × 720, centré) vers les pixels du bureau."""
    gauche, haut, largeur, hauteur = cadre(h)
    echelle = hauteur / 720
    return round(gauche + largeur / 2 + (x - 640) * echelle), round(haut + y * echelle)
