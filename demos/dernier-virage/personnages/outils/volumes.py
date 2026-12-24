"""Sculpture par volumes : distances signées, maillage, texture. Numpy seul, sans Blender.

Une forme est une fonction `f(p)` qui donne, pour des points `p` (N×3, en mètres), la distance
signée à sa surface (négative à l'intérieur). On les combine (union lisse, creux, plis), puis
[`mailler`] en tire des triangles et [`peindre`] une texture calculée en 3D, sans couture.
"""

import numpy as np

F = np.float32


# --- Bruit -----------------------------------------------------------------------------------
def _hache(i, j, k, graine):
    h = (i * 374761393 + j * 668265263 + k * 2147483647 + graine * 1274126177) & 0xFFFFFFFF
    h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
    return ((h ^ (h >> 16)) & 0xFFFF).astype(F) / 65535.0


def bruit(p, taille, graine=0):
    """Bruit de valeur lissé, de −1 à 1, de motif `taille` (m, ou un triplet)."""
    q = np.asarray(p, dtype=np.float64) / np.asarray(taille, dtype=np.float64) + 1000.0
    base = np.floor(q).astype(np.int64)
    f = (q - base).astype(F)
    f = f * f * (3 - 2 * f)
    total = np.zeros(len(q), dtype=F)
    for dx in (0, 1):
        for dy in (0, 1):
            for dz in (0, 1):
                poids = (
                    (f[:, 0] if dx else 1 - f[:, 0])
                    * (f[:, 1] if dy else 1 - f[:, 1])
                    * (f[:, 2] if dz else 1 - f[:, 2])
                )
                total += poids * _hache(base[:, 0] + dx, base[:, 1] + dy, base[:, 2] + dz, graine)
    return total * 2 - 1


def nuage(p, taille, graine=0, octaves=3):
    """Somme de bruits de plus en plus fins, de −1 à 1 environ."""
    taille = np.asarray(taille, dtype=np.float64)
    total, ampleur, somme = 0.0, 1.0, 0.0
    for o in range(octaves):
        total = total + ampleur * bruit(p, taille / 2**o, graine + 17 * o)
        somme += ampleur
        ampleur *= 0.5
    return total / somme


def marche(a, b, x):
    """Passage lissé de 0 (en `a`) à 1 (en `b`) ; `a` peut dépasser `b`."""
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def bosse(x, centre, largeur):
    """Cloche de hauteur 1 autour de `centre`."""
    return np.exp(-(((x - centre) / largeur) ** 2))


# --- Formes ----------------------------------------------------------------------------------
def ellipsoide(p, centre, rayons):
    q = p - np.asarray(centre, dtype=F)
    r = np.asarray(rayons, dtype=F)
    k0 = np.linalg.norm(q / r, axis=1)
    k1 = np.linalg.norm(q / (r * r), axis=1) + 1e-9
    return k0 * (k0 - 1.0) / k1


def capsule(p, a, b, ra, rb=None):
    """Capsule de `a` à `b` dont le rayon passe de `ra` à `rb`."""
    rb = ra if rb is None else rb
    a, b = np.asarray(a, dtype=F), np.asarray(b, dtype=F)
    ab = b - a
    t = np.clip((p - a) @ ab / max(float(ab @ ab), 1e-12), 0, 1)
    return np.linalg.norm(p - a - t[:, None] * ab, axis=1) - (ra + (rb - ra) * t)


def boite(p, centre, demi, arrondi=0.0):
    q = np.abs(p - np.asarray(centre, dtype=F)) - (np.asarray(demi, dtype=F) - arrondi)
    return (
        np.linalg.norm(np.maximum(q, 0), axis=1) + np.minimum(q.max(axis=1), 0) - arrondi
    )


def courbe(x, cles, valeurs):
    """Interpolation lisse et sans dépassement (Hermite monotone) de `valeurs` aux `cles`."""
    c, v = np.asarray(cles, dtype=np.float64), np.asarray(valeurs, dtype=np.float64)
    h = np.diff(c)
    pente = np.diff(v) / h
    m = np.zeros(len(c))
    m[1:-1] = np.where(
        pente[1:] * pente[:-1] > 0,
        2 * pente[1:] * pente[:-1] / np.where(pente[1:] + pente[:-1] == 0, 1, pente[1:] + pente[:-1]),
        0,
    )
    m[0], m[-1] = pente[0], pente[-1]
    x = np.clip(x, c[0], c[-1])
    i = np.clip(np.searchsorted(c, x) - 1, 0, len(c) - 2)
    t = (x - c[i]) / h[i]
    return (
        v[i] * (1 + 2 * t) * (1 - t) ** 2
        + h[i] * m[i] * t * (1 - t) ** 2
        + v[i + 1] * t * t * (3 - 2 * t)
        + h[i] * m[i + 1] * t * t * (t - 1)
    ).astype(F)


def colonne(p, sections, axe=2, n=2.0):
    """Volume fait de sections empilées le long d'un axe.

    `sections` : lignes (position, centre u, centre v, demi-largeur u, demi-largeur v avant,
    demi-largeur v arrière), avec (u, v) = (x, y) pour l'axe z et (x, z) pour l'axe y.
    `n` : 2 = ellipse, plus = section plus carrée.
    """
    s = np.asarray(sections, dtype=np.float64)
    s = s[np.argsort(s[:, 0])]
    u, v = p[:, 0], p[:, 1 if axe == 2 else 2]
    w = p[:, axe]
    cu, cv, ru, rf, rb = (courbe(w, s[:, 0], s[:, k]) for k in range(1, 6))
    du, dv = u - cu, v - cv
    rv = np.where(dv > 0, rf, rb)
    a, b = np.abs(du / ru), np.abs(dv / rv)
    if n == 2.0:
        k0 = np.sqrt(a * a + b * b)
    else:
        k0 = (a**n + b**n) ** (1.0 / n)
    k1 = np.sqrt((du / ru**2) ** 2 + (dv / rv**2) ** 2) + 1e-6
    d = np.where(k0 > 1e-4, k0 * (k0 - 1.0) / k1, -np.minimum(ru, rv))
    d = np.maximum(d, -np.minimum(ru, rv))
    bouts = np.maximum(s[0, 0] - w, w - s[-1, 0])
    return np.where(bouts > 0, np.hypot(np.maximum(d, 0), bouts), np.maximum(d, bouts))


def union(a, b, k=0.0):
    if k <= 0:
        return np.minimum(a, b)
    h = np.clip(0.5 + 0.5 * (b - a) / k, 0, 1)
    return b + (a - b) * h - k * h * (1 - h)


def creux(a, b, k=0.0):
    """`a` moins `b`."""
    return -union(-a, b, k)


def inter(a, b, k=0.0):
    return -union(-a, -b, k)


def gradient(f, p, e=0.0015):
    g = np.empty_like(p)
    for i in range(3):
        d = np.zeros(3, dtype=F)
        d[i] = e
        g[:, i] = f(p + d) - f(p - d)
    return g / (np.linalg.norm(g, axis=1, keepdims=True) + 1e-12)


# --- Maillage --------------------------------------------------------------------------------
def mailler(f, bas, haut, pas, lissages=1):
    """Surface de `f` dans la boîte [bas, haut] (méthode « surface nets ») : sommets, quads."""
    bas, haut = np.asarray(bas, dtype=np.float64), np.asarray(haut, dtype=np.float64)
    n = np.maximum(np.ceil((haut - bas) / pas).astype(int) + 1, 4)
    axes = [bas[i] + pas * np.arange(n[i]) for i in range(3)]
    champ = np.empty(tuple(n), dtype=F)
    yz = np.stack(np.meshgrid(axes[1], axes[2], indexing="ij"), axis=-1).reshape(-1, 2)
    tranches = max(1, 400_000 // len(yz))
    for i in range(0, n[0], tranches):
        xs = axes[0][i : i + tranches]
        p = np.empty((len(xs) * len(yz), 3), dtype=F)
        p[:, 0] = np.repeat(xs, len(yz))
        p[:, 1:] = np.tile(yz, (len(xs), 1))
        champ[i : i + len(xs)] = f(p).reshape(len(xs), n[1], n[2])
    dedans = champ < 0
    coins = [(a, b, c) for a in (0, 1) for b in (0, 1) for c in (0, 1)]
    c_ = tuple(m - 1 for m in n)

    def vue(t, d):
        return t[d[0] : d[0] + c_[0], d[1] : d[1] + c_[1], d[2] : d[2] + c_[2]]

    compte = sum(vue(dedans, d).astype(np.int8) for d in coins)
    actif = (compte > 0) & (compte < 8)
    cellules = np.argwhere(actif)
    numero = np.full(c_, -1, dtype=np.int64)
    numero[actif] = np.arange(len(cellules))
    somme, nombre = np.zeros((len(cellules), 3)), np.zeros(len(cellules))
    valeurs = {d: vue(champ, d)[actif].astype(np.float64) for d in coins}
    for d in coins:
        for axe in range(3):
            if d[axe]:
                continue
            e = tuple(1 if k == axe else d[k] for k in range(3))
            a, b = valeurs[d], valeurs[e]
            coupe = (a < 0) != (b < 0)
            t = np.where(coupe, a / np.where(coupe, a - b, 1), 0)
            q = np.tile(np.asarray(d, dtype=float), (len(cellules), 1))
            q[:, axe] = t
            somme += q * coupe[:, None]
            nombre += coupe
    sommets = bas + pas * (cellules + somme / nombre[:, None])
    quads = []
    for axe in range(3):
        u, v = (axe + 1) % 3, (axe + 2) % 3
        a = dedans[tuple(slice(0, -1) if k == axe else slice(None) for k in range(3))]
        b = dedans[tuple(slice(1, None) if k == axe else slice(None) for k in range(3))]
        ou = np.argwhere(a != b)
        ou = ou[(ou[:, u] > 0) & (ou[:, v] > 0) & (ou[:, u] < c_[u]) & (ou[:, v] < c_[v])]
        sens = a[tuple(ou.T)]
        coin = []
        for du, dv in ((1, 1), (0, 1), (0, 0), (1, 0)):
            q = ou.copy()
            q[:, u] -= du
            q[:, v] -= dv
            coin.append(numero[tuple(q.T)])
        q = np.stack(coin, axis=1)
        quads.append(np.where(sens[:, None], q, q[:, ::-1]))
    quads = np.concatenate(quads)
    quads = quads[(quads >= 0).all(axis=1)]
    # Ramène les sommets sur la vraie surface : arêtes et lèvres nettes.
    for _ in range(lissages):
        s = sommets.astype(F)
        d = f(s)
        sommets = sommets - gradient(f, s, pas * 0.5) * np.clip(d, -pas, pas)[:, None]
    return sommets, quads


# --- Texture ---------------------------------------------------------------------------------
def texels(uv, triangles, taille):
    """Texels couverts : (ligne, colonne, triangle, poids des trois sommets), un seul par texel."""
    lignes, colonnes, numeros, poids = [], [], [], []
    xy = uv * taille - 0.5
    for t, tri in enumerate(triangles):
        a, b, c = xy[tri[0]], xy[tri[1]], xy[tri[2]]
        x0, y0 = np.floor(np.minimum(np.minimum(a, b), c)).astype(int)
        x1, y1 = np.ceil(np.maximum(np.maximum(a, b), c)).astype(int)
        x0, y0 = max(x0, 0), max(y0, 0)
        x1, y1 = min(x1, taille - 1), min(y1, taille - 1)
        if x1 < x0 or y1 < y0:
            continue
        aire = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        if abs(aire) < 1e-9:
            continue
        gx, gy = np.meshgrid(np.arange(x0, x1 + 1), np.arange(y0, y1 + 1))
        gx, gy = gx.ravel(), gy.ravel()
        w1 = ((gx - a[0]) * (c[1] - a[1]) - (gy - a[1]) * (c[0] - a[0])) / aire
        w2 = ((b[0] - a[0]) * (gy - a[1]) - (b[1] - a[1]) * (gx - a[0])) / aire
        w0 = 1 - w1 - w2
        marge = -0.75 / max(np.sqrt(abs(aire)), 0.5)
        ok = (w0 >= marge) & (w1 >= marge) & (w2 >= marge)
        lignes.append(gy[ok])
        colonnes.append(gx[ok])
        numeros.append(np.full(ok.sum(), t))
        poids.append(np.stack([w0[ok], w1[ok], w2[ok]], axis=1))
    lignes, colonnes = np.concatenate(lignes), np.concatenate(colonnes)
    numeros, poids = np.concatenate(numeros), np.concatenate(poids)
    # Le triangle qui contient vraiment le texel l'emporte sur les débords des voisins.
    ordre = np.argsort(poids.min(axis=1), kind="stable")
    cle = lignes[ordre] * taille + colonnes[ordre]
    _, dernier = np.unique(cle[::-1], return_index=True)
    garde = ordre[len(ordre) - 1 - dernier]
    return lignes[garde], colonnes[garde], numeros[garde], poids[garde]


def deborder(image, couvert):
    """Remplit le vide entre les panneaux avec la couleur la plus proche, à toutes les échelles :
    pas de liseré ni de points clairs aux niveaux de texture réduits."""
    etages = [(image * couvert[..., None], couvert.astype(F))]
    while etages[-1][1].shape[0] > 1:
        c, p = etages[-1]
        n = p.shape[0] // 2
        p = p.reshape(n, 2, n, 2).sum(axis=(1, 3))
        c = c.reshape(n, 2, n, 2, -1).sum(axis=(1, 3)) / np.maximum(p, 1e-6)[..., None]
        plein = (p > 0).astype(F)
        etages.append((c * plein[..., None], plein))
    fond = etages[-1][0]
    for c, p in reversed(etages[:-1]):
        fond = fond.repeat(2, axis=0).repeat(2, axis=1)
        fond = np.where(p[..., None] > 0, c, fond)
    return fond


def ombre_douce(f, p, n, portees=(0.012, 0.03, 0.07)):
    """Creux et plis : 1 à découvert, vers 0 dans un repli."""
    total, somme = np.zeros(len(p), dtype=F), 0.0
    for i, h in enumerate(portees):
        poids = 0.7**i
        total += poids * np.clip((h - f(p + n * F(h))) / h, 0, 1)
        somme += poids
    return 1 - total / somme
