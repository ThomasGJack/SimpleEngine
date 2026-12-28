"""Maisons du village, église et chalets (posés par village.py) : murs percés, fenêtres à carreaux, balcons, toits.
Repère : façade vers +Z, origine au milieu de la façade, au sol."""

import numpy as np

from batir import AMPOULE, BLANC, CUIVRE, FER, LANTERNE, OR, VITRE, Lieu
from outils import Matiere
from textures import decoupe, interieur, matiere
from vegetation import carte

LAMPES = []      # x, y, z (monde), lumens, portée


def poser_lampes(l, liste):
    for x, y, z, lm, portee in liste:
        p = l.r @ np.array([x, y, z], float) + l.p
        LAMPES.append([*(round(float(q), 3) for q in p), lm, portee])


def fenetre(l, x, y, w, h, r, allumee, volets=None, fleurs=False, cadre=BLANC, prof=.16, piece=None):
    """Fenêtre dans un trou de mur : tableaux, cadre, croisillons, vitre et pièce derrière."""
    mur = matiere("crepi")
    x0, x1, y0, y1 = x - w / 2, x + w / 2, y, y + h
    l.faces(mur, [[(x0, y0, 0), (x0, y0, -prof), (x0, y1, -prof), (x0, y1, 0)][::-1],
                  [(x1, y0, 0), (x1, y0, -prof), (x1, y1, -prof), (x1, y1, 0)],
                  [(x0, y1, 0), (x0, y1, -prof), (x1, y1, -prof), (x1, y1, 0)][::-1]], (.8, .78, .74))
    l.boite(matiere("granit"), (x0 - .08, y0 - .07, -prof), (x1 + .08, y0, .07), .01)
    e = .055
    zf = -prof + .02
    for a, b in (((x0, y0, zf - .05), (x0 + e, y1, zf + .02)), ((x1 - e, y0, zf - .05), (x1, y1, zf + .02)),
                 ((x0, y0, zf - .05), (x1, y0 + e, zf + .02)), ((x0, y1 - e, zf - .05), (x1, y1, zf + .02)),
                 ((x - .035, y0, zf - .04), (x + .035, y1, zf + .03))):
        l.boite(cadre, a, b, .008)
    for k in range(1, 3 if h > 1.1 else 2):
        yy = y0 + h * k / (3 if h > 1.1 else 2)
        l.boite(cadre, (x0, yy - .014, zf - .03), (x1, yy + .014, zf + .012), .004)
    l.faces(VITRE, [[(x0, y0, zf - .015), (x1, y0, zf - .015), (x1, y1, zf - .015), (x0, y1, zf - .015)]])
    # La pièce : fond en retrait, un peu plus grand que l'ouverture, pour la parallaxe.
    k = int(r.integers(0, 3)) if piece is None else piece
    m = interieur(k, 2.6 if allumee else .0)
    d = .75
    zz = zf - d
    gx, gy = w * .5 + .25, h * .5 + .2
    cy = (y0 + y1) / 2
    v = np.array([(x - gx, cy - gy, zz), (x + gx, cy - gy, zz), (x + gx, cy + gy, zz), (x - gx, cy + gy, zz)])
    u0 = r.uniform(0, .2)
    uv = np.array([(u0, 1), (u0 + .8, 1), (u0 + .8, .12), (u0, .12)])
    l.pose(m, v, [(0, 1, 2), (0, 2, 3)], uv, np.tile([0, 0, 1.], (4, 1)), None if allumee else np.full((4, 3), .25))
    bois = matiere("bardage")
    f = .9 if allumee else .15
    l.faces(bois, [[(x - gx, cy - gy, zz), (x - gx, cy - gy, zf - .06), (x - gx, cy + gy, zf - .06), (x - gx, cy + gy, zz)][::-1],
                   [(x + gx, cy - gy, zz), (x + gx, cy - gy, zf - .06), (x + gx, cy + gy, zf - .06), (x + gx, cy + gy, zz)]], (f, f, f))
    if allumee:   # rideaux
        toile = Matiere_rideau()
        for s in (-1, 1):
            xs = np.linspace(0, .2, 9)
            a = np.stack([x + s * (w / 2 - e - xs), np.full(9, y0 + .02), zf - .13 + .018 * np.sin(xs * 110)], 1)
            b = a + [0, h - .05, 0]
            v = np.concatenate([a, b])
            t = np.concatenate([[(i, i + 1, i + 9), (i + 1, i + 10, i + 9)] for i in range(8)])
            l.pose(toile, v, t, v[:, :2], np.tile([0, 0, 1.], (18, 1)))
    if volets:
        lv = w / 2
        for s in (-1, 1):
            a, b = x + s * (w / 2 + .03), x + s * (w / 2 + .03 + lv)
            l.boite(volets, (a, y0 - .02, .012), (b, y1 + .02, .05), .006, fil=1)
            for yy in (y0 + .14, y1 - .24):
                l.boite(volets, (a, yy, .05), (b, yy + .1, .07), .006, fil=0)
            l.boite(FER, (min(a, b) + (0 if s > 0 else lv - .2), y0 + .17, .07), (min(a, b) + (.2 if s > 0 else lv), y0 + .195, .078), .002)
    if fleurs:
        l.boite(matiere("bardage"), (x0 - .1, y0 - .26, .06), (x1 + .1, y0 - .05, .28), .01, fil=0)
        ger = decoupe("geranium", (1024, 440))
        for z, dy in ((.31, 0), (.2, .07)):
            v = np.array([(x0 - .2, y0 - .42 + dy, z + .05), (x1 + .2, y0 - .42 + dy, z + .05), (x1 + .2, y0 + .2 + dy, z - .03), (x0 - .2, y0 + .2 + dy, z - .03)])
            l.pose(ger, v, [(0, 1, 2), (0, 2, 3)], [(0, 1), (1, 1), (1, 0), (0, 0)], np.tile([0, .35, .93], (4, 1)))


_rideau = Matiere("rideau", teinte=(.8, .66, .48), rugosite=.95, deux_faces=True, lumiere=(.16, .085, .032))


def Matiere_rideau():
    return _rideau


def porte(l, x, w, h, m):
    l.boite(m, (x - w / 2, 0.02, -.14), (x + w / 2, h, -.09), .01, fil=1)
    for y in (.25, .95, h - .62):
        for s in (-1, 1):
            a = x + s * (w * .25)
            l.boite(m, (a - w * .17, y, -.09), (a + w * .17, y + .45, -.07), .015, fil=1)
    bois = matiere("bardage")
    for a, b in (((x - w / 2 - .11, 0, -.12), (x - w / 2, h + .1, .035)), ((x + w / 2, 0, -.12), (x + w / 2 + .11, h + .1, .035)),
                 ((x - w / 2 - .11, h, -.12), (x + w / 2 + .11, h + .13, .045))):
        l.boite(bois, a, b, .012, fil=1 if b[1] - a[1] > 1 else 0)
    l.bulle(OR, (x + w * .4, 1.02, -.045), .032, 10)
    l.boite(matiere("granit"), (x - w / 2 - .25, -.12, -.12), (x + w / 2 + .25, .02, .42), .02)


def applique(l, x, y, z=0.):
    """Lanterne murale ; rend la place de sa lampe."""
    l.boite(FER, (x - .04, y - .12, z), (x + .04, y + .12, z + .02), .004)
    l.tube(FER, [(x, y + .06, z + .01), (x, y + .13, z + .12), (x, y + .1, z + .2)], .011, 6)
    lanterne(l, (x, y - .16, z + .2), .7)
    return (x, y - .02, z + .22)


def lanterne(l, p, e=1.):
    x, y, z = p
    b, h, t = .085 * e, .13 * e, .34 * e
    l.pose(LANTERNE, *_tronc((x, y + .02 * e, z), b * .85, h * .9, t - .05 * e))
    for sx in (-1, 1):
        for sz in (-1, 1):
            l.tube(FER, [(x + sx * b, y, z + sz * b), (x + sx * h, y + t, z + sz * h)], .009 * e, 4)
    l.boite(FER, (x - b * 1.15, y - .025 * e, z - b * 1.15), (x + b * 1.15, y + .01 * e, z + b * 1.15), .004)
    l.pose(FER, *_tronc((x, y + t, z), h * 1.3, .02 * e, .14 * e))
    l.bulle(FER, (x, y + t + .16 * e, z), .025 * e, 6)


def _tronc(p, b, h, t):
    x, y, z = p
    q = []
    c = [(-1, -1), (-1, 1), (1, 1), (1, -1)]
    for i in range(4):
        a, d = c[i], c[(i + 1) % 4]
        q.append([(x + a[0] * b, y, z + a[1] * b), (x + d[0] * b, y, z + d[1] * b), (x + d[0] * h, y + t, z + d[1] * h), (x + a[0] * h, y + t, z + a[1] * h)])
    q.append([(x + a[0] * h, y + t, z + a[1] * h) for a in c])
    q.append([(x + a[0] * b, y, z + a[1] * b) for a in c[::-1]])
    q = np.array(q, float)
    n = np.cross(q[:, 1] - q[:, 0], q[:, 2] - q[:, 0])
    n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-9)
    return q.reshape(-1, 3), (np.arange(6)[:, None] * 4 + np.array([0, 1, 2, 0, 2, 3])).reshape(-1, 3), q.reshape(-1, 3)[:, :2], np.repeat(n, 4, 0)


def toit(l, w, prof, egout, sommet, avant, cote, mat, ep=.16):
    """Deux pans, faîte le long de Z. `egout` : hauteur du bas du toit au droit du mur."""
    pente = (sommet - egout) / (w / 2)
    xb = w / 2 + cote
    yb = egout - cote * pente
    z0, z1 = avant, -prof - avant * .6
    lg = np.hypot(xb, sommet - yb)
    for s in (-1, 1):
        n = np.array([s * (sommet - yb), xb, 0]) / lg
        haut, bas = np.array([0, sommet, 0]) + n * ep, np.array([s * xb, yb, 0]) + n * ep
        # Rangées d'ardoises en léger recouvrement.
        rang = int(lg / .26)
        for k in range(rang):
            a, b = haut + (bas - haut) * k / rang, haut + (bas - haut) * (k + 1.06) / rang
            b = b + n * .012
            v = np.array([a + [0, 0, z0], b + [0, 0, z0], b + [0, 0, z1], a + [0, 0, z1]])
            c = np.array([a - n * .0, b - n * .014, b * 1., a])
            # Un rang de l'image (dix en tout) pour un rang du toit.
            u = lambda rang_v, z: (z / mat.metres, rang_v / 10 - .985)
            uv = [u(k, z0), u(k + 1, z0), u(k + 1, z1), u(k, z1)]
            t = np.array([(0, 1, 2), (0, 2, 3)])
            if np.dot(np.cross(v[1] - v[0], v[2] - v[0]), n) < 0:
                t = t[:, ::-1]
            l.pose(mat, v, t, uv, np.tile(n, (4, 1)))
            q = np.array([b + [0, 0, z0], b - n * .02 + [0, 0, z0], b - n * .02 + [0, 0, z1], b + [0, 0, z1]])
            nn = (bas - haut) / lg
            t = np.array([(0, 1, 2), (0, 2, 3)])
            if np.dot(np.cross(q[1] - q[0], q[2] - q[0]), nn) < 0:
                t = t[:, ::-1]
            l.pose(mat, q, t, [(z / 2.6, .5) for z in (z0, z0, z1, z1)], np.tile(nn, (4, 1)))
        # Sous-face en planches et rives.
        bois = matiere("bardage")
        a, b = np.array([0, sommet, 0.]), np.array([s * xb, yb, 0.])
        q = [a + [0, 0, z0], b + [0, 0, z0], b + [0, 0, z1], a + [0, 0, z1]]
        if np.dot(np.cross(q[1] - q[0], q[2] - q[0]), -n) < 0:
            q = q[::-1]
        l.faces(bois, [q], (.7, .7, .7))
        for z in (z0, z1):
            q = [a + n * ep + [0, .02, z], b + n * ep + [0, .02, z], b - n * .1 + [0, 0, z], a - n * .1 + [0, 0, z]]
            for sens in (1, -1):
                d = [p + np.array([0, 0, sens * .02]) for p in q]
                if np.cross(d[1] - d[0], d[2] - d[0])[2] * sens < 0:
                    d = d[::-1]
                l.faces(bois, [d], (.8, .8, .8))
        # Gouttière de zinc.
        gx = s * (xb + .06)
        l.tube(CUIVRE, [(gx, yb + .02, z0), (gx, yb + .02, z1)], .06, 8)
        l.tube(CUIVRE, [(gx, yb, z0 - avant * .9), (s * (w / 2 + .07), yb - .35, z0 - avant * .95), (s * (w / 2 + .07), .1, z0 - avant * .95)], .04, 8)
    l.tube(CUIVRE, [(0, sommet + ep * 1.05, z0), (0, sommet + ep * 1.05, z1)], .07, 8)
    # Pannes qui dépassent du pignon.
    for f in (0, .5, .93):
        for s in ((1,) if f == 0 else (-1, 1)):
            x = s * w / 2 * f
            y = sommet - w / 2 * f * pente - .13
            l.boite(matiere("bardage"), (x - .08, y - .2, -.05), (x + .08, y, z0 - .08), .01, fil=2, c=(.75, .75, .75))


def balcon(l, w, y, prof=1.15, m=None):
    bois = matiere("bardage")
    x0, x1 = -w / 2, w / 2
    l.boite(matiere("planches"), (x0, y - .06, 0), (x1, y, prof), .008, fil=0)
    for x in np.arange(x0 + .15, x1, 1.1):
        l.boite(bois, (x - .06, y - .22, -.02), (x + .06, y - .06, prof - .05), .01, fil=2, c=(.75, .75, .75))
    for x in np.linspace(x0 + .05, x1 - .05, max(2, round(w / 1.9) + 1)):
        l.boite(bois, (x - .05, y, prof - .1), (x + .05, y + 1.05, prof), .01, fil=1)
    l.boite(bois, (x0 - .03, y + 1.0, prof - .12), (x1 + .03, y + 1.07, prof + .03), .012, fil=0)
    l.boite(bois, (x0, y + .12, prof - .075), (x1, y + .18, prof - .025), .008, fil=0)
    for x in np.arange(x0 + .12, x1 - .06, .135):
        l.boite(bois, (x - .04, y + .16, prof - .065), (x + .04, y + 1.0, prof - .04), .006, fil=1, c=(.9, .9, .9))
    for s in (-1, 1):
        l.boite(bois, (s * w / 2 - .04, y + 1.0, 0), (s * w / 2 + .04, y + 1.07, prof), .01, fil=2)
        for z in np.arange(.12, prof - .1, .135):
            l.boite(bois, (s * w / 2 - .015, y, z - .04), (s * w / 2 + .015, y + 1.0, z + .04), .006, fil=1, c=(.9, .9, .9))
    ger = decoupe("geranium", (1024, 440))
    for x in np.arange(x0 + .9, x1 - .5, 1.75):
        v = np.array([(x - .85, y + .62, prof + .2), (x + .85, y + .62, prof + .2), (x + .85, y + 1.3, prof + .08), (x - .85, y + 1.3, prof + .08)])
        l.pose(ger, v, [(0, 1, 2), (0, 2, 3)], [(0, 1), (1, 1), (1, 0), (0, 0)], np.tile([0, .35, .93], (4, 1)))
        l.boite(matiere("bardage"), (x - .75, y + .72, prof), (x + .75, y + .9, prof + .16), .01, fil=0)


def maison(nom, l, w, prof, etages, graine, bas="crepi", haut="bardage", teinte=(1., 1., 1.), volet=(1., 1., 1.), cafe=False, balcons=True, pente=.62, cheminee=True):
    r = np.random.default_rng(graine)
    lampes = []
    he = 2.75
    total = he * etages + .35
    sommet = total + w / 2 * pente
    pignon = lambda x: sommet - abs(x) * pente
    m_bas, m_haut = matiere(bas, teinte if bas == "crepi" else (1., 1., 1.)), matiere(haut, teinte if haut == "crepi" else (1., 1., 1.))
    m_volet = matiere("peint", volet)
    socle = .55
    l.boite(matiere("pierre"), (-w / 2 - .07, -1.8, -prof - .07), (w / 2 + .07, socle, .07 - .0), .02) if not cafe else \
        l.boite(matiere("pierre"), (-w / 2 - .02, -1.8, -prof - .07), (w / 2 + .02, .05, .02), .02)
    y_bois = he + .1
    # Façade avant.
    trous_bas, trous_haut, fen = [], [], []
    xp = 0. if cafe else -w / 2 + 1.35
    lp = 1.5 if cafe else 1.02
    trous_bas.append((xp - lp / 2, 0, xp + lp / 2, 2.2))
    if cafe:
        for s in (-1, 1):
            fen.append((s * (w / 4 + .35), .75, w / 2 - 1.75, 1.6, True, None, False, 0))
    else:
        n = max(1, int((w - 2.6) // 1.9))
        for x in np.linspace(xp + 2.05, w / 2 - 1.15, n) if n > 1 else [w / 2 - 1.6]:
            fen.append((x, 1.0, .95, 1.2, r.random() < .75, m_volet if n < 3 else None, r.random() < .8, 0))
    for e in range(1, etages):
        n = max(2, int(w // 2.35))
        for x in np.linspace(-w / 2 + 1.25, w / 2 - 1.25, n):
            avec = balcons and e == 1
            fen.append((x, he * e + (.35 if avec else 1.0), .92, 1.85 if avec else 1.15, r.random() < .62, m_volet if w / n > 2.05 and not avec else None, not avec and r.random() < .7, e))
    y = total + .55
    if sommet - y > 1.9:
        fen.append((0, y, .85, 1.0, r.random() < .7, None, False, 9))
    for x, yy, fw, fh, al, vo, fl, e in fen:
        (trous_bas if e == 0 else trous_haut).append((x - fw / 2, yy, x + fw / 2, yy + fh))
    l.mur(m_bas, w, y_bois, trous_bas)
    lh = l.sous((0, 0, .03))
    lh.mur(m_haut, w + .06, total - y_bois, trous_haut, pignon, y0=y_bois)
    l.boite(matiere("bardage"), (-w / 2 - .05, y_bois - .1, -.02), (w / 2 + .05, y_bois + .08, .09), .012, fil=0, c=(.7, .7, .7))
    for x, yy, fw, fh, al, vo, fl, e in fen:
        fenetre(l if e == 0 else lh, x, yy, fw, fh, r, al, vo, fl, piece=3 if cafe and e == 0 else None)
    porte(l, xp, lp, 2.2, m_volet)
    lampes.append((*applique(l, xp + lp / 2 + .32, 2.25), 700, 9))
    # Côtés et arrière.
    for s, ang in ((-1, -np.pi / 2), (1, np.pi / 2)):
        c = l.sous((s * w / 2, 0, -prof / 2), ang)
        f2 = []
        for e in range(etages):
            for x in np.linspace(-prof / 2 + 1.6, prof / 2 - 1.6, max(1, int(prof // 3.2))):
                f2.append((x, he * e + 1.0, .9, 1.15, r.random() < .5, e))
        c.mur(m_bas, prof, y_bois, [(x - a / 2, b, x + a / 2, b + h) for x, b, a, h, _, e in f2 if e == 0])
        ch = c.sous((0, 0, .03))
        ch.mur(m_haut, prof + .06, total - y_bois, [(x - a / 2, b, x + a / 2, b + h) for x, b, a, h, _, e in f2 if e > 0], y0=y_bois)
        for x, b, a, h, al, e in f2:
            fenetre(c if e == 0 else ch, x, b, a, h, r, al, m_volet if e else None, False)
        for q in (-1, 1):
            c.boite(matiere("bardage"), (q * prof / 2 - .1, y_bois, -.04), (q * prof / 2 + .1, total, .09), .012, fil=1, c=(.7, .7, .7))
    d = l.sous((0, 0, -prof), np.pi)
    d.mur(m_bas, w, y_bois)
    d.sous((0, 0, .03)).mur(m_haut, w + .06, total - y_bois, (), pignon, y0=y_bois)
    toit(l, w, prof, total, sommet, 1.35 if balcons else .8, .85, matiere("ardoise"))
    if balcons and etages > 1:
        balcon(lh, w * .94, he + .3)
        lampes.append((0., he * 2 + .1, .8, 260, 6))
        l.bulle(AMPOULE, (0., he * 2 + .1, .8), .05)
        l.tube(FER, [(0, he * 2 + .13, .8), (0, he * 2 + .5, .8)], .008, 4)
    if cheminee:
        x, z = w * .22, -prof * .62
        yt = pignon(x)
        l.boite(matiere("pierre"), (x - .38, yt - .6, z - .32), (x + .38, sommet + .75, z + .32), .02)
        l.boite(matiere("granit"), (x - .46, sommet + .75, z - .4), (x + .46, sommet + .84, z + .4), .02)
        for q in (-.17, .17):
            l.tour(CUIVRE, [(.11, 0), (.12, .3), (.09, .3), (.09, .1)], 12, (x + q, sommet + .84, z))
    if cafe:
        # Store de toile et enseigne.
        from batir import TOILE_R, TOILE
        k = 28
        for i in range(k):
            a, b = -w / 2 + .3 + (w - .6) * i / k, -w / 2 + .3 + (w - .6) * (i + 1) / k
            m = TOILE_R if i % 2 else TOILE
            l.faces(m, [[(a, 2.72, .08), (a, 2.28, 1.75), (b, 2.28, 1.75), (b, 2.72, .08)]])
            l.faces(m, [[(a, 2.28, 1.75), (a, 2.06, 1.77), (b, 2.06, 1.77), (b, 2.28, 1.75)]])
        for s in (-1, 1):
            l.tube(FER, [(s * (w / 2 - .3), 1.9, .05), (s * (w / 2 - .3), 2.27, 1.74)], .014, 6)
        for x in np.linspace(-w / 2 + 1, w / 2 - 1, 4):
            l.bulle(AMPOULE, (x, 2.3, 1.0), .045)
            l.tube(FER, [(x, 2.33, 1.0), (x, 2.5, 1.0)], .006, 4)
            lampes.append((float(x), 2.25, 1.0, 420, 7))
    # Lumière des fenêtres du rez-de-chaussée sur le sol.
    for x, yy, fw, fh, al, vo, fl, e in fen:
        if al and e == 0:
            lampes.append((float(x), yy + fh * .6, .35, 260, 6))
    poser_lampes(l, lampes)


def eglise(nom, l):
    r = np.random.default_rng(77)
    cr, pi, gr, ar = matiere("crepi"), matiere("pierre"), matiere("granit"), matiere("ardoise")
    w, prof, h, pente = 9., 17., 6.4, 1.05
    sommet = h + w / 2 * pente
    pig = lambda x: sommet - abs(x) * pente
    l.boite(pi, (-w / 2 - .1, -2, -prof - .1), (w / 2 + .1, .9, .1), .03)
    l.mur(cr, w, h, [(-.9, 0, .9, 2.9)], pig)
    porte(l, 0, 1.8, 2.9, matiere("bardage"))
    for s, a in ((-1, -np.pi / 2), (1, np.pi / 2)):
        c = l.sous((s * w / 2, 0, -prof / 2), a)
        f = [(x, 2.2, 1.0, 2.6) for x in np.linspace(-prof / 2 + 2.2, prof / 2 - 2.2, 4)]
        c.mur(cr, prof, h, [(x - q / 2, y, x + q / 2, y + hh) for x, y, q, hh in f])
        for x, y, q, hh in f:
            fenetre(c, x, y, q, hh, r, True, None, False, prof=.3)
        for x in np.linspace(-prof / 2 + .3, prof / 2 - .3, 5):
            c.boite(pi, (x - .32, -1, 0), (x + .32, h - 1.3, .5), .03)
    l.sous((0, 0, -prof), np.pi).mur(cr, w, h, (), pig)
    toit(l, w, prof, h, sommet, .45, .5, ar)
    # Clocher sur le flanc gauche.
    t = l.sous((-w / 2 - 2.1, 0, -3.2))
    c = 4.0
    ht = 15.5
    t.boite(pi, (-c / 2 - .1, -2, -c / 2 - .1), (c / 2 + .1, 1.4, c / 2 + .1), .03)
    for k in range(4):
        q = t.sous((np.sin(k * np.pi / 2) * c / 2, 0, np.cos(k * np.pi / 2) * c / 2), k * np.pi / 2)
        tr = [(-.55, 11.4, .55, 13.7), (-.3, 5, .3, 6.4)]
        q.mur(cr, c, ht, tr)
        q.faces(FER, [[(-.55, 11.4, -.5), (.55, 11.4, -.5), (.55, 13.7, -.5), (-.55, 13.7, -.5)], [(-.3, 5, -.3), (.3, 5, -.3), (.3, 6.4, -.3), (-.3, 6.4, -.3)]])
        for y in np.arange(11.5, 13.6, .22):
            q.boite(matiere("bardage"), (-.55, y, -.24), (.55, y + .05, -.02), .006, fil=0)
        for x in (-c / 2 + .22, c / 2 - .22):
            for j, y in enumerate(np.arange(1.4, ht, .46)):
                e = .34 if j % 2 else .22
                q.boite(gr, (x - e, y + .01, -.02), (x + e, y + .45, .035), .015)
        for y in (10.7, ht - .15):
            q.boite(gr, (-c / 2 - .12, y, -.05), (c / 2 + .12, y + .2, .12), .03)
        # Horloge.
        a = np.linspace(0, 2 * np.pi, 33)
        v = np.concatenate([[(0, 9.3, .06)], np.stack([np.cos(a) * .78, 9.3 + np.sin(a) * .78, np.full(33, .06)], 1)])
        q.pose(BLANC, v, [(0, i, i + 1) for i in range(1, 33)], v[:, :2], np.tile([0, 0, 1.], (34, 1)))
        q.tube(OR, np.stack([np.cos(a) * .8, 9.3 + np.sin(a) * .8, np.full(33, .06)], 1), .035, 6)
        for i in range(12):
            b = i * np.pi / 6
            q.boite(FER, (np.cos(b) * .66 - .02, 9.3 + np.sin(b) * .66 - .05, .06), (np.cos(b) * .66 + .02, 9.3 + np.sin(b) * .66 + .05, .075), .003)
        q.boite(FER, (-.025, 9.25, .075), (.025, 9.85, .085), .003)
        q.boite(FER, (-.36, 9.275, .085), (.05, 9.325, .095), .003)
    # Flèche à huit pans, cassée à la base.
    prof_f = [(3.05, ht), (2.2, ht + .9), (1.35, ht + 3.6), (.75, ht + 6.6), (.08, ht + 10)]
    a = np.linspace(0, 2 * np.pi, 9) + np.pi / 8
    for (r0, y0), (r1, y1) in zip(prof_f[:-1], prof_f[1:]):
        for i in range(8):
            q = [(np.cos(a[i]) * r0, y0, np.sin(a[i]) * r0), (np.cos(a[i]) * r1, y1, np.sin(a[i]) * r1), (np.cos(a[i + 1]) * r1, y1, np.sin(a[i + 1]) * r1), (np.cos(a[i + 1]) * r0, y0, np.sin(a[i + 1]) * r0)]
            t.faces(ar, [q])
    t.faces(matiere("bardage"), [[(np.cos(a[i]) * 3.05, ht, np.sin(a[i]) * 3.05), (np.cos(a[i + 1]) * 3.05, ht, np.sin(a[i + 1]) * 3.05), (0, ht, 0), (0, ht, 0)] for i in range(8)], (.6, .6, .6))
    t.bulle(OR, (0, ht + 10.1, 0), .16, 12)
    t.boite(OR, (-.03, ht + 10.2, -.03), (.03, ht + 11.4, .03), .005)
    t.boite(OR, (-.3, ht + 10.9, -.03), (.3, ht + 10.97, .03), .005)
    poser_lampes(l, [(*applique(l, 1.4, 2.9), 900, 11), (*applique(l, -1.4, 2.9), 900, 11)])


MAISONS = {
    "cafe": dict(w=10, prof=10, etages=3, graine=5, haut="bardage", cafe=True, volet=(.55, 1.1, 1.1)),
    "maison_1": dict(w=7.6, prof=9, etages=2, graine=6, teinte=(.95, .82, .62)),
    "maison_2": dict(w=8.6, prof=10, etages=3, graine=7, haut="crepi", teinte=(.86, .62, .50), balcons=False, pente=.9, volet=(.8, .9, 1.6)),
    "maison_3": dict(w=9.2, prof=11, etages=3, graine=8, bas="pierre"),
    "maison_4": dict(w=7.2, prof=9, etages=3, graine=9, haut="crepi", teinte=(.93, .88, .78), balcons=False, pente=1.0, volet=(2.6, .55, .5)),
    "maison_5": dict(w=8.4, prof=10, etages=2, graine=10, bas="pierre", pente=.55),
    "maison_6": dict(w=7.8, prof=10, etages=3, graine=11, haut="crepi", teinte=(.72, .78, .74), balcons=True, pente=.8, volet=(1.2, 1.5, .9)),
    "chalet": dict(w=8.0, prof=8, etages=2, graine=12, bas="pierre", pente=.5),
}
