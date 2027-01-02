//! Ombres du soleil par carrés : une carte n'est redessinée que là où quelque chose a changé.
//!
//! Chaque cascade est une fenêtre posée sur une grille du monde, vue du soleil et découpée en
//! carrés de [`PAGE`] texels. Quand la caméra avance, la fenêtre glisse d'un nombre entier de
//! carrés : ceux qui restent gardent leur ombre, à leur place dans la texture, et ceux qui
//! entrent prennent la place de ceux qui sortent (la texture se referme sur elle-même). Chaque
//! carré retient la signature des objets qui le touchent : une voiture qui passe ne fait
//! refaire que les carrés sous elle.
//!
//! L'image est la même qu'en redessinant tout. Ce module ne touche pas au GPU : il décide, le
//! moteur de rendu dessine.

use glam::{DVec3, Mat4, Vec2, Vec3};

use super::cull::Sphere;

/// Côté d'un carré, en texels. Les cartes de teinte (verre) ont la moitié des texels : un
/// multiple de 2 au moins.
pub(crate) const PAGE: u32 = 64;
/// Morceaux dessinés au plus par cascade : au-delà, les plus proches sont réunis.
pub(crate) const MAX_PIECES: usize = 16;
/// Rectangles avant la coupe au bord de la texture (quatre morceaux au plus chacun).
const MAX_RECTS: usize = MAX_PIECES / 4;
/// Rectangles gardés avant de compter ce que chacun fait redessiner.
const ROUGH_RECTS: usize = 8;
/// Ce que coûte un carré vidé et rempli, en triangles.
const PAGE_COST: f32 = 200.0;
/// Ce que coûte un objet redessiné, en triangles : le processeur prépare et envoie chaque dessin,
/// même petit.
const DRAW_COST: f32 = 1000.0;
/// Objets comptés au plus pour estimer le coût d'un rectangle.
const SAMPLE: usize = 2048;

/// Fenêtre d'une cascade sur la grille du monde vue du soleil.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageWindow {
    /// Rotation du monde vers le repère du soleil (y vers le bas, comme les texels).
    turn: Mat4,
    /// Côté d'un carré (m).
    page: f32,
    /// Carrés par côté.
    pages: u32,
    /// Place de l'origine de l'image dans son carré.
    shift: Vec2,
    /// Premier carré de la fenêtre, compté depuis celui de l'origine.
    near: [i32; 2],
    /// Carré de l'origine de l'image dans le monde.
    home: [i64; 2],
    /// Tranche de profondeur (elle ne change que de loin en loin) et recul vers le soleil.
    slice: i64,
    back: f32,
    /// Sphère à couvrir.
    center: Vec3,
    radius: f32,
}

/// Ce qui doit être pareil pour qu'un carré déjà dessiné serve encore.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Grid {
    turn: Mat4,
    page: f32,
    pages: u32,
    slice: i64,
    back: f32,
}

impl PageWindow {
    /// Fenêtre de `pages` carrés qui contient la sphère (`center`, `radius`), et sa matrice.
    /// `texels` : texels du diamètre de la sphère. `cast` : distance (m) d'où un objet peut
    /// encore porter son ombre.
    pub(crate) fn around(
        (center, radius): (Vec3, f32),
        light: Mat4,
        texels: u32,
        cast: f32,
        origin: DVec3,
    ) -> (Self, Mat4) {
        let down = Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0));
        let turn = down * light;
        let page = radius * 2.0 * PAGE as f32 / texels.max(1) as f32;
        // Un carré de plus que le diamètre : la fenêtre avance par carrés entiers.
        let pages = texels.div_ceil(PAGE) + 1;
        let at = turn.transform_point3(center);
        let far = turn.as_dmat4().transform_vector3(origin);
        let size = f64::from(page);
        let home = [far.x, far.y].map(|v| (v / size).floor());
        let shift = Vec2::new(
            (far.x / size - home[0]) as f32,
            (far.y / size - home[1]) as f32,
        );
        let low = at.truncate() - Vec2::splat(radius);
        let near = [0, 1].map(|k| (low[k] / page + shift[k]).floor() as i32);
        // Le recul est arrondi par paliers de 19 %, pour qu'un objet au bord de la scène ne change
        // pas la matrice à chaque image ; en profondeur, la carte ne bouge que d'un huitième de
        // ce recul à la fois.
        let reach = (1.0 + cast.max(radius) / radius).log2();
        let reach = ((reach * 4.0).ceil() * 0.25).exp2() * radius;
        let step = (reach * 0.125).max(radius);
        let depth = f64::from(step);
        let slice = ((f64::from(at.z) + far.z) / depth).round();
        let middle_z = (slice * depth - far.z) as f32;
        let back = reach + step * 0.5;
        let window = Self {
            turn,
            page,
            pages,
            shift,
            near,
            home: home.map(|v| v as i64),
            slice: slice as i64,
            back,
            center,
            radius,
        };
        // Le regard va vers les z négatifs.
        let half = page * pages as f32 * 0.5;
        let corner = |k: usize| (near[k] as f32 - shift[k]) * page;
        let middle = Vec3::new(corner(0) + half, corner(1) + half, middle_z + back);
        let proj = glam::camera::rh::proj::directx::orthographic(
            -half,
            half,
            -half,
            half,
            0.0,
            back + radius + step * 0.5,
        );
        let view = Mat4::from_translation(-Vec3::new(middle.x, -middle.y, middle.z)) * light;
        (window, proj * view)
    }

    fn grid(&self) -> Grid {
        Grid {
            turn: self.turn,
            page: self.page,
            pages: self.pages,
            slice: self.slice,
            back: self.back,
        }
    }

    /// Premier carré de la fenêtre dans le monde.
    fn first(&self) -> [i64; 2] {
        [0, 1].map(|k| self.home[k] + i64::from(self.near[k]))
    }

    /// Carrés de la fenêtre que touche l'ombre d'une sphère, s'il y en a.
    fn touched(&self, s: &Sphere) -> Option<Rect> {
        let n = self.pages as i32;
        if s.radius < 0.0 || !s.radius.is_finite() {
            return Some(Rect::new([0, 0], [n, n]));
        }
        let at = self.turn.transform_point3(s.center).truncate() / self.page + self.shift;
        // Une marge d'un texel contre les arrondis.
        let r = s.radius / self.page + 1.0 / PAGE as f32;
        let low = [0, 1].map(|k| {
            ((at[k] - r).floor() as i32)
                .saturating_sub(self.near[k])
                .max(0)
        });
        let high = [0, 1].map(|k| {
            ((at[k] + r).floor() as i32)
                .saturating_sub(self.near[k])
                .saturating_add(1)
                .min(n)
        });
        (low[0] < high[0] && low[1] < high[1]).then(|| Rect::new(low, high))
    }
}

/// Carrés `low` compris à `high` exclu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rect {
    low: [i32; 2],
    high: [i32; 2],
}

impl Rect {
    const fn new(low: [i32; 2], high: [i32; 2]) -> Self {
        Self { low, high }
    }

    fn area(&self) -> i32 {
        (self.high[0] - self.low[0]) * (self.high[1] - self.low[1])
    }

    fn with(&self, o: &Self) -> Self {
        Self {
            low: [0, 1].map(|k| self.low[k].min(o.low[k])),
            high: [0, 1].map(|k| self.high[k].max(o.high[k])),
        }
    }

    fn meets(&self, o: &Self) -> bool {
        (0..2).all(|k| self.low[k] < o.high[k] && o.low[k] < self.high[k])
    }
}

/// Un objet d'une cascade : sa sphère et la signature de ce qu'il y dessine.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Caster {
    pub sphere: Sphere,
    pub signature: u64,
    /// Triangles dessinés.
    pub weight: f32,
    /// Rangé par cases ([`super::cells`]) : un morceau n'en dessine que sa part.
    pub split: bool,
}

/// Morceau d'une carte à redessiner.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Piece {
    /// Matrice qui dessine ce morceau à sa place dans la texture.
    pub view_proj: Mat4,
    /// Coin et taille dans la texture, en texels.
    pub corner: [u32; 2],
    pub size: [u32; 2],
    /// Objets (rangs dans la liste donnée) qui le touchent.
    pub casters: Vec<u32>,
}

/// Travail d'une cascade pour une image.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PageWork {
    /// Rien à dessiner.
    Keep,
    /// Toute la carte, avec la matrice de la fenêtre.
    Whole,
    /// Ces morceaux ; le reste de la carte est gardé.
    Pieces(Vec<Piece>),
}

/// Une carte d'ombre du soleil et ce qu'elle contient.
#[derive(Debug, Clone)]
pub(crate) struct PageMap {
    grid: Grid,
    /// Carré du monde rangé en (0, 0) dans la texture, à un tour près.
    base: [i64; 2],
    /// Fenêtre dessinée en dernier.
    first: [i64; 2],
    view_proj: Mat4,
    /// Signature de chaque carré de la fenêtre, rangée par rangée.
    signatures: Vec<u64>,
    /// Image où elle a été dessinée pour la dernière fois.
    drawn: u64,
    /// Les signatures disent tout ce qu'elle contient : ni foule, ni gravats, ni Maille.
    listed: bool,
}

/// Comment lire une carte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PageView {
    pub view_proj: Mat4,
    /// Place du coin de la fenêtre dans la texture (0 à 1), par axe.
    pub turn: [f32; 2],
}

/// Décision pour une carte, et part de la carte redessinée (0 à 1).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PageStep {
    pub work: PageWork,
    pub view: PageView,
    pub drawn: f32,
}

/// Comment une carte peut être refaite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Redraw {
    /// Carré par carré.
    Pages,
    /// En entier ou pas du tout.
    Together,
    /// En entier, quoi qu'il arrive.
    Always,
}

impl PageMap {
    /// Décide du travail de l'image `frame`, et le note comme fait. `known` : la carte de
    /// l'image précédente, si sa texture existe encore.
    pub fn step(
        known: &mut Option<Self>,
        (window, view_proj): (&PageWindow, Mat4),
        casters: &[Caster],
        (frame, redraw): (u64, Redraw),
    ) -> PageStep {
        let n = window.pages as usize;
        let touched: Vec<Option<Rect>> =
            casters.iter().map(|c| window.touched(&c.sphere)).collect();
        let signatures = page_signatures(n, casters, &touched);
        let first = window.first();
        let whole = |known: &mut Option<Self>, signatures| {
            *known = Some(Self {
                grid: window.grid(),
                base: first,
                first,
                view_proj,
                signatures,
                drawn: frame,
                listed: redraw != Redraw::Always,
            });
            PageStep {
                work: PageWork::Whole,
                view: PageView {
                    view_proj,
                    turn: [0.0; 2],
                },
                drawn: 1.0,
            }
        };
        let old = match known {
            Some(old) if old.grid == window.grid() && old.listed && redraw != Redraw::Always => old,
            _ => return whole(known, signatures),
        };
        // Un carré est à refaire s'il entre dans la fenêtre ou si son contenu a changé.
        let moved = [0, 1].map(|k| first[k] - old.first[k]);
        let span = 0..n as i64;
        let stale: Vec<bool> = (0..n * n)
            .map(|i| {
                let was = [(i % n) as i64 + moved[0], (i / n) as i64 + moved[1]];
                !was.iter().all(|v| span.contains(v))
                    || old.signatures[was[1] as usize * n + was[0] as usize] != signatures[i]
            })
            .collect();
        let rough = gather(n, &stale);
        if !rough.is_empty() && redraw == Redraw::Together {
            return whole(known, signatures);
        }
        let count = Cost::new(window.page, casters, &touched);
        let (rects, cost) = count.regroup(rough);
        if cost >= count.of(&Rect::new([0, 0], [n as i32, n as i32])) {
            return whole(known, signatures);
        }
        let turned = [0, 1].map(|k| (first[k] - old.base[k]).rem_euclid(n as i64) as i32);
        let turn = turned.map(|t| t as f32 / n as f32);
        let mut pieces = Vec::new();
        let mut area = 0;
        for rect in &rects {
            for place in cut(rect, turned, n as i32) {
                let (view_proj, corner) = place_of(&place, view_proj, turned, n as i32);
                area += place.area();
                pieces.push(Piece {
                    view_proj,
                    corner,
                    size: [0, 1].map(|k| (place.high[k] - place.low[k]) as u32 * PAGE),
                    casters: (0u32..)
                        .zip(&touched)
                        .filter(|(_, t)| t.is_some_and(|t| t.meets(&place)))
                        .map(|(i, _)| i)
                        .collect(),
                });
            }
        }
        old.first = first;
        old.view_proj = view_proj;
        old.signatures = signatures;
        let view = PageView { view_proj, turn };
        if pieces.is_empty() {
            return PageStep {
                work: PageWork::Keep,
                view,
                drawn: 0.0,
            };
        }
        old.drawn = frame;
        PageStep {
            work: PageWork::Pieces(pieces),
            view,
            drawn: area as f32 / (n * n) as f32,
        }
    }

    /// Lecture de la carte telle qu'elle est, si elle peut attendre : dessinée depuis moins de
    /// `wait` images, et elle couvre encore toute la sphère de `window`.
    pub fn held(&self, window: &PageWindow, (frame, wait): (u64, u32)) -> Option<PageView> {
        let n = i64::from(window.pages);
        let at = self.view_proj.project_point3(window.center);
        let room = 1.0 - 2.0 * window.radius / (window.page * window.pages as f32);
        let covers = at.truncate().abs().max_element() <= room && (0.0..=1.0).contains(&at.z);
        let fresh = frame.saturating_sub(self.drawn) < u64::from(wait.max(1));
        let same = self.grid.pages == window.pages && self.grid.page == window.page;
        (covers && fresh && same).then(|| PageView {
            view_proj: self.view_proj,
            turn: [0, 1].map(|k| (self.first[k] - self.base[k]).rem_euclid(n) as f32 / n as f32),
        })
    }
}

/// Estime ce que coûte un rectangle : ses carrés, et les triangles des objets qui le touchent.
struct Cost {
    /// Carrés touchés, triangles, et triangles par carré pour un objet rangé par cases.
    casters: Vec<(Rect, f32, Option<f32>)>,
    /// Coût du dessin de chaque objet compté, quelle que soit la part dessinée.
    draw: f32,
}

impl Cost {
    fn new(page: f32, casters: &[Caster], touched: &[Option<Rect>]) -> Self {
        let every = casters.len().div_ceil(SAMPLE).max(1);
        let casters = (casters.iter().zip(touched).step_by(every))
            .filter_map(|(c, t)| {
                let weight = c.weight * every as f32;
                let side = (c.sphere.radius * 2.0 / page).max(1.0);
                Some(((*t)?, weight, c.split.then(|| weight / (side * side))))
            })
            .collect();
        Self {
            casters,
            draw: DRAW_COST * every as f32,
        }
    }

    fn of(&self, rect: &Rect) -> f32 {
        let area = rect.area() as f32;
        let drawn = self.casters.iter().filter(|(t, ..)| t.meets(rect));
        let drawn =
            drawn.map(|(_, all, each)| self.draw + each.map_or(*all, |each| all.min(each * area)));
        area * PAGE_COST + drawn.sum::<f32>()
    }

    /// Réunit les rectangles tant que cela fait moins à dessiner : deux voisins font souvent
    /// redessiner deux fois les mêmes objets. Rend aussi le coût total.
    fn regroup(&self, mut rects: Vec<Rect>) -> (Vec<Rect>, f32) {
        let side = rects.len();
        let mut costs: Vec<f32> = rects.iter().map(|r| self.of(r)).collect();
        // Coût de chaque paire réunie, gardé d'un tour à l'autre : seules celles d'un rectangle qui
        // change se recomptent.
        let mut pairs = vec![0.0f32; side * side];
        let recount = |pairs: &mut [f32], rects: &[Rect], i: usize| {
            for k in (0..rects.len()).filter(|k| *k != i) {
                pairs[i.min(k) * side + i.max(k)] = self.of(&rects[i].with(&rects[k]));
            }
        };
        for i in 0..side {
            recount(&mut pairs, &rects[..=i], i);
        }
        while rects.len() > 1 {
            let mut best: Option<(f32, usize, usize)> = None;
            for i in 0..rects.len() {
                for j in i + 1..rects.len() {
                    let more = pairs[i * side + j] - costs[i] - costs[j];
                    if best.is_none_or(|(m, ..)| more < m) {
                        best = Some((more, i, j));
                    }
                }
            }
            let Some((more, i, j)) = best else {
                break;
            };
            if more > 0.0 && rects.len() <= MAX_RECTS {
                break;
            }
            costs[i] = pairs[i * side + j];
            let other = rects.swap_remove(j);
            costs.swap_remove(j);
            rects[i] = rects[i].with(&other);
            // Le dernier rectangle a pris la place `j`.
            if j < rects.len() {
                recount(&mut pairs, &rects, j);
            }
            recount(&mut pairs, &rects, i);
        }
        let total = costs.iter().sum();
        (rects, total)
    }
}

/// Signature de chaque carré : la somme de celles des objets qui le touchent, quel que soit leur
/// ordre. Un objet n'écrit que les quatre coins de son rectangle, même s'il couvre la carte.
fn page_signatures(n: usize, casters: &[Caster], touched: &[Option<Rect>]) -> Vec<u64> {
    let side = n + 1;
    let mut corners = vec![0u64; side * side];
    for (c, rect) in casters.iter().zip(touched) {
        let Some(r) = rect else { continue };
        let at = |x: i32, y: i32| y as usize * side + x as usize;
        let s = c.signature;
        for (i, add) in [
            (at(r.low[0], r.low[1]), true),
            (at(r.high[0], r.low[1]), false),
            (at(r.low[0], r.high[1]), false),
            (at(r.high[0], r.high[1]), true),
        ] {
            corners[i] = if add {
                corners[i].wrapping_add(s)
            } else {
                corners[i].wrapping_sub(s)
            };
        }
    }
    let mut out = vec![0u64; n * n];
    for y in 0..n {
        let mut row = 0u64;
        for x in 0..n {
            row = row.wrapping_add(corners[y * side + x]);
            let above = if y > 0 { out[(y - 1) * n + x] } else { 0 };
            out[y * n + x] = row.wrapping_add(above);
        }
    }
    out
}

/// Peu de rectangles qui couvrent tous les carrés à refaire.
fn gather(n: usize, stale: &[bool]) -> Vec<Rect> {
    // De plus en plus grossier tant que les morceaux sont trop nombreux pour être comparés.
    let mut step = 1;
    let mut rects = loop {
        let rects = runs(n, step, stale);
        if rects.len() <= 48 || step >= n {
            break rects;
        }
        step *= 2;
    };
    // Réunir d'abord ceux qui ajoutent le moins de carrés inutiles.
    while rects.len() > 1 {
        let mut best: Option<(i32, usize, usize)> = None;
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let waste = rects[i].with(&rects[j]).area() - rects[i].area() - rects[j].area();
                if best.is_none_or(|(w, _, _)| waste < w) {
                    best = Some((waste, i, j));
                }
            }
        }
        let Some((waste, i, j)) = best else { break };
        if waste > 0 && rects.len() <= ROUGH_RECTS {
            break;
        }
        let other = rects.swap_remove(j);
        rects[i] = rects[i].with(&other);
    }
    rects
}

/// Suites de carrés à refaire, d'une rangée à l'autre, lues par blocs de `step`.
fn runs(n: usize, step: usize, stale: &[bool]) -> Vec<Rect> {
    let blocks = n.div_ceil(step);
    let dirty = |bx: usize, by: usize| {
        let (xs, ys) = (
            bx * step..((bx + 1) * step).min(n),
            by * step..((by + 1) * step).min(n),
        );
        ys.into_iter().any(|y| xs.clone().any(|x| stale[y * n + x]))
    };
    let edge = |b: usize| (b * step).min(n) as i32;
    let mut rects: Vec<Rect> = Vec::new();
    for by in 0..blocks {
        let (top, bottom) = (edge(by), edge(by + 1));
        let mut bx = 0;
        while bx < blocks {
            if !dirty(bx, by) {
                bx += 1;
                continue;
            }
            let from = bx;
            while bx < blocks && dirty(bx, by) {
                bx += 1;
            }
            let (left, right) = (edge(from), edge(bx));
            match rects
                .iter_mut()
                .find(|r| r.high[1] == top && r.low[0] == left && r.high[0] == right)
            {
                Some(r) => r.high[1] = bottom,
                None => rects.push(Rect::new([left, top], [right, bottom])),
            }
        }
    }
    rects
}

/// Coupe un rectangle là où la texture se referme.
fn cut(rect: &Rect, turned: [i32; 2], n: i32) -> Vec<Rect> {
    let spans = [0, 1].map(|k| {
        let seam = n - turned[k];
        let (a, b) = (rect.low[k], rect.high[k]);
        if a < seam && seam < b {
            vec![(a, seam), (seam, b)]
        } else {
            vec![(a, b)]
        }
    });
    let mut out = Vec::with_capacity(4);
    for &(y0, y1) in &spans[1] {
        for &(x0, x1) in &spans[0] {
            out.push(Rect::new([x0, y0], [x1, y1]));
        }
    }
    out
}

/// Matrice et coin (texels) d'un rectangle qui ne passe pas le bord de la texture.
fn place_of(rect: &Rect, view_proj: Mat4, turned: [i32; 2], n: i32) -> (Mat4, [u32; 2]) {
    let slide = [0, 1].map(|k| {
        if rect.low[k] + turned[k] >= n {
            turned[k] - n
        } else {
            turned[k]
        }
    });
    let part = slide.map(|s| 2.0 * s as f32 / n as f32);
    (
        Mat4::from_translation(Vec3::new(part[0], -part[1], 0.0)) * view_proj,
        [0, 1].map(|k| (rect.low[k] + slide[k]) as u32 * PAGE),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUN: Vec3 = Vec3::new(-0.4, -1.0, -0.3);

    fn window(x: f32, origin: DVec3) -> (PageWindow, Mat4) {
        let light = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, SUN.normalize(), Vec3::Y);
        PageWindow::around((Vec3::new(x, 1.0, 0.0), 8.0), light, 1024, 20.0, origin)
    }

    fn caster(x: f32, z: f32, signature: u64) -> Caster {
        Caster {
            sphere: Sphere {
                center: Vec3::new(x, 0.5, z),
                radius: 0.5,
            },
            signature,
            weight: 500.0,
            split: false,
        }
    }

    /// Texel de la texture où `p` est lu, pour une vue donnée.
    fn texel(view: &PageView, p: Vec3, side: f32) -> Vec2 {
        let q = view.view_proj.project_point3(p);
        let uv = Vec2::new(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5) + Vec2::from(view.turn);
        (uv - uv.floor()) * side
    }

    #[test]
    fn the_window_holds_its_sphere_and_its_depth() {
        for x in [0.0, 3.3, -71.9, 412.7] {
            let (_, m) = window(x, DVec3::new(1234.5, 7.0, -98765.4));
            for d in [Vec3::X, Vec3::Y, Vec3::Z] {
                for s in [-8.0, 8.0] {
                    let q = m.project_point3(Vec3::new(x, 1.0, 0.0) + d * s);
                    assert!(q.truncate().abs().max_element() <= 1.0, "{q}");
                    assert!((0.0..=1.0).contains(&q.z), "{q}");
                }
            }
        }
    }

    #[test]
    fn nothing_is_drawn_twice_and_a_mover_redraws_only_its_pages() {
        let mut map = None;
        let (w, m) = window(0.0, DVec3::ZERO);
        let mut list = vec![caster(0.0, 0.0, 11), caster(3.0, 2.0, 22)];
        let mut step =
            |list: &[Caster], frame| PageMap::step(&mut map, (&w, m), list, (frame, Redraw::Pages));
        assert_eq!(step(&list, 1).work, PageWork::Whole);
        assert_eq!(step(&list, 2).work, PageWork::Keep);
        // L'ordre des objets ne compte pas.
        list.reverse();
        assert_eq!(step(&list, 3).work, PageWork::Keep);
        list[0] = caster(3.2, 2.0, 23);
        let moved = step(&list, 4);
        let PageWork::Pieces(pieces) = &moved.work else {
            panic!("{moved:?}");
        };
        assert!(moved.drawn < 0.1, "{}", moved.drawn);
        // L'autre objet, loin de là, n'est pas redessiné.
        assert!(pieces.iter().all(|p| p.casters == [0]), "{pieces:?}");
    }

    #[test]
    fn a_sliding_window_keeps_what_it_has() {
        let mut map = None;
        let side = (1024 + PAGE) as f32;
        let p = Vec3::new(2.0, 0.3, 1.0);
        let list: Vec<Caster> = (0..40)
            .map(|i| {
                caster(
                    (i % 8) as f32 * 2.0 - 8.0,
                    (i / 8) as f32 * 2.0 - 4.0,
                    i + 1,
                )
            })
            .collect();
        let mut at = None;
        let (mut drawn, mut pieces) = (0.0, 0);
        for i in 0..60 {
            let (w, m) = window(i as f32 * 0.1, DVec3::ZERO);
            let s = PageMap::step(&mut map, (&w, m), &list, (i, Redraw::Pages));
            if i > 0 {
                drawn += s.drawn;
            }
            if let PageWork::Pieces(list) = &s.work {
                pieces += list.len();
                for piece in list {
                    for k in 0..2 {
                        assert!(piece.corner[k] + piece.size[k] <= 1024 + PAGE);
                    }
                }
            }
            // Un point du monde garde son texel.
            let here = texel(&s.view, p, side);
            let first = *at.get_or_insert(here);
            assert!((here - first).length() < 0.05, "image {i} : {first} {here}");
        }
        assert!(pieces > 0);
        // Six mètres parcourus dans une fenêtre de dix-sept : moins d'une carte en tout.
        assert!(drawn < 1.5, "{drawn}");
    }

    #[test]
    fn pieces_land_where_they_are_read() {
        let mut map = None;
        let (w, m) = window(0.0, DVec3::ZERO);
        PageMap::step(&mut map, (&w, m), &[], (0, Redraw::Pages));
        let (w, m) = window(5.0, DVec3::ZERO);
        let list = [
            caster(5.0, 0.0, 7),
            caster(11.0, 1.0, 8),
            caster(4.0, -6.0, 9),
        ];
        let mut crowd: Vec<Caster> = (0..60).map(|i| caster(1.0, 0.0, 100 + i)).collect();
        crowd.extend(list);
        PageMap::step(&mut map, (&w, m), &crowd[..60], (1, Redraw::Pages));
        let s = PageMap::step(&mut map, (&w, m), &crowd, (2, Redraw::Pages));
        let PageWork::Pieces(pieces) = &s.work else {
            panic!("{s:?}");
        };
        let side = (1024 + PAGE) as f32;
        for c in &list {
            let read = texel(&s.view, c.sphere.center, side);
            let found = pieces.iter().any(|p| {
                let q = p.view_proj.project_point3(c.sphere.center);
                let drawn = Vec2::new(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5) * side;
                let corner = Vec2::new(p.corner[0] as f32, p.corner[1] as f32);
                let end = corner + Vec2::new(p.size[0] as f32, p.size[1] as f32);
                drawn.cmpge(corner).all()
                    && drawn.cmplt(end).all()
                    && (drawn - read).length() < 0.05
            });
            assert!(found, "{c:?} lu en {read}");
        }
    }

    #[test]
    fn a_turning_sun_or_an_isolated_image_redraws_everything() {
        let mut map = None;
        let (w, m) = window(0.0, DVec3::ZERO);
        let go = |map: &mut Option<PageMap>, w: &PageWindow, m, r| {
            PageMap::step(map, (w, m), &[], (1, r)).work
        };
        assert_eq!(go(&mut map, &w, m, Redraw::Pages), PageWork::Whole);
        assert_eq!(go(&mut map, &w, m, Redraw::Always), PageWork::Whole);
        // La foule ou les gravats d'avant y sont encore, sans signature : rien n'en reste.
        assert_eq!(go(&mut map, &w, m, Redraw::Together), PageWork::Whole);
        assert_eq!(go(&mut map, &w, m, Redraw::Together), PageWork::Keep);
        let light = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, Vec3::NEG_Y, Vec3::Z);
        let (w, m) = PageWindow::around((Vec3::ZERO, 8.0), light, 1024, 20.0, DVec3::ZERO);
        assert_eq!(go(&mut map, &w, m, Redraw::Pages), PageWork::Whole);
    }

    #[test]
    fn the_grid_stays_in_the_world_when_the_origin_moves() {
        let p = Vec3::new(1.0, 0.0, 2.0);
        let away = DVec3::new(4096.0, 0.0, -2048.0);
        let (a, _) = window(0.0, DVec3::ZERO);
        let light = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, SUN.normalize(), Vec3::Y);
        let center = Vec3::new(0.0, 1.0, 0.0) - away.as_vec3();
        let (b, _) = PageWindow::around((center, 8.0), light, 1024, 20.0, away);
        assert_eq!(a.first(), b.first());
        assert_eq!(a.slice, b.slice);
        let s = |p: Vec3| Sphere {
            center: p,
            radius: 0.1,
        };
        assert_eq!(a.touched(&s(p)), b.touched(&s(p - away.as_vec3())));
    }
}
