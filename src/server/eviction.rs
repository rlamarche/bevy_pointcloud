use std::cmp::Reverse;

use bevy::{
    asset::AssetEvent,
    ecs::{
        message::MessageReader,
        resource::Resource,
        system::{Res, ResMut},
    },
    time::{Real, Time},
};
use priority_queue::PriorityQueue;

use crate::{
    GlobalVisiblePointCloudNodes, PointCloud, PointCloudChunkKey, PointCloudNodeKey,
    PointCloudServer,
};

#[derive(Resource, Default)]
pub struct PointCloudTotalSize {
    pub(crate) total_size: usize,
}

/// This resource contains a priority queue to determine which nodes to evict first.
/// Nodes that are seen less recently are first in this queue.
#[derive(Resource, Default)]
pub struct PointCloudServerEvictionQueue {
    pub(crate) eviction_queue: PriorityQueue<PointCloudNodeKey, Reverse<u128>>,
}

// TODO: remove this now useless resource
#[derive(Resource, Default)]
pub struct PointCloudTracking {
    pub(crate) loaded_chunks: Vec<PointCloudChunkKey>,
}

/// Remove loader from cache upon point cloud asset removal
pub fn cleanup_loaders(
    server: Res<PointCloudServer>,
    mut events: MessageReader<AssetEvent<PointCloud>>,
) {
    let mut loaders = server.write_loaders();
    for event in events.read() {
        if let AssetEvent::Removed { id } = event {
            loaders.remove(id);
        }
    }
}

/// This system update the point cloud node eviction queue with latest informations
/// TODO: remove this useless system
pub fn update_point_cloud_server_node_eviction_queue(
    mut point_cloud_node_eviction_queue: ResMut<PointCloudServerEvictionQueue>,
    global_visible_point_cloud_nodes: Res<GlobalVisiblePointCloudNodes>,
    time: Res<Time<Real>>,
) {
    let elapsed = time.elapsed().as_millis();
    let eviction_queue = &mut point_cloud_node_eviction_queue.eviction_queue;

    for (key, _) in &global_visible_point_cloud_nodes.visible_nodes {
        eviction_queue.push(key.clone(), Reverse(elapsed));
    }
}
