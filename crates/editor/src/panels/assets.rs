//! Panneau Fichiers : bibliothèque intégrée et fichiers du projet en tuiles, dossier par dossier,
//! recherche, et dépôt dans la scène (phase 145). Les gestes sur les dossiers sont dans
//! [`super::folders`].

use std::ops::Range;
use std::time::{Duration, Instant};

use egui::{Rect, RichText, Sense, Ui, vec2};
use glam::Vec3;
use se_ecs::Transform3d;

use super::folders::{self, LIBRARY};
use super::{DiscardAction, Viewer, list_files};
use crate::fx;
use crate::icons::{self, Icon};
use crate::orbit::on_plane;
use crate::placing::{
    Around, AssetKind, Placing, Shape, Surface, asset_label, corners, library, matches,
};
use crate::state::Severity;
use crate::theme::{self, color};

/// Asset glissé depuis le panneau, et le reste de la sélection. Un dossier finit par « / ».
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetDrag(pub String, pub Vec<String>);

impl AssetDrag {
    /// Tout ce que tient la souris.
    pub(super) fn all(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.0).chain(&self.1).map(String::as_str)
    }
}

/// Largeur visée d'une tuile.
const TILE: f32 = 104.0;
/// Hauteur d'une tuile : vignette et deux lignes de nom.
const TILE_HEIGHT: f32 = 118.0;
const HEADING: f32 = 30.0;
/// Largeur visée et hauteur d'un dossier.
const FOLDER: egui::Vec2 = vec2(168.0, 52.0);

/// Ce que montre le panneau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Shown {
    #[default]
    All,
    Models,
    Images,
    Sounds,
    Scripts,
    Scenes,
}

impl Shown {
    const ALL: [(Self, &'static str); 6] = [
        (Self::All, "Tout"),
        (Self::Models, "Modèles"),
        (Self::Images, "Images"),
        (Self::Sounds, "Sons"),
        (Self::Scripts, "Scripts"),
        (Self::Scenes, "Scènes"),
    ];

    fn keeps(self, asset: &str) -> bool {
        let ext = extension(asset);
        match self {
            Self::All => true,
            Self::Models => asset.starts_with('@') || matches!(ext, "glb" | "seprefab" | "setree"),
            Self::Images => matches!(ext, "png" | "sesprite" | "ktx2"),
            Self::Sounds => matches!(ext, "ogg" | "wav" | "mp3" | "flac"),
            Self::Scripts => ext == "luau",
            Self::Scenes => ext == "sescene",
        }
    }
}

fn extension(asset: &str) -> &str {
    asset.rsplit_once('.').map_or("", |(_, ext)| ext)
}

/// Icône, couleur et nature d'un fichier sans vignette.
fn look(asset: &str) -> (Icon, egui::Color32, &'static str) {
    if asset.starts_with('@') {
        return (Icon::Cube, color::accent(), "modèle");
    }
    match extension(asset) {
        "sescene" => (Icon::Film, color::accent(), "scène"),
        "luau" => (Icon::Code, color::info(), "script"),
        "png" | "ktx2" => (Icon::Image, color::ok(), "image"),
        "sesprite" => (Icon::Brush, color::ok(), "pixel art"),
        "glb" => (Icon::Cube, color::accent(), "modèle"),
        "setree" => (Icon::Cube, color::ok(), "arbre"),
        "seprefab" => (Icon::Cube, color::info(), "objet prêt"),
        "ogg" | "wav" | "mp3" | "flac" => (Icon::Sound, color::warn(), "son"),
        "seui" => (Icon::Window, color::info(), "écran"),
        "toml" | "json" => (Icon::Sliders, color::muted(), "réglages"),
        _ => (Icon::File, color::muted(), "fichier"),
    }
}

/// Une tuile du panneau : modèle intégré (`@…`), fichier du projet ou dossier (`…/`).
struct Tile {
    asset: String,
    label: String,
    /// Nombre de fichiers d'un dossier.
    count: Option<usize>,
}

/// Dossier des modèles intégrés, comme une tuile.
const LIBRARY_TILE: &str = "@/";

enum Line {
    Heading(String),
    Tiles(Range<usize>),
}

impl Viewer<'_> {
    pub(super) fn assets_ui(&mut self, ui: &mut Ui) {
        // Un changement (annulation, IA) se voit vite, sans relire le disque à chaque image d'un
        // objet qu'on déplace.
        let changed = self.ui_state.folders.seen != self.state.history.revision();
        let patience = Duration::from_millis(if changed { 300 } else { 2000 });
        let stale = self
            .ui_state
            .assets_refreshed
            .is_none_or(|t| t.elapsed() > patience)
            || self.ui_state.assets_scene != self.state.scene_path;
        if stale {
            self.ui_state
                .assets_scene
                .clone_from(&self.state.scene_path);
            self.ui_state.assets_cache = list_files(&self.state.assets_root);
            self.ui_state.assets_refreshed = Some(Instant::now());
            self.ui_state.thumbs.refresh(&self.state.assets_root);
            self.ui_state.folders.refresh(self.state);
        }
        ui.horizontal(|ui| {
            let kinds = Shown::ALL.map(|(kind, label)| (kind, None, label, label));
            let shown = self.ui_state.assets_shown;
            if let Some(kind) = fx::segments_or_list(ui, "genre", shown, &kinds, 170.0) {
                self.ui_state.assets_shown = kind;
            }
            fx::search_field(
                ui,
                &mut self.ui_state.assets_filter,
                "Chercher un fichier : chaise, .png, mur…",
            );
        });
        self.folder_bar(ui);
        let (tiles, groups) = self.found_assets();
        if tiles.is_empty() {
            if self.flat() {
                fx::empty_state(
                    ui,
                    Icon::Search,
                    "Aucun fichier trouvé",
                    "Change la recherche, ou clique sur « Projet » pour revoir tous les dossiers.",
                );
            } else {
                fx::empty_state(
                    ui,
                    Icon::Folder,
                    "Ce dossier est vide",
                    "Glisse des fichiers sur un dossier pour les y ranger, ou copie tes images, sons \
                     et modèles dans le dossier « assets » du projet : ils apparaissent tout seuls.",
                );
            }
            return;
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt(("fichiers", self.ui_state.folders.here.clone(), self.flat()))
            .auto_shrink(false)
            .show_viewport(ui, |ui, view| self.tiles_ui(ui, view, &tiles, groups));
        self.drag_label(ui);
    }

    /// Recherche ou genre choisi : tous les fichiers sous le dossier montré, sans les dossiers.
    fn flat(&self) -> bool {
        !self.ui_state.assets_filter.trim().is_empty() || self.ui_state.assets_shown != Shown::All
    }

    /// Tuiles à montrer, et leurs groupes : (titre, nombre). Un titre vide ne s'affiche pas.
    fn found_assets(&self) -> (Vec<Tile>, Vec<(String, usize)>) {
        let filter = &self.ui_state.assets_filter;
        let shown = self.ui_state.assets_shown;
        let here = self.ui_state.folders.here.as_str();
        let flat = self.flat();
        let mut models: Vec<(String, Tile)> = Vec::new();
        if here == LIBRARY || (flat && here.is_empty()) {
            let found = library().into_iter().filter(|(id, label, group)| {
                shown.keeps(id) && matches(&format!("{label} {group} {id}"), filter)
            });
            for (id, label, group) in found {
                let tile = Tile {
                    asset: id.to_owned(),
                    label,
                    count: None,
                };
                models.push((format!("Prêts à poser · {group}"), tile));
            }
            // Un seul titre par rayon, dans l'ordre où ils arrivent.
            let mut order: Vec<String> = Vec::new();
            for (group, _) in &models {
                if !order.contains(group) {
                    order.push(group.clone());
                }
            }
            models.sort_by_key(|(group, _)| order.iter().position(|g| g == group));
        } else if here.is_empty() {
            let tile = Tile {
                asset: LIBRARY_TILE.to_owned(),
                label: "Prêts à poser".to_owned(),
                count: Some(library().len()),
            };
            models.push((String::new(), tile));
        }
        // Dans un jeu en 2D, les fichiers du projet d'abord.
        let first_3d = self.viewport.is_3d || self.viewport.last_sprites.is_empty();
        let mut files: Vec<(String, Tile)> = Vec::new();
        if !flat {
            let inside = self.ui_state.folders.known.iter().filter(|f| {
                !f.path.is_empty() && here != LIBRARY && folders::parent(&f.path) == here
            });
            for folder in inside {
                let tile = Tile {
                    asset: format!("{}/", folder.path),
                    label: folders::last(&folder.path).to_owned(),
                    count: Some(folder.total),
                };
                files.push((String::new(), tile));
            }
        }
        let mut loose: Vec<(String, Tile)> = Vec::new();
        for path in &self.ui_state.assets_cache {
            let Ok(rel) = path.strip_prefix(&self.state.assets_root) else {
                continue;
            };
            let rel = rel.display().to_string().replace('\\', "/");
            let dir = folders::parent(&rel);
            let inside = if flat {
                here.is_empty() || rel.strip_prefix(here).is_some_and(|r| r.starts_with('/'))
            } else {
                dir == here
            };
            if inside
                && !se_assetpipe::folders::is_internal(dir)
                && shown.keeps(&rel)
                && matches(&rel, filter)
            {
                let title = if flat {
                    folders::shown(dir)
                } else {
                    String::new()
                };
                let tile = Tile {
                    label: rel.clone(),
                    asset: rel,
                    count: None,
                };
                loose.push((title, tile));
            }
        }
        if flat {
            loose.sort_by(|a, b| a.0.cmp(&b.0));
        }
        if !flat && !first_3d {
            // Avec les dossiers, avant les fichiers posés à la racine.
            files.append(&mut models);
        }
        files.extend(loose);
        let (mut all, rest) = if first_3d {
            (models, files)
        } else {
            (files, models)
        };
        all.extend(rest);
        let mut groups: Vec<(String, usize)> = Vec::new();
        for (group, _) in &all {
            match groups.last_mut() {
                Some((title, count)) if title == group => *count += 1,
                _ => groups.push((group.clone(), 1)),
            }
        }
        (all.into_iter().map(|(_, tile)| tile).collect(), groups)
    }

    /// Seules les lignes visibles sont dessinées, quel que soit le nombre de fichiers.
    fn tiles_ui(&mut self, ui: &mut Ui, view: Rect, tiles: &[Tile], groups: Vec<(String, usize)>) {
        let width = ui.available_width();
        let columns = |wanted: f32| ((width / wanted).floor() as usize).max(1);
        // Les dossiers tiennent sur des lignes à eux, plus basses que les vignettes.
        let size_of = |tile: &Tile| match tile.count {
            Some(_) => (columns(FOLDER.x), FOLDER.y),
            None => (columns(TILE), TILE_HEIGHT),
        };
        let mut lines = Vec::new();
        let (mut y, mut first) = (0.0, 0);
        for (title, count) in groups {
            if !title.is_empty() {
                lines.push((y, Line::Heading(title)));
                y += HEADING;
            }
            let end = first + count;
            while first < end {
                let (columns, height) = size_of(&tiles[first]);
                let folder = tiles[first].count.is_some();
                let same = tiles[first..end].iter().take(columns);
                let next = first + same.take_while(|t| t.count.is_some() == folder).count();
                lines.push((y, Line::Tiles(first..next)));
                y += height;
                first = next;
            }
        }
        ui.set_height(y);
        let origin = ui.min_rect().min;
        for (top, line) in lines {
            if top > view.bottom() || top + TILE_HEIGHT < view.top() {
                continue;
            }
            match line {
                Line::Heading(title) => {
                    ui.painter().text(
                        origin + vec2(2.0, top + HEADING / 2.0),
                        egui::Align2::LEFT_CENTER,
                        title,
                        theme::bold(13.0),
                        color::muted(),
                    );
                }
                Line::Tiles(range) => {
                    let (columns, height) = size_of(&tiles[range.start]);
                    let side = width / columns as f32;
                    for (column, tile) in tiles[range].iter().enumerate() {
                        let min = origin + vec2(column as f32 * side, top);
                        let rect = Rect::from_min_size(min, vec2(side, height)).shrink(3.0);
                        self.tile_ui(ui, rect, tile);
                    }
                }
            }
        }
    }

    fn tile_ui(&mut self, ui: &mut Ui, rect: Rect, tile: &Tile) {
        let asset = tile.asset.as_str();
        let id = egui::Id::unique(("tuile", asset));
        let r = ui.interact(rect, id, Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tile.label));
        if r.has_focus() {
            r.scroll_to_me(None);
        }
        let hover = ui
            .ctx()
            .animate_bool_responsive(id.with("survol"), r.hovered() || r.has_focus());
        let (icon, ink, kind) = match tile.count {
            Some(_) => (Icon::Folder, color::accent(), "dossier"),
            None => look(asset),
        };
        // La tuile se soulève un peu sous la souris.
        let card = rect.translate(vec2(0.0, -2.0 * hover));
        let painter = ui.painter();
        fx::glow(
            painter,
            card,
            theme::CONTROL_RADIUS,
            color::accent(),
            hover * 0.6,
        );
        let fill = color::panel_header().lerp_to_gamma(color::hover(), hover);
        painter.rect_filled(card, theme::CONTROL_RADIUS, fill);
        let picked = self.ui_state.folders.picked.contains(asset);
        if picked {
            painter.rect_filled(card, theme::CONTROL_RADIUS, color::selection());
        }
        if hover > 0.0 || picked {
            let strength = if picked { 1.0 } else { hover };
            painter.rect_stroke(
                card,
                theme::CONTROL_RADIUS,
                egui::Stroke::new(1.0, color::accent().gamma_multiply(strength)),
                egui::StrokeKind::Inside,
            );
        }
        if let Some(count) = tile.count {
            let painter = ui.painter();
            let center = card.left_center() + vec2(24.0, 0.0);
            let place = Rect::from_center_size(center, vec2(26.0, 26.0) * (1.0 + 0.06 * hover));
            icons::paint(painter, place, icon, ink);
            let left = card.left() + 46.0;
            let font = theme::bold(13.0);
            let room = card.right() - left - 8.0;
            let name = fx::short_text(painter, &tile.label, font, color::text(), room);
            painter.galley(egui::pos2(left, card.top() + 6.0), name, color::text());
            let inside = match (asset, count) {
                (LIBRARY_TILE, n) => format!("{n} modèles"),
                (_, 0) => "vide".to_owned(),
                (_, n) => folders::files(n),
            };
            painter.text(
                egui::pos2(left, card.bottom() - 6.0),
                egui::Align2::LEFT_BOTTOM,
                inside,
                egui::FontId::proportional(11.0),
                color::muted(),
            );
            if asset != LIBRARY_TILE {
                self.drop_in_folder(ui, &r, asset.trim_end_matches('/'));
            }
            self.tile_actions(r, tile, kind);
            return;
        }
        let area = Rect::from_min_max(card.min, egui::pos2(card.right(), card.bottom() - 36.0));
        let picture = self
            .ui_state
            .thumbs
            .get(ui.ctx(), &self.state.assets_root, asset)
            .map(|t| (t.id(), t.resolution_vec2()));
        let painter = ui.painter();
        if let Some((texture, size)) = picture {
            let shown = fx::appear(ui.ctx(), id.with("vignette"), 0.0, 0.2);
            let inside = area.shrink(6.0);
            let scale = (inside.width() / size.x).min(inside.height() / size.y);
            let place = Rect::from_center_size(area.center(), size * scale * (1.0 + 0.05 * hover));
            painter.image(
                texture,
                place,
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE.gamma_multiply(shown),
            );
        } else {
            let place = Rect::from_center_size(area.center(), vec2(30.0, 30.0));
            icons::paint(painter, place, icon, ink);
        }
        let name = tile.label.rsplit('/').next().unwrap_or(&tile.label);
        let mut job = egui::text::LayoutJob::simple(
            name.to_owned(),
            egui::FontId::proportional(12.0),
            color::text(),
            card.width() - 10.0,
        );
        job.halign = egui::Align::Center;
        job.wrap.max_rows = 2;
        job.wrap.break_anywhere = !name.contains(' ');
        let galley = painter.layout_job(job);
        let at = egui::pos2(
            card.center().x,
            card.bottom() - 19.0 - galley.size().y / 2.0,
        );
        painter.galley(at, galley, color::text());
        self.tile_actions(r, tile, kind);
    }

    /// Glisser, double-clic et clic droit sur une tuile.
    fn tile_actions(&mut self, r: egui::Response, tile: &Tile, kind: &str) {
        let asset = tile.asset.as_str();
        let placeable = AssetKind::of(asset).is_some();
        let built_in = asset.starts_with('@');
        if asset != LIBRARY_TILE {
            let mut with = self.ui_state.folders.with(asset);
            with.retain(|other| other != asset);
            r.dnd_set_drag_payload(AssetDrag(asset.to_owned(), with));
            r.context_menu(|ui| {
                if !built_in {
                    self.folder_menu(ui, asset);
                }
                if ui.button("Copier le chemin").clicked() {
                    ui.ctx().copy_text(asset.trim_end_matches('/').to_owned());
                    ui.close();
                }
            });
        }
        if r.clicked() && !built_in {
            let several = r.ctx.input(|i| i.modifiers.command);
            let picked = &mut self.ui_state.folders.picked;
            if !several {
                picked.clear();
            }
            if !picked.remove(asset) {
                picked.insert(asset.to_owned());
            }
        }
        let how = match extension(asset) {
            _ if asset == LIBRARY_TILE => {
                "Double-clic : voir les murs, meubles et arbres du moteur"
            }
            _ if tile.count.is_some() => {
                "Double-clic : ouvrir\nLâche des fichiers dessus pour les y ranger"
            }
            "sescene" => "Double-clic : ouvrir la scène",
            "sesprite" => "Double-clic : ouvrir dans le panneau Pixel art",
            "luau" => {
                "Double-clic : ouvrir dans l'onglet Code\nGlisser sur un objet : l'y attacher"
            }
            _ if placeable => "Glisser dans la scène, ou double-clic : au centre de la vue",
            _ => "Clic droit : copier le chemin, renommer ou déplacer",
        };
        let r = r.on_hover_ui(|ui| {
            ui.label(RichText::new(&tile.label).strong());
            ui.label(RichText::new(kind).color(color::muted()).small());
            ui.label(how);
        });
        if tile.count.is_some() {
            // Au clavier, Entrée suffit.
            let typed = r.clicked() && !r.clicked_by(egui::PointerButton::Primary);
            if r.double_clicked() || typed {
                self.ui_state.folders.open(asset);
            }
            return;
        }
        if !r.double_clicked() {
            return;
        }
        match extension(asset) {
            "sesprite" => {
                self.pixel_open(asset);
                self.ui_state.pixel.focus_tab = true;
            }
            "luau" => {
                let script = asset
                    .strip_prefix("scripts/")
                    .map_or_else(|| format!("../{asset}"), str::to_owned);
                self.code_show(&script);
            }
            "sescene" => {
                let path = self.state.assets_root.join(asset);
                self.ui_state
                    .request_discard(DiscardAction::Open(path), self.state);
            }
            _ if placeable => self.place_in_view(asset),
            _ => {}
        }
    }

    /// Pose `asset` au milieu de ce que montre le viewport.
    fn place_in_view(&mut self, asset: &str) {
        let rect = self.ui_state.viewport_rect;
        let turn = self.ui_state.place_turn;
        let (place, _) = self.spot(asset, rect, rect.center(), turn);
        self.put_asset(asset, place);
    }

    fn put_asset(&mut self, asset: &str, place: Transform3d) {
        let three = self.places_in_3d(asset);
        let item = Placing {
            asset: asset.to_owned(),
            place,
            name: None,
            tint: None,
            parent: None,
            settings: serde_json::Map::new(),
        };
        if let Err(e) = self.state.place(&[item], three) {
            self.state.say(Severity::Error, e);
        }
    }

    /// L'objet créé est en 3D : la vue l'est, ou un modèle arrive dans une scène encore vide.
    fn places_in_3d(&self, asset: &str) -> bool {
        self.viewport.is_3d
            || (AssetKind::of(asset) == Some(AssetKind::Model)
                && self.viewport.last_sprites.is_empty())
    }

    /// Place d'un asset lâché en `pos`, et son encombrement.
    fn spot(
        &mut self,
        asset: &str,
        rect: Rect,
        pos: egui::Pos2,
        turn: f32,
    ) -> (Transform3d, std::sync::Arc<Shape>) {
        let shape = self.state.asset_shape(asset);
        let snap = self.state.snap;
        let mut keep = Transform3d::IDENTITY;
        if self.viewport.is_3d {
            keep.rotation.y = turn;
            let ray = self.viewport.ray(rect, pos);
            let around = Around {
                origin: self.viewport.origin,
                boxes: &self.viewport.last_models,
                ..Around::default()
            };
            let surface = self.state.cast(around, ray).unwrap_or_else(|| {
                // Rien sous la souris : le sol, ou ce que la caméra regarde.
                let ground = on_plane(ray, Vec3::ZERO, Vec3::Y);
                let target = self.viewport.orbit.unwrap_or_default().target;
                let target = (target - self.viewport.origin).as_vec3();
                Surface {
                    id: None,
                    point: ground.unwrap_or(target.with_y(0.0)),
                    normal: Vec3::Y,
                }
            });
            keep = self.state.set_down(around, &shape, surface, &keep, snap);
        } else if self.places_in_3d(asset) {
            keep.translation.y = -shape.min.y;
        } else {
            let world = self.viewport.screen_to_world(rect, pos);
            keep.translation = Vec3::new(snap.length(world.x), snap.length(world.y), 0.0);
        }
        (keep, shape)
    }

    /// Asset tenu au-dessus du viewport : aperçu de sa place, puis création au relâchement.
    pub(super) fn drop_asset_ui(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        let Some(asset) = response.dnd_hover_payload::<AssetDrag>() else {
            return;
        };
        let Some(pos) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let released = response.dnd_release_payload::<AssetDrag>().is_some();
        let asset = asset.0.as_str();
        let painter = ui.painter_at(rect);
        if AssetKind::of(asset).is_none() {
            hint(
                &painter,
                pos,
                "se range dans un dossier du panneau Fichiers",
            );
            return;
        }
        if AssetKind::of(asset) == Some(AssetKind::Script) {
            let target = if self.viewport.is_3d {
                let ray = self.viewport.ray(rect, pos);
                let found = self.state.pick_solid(&self.viewport.last_models, ray);
                found.map(|(id, _)| id)
            } else {
                self.viewport.pick(self.viewport.screen_to_world(rect, pos))
            };
            let name = target.and_then(|id| self.state.name_of(id));
            let text = match (&target, name) {
                (Some(id), name) => {
                    format!(
                        "attacher à « {} »",
                        name.unwrap_or_else(|| format!("#{id}"))
                    )
                }
                (None, _) => "lâcher sur un objet".to_owned(),
            };
            hint(&painter, pos, &text);
            if released {
                match target {
                    Some(id) => {
                        if self.state.put_script(id, asset) {
                            self.state.selected = Some(id);
                        }
                    }
                    None => self.state.say(
                        Severity::Warn,
                        "un script s'attache à un objet : lâchez-le dessus",
                    ),
                }
            }
            return;
        }
        if ui.input(|i| i.key_pressed(egui::Key::R)) {
            self.ui_state.place_turn = (self.ui_state.place_turn + 90.0).rem_euclid(360.0);
        }
        let turn = self.ui_state.place_turn;
        let (place, shape) = self.spot(asset, rect, pos, turn);
        if self.viewport.is_3d {
            let local = place.seen_from(self.viewport.origin);
            let matrix = local.matrix();
            let corners = corners(shape.min, shape.max).map(|c| matrix.transform_point3(c));
            self.draw_floor_grid(&painter, rect, local.translation);
            self.draw_box(&painter, rect, corners);
            hint(
                &painter,
                pos,
                &format!("{} · R : tourner", asset_label(asset)),
            );
        } else {
            let at = self
                .viewport
                .world_to_screen(rect, place.translation.truncate());
            painter.circle_stroke(at, 8.0, egui::Stroke::new(2.0, color::accent()));
            hint(&painter, pos, &asset_label(asset));
        }
        if released {
            self.put_asset(asset, place);
        }
    }
}

fn hint(painter: &egui::Painter, pos: egui::Pos2, text: &str) {
    painter.text(
        pos + egui::vec2(16.0, 16.0),
        egui::Align2::LEFT_TOP,
        text,
        egui::FontId::proportional(13.0),
        color::text(),
    );
}
