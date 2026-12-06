use bevy::{
    asset::AssetEvent,
    ecs::{
        message::MessageReader,
        resource::Resource,
        system::{Res, ResMut},
    },
};

use crate::{PointCloud, PointCloudServer, ServerPointClouds};

#[derive(Resource, Default)]
pub struct PointCloudServerTotalSize {
    pub(crate) total_size: usize,
}

/// Removes cached loaders and unregisters deleted point clouds from [`ServerPointClouds`].
pub fn cleanup_loaders(
    server: Res<PointCloudServer>,
    mut server_point_clouds: ResMut<ServerPointClouds>,
    mut events: MessageReader<AssetEvent<PointCloud>>,
) {
    let mut loaders = server.write_loaders();
    for event in events.read() {
        if let AssetEvent::Removed { id } = event {
            loaders.remove(id);
            server_point_clouds.ids.remove(id);
        }
    }
}
