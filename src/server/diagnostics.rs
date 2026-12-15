//! Diagnostics and runtime settings validation of the point cloud server.

use bevy::{
    diagnostic::{
        Diagnostic, DiagnosticPath, Diagnostics, RegisterDiagnostic, DEFAULT_MAX_HISTORY_LENGTH,
    },
    log::warn,
    prelude::*,
};

use super::{
    GpuUploadQueue, PointCloudCpuServerTotalSize, PointCloudServerSettings,
    PointCloudServerTotalSize,
};
use crate::PointCloudLoadTasks;

/// Publishes the residency and streaming state of the point cloud server as diagnostics.
///
/// Not added by [`PointCloudPlugin`](crate::PointCloudPlugin): add it next to
/// `FrameTimeDiagnosticsPlugin` & co when you want to display these values.
pub struct PointCloudServerDiagnosticsPlugin;

impl PointCloudServerDiagnosticsPlugin {
    /// Bytes of chunk vertex buffers resident in GPU memory.
    pub const GPU_RESIDENT: DiagnosticPath = DiagnosticPath::const_new("pcl_server_gpu_resident");
    /// Bytes of chunk payloads resident in CPU memory.
    pub const CPU_RESIDENT: DiagnosticPath = DiagnosticPath::const_new("pcl_server_cpu_resident");
    /// Chunks waiting for a GPU upload.
    pub const UPLOAD_QUEUE: DiagnosticPath = DiagnosticPath::const_new("pcl_server_upload_queue");
    /// Chunk loads currently running.
    pub const CHUNK_LOADS: DiagnosticPath = DiagnosticPath::const_new("pcl_server_chunk_loads");
    /// Chunk loads requested this frame and not started yet.
    pub const PENDING_CHUNK_LOADS: DiagnosticPath =
        DiagnosticPath::const_new("pcl_server_pending_chunk_loads");
}

impl Plugin for PointCloudServerDiagnosticsPlugin {
    fn build(&self, app: &mut App) {
        for (path, suffix) in [
            (Self::GPU_RESIDENT, " MiB"),
            (Self::CPU_RESIDENT, " MiB"),
            (Self::UPLOAD_QUEUE, " chunks"),
            (Self::CHUNK_LOADS, " chunks"),
            (Self::PENDING_CHUNK_LOADS, " chunks"),
        ] {
            app.register_diagnostic(
                Diagnostic::new(path)
                    .with_suffix(suffix)
                    .with_max_history_length(DEFAULT_MAX_HISTORY_LENGTH)
                    .with_smoothing_factor(0.0),
            );
        }
        app.add_systems(Last, record_server_diagnostics);
    }
}

const MIB: f64 = 1024.0 * 1024.0;

fn record_server_diagnostics(
    mut diagnostics: Diagnostics,
    gpu_size: Res<PointCloudServerTotalSize>,
    cpu_size: Res<PointCloudCpuServerTotalSize>,
    upload_queue: Res<GpuUploadQueue>,
    load_tasks: Res<PointCloudLoadTasks>,
) {
    use PointCloudServerDiagnosticsPlugin as P;
    diagnostics.add_measurement(&P::GPU_RESIDENT, || gpu_size.total_size() as f64 / MIB);
    diagnostics.add_measurement(&P::CPU_RESIDENT, || cpu_size.total_size() as f64 / MIB);
    diagnostics.add_measurement(&P::UPLOAD_QUEUE, || upload_queue.len() as f64);
    diagnostics.add_measurement(&P::CHUNK_LOADS, || {
        load_tasks.chunk_loads_in_flight() as f64
    });
    diagnostics.add_measurement(&P::PENDING_CHUNK_LOADS, || {
        load_tasks.pending_chunk_loads() as f64
    });
}

/// Enforces `max_cpu_size >= max_size` when [`PointCloudServerSettings`] is replaced or modified
/// after the plugin is built (GPU residency is a subset of CPU residency).
pub(crate) fn clamp_server_settings(mut settings: ResMut<PointCloudServerSettings>) {
    if settings.max_cpu_size < settings.max_size {
        warn!(
            "max_cpu_size ({} bytes) is smaller than max_size ({} bytes); a GPU-resident chunk's \
             mesh is always also CPU-resident, so clamping max_cpu_size up to max_size.",
            settings.max_cpu_size, settings.max_size
        );
        settings.max_cpu_size = settings.max_size;
    }
}
