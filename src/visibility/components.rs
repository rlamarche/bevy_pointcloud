use std::sync::Arc;

use bevy::{
    asset::{AssetId, Handle},
    ecs::{
        component::Component,
        entity::{Entity, EntityHashMap},
        reflect::ReflectComponent,
    },
    mesh::Mesh,
    reflect::{std_traits::ReflectDefault, Reflect},
};

use crate::{ChildIndex, ChildrenMask, NodeId, PointCloud, PointCloudChunk, PointCloudNode};

/// Level of detail of the octree point clouds seen by a camera, or by the shadow cascades of a
/// directional light.
#[derive(Clone, Debug, Component, Reflect)]
pub struct PointCloudVisibilitySettings {
    /// Minimum screen-space radius of a node, in pixels. `None`: no minimum.
    pub min_radius: Option<f32>,
    /// Maximum number of points selected. `None`: no maximum.
    ///
    /// The default (1 million) suits small devices such as phones: raise it on desktop GPUs for
    /// more detail.
    pub point_budget: Option<usize>,
    /// Deepest octree level selected. `None`: no limit.
    pub max_depth: Option<u32>,
}

impl Default for PointCloudVisibilitySettings {
    fn default() -> Self {
        Self {
            min_radius: Some(30.0),
            point_budget: Some(1_000_000),
            max_depth: None,
        }
    }
}

/// This component stores the visible nodes for each point cloud octree at view level (camera) in
/// "main world".
#[derive(Component, Clone, Debug, Default, Reflect)]
#[reflect(Component, Default, Clone)]
pub struct VisiblePointCloudOctreeEntities {
    #[reflect(ignore, clone)]
    pub entities: EntityHashMap<VisiblePointCloudOctreeEntity>,
    pub changed_this_frame: bool,
}

impl VisiblePointCloudOctreeEntities {
    pub fn get_mut(&mut self, entity: Entity) -> &mut VisiblePointCloudOctreeEntity {
        self.entities.entry(entity).or_default()
    }

    pub fn remove(&mut self, entity: &Entity) -> Option<VisiblePointCloudOctreeEntity> {
        self.entities.remove(entity)
    }

    pub fn clear_all(&mut self) {
        // Don't just nuke the hash table; we want to reuse allocations.
        for point_cloud_entities in self.entities.values_mut() {
            point_cloud_entities.asset_id = Default::default();
            point_cloud_entities.node_entities.clear();
        }
    }
}

#[derive(Component, Clone, Debug, Default, Reflect)]
#[reflect(Component, Default, Clone)]
pub struct VisiblePointCloudFlatEntities {
    #[reflect(ignore, clone)]
    pub entities: EntityHashMap<AssetId<PointCloud>>,
    pub changed_this_frame: bool,
}

impl VisiblePointCloudFlatEntities {
    pub fn clear(&mut self) {
        self.entities.clear();
    }
}

#[derive(Clone, Debug, Default)]
pub struct VisiblePointCloudOctreeEntity {
    pub asset_id: AssetId<PointCloud>,
    pub node_entities: Vec<VisiblePointCloudNodeEntity>,
}

/// Contains useful informations about a visible node
#[derive(Clone, Default, Debug)]
pub struct VisiblePointCloudNodeEntity {
    /// the corresponding chunk entity, if available
    pub id: NodeId,
    pub chunk_id: Option<AssetId<PointCloudChunk>>,
    pub name: Arc<str>,
    pub parent_id: Option<NodeId>,
    pub depth: u32,
    /// offset applied to point size
    pub offset: Option<f32>,
    pub child_index: ChildIndex,
    pub children: [usize; 8],
    pub children_mask: ChildrenMask,
    /// the larger, the more visible is this chunk (so prioritized)
    pub weight: f32,
    pub entity: Option<Entity>,
    pub mesh_asset_id: Option<AssetId<Mesh>>,
}

impl VisiblePointCloudNodeEntity {
    pub fn from_node_with_weight(value: &PointCloudNode, weight: f32) -> Self {
        VisiblePointCloudNodeEntity {
            id: value.id,
            chunk_id: value.chunk_handle.as_ref().map(Handle::id),
            name: value.name.clone(),
            parent_id: value.parent_id,
            depth: value.depth,
            offset: value.offset,
            child_index: value.child_index,
            children: [0_usize; 8],
            children_mask: ChildrenMask::empty(),
            weight,
            // Will be populated in [`update_point_clouds_visibility`] system.
            entity: None,
            // Will be populated in [`update_point_clouds_visibility`] system.
            mesh_asset_id: None,
        }
    }
}
// impl From<&PointCloudNode> for VisiblePointCloudNodeEntity {
//     fn from(value: &PointCloudNode) -> Self {
//         VisiblePointCloudNodeEntity {
//             id: value.id,
//             chunk_id: value.chunk.as_ref().map(Handle::id),
//             name: value.name.clone(),
//             parent_id: value.parent_id,
//             depth: value.depth,
//             child_index: value.child_index,
//             children: [0_usize; 8],
//             children_mask: ChildrenMask::empty(),
//             entity: None,
//         }
//     }
// }

/// This component stores the visible nodes for each octree at view level (camera) in "main world".
#[derive(Component)]
pub struct SkipPointCloudVisibility;
