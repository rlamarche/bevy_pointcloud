//! Load requests produced by the visibility passes and consumed by the point cloud server.
//!
//! These types live outside the `server` module so the visibility systems can be built without the
//! `server` feature: the requests are then simply discarded every frame.

use std::{
    cmp::Ordering,
    collections::BinaryHeap,
    hash::{Hash, Hasher},
};

#[cfg(feature = "server")]
use std::time::Duration;

#[cfg(feature = "server")]
use bevy::platform::time::Instant;
use bevy::{
    asset::AssetId,
    ecs::{component::Component, resource::Resource, schedule::SystemSet},
    platform::collections::{HashMap, HashSet},
};
use ordered_float::OrderedFloat;

use crate::{NodeId, PointCloud, PointCloudNodeKey};

/// A system set where commands accumulated when handling point cloud events are applied to the
/// world. So, depending on this system set will make sure that inserted components are available
/// (like Aabb for example).
///
/// [`Messages`]: bevy_ecs::message::Messages
#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
pub struct PointCloudServerSystems;

#[derive(Resource, Default)]
pub struct PointCloudLoadTasks {
    pub(crate) hierarchy_heap: BinaryHeap<WeightedPointCloudLoadTask>,
    pub(crate) chunk_heap: BinaryHeap<WeightedPointCloudLoadTask>,
    pub(crate) hierarchy_in_flight: HashSet<PointCloudNodeKey>,
    /// Maps an in-flight chunk load to the screen-space weight that motivated it, so the decoded
    /// chunk can be tracked for eviction before any visibility pass has seen it.
    pub(crate) chunk_in_flight: HashMap<PointCloudNodeKey, OrderedFloat<f32>>,
    /// Nodes whose last load (hierarchy or chunk) failed.
    #[cfg(feature = "server")]
    failures: HashMap<PointCloudNodeKey, LoadFailure>,
}

/// Failed loads of a node since its last successful one.
#[cfg(feature = "server")]
struct LoadFailure {
    count: u32,
    /// The load isn't retried before. Not based on `Time<Real>`, which lags one frame behind: this
    /// can be seconds in an app rendering on demand.
    retry_at: Instant,
}

/// Delay before retrying a load that failed once; doubled at each new failure.
#[cfg(feature = "server")]
const FIRST_RETRY_DELAY: Duration = Duration::from_millis(500);
#[cfg(feature = "server")]
const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

#[cfg(feature = "server")]
impl PointCloudLoadTasks {
    /// Delays the next load of `key`, which would otherwise be retried at the very next frame, over
    /// and over. Returns the delay.
    pub(crate) fn record_failure(&mut self, key: PointCloudNodeKey, now: Instant) -> Duration {
        let failure = self.failures.entry(key).or_insert(LoadFailure {
            count: 0,
            retry_at: now,
        });
        let delay = FIRST_RETRY_DELAY
            .saturating_mul(2u32.saturating_pow(failure.count))
            .min(MAX_RETRY_DELAY);
        failure.count = failure.count.saturating_add(1);
        failure.retry_at = now + delay;
        delay
    }

    pub(crate) fn record_success(&mut self, key: &PointCloudNodeKey) {
        self.failures.remove(key);
    }

    /// Whether `key` failed to load too recently to be retried.
    pub(crate) fn is_waiting_for_retry(&self, key: &PointCloudNodeKey, now: Instant) -> bool {
        self.failures
            .get(key)
            .is_some_and(|failure| now < failure.retry_at)
    }

    /// Forgets the failed loads of a removed point cloud.
    pub(crate) fn forget_failures(&mut self, id: AssetId<PointCloud>) {
        self.failures.retain(|key, _| key.id != id);
    }
}

#[derive(Clone, Debug)]
pub enum LoadRequestType {
    Hierarchy,
    Chunk,
}

impl PointCloudLoadTasks {
    /// Number of hierarchy loads currently running.
    pub fn hierarchy_loads_in_flight(&self) -> usize {
        self.hierarchy_in_flight.len()
    }

    /// Number of chunk loads currently running.
    pub fn chunk_loads_in_flight(&self) -> usize {
        self.chunk_in_flight.len()
    }

    /// Number of chunk loads requested this frame and not started yet.
    pub fn pending_chunk_loads(&self) -> usize {
        self.chunk_heap.len()
    }

    /// Number of hierarchy loads requested this frame and not started yet.
    pub fn pending_hierarchy_loads(&self) -> usize {
        self.hierarchy_heap.len()
    }

    /// Clear all pending load tasks, must be called every time the visibility check is done.
    /// Why we clear at every visibility check ? Because when the camera moves, node's loading priority change.
    /// And if a node is out of sight, it must be removed from this queue.
    /// It is simplier to clear all, than to track previously added nodes.
    pub fn clear(&mut self) {
        self.hierarchy_heap.clear();
        self.chunk_heap.clear();
    }

    /// Queue a load request either for a sub hierarchy, or a chunk.
    pub fn queue_load_request(
        &mut self,
        id: AssetId<PointCloud>,
        node_id: NodeId,
        weight: OrderedFloat<f32>,
        request_type: LoadRequestType,
    ) {
        let key = PointCloudNodeKey { id, node_id };

        match request_type {
            LoadRequestType::Hierarchy => {
                if !self.hierarchy_in_flight.contains(&key) {
                    self.hierarchy_heap.push(WeightedPointCloudLoadTask(
                        PointCloudLoadTask {
                            asset_id: id,
                            node_id,
                        },
                        weight,
                    ));
                }
            }
            LoadRequestType::Chunk => {
                if !self.chunk_in_flight.contains_key(&key) {
                    self.chunk_heap.push(WeightedPointCloudLoadTask(
                        PointCloudLoadTask {
                            asset_id: id,
                            node_id,
                        },
                        weight,
                    ));
                }
            }
        }
    }

    /// Returns the screen-space weight of the highest-priority chunk load request still pending,
    /// without removing it from the queue. Used by CPU eviction to decide whether an already
    /// CPU-resident chunk is clearly less important than one still waiting to be decoded, even
    /// while both are currently visible.
    ///
    /// Reflects the previous visibility pass' queue (`PointCloudServerSystems` runs before
    /// `PointCloudVisibilitySystems::CheckPointCloudNodesVisibility`, where
    /// `clear_point_cloud_load_tasks` clears it before the cameras and directional light cascades
    /// rebuild it), so it lags one frame behind the current camera position. This is a reasonable
    /// trade-off: the one case this matters most — CPU budget staying exceeded for many
    /// consecutive frames — is exactly where the queue is left untouched across frames, because
    /// `process_chunk_loads`'s own CPU budget gate returns before draining it.
    pub fn highest_chunk_load_weight(&self) -> Option<OrderedFloat<f32>> {
        self.chunk_heap.peek().map(|task| task.1)
    }
}

#[derive(Debug, Component)]
pub struct PointCloudLoadTask {
    pub asset_id: AssetId<PointCloud>,
    pub node_id: NodeId,
}

impl Hash for PointCloudLoadTask {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.asset_id.hash(state);
        self.node_id.hash(state);
    }
}

impl PartialEq<Self> for PointCloudLoadTask {
    fn eq(&self, other: &Self) -> bool {
        self.asset_id == other.asset_id && self.node_id == other.node_id
    }
}

impl Eq for PointCloudLoadTask {}

pub struct WeightedPointCloudLoadTask(pub PointCloudLoadTask, pub OrderedFloat<f32>);

impl PartialEq<Self> for WeightedPointCloudLoadTask {
    fn eq(&self, other: &Self) -> bool {
        self.1.eq(&other.1)
    }
}

impl Eq for WeightedPointCloudLoadTask {}

impl PartialOrd<Self> for WeightedPointCloudLoadTask {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for WeightedPointCloudLoadTask {
    fn cmp(&self, other: &Self) -> Ordering {
        self.1.cmp(&other.1)
    }
}

#[cfg(all(test, feature = "server"))]
mod tests {
    use super::*;

    #[test]
    fn failed_loads_are_retried_later_and_later() {
        let mut tasks = PointCloudLoadTasks::default();
        let key = PointCloudNodeKey {
            id: AssetId::default(),
            node_id: NodeId::default(),
        };
        let now = Instant::now();
        assert!(!tasks.is_waiting_for_retry(&key, now));

        assert_eq!(
            tasks.record_failure(key.clone(), now),
            Duration::from_millis(500)
        );
        assert!(tasks.is_waiting_for_retry(&key, now + Duration::from_millis(499)));
        assert!(!tasks.is_waiting_for_retry(&key, now + Duration::from_millis(500)));

        assert_eq!(
            tasks.record_failure(key.clone(), now),
            Duration::from_secs(1)
        );
        for _ in 0..100 {
            tasks.record_failure(key.clone(), now);
        }
        assert_eq!(tasks.record_failure(key.clone(), now), MAX_RETRY_DELAY);

        tasks.record_success(&key);
        assert_eq!(tasks.record_failure(key.clone(), now), FIRST_RETRY_DELAY);
        tasks.forget_failures(key.id);
        assert!(!tasks.is_waiting_for_retry(&key, now));
    }
}
