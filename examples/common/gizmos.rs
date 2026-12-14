//! Draws the bounds of the octree nodes visible from each view (`B` toggles).

use bevy::{color::palettes::css::RED, prelude::*};
use bevy_pointcloud::{prelude::*, VisiblePointCloudOctreeEntities};

/// Plugin drawing node bounds when [`ShowNodeBounds`] is enabled.
pub struct NodeBoundsPlugin;

impl Plugin for NodeBoundsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShowNodeBounds>().add_systems(
            Update,
            (
                toggle_node_bounds.run_if(not(super::ui::is_typing)),
                draw_node_bounds.run_if(|show: Res<ShowNodeBounds>| show.0),
            ),
        );
    }
}

/// Whether the bounds of the visible nodes are drawn.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct ShowNodeBounds(pub bool);

fn toggle_node_bounds(keyboard: Res<ButtonInput<KeyCode>>, mut show: ResMut<ShowNodeBounds>) {
    if keyboard.just_pressed(KeyCode::KeyB) {
        show.0 = !show.0;
    }
}

fn draw_node_bounds(
    point_clouds: Res<Assets<PointCloud>>,
    entities: Query<&GlobalTransform, With<PointCloud3d>>,
    views: Query<&VisiblePointCloudOctreeEntities>,
    mut gizmos: Gizmos,
) {
    for visible in &views {
        for (entity, visible_point_cloud) in &visible.entities {
            let Ok(global_transform) = entities.get(*entity) else {
                continue;
            };
            let Some(octree) = point_clouds
                .get(visible_point_cloud.asset_id)
                .and_then(|point_cloud| point_cloud.topology.as_octree())
            else {
                continue;
            };
            for visible_node in &visible_point_cloud.node_entities {
                let Some(aabb) = octree
                    .get_node(visible_node.id)
                    .and_then(|node| node.aabb.as_ref())
                else {
                    continue;
                };
                let local = Transform::from_translation(aabb.center.into())
                    .with_scale((aabb.half_extents * 2.0).into());
                gizmos.cube(global_transform.mul_transform(local), RED);
            }
        }
    }
}
