use std::cmp::Reverse;

use bevy::{asset::AssetId, ecs::resource::Resource, platform::collections::HashSet};
use ordered_float::OrderedFloat;
use priority_queue::PriorityQueue;

use crate::{PointCloud, PointCloudChunkKey};

/// Tracks point cloud assets managed by [`PointCloudServer`].
///
/// Systems use this registry to ignore point clouds loaded or owned by external modules.
#[derive(Resource, Default, Debug)]
pub struct ServerPointClouds {
    /// Asset identifiers belonging to point clouds managed by the server.
    pub ids: HashSet<AssetId<PointCloud>>,
}

/// Eviction priority key for a GPU-resident octree node.
/// Wrapped in `Reverse` inside the max-heap so the oldest unseen node
/// (smallest `last_seen_elapsed`) and smallest screen-space `weight` pop first.
#[derive(Clone, Copy, Debug)]
pub struct NodeUploadPriority {
    /// Screen-space size weight of the node.
    pub weight: OrderedFloat<f32>,
    /// Timestamp (`Time::<Real>::elapsed().as_millis()`) when the node was last seen.
    pub last_seen_elapsed: u128,
}

impl PartialEq for NodeUploadPriority {
    fn eq(&self, other: &Self) -> bool {
        self.weight == other.weight
    }
}

impl Eq for NodeUploadPriority {}

impl PartialOrd for NodeUploadPriority {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for NodeUploadPriority {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.weight.cmp(&other.weight)
    }
}

/// Queue of CPU-resident point cloud chunks eligible for GPU upload during the current frame.
#[derive(Resource, Default, Debug)]
pub struct GpuUploadQueue {
    queue: PriorityQueue<PointCloudChunkKey, NodeUploadPriority>,
}

impl GpuUploadQueue {
    /// Clears all queued nodes at the start of a new frame/iteration.
    pub fn clear(&mut self) {
        self.queue.clear();
    }

    /// Inserts a node or updates its priority only if the new weight is strictly greater
    /// than any weight already stored for this key.
    pub fn push_or_upgrade(
        &mut self,
        key: PointCloudChunkKey,
        weight: f32,
        last_seen_elapsed: u128,
    ) {
        let candidate = NodeUploadPriority {
            weight: weight.into(),
            last_seen_elapsed,
        };

        if !self.queue.change_priority_by(&key, |priority| {
            if candidate > *priority {
                *priority = candidate;
            }
        }) {
            self.queue.push(key, candidate);
        }
    }

    /// Pops the highest-priority node (largest screen-space weight) for GPU upload.
    pub fn pop_highest_priority(&mut self) -> Option<(PointCloudChunkKey, NodeUploadPriority)> {
        self.queue.pop()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }
}

/// Eviction priority key for a GPU-resident octree node.
/// Wrapped in `Reverse` inside the max-heap so the oldest unseen node
/// (smallest `last_seen_elapsed`) and smallest screen-space `weight` pop first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeEvictionPriority {
    /// Timestamp (`Time::<Real>::elapsed().as_millis()`) when the node was last seen.
    pub last_seen_elapsed: u128,
    /// Screen-space size weight of the node.
    pub weight: OrderedFloat<f32>,
}

/// Queue of GPU-resident point cloud chunks ordered for eviction.
#[derive(Resource, Default)]
pub struct GpuEvictionQueue {
    pub(crate) eviction_queue: PriorityQueue<PointCloudChunkKey, Reverse<NodeEvictionPriority>>,
}

impl GpuEvictionQueue {
    /// Marks a visible node as seen at `now_elapsed` and updates its screen-space weight.
    /// Keeps the larger weight if the node is already queued with a higher weight.
    pub fn record_visible_node(&mut self, key: PointCloudChunkKey, now_elapsed: u128, weight: f32) {
        let candidate_weight = OrderedFloat(weight);

        // Returns `false` if the key is not in the queue yet; otherwise updates
        // `last_seen_elapsed` and preserves the higher screen-space weight.
        if !self
            .eviction_queue
            .change_priority_by(&key, |reverse_prio| {
                let current = &mut reverse_prio.0;
                current.last_seen_elapsed = now_elapsed;
                if candidate_weight > current.weight {
                    current.weight = candidate_weight;
                }
            })
        {
            self.eviction_queue.push(
                key,
                Reverse(NodeEvictionPriority {
                    last_seen_elapsed: now_elapsed,
                    weight: candidate_weight,
                }),
            );
        }
    }

    /// Updates only the `last_seen_elapsed` timestamp for an already queued node
    /// without altering its stored `weight`.
    pub fn touch_last_seen(&mut self, key: &PointCloudChunkKey, now_elapsed: u128) -> bool {
        self.eviction_queue.change_priority_by(key, |reverse_prio| {
            reverse_prio.0.last_seen_elapsed = now_elapsed;
        })
    }

    /// Pops the highest-priority node to evict, along with its eviction priority metadata.
    pub fn pop_eviction_candidate(&mut self) -> Option<(PointCloudChunkKey, NodeEvictionPriority)> {
        self.eviction_queue
            .pop()
            .map(|(key, Reverse(priority))| (key, priority))
    }

    /// Pops the highest-priority eviction candidate only if `predicate` returns `true`.
    /// Leaves the node in the queue if the predicate rejects it.
    pub fn pop_eviction_candidate_if<F>(
        &mut self,
        predicate: F,
    ) -> Option<(PointCloudChunkKey, NodeEvictionPriority)>
    where
        F: FnOnce(&PointCloudChunkKey, &NodeEvictionPriority) -> bool,
    {
        self.eviction_queue
            .pop_if(|key, Reverse(priority)| predicate(key, priority))
            .map(|(key, Reverse(priority))| (key, priority))
    }
}
