use std::{
    cmp::Reverse,
    ops::{Deref, DerefMut},
};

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
    /// Whether uploads stopped this frame because nothing could be evicted to make room for the
    /// next chunk (which was popped: an empty queue doesn't mean that nothing is waiting).
    pub(crate) blocked_by_budget: bool,
}

impl GpuUploadQueue {
    /// Clears all queued nodes at the start of a new frame/iteration.
    pub fn clear(&mut self) {
        self.queue.clear();
        self.blocked_by_budget = false;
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

    /// Returns `true` if the chunk is currently queued for GPU upload.
    pub fn contains(&self, key: &PointCloudChunkKey) -> bool {
        self.queue.get(key).is_some()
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

/// Point cloud chunks ordered for eviction: the oldest unseen node, then the smallest
/// screen-space weight, then the deepest node pop first.
#[derive(Default)]
pub struct EvictionQueue {
    pub(crate) eviction_queue: PriorityQueue<PointCloudChunkKey, Reverse<NodeEvictionPriority>>,
}

impl EvictionQueue {
    /// Marks a node as seen at `now_elapsed` and updates its screen-space weight.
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

    /// Whether a chunk left the view less than `grace_period_ms` ago: it isn't stale yet, but it
    /// will be soon, without anything else changing.
    pub(crate) fn has_chunk_about_to_be_stale(
        &self,
        now_elapsed: u128,
        grace_period_ms: u128,
    ) -> bool {
        self.eviction_queue.iter().any(|(_, Reverse(priority))| {
            let unseen_ms = now_elapsed.saturating_sub(priority.last_seen_elapsed);
            unseen_ms > 0 && unseen_ms < grace_period_ms
        })
    }

    /// Pops the highest-priority node to evict, along with its eviction priority metadata.
    pub fn pop_eviction_candidate(&mut self) -> Option<(PointCloudChunkKey, NodeEvictionPriority)> {
        self.eviction_queue
            .pop()
            .map(|(key, Reverse(priority))| (key, priority))
    }

    /// Pops the highest-priority candidate for which `predicate` returns `true`, skipping past
    /// (but keeping in the queue, at their original priority) any higher-priority candidates
    /// that fail it.
    ///
    /// The scan matters because the eviction predicates are *not* monotonic with the queue's own
    /// ordering (recency, then weight, then depth): "is this chunk a leaf" is a structural
    /// property of the octree, and "is this chunk clearly worse than the chunk that wants its
    /// memory" mixes staleness with a weight comparison against one specific candidate. Stopping
    /// at the topmost entry would let a single rejected candidate sit at the top of the queue
    /// forever, silently blocking eviction of perfectly evictable chunks right behind it.
    pub fn pop_first_evictable<F>(
        &mut self,
        mut predicate: F,
    ) -> Option<(PointCloudChunkKey, NodeEvictionPriority)>
    where
        F: FnMut(&PointCloudChunkKey, &NodeEvictionPriority) -> bool,
    {
        let mut skipped = Vec::new();

        let found = loop {
            let Some((key, Reverse(priority))) = self.eviction_queue.pop() else {
                break None;
            };
            if predicate(&key, &priority) {
                break Some((key, priority));
            }
            skipped.push((key, Reverse(priority)));
        };

        for (key, priority) in skipped {
            self.eviction_queue.push(key, priority);
        }

        found
    }
}

/// Queue of GPU-resident point cloud chunks ordered for eviction.
#[derive(Resource, Default)]
pub struct GpuEvictionQueue(pub(crate) EvictionQueue);

impl Deref for GpuEvictionQueue {
    type Target = EvictionQueue;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for GpuEvictionQueue {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Queue of CPU-resident point cloud chunks (chunks with a decoded `mesh`) ordered for eviction
/// from CPU memory.
#[derive(Resource, Default)]
pub struct CpuEvictionQueue {
    pub(crate) queue: EvictionQueue,
    /// Highest screen-space weight among chunks still waiting to be CPU-decoded this frame (see
    /// [`PointCloudLoadTasks::highest_chunk_load_weight`](crate::PointCloudLoadTasks::highest_chunk_load_weight)).
    /// Set once per frame directly by callers. Lets eviction free room for a pending chunk that
    /// clearly outweighs an already CPU-resident one, even while both are visible — without this,
    /// a low-weight chunk that stays continuously visible can never be evicted (its
    /// `last_seen_elapsed` never goes stale), permanently starving a more important chunk that
    /// shares the same frustum.
    pub(crate) highest_pending_load_weight: Option<OrderedFloat<f32>>,
}

impl Deref for CpuEvictionQueue {
    type Target = EvictionQueue;

    fn deref(&self) -> &Self::Target {
        &self.queue
    }
}

impl DerefMut for CpuEvictionQueue {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.queue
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
        let mut queue = EvictionQueue::default();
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
        let mut queue = EvictionQueue::default();
        queue.record_visible_node(key(1), 10, f32::MAX, 1);
        // Same frame, another view: the larger weight is kept.
        queue.record_visible_node(key(1), 10, 5.0, 1);
        queue.record_visible_node(key(1), 20, 5.0, 1);

        let (_, priority) = queue.pop_eviction_candidate().unwrap();
        assert_eq!(priority.weight, OrderedFloat(5.0));
        assert_eq!(priority.last_seen_elapsed, 20);
    }

    #[test]
    fn pop_first_evictable_skips_rejected_older_entries() {
        let (old_non_leaf, newer_leaf) = (key(1), key(2));
        let mut queue = EvictionQueue::default();
        queue.record_visible_node(old_non_leaf.clone(), 10, f32::MAX, 1);
        queue.record_visible_node(newer_leaf.clone(), 20, f32::MAX, 2);

        // `old_non_leaf` is older, so it would normally be popped first, but it fails the
        // predicate (simulating a non-leaf chunk with a still-resident child). The scan must
        // keep going instead of stopping at the first rejection.
        let (evicted, _) = queue
            .pop_first_evictable(|key, _| *key == newer_leaf)
            .expect("a later, evictable candidate should still be found");
        assert_eq!(evicted, newer_leaf);

        // The rejected candidate is still in the queue, at its original priority.
        assert_eq!(queue.pop_eviction_candidate().unwrap().0, old_non_leaf);
    }

    #[test]
    fn pop_first_evictable_returns_none_and_restores_queue_when_nothing_matches() {
        let mut queue = EvictionQueue::default();
        queue.record_visible_node(key(1), 10, f32::MAX, 1);
        queue.record_visible_node(key(2), 20, f32::MAX, 2);

        assert!(queue.pop_first_evictable(|_, _| false).is_none());

        // Both candidates are still present, in their original priority order.
        assert_eq!(queue.pop_eviction_candidate().unwrap().0, key(1));
        assert_eq!(queue.pop_eviction_candidate().unwrap().0, key(2));
    }
}
