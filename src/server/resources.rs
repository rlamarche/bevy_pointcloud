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

/// Upload priority key for a CPU-resident octree node.
/// The largest screen-space `weight` pops first, then the shallowest node, so that a parent is
/// uploaded before its children.
#[derive(Clone, Copy, Debug)]
pub struct NodeUploadPriority {
    /// Screen-space size weight of the node.
    pub weight: OrderedFloat<f32>,
    /// Timestamp (`Time::<Real>::elapsed().as_millis()`) when the node was last seen.
    pub last_seen_elapsed: u128,
    /// Depth of the node in the octree.
    pub depth: u32,
}

impl PartialEq for NodeUploadPriority {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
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
        self.weight
            .cmp(&other.weight)
            .then_with(|| other.depth.cmp(&self.depth))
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
        depth: u32,
    ) {
        let candidate = NodeUploadPriority {
            weight: weight.into(),
            last_seen_elapsed,
            depth,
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
/// (smallest `last_seen_elapsed`), then the smallest screen-space `weight`, then the deepest
/// node pop first. A child is therefore always evicted before its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeEvictionPriority {
    /// Timestamp (`Time::<Real>::elapsed().as_millis()`) when the node was last seen.
    pub last_seen_elapsed: u128,
    /// Screen-space size weight of the node.
    pub weight: OrderedFloat<f32>,
    /// Depth of the node in the octree, reversed so that deeper nodes are evicted first.
    pub depth: Reverse<u32>,
}

/// Queue of GPU-resident point cloud chunks ordered for eviction.
#[derive(Resource, Default)]
pub struct GpuEvictionQueue {
    pub(crate) eviction_queue: PriorityQueue<PointCloudChunkKey, Reverse<NodeEvictionPriority>>,
}

impl GpuEvictionQueue {
    /// Marks a visible node as seen at `now_elapsed` and updates its screen-space weight.
    /// The weight of an earlier frame is replaced. When the node is recorded several times in the
    /// same frame (several views), the larger weight is kept.
    pub fn record_visible_node(
        &mut self,
        key: PointCloudChunkKey,
        now_elapsed: u128,
        weight: f32,
        depth: u32,
    ) {
        let candidate_weight = OrderedFloat(weight);

        // Returns `false` if the key is not in the queue yet; otherwise updates its priority.
        if !self
            .eviction_queue
            .change_priority_by(&key, |reverse_prio| {
                let current = &mut reverse_prio.0;
                if current.last_seen_elapsed != now_elapsed || candidate_weight > current.weight {
                    current.weight = candidate_weight;
                }
                current.last_seen_elapsed = now_elapsed;
            })
        {
            self.eviction_queue.push(
                key,
                Reverse(NodeEvictionPriority {
                    last_seen_elapsed: now_elapsed,
                    weight: candidate_weight,
                    depth: Reverse(depth),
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

#[cfg(test)]
mod tests {
    use bevy::asset::{uuid::Uuid, AssetId};

    use super::*;

    fn key(chunk: u128) -> PointCloudChunkKey {
        let chunk_id = AssetId::Uuid {
            uuid: Uuid::from_u128(chunk),
        };
        (AssetId::default(), chunk_id).into()
    }

    #[test]
    fn child_is_evicted_before_parent_on_equal_weights() {
        let (parent, child) = (key(1), key(2));
        let mut queue = GpuEvictionQueue::default();
        queue.record_visible_node(parent.clone(), 10, f32::MAX, 1);
        queue.record_visible_node(child.clone(), 10, f32::MAX, 2);

        assert_eq!(queue.pop_eviction_candidate().unwrap().0, child);
        assert_eq!(queue.pop_eviction_candidate().unwrap().0, parent);
    }

    #[test]
    fn parent_is_uploaded_before_child_on_equal_weights() {
        let (parent, child) = (key(1), key(2));
        let mut queue = GpuUploadQueue::default();
        queue.push_or_upgrade(child.clone(), f32::MAX, 10, 2);
        queue.push_or_upgrade(parent.clone(), f32::MAX, 10, 1);

        assert_eq!(queue.pop_highest_priority().unwrap().0, parent);
        assert_eq!(queue.pop_highest_priority().unwrap().0, child);
    }

    #[test]
    fn eviction_weight_follows_the_current_frame() {
        let mut queue = GpuEvictionQueue::default();
        queue.record_visible_node(key(1), 10, f32::MAX, 1);
        // Same frame, another view: the larger weight is kept.
        queue.record_visible_node(key(1), 10, 5.0, 1);
        queue.record_visible_node(key(1), 20, 5.0, 1);

        let (_, priority) = queue.pop_eviction_candidate().unwrap();
        assert_eq!(priority.weight, OrderedFloat(5.0));
        assert_eq!(priority.last_seen_elapsed, 20);
    }
}
