#!/usr/bin/env python3
"""Affaissement d'un cylindre de boue, par éléments finis : une référence indépendante des grains.

Même essai que `se_grains::laws::slump` : cylindre de 10 cm sur 10, 1 601 kg/m³, seuil de 200 Pa au
plus grand cisaillement (Tresca), viscosité de 600 Pa·s, posé sur un sol où il colle. La pâte est
incompressible et sans inertie ; le maillage (triangles P2-P1) suit la surface et est refait à
chaque pas. La loi de Pashias et al. (1996) suppose, elle, que chaque tranche reste plate.

    pip install numpy scipy scikit-fem triangle
    python3 tools/boue/affaissement.py --maille 0.0035 --duree 24
"""

import argparse

import numpy as np
import scipy.sparse as sp
import triangle
from scipy.interpolate import NearestNDInterpolator
from scipy.sparse.linalg import splu
from scipy.spatial import cKDTree
from skfem import (
    Basis,
    BilinearForm,
    ElementTriP1,
    ElementTriP2,
    ElementVector,
    LinearForm,
    MeshTri,
)

DENSITY, GRAVITY, TALL, RADIUS, VISCOSITY = 1601.0, 9.81, 0.1, 0.05, 600.0
# Vitesse de cisaillement (1/s) sous laquelle la pâte est tenue pour arrêtée.
STILL = 1e-4


@BilinearForm
def viscous(u, v, w):
    g, h = u.grad, v.grad
    slip = 0.5 * (g[0, 1] + g[1, 0]) * (h[0, 1] + h[1, 0])
    return 2 * w.eta * (g[0, 0] * h[0, 0] + g[1, 1] * h[1, 1] + slip + u[0] * v[0] / w.r**2) * w.r


@BilinearForm
def squeeze(u, q, w):
    return -q * ((u.grad[0, 0] + u.grad[1, 1]) * w.r + u[0])


@LinearForm
def weight(v, w):
    return -DENSITY * GRAVITY * v[1] * w.r


def line(a, b, size):
    n = max(3, round(float(np.hypot(*(b - a))) / size))
    return a + (b - a) * np.linspace(0, 1, n + 1)[:, None]


def tidy(points, size):
    """Garde des segments ni trop courts, ni trop longs."""
    kept = [points[0]]
    for i in range(1, len(points)):
        long = np.hypot(*(points[i] - kept[-1]))
        if long < 0.5 * size and i < len(points) - 1:
            continue
        if long < 0.3 * size and len(kept) > 1:
            kept.pop()
        start = kept[-1]
        n = int(np.ceil(np.hypot(*(points[i] - start)) / (1.5 * size)))
        kept += [start + (points[i] - start) * j / n for j in range(1, n + 1)]
    return np.array(kept)


def shear_rate(grad, u, r, law):
    a, b, c, hoop = grad[0, 0], grad[1, 1], 0.5 * (grad[0, 1] + grad[1, 0]), u / r
    if law == "mises":
        return np.sqrt(2 * (a * a + b * b + 2 * c * c + hoop * hoop))
    middle, half = 0.5 * (a + b), np.sqrt(0.25 * (a - b) ** 2 + c * c)
    return np.maximum(middle + half, hoop) - np.minimum(middle - half, hoop)


def content(side, top):
    """Volume, à π/3 près."""
    p = np.vstack([side, top[1:]])
    a, b = p[:-1], p[1:]
    return np.sum((b[:, 1] - a[:, 1]) * (a[:, 0] ** 2 + a[:, 0] * b[:, 0] + b[:, 0] ** 2))


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--maille", type=float, default=0.0035, help="côté des triangles (m)")
    parser.add_argument("--duree", type=float, default=24.0, help="secondes simulées")
    parser.add_argument("--seuil", type=float, default=200.0, help="seuil (Pa)")
    parser.add_argument("--loi", choices=["tresca", "mises"], default="tresca")
    parser.add_argument("--glisse", action="store_true", help="sol sans frottement")
    args = parser.parse_args()
    size = args.maille
    corner = np.array([RADIUS, TALL])
    side = line(np.array([RADIUS, 0.0]), corner, size)
    top = line(corner, np.array([0.0, TALL]), size)
    before, time, told, known = content(side, top), 0.0, 0.0, None

    def tell():
        print(
            f"{time:6.2f} s : axe {100 * (1 - top[-1, 1] / TALL):.1f} %, "
            f"arête {100 * (1 - top[0, 1] / TALL):.1f} %, "
            f"rayon au sol {100 * side[:, 0].max():.2f} cm",
            flush=True,
        )

    while time < args.duree - 1e-9:
        foot, peak = side[0], top[-1]
        middle = np.zeros(2)
        ring = [line(middle, foot, size), side, top, line(peak, middle, size)]
        ring = np.vstack([part[:-1] for part in ring])
        n = np.arange(len(ring))
        meshed = triangle.triangulate(
            {"vertices": ring, "segments": np.c_[n, (n + 1) % len(ring)]},
            f"pq28a{0.6 * size**2:.12f}YY",
        )
        mesh = MeshTri(
            np.ascontiguousarray(meshed["vertices"].T), np.ascontiguousarray(meshed["triangles"].T)
        )
        flow = Basis(mesh, ElementVector(ElementTriP2()), intorder=4)
        squash = flow.with_element(ElementTriP1())
        at = flow.mapping.F(flow.X)
        r = at[0]
        load = np.r_[weight.assemble(flow, r=r), np.zeros(squash.N)]
        link = squeeze.assemble(flow, squash, r=r)
        up = np.zeros(flow.N, bool)
        up[flow.nodal_dofs[1]] = up[flow.facet_dofs[1]] = True
        x, z = flow.doflocs
        held = ((x < 1e-9) & ~up) | ((z < 1e-9) & (up | (not args.glisse)))
        free = np.r_[np.where(~held)[0], flow.N + np.arange(squash.N)]
        eta = np.full(r.shape, VISCOSITY + 10 * args.seuil) if known is None else known(*at)
        speed = np.zeros(flow.N)
        for turn in range(150):
            system = sp.bmat(
                [
                    [viscous.assemble(flow, eta=eta, r=r), link.T],
                    [link, -1e-12 * sp.eye(squash.N)],
                ]
            ).tocsc()
            found = np.zeros(flow.N + squash.N)
            found[free] = splu(system[free][:, free]).solve(load[free])
            field = flow.interpolate(found[: flow.N])
            rate = shear_rate(field.grad, field.value[0], r, args.loi)
            most = max(np.abs(found[: flow.N]).max(), 1e-12)
            change = np.abs(found[: flow.N] - speed).max() / most
            speed = found[: flow.N]
            fresh = VISCOSITY + args.seuil / np.sqrt(rate**2 + STILL**2)
            eta = fresh if turn < 6 else np.sqrt(fresh * eta)
            if change < 3e-3:
                break
        known = NearestNDInterpolator(at.reshape(2, -1).T, eta.ravel())
        dt = min(0.2 * size / np.abs(speed).max(), 0.1, args.duree - time)
        moves = dt * speed[flow.nodal_dofs].T
        near = cKDTree(mesh.p.T)
        side, top = (p + moves[near.query(p)[1]] for p in (side, top))
        top[-1, 0] = 0.0
        side[-1] = top[0]
        # Ce qui touche le sol y reste.
        landed = np.where(side[:, 1] <= 0.02 * size)[0]
        if len(landed):
            side = side[landed.max() :]
            side[0, 1] = 0.0
        side, top = tidy(side, size), tidy(top, size)
        # Le contour suit la matière à un millième près par pas : rendu au rayon.
        wider = np.sqrt(before / content(side, top))
        side[:, 0] *= wider
        top[:, 0] *= wider
        time += dt
        if time >= told + 2.0:
            told = time
            tell()
    tell()


if __name__ == "__main__":
    main()
