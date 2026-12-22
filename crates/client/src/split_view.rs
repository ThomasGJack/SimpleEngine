//! Phase 131 : vues des joueurs d'un même écran (composants [`PlayerView`]), en 2D et en 3D.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use se_core::interpolated_transform;
use se_ecs::{PlayerView, UiLabel};
use se_render::{Camera2d, MAX_SPLIT_VIEWS, RenderError, SplitView, Sprite, ViewRect};
use se_script::ScriptActions;

/// Vue d'un joueur à l'écran.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveView {
    /// Entité caméra.
    pub entity: Entity,
    /// Joueur, à partir de 1.
    pub player: u8,
    /// Place à l'écran.
    pub rect: ViewRect,
}

/// Garde une vue par joueur présent, dans l'ordre des joueurs, et partage l'écran.
fn arrange(world: &World, mut found: Vec<(Entity, PlayerView)>) -> Vec<ActiveView> {
    let players = world
        .get_resource::<ScriptActions>()
        .map(ScriptActions::player_count);
    found.retain(|(_, v)| v.player >= 1 && players.is_none_or(|n| v.player <= n));
    found.sort_by_key(|(entity, v)| (v.player, *entity));
    found.dedup_by_key(|(_, v)| v.player);
    found.truncate(MAX_SPLIT_VIEWS);
    let layout = ViewRect::layout(found.len());
    found
        .into_iter()
        .zip(layout)
        .map(|((entity, v), auto)| ActiveView {
            entity,
            player: v.player,
            rect: v
                .rect
                .map_or(auto, |[x, y, w, h]| ViewRect::new(x, y, w, h)),
        })
        .collect()
}

/// Vues 3D de la scène (entités `PlayerView` + `Camera3d`).
pub fn views_3d(world: &mut World) -> Vec<ActiveView> {
    let mut q =
        world.query_filtered::<(Entity, &PlayerView), bevy_ecs::query::With<se_ecs::Camera3d>>();
    let found = q.iter(world).map(|(e, v)| (e, *v)).collect();
    arrange(world, found)
}

/// Vues 2D de la scène (entités `PlayerView` + `Transform`), avec leur caméra.
pub fn views_2d(world: &mut World, alpha: f32) -> Vec<(ActiveView, Camera2d)> {
    let mut q =
        world.query_filtered::<(Entity, &PlayerView), bevy_ecs::query::With<se_ecs::Transform>>();
    let found = q.iter(world).map(|(e, v)| (e, *v)).collect();
    arrange(world, found)
        .into_iter()
        .filter_map(|view| {
            let entity = world.get_entity(view.entity).ok()?;
            let center = interpolated_transform(&entity, alpha)?.translation;
            let height = entity.get::<PlayerView>()?.view_height;
            Some((view, Camera2d::new(center, height.clamp(0.1, 10_000.0))))
        })
        .collect()
}

/// Dessine les sprites d'une vue 2D.
///
/// # Errors
/// Voir [`se_render::SpriteRenderer::draw`].
pub fn draw_sprites(
    camera: &Camera2d,
    sprites: &[Sprite],
    view: SplitView<'_>,
) -> Result<(), RenderError> {
    view.sprites.draw(
        view.gpu,
        view.encoder,
        view.target,
        view.size,
        camera,
        sprites,
    )
}

/// Vues affichées, 3D ou 2D.
pub fn views(world: &mut World) -> Vec<ActiveView> {
    let views = views_3d(world);
    if views.is_empty() {
        views_2d(world, 1.0).into_iter().map(|(v, _)| v).collect()
    } else {
        views
    }
}

/// Texte à l'écran et le rectangle dont part sa position.
pub type PlacedLabel = (UiLabel, ViewRect);

/// Place chaque texte dans la vue de son joueur ; ceux d'un joueur sans vue sont retirés.
#[must_use]
pub fn place_labels(labels: Vec<UiLabel>, views: &[ActiveView]) -> Vec<PlacedLabel> {
    labels
        .into_iter()
        .filter_map(|label| {
            let rect = match label.player {
                0 => ViewRect::FULL,
                // Sans écran partagé, l'écran entier est la vue du premier joueur.
                1 if views.is_empty() => ViewRect::FULL,
                n => views.iter().find(|v| v.player == n)?.rect,
            };
            Some((label, rect))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::{Camera3d, Transform, Transform3d};

    #[test]
    fn only_present_players_share_the_screen() {
        let mut world = World::new();
        for player in [3, 1, 2, 4] {
            world.spawn((
                PlayerView::new(player),
                Camera3d::default(),
                Transform3d::IDENTITY,
            ));
        }
        assert_eq!(
            views_3d(&mut world).len(),
            4,
            "sans entrées : tout le monde"
        );
        let mut actions = ScriptActions::default();
        actions.set_player_count(2);
        world.insert_resource(actions);
        let views = views_3d(&mut world);
        assert_eq!(views.iter().map(|v| v.player).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(views[1].rect, ViewRect::new(0.5, 0.0, 0.5, 1.0));
    }

    #[test]
    fn labels_follow_their_player() {
        let mut world = World::new();
        for player in [1, 2] {
            world.spawn((
                PlayerView::new(player),
                Transform::from_xy(f32::from(player), 0.0),
            ));
        }
        let cameras = views_2d(&mut world, 1.0);
        assert_eq!(cameras[1].1.position.x, 2.0);
        let label = |player| UiLabel {
            player,
            ..UiLabel::new("vie")
        };
        let views = views(&mut world);
        let placed = place_labels(vec![label(0), label(2), label(3)], &views);
        assert_eq!(placed.len(), 2, "pas de vue pour le joueur 3");
        assert_eq!(placed[1].1.x, 0.5);
        assert_eq!(place_labels(vec![label(1)], &[])[0].1, ViewRect::FULL);
    }
}
