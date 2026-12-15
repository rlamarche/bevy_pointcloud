use std::io::Cursor;

use bevy::{
    app::{App, Plugin},
    asset::{AssetApp, AssetLoader, RenderAssetUsages},
    camera::primitives::Aabb,
    log::warn,
    math::Vec3,
    mesh::{Mesh, VertexAttributeValues},
    reflect::TypePath,
};
use thiserror::Error;

use crate::{
    ByteSource, ByteSourceError, ChunkLoadResult, InsertNodeParams, OctreeError,
    OctreeHierarchyBuilder, OctreeLoader, PointCloud, PointCloudChunk, PointCloudChunkTopology,
    PointCloudNodeStatus, PointCloudTopology,
};

/// Naive implementation of a las loader because it loads the las file completely in memory
pub struct LasLoaderPlugin;

impl Plugin for LasLoaderPlugin {
    fn build(&self, app: &mut App) {
        app.register_asset_loader(LasAssetLoader);
    }
}

/// An error that occurs when loading a glTF file.
#[derive(Error, Debug)]
pub enum LasLoaderError {
    /// Failed to load a file.
    #[error("failed to read las: {0}")]
    LoadError(#[from] las::Error),
    /// Failed to load a file.
    #[error("failed to load source: {0}")]
    ByteSource(#[from] ByteSourceError),
    /// Failed to load a file.
    #[error("failed to load file: {0}")]
    Io(#[from] std::io::Error),

    #[error("octree topology error: {0}")]
    Octree(#[from] OctreeError),
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct LasLoaderSettings {
    pub load_normals: bool,
    pub load_colors: bool,
    pub min_color: f32,
    pub max_color: f32,
}

impl Default for LasLoaderSettings {
    fn default() -> Self {
        Self {
            load_normals: false,
            load_colors: true,
            min_color: 0.0,
            max_color: 65535.0,
        }
    }
}

#[derive(TypePath)]
pub struct LasLoader<S> {
    source: S,
}

impl<S: ByteSource> From<S> for LasLoader<S> {
    fn from(source: S) -> Self {
        Self { source }
    }
}

impl<S: ByteSource> OctreeLoader for LasLoader<S> {
    type Source = S;
    type Hierarchy = usize; // just the number of points for faster allocations
    type Error = LasLoaderError;
    type Settings = ();

    async fn from_source(
        source: Self::Source,
        _settings: Self::Settings,
    ) -> Result<Self, Self::Error> {
        Ok(Self::from(source))
    }

    async fn load_initial_hierarchy(
        &self,
        builder: &mut OctreeHierarchyBuilder<Self::Hierarchy>,
    ) -> Result<(), Self::Error> {
        // TODO find an async las impl that doesn't need to own the data
        let data = self.source.read_to_end(0).await?;
        let cursor = Cursor::new(data);
        let mut las_reader = las::Reader::new(cursor)?;

        let mut min = Vec3::new(f32::MAX, f32::MAX, f32::MAX);
        let mut max = Vec3::new(f32::MIN, f32::MIN, f32::MIN);
        let mut point_count = 0;

        for point in las_reader.read_all()?.points() {
            let point = point?;
            let vec = Vec3::new(point.x as f32, point.y as f32, point.z as f32);

            min = min.min(vec);
            max = max.max(vec);
            point_count += 1;
        }

        let aabb = Aabb::from_min_max(min, max);

        builder.insert_root(
            InsertNodeParams {
                status: PointCloudNodeStatus::Loaded,
                point_count,
                aabb: Some(aabb),
            },
            point_count,
        )?;

        Ok(())
    }

    async fn load_chunk(
        &self,
        &point_count: &Self::Hierarchy,
    ) -> Result<ChunkLoadResult, Self::Error> {
        let data = self.source.read_to_end(0).await?;
        let cursor = Cursor::new(data);
        let mut las_reader = las::Reader::new(cursor)?;

        let mut positions = Vec::with_capacity(point_count);
        let mut colors = Vec::with_capacity(point_count);

        for point in las_reader.read_all()?.points() {
            let point = match point {
                Ok(point) => point,
                Err(e) => {
                    warn!("An error occured while parsing a point: {:#}", e);
                    continue;
                }
            };

            positions.push([point.x as f32, point.y as f32, point.z as f32]);
            if let Some(color) = &point.color {
                colors.push([
                    color.red as f32 / u16::MAX as f32,
                    color.green as f32 / u16::MAX as f32,
                    color.blue as f32 / u16::MAX as f32,
                    1.0,
                ]);
            } else {
                // Opaque black, as in the COPC and Potree loaders: alpha 0 points are discarded.
                colors.push([0.0, 0.0, 0.0, 1.0]);
            }
        }

        let mesh = Mesh::new(
            bevy::mesh::PrimitiveTopology::PointList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_POSITION,
            VertexAttributeValues::Float32x3(positions),
        )
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_COLOR,
            VertexAttributeValues::Float32x4(colors),
        );

        Ok(ChunkLoadResult {
            mesh: Some(mesh),
            offset: None,
            final_point_count: point_count,
        })
    }
}

#[derive(TypePath)]
pub struct LasAssetLoader;

impl AssetLoader for LasAssetLoader {
    type Asset = PointCloud;

    type Settings = LasLoaderSettings;

    type Error = LasLoaderError;

    async fn load(
        &self,
        reader: &mut dyn bevy::asset::io::Reader,
        settings: &Self::Settings,
        load_context: &mut bevy::asset::LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let reader = Cursor::new(bytes);

        let mut las_reader = las::Reader::new(reader)?;
        let header = las_reader.header();
        let point_count = header.number_of_points() as usize;
        let bounds = header.bounds();
        let aabb = Aabb::from_min_max(
            Vec3::new(
                bounds.min.x as f32,
                bounds.min.y as f32,
                bounds.min.z as f32,
            ),
            Vec3::new(
                bounds.max.x as f32,
                bounds.max.y as f32,
                bounds.max.z as f32,
            ),
        );

        let mesh = load_points_as_mesh(point_count, &mut las_reader, settings)?;
        let vertex_buffer_size = mesh.get_vertex_buffer_size();

        let mesh_handle = load_context.add_labeled_asset("mesh", mesh);
        let chunk_handle = load_context.add_labeled_asset(
            "chunk",
            PointCloudChunk {
                topology: PointCloudChunkTopology::Flat,
                point_count,
                mesh: None,
                mesh_handle: Some(mesh_handle),
                aabb: Some(aabb),
                vertex_buffer_size,
            },
        );

        Ok(PointCloud {
            aabb: Some(aabb),
            spacing: None,
            topology: PointCloudTopology::Flat(chunk_handle),
        })
    }

    fn extensions(&self) -> &[&str] {
        &["las", "laz"]
    }
}

fn load_points_as_mesh(
    point_count: usize,
    las_reader: &mut las::Reader,
    settings: &LasLoaderSettings,
) -> Result<Mesh, las::Error> {
    let header = las_reader.header();

    let mut positions = Vec::with_capacity(point_count);
    let mut maybe_colors = if header.point_format().has_color && settings.load_colors {
        Some(Vec::with_capacity(point_count))
    } else {
        None
    };

    let mut maybe_normals: Option<Vec<[f32; 3]>> =
        // assume normals are stored in extra bytes in f32 format
        // TODO: add an option to load normals from double ?
        if settings.load_normals && header.point_format().extra_bytes >= 3 * size_of::<f32>() as u16 {
            Some(Vec::with_capacity(point_count))
        } else {
            None
        };

    let color_diff = settings.max_color - settings.min_color;

    for point in las_reader.read_all()?.points() {
        let point = match point {
            Ok(point) => point,
            Err(e) => {
                warn!("An error occured while parsing a point: {:#}", e);
                continue;
            }
        };

        positions.push([point.x as f32, point.y as f32, point.z as f32]);
        if let Some(colors) = &mut maybe_colors {
            if let Some(color) = &point.color {
                colors.push([
                    (color.red as f32 - settings.min_color) / color_diff,
                    (color.green as f32 - settings.min_color) / color_diff,
                    (color.blue as f32 - settings.min_color) / color_diff,
                    1.0,
                ]);
            } else {
                // Opaque black, as in the COPC and Potree loaders: alpha 0 points are discarded.
                colors.push([0.0, 0.0, 0.0, 1.0]);
            }
        }
        if let Some(normals) = &mut maybe_normals {
            if point.extra_bytes.len() >= size_of::<f32>() * 3 {
                normals.push(*bytemuck::from_bytes(
                    &point.extra_bytes[0..size_of::<f32>() * 3],
                ));
            } else {
                normals.push([0.0, 0.0, 0.0]);
            }
        }
    }

    let mut mesh = Mesh::new(
        bevy::mesh::PrimitiveTopology::PointList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        VertexAttributeValues::Float32x3(positions),
    );

    if let Some(colors) = maybe_colors {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_COLOR,
            VertexAttributeValues::Float32x4(colors),
        );
    }

    if let Some(normals) = maybe_normals {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_NORMAL,
            VertexAttributeValues::Float32x3(normals),
        );
    }

    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use bevy::{
        mesh::{Mesh, VertexAttributeValues},
        tasks::block_on,
    };
    use las::{point::Format, Builder, Color, Point, Writer};

    use super::{load_points_as_mesh, LasLoader, LasLoaderSettings};
    use crate::{OctreeHierarchyBuilder, OctreeLoader};

    /// An in-memory LAS file with 3 points.
    fn las_file(has_color: bool, extra_bytes: u16) -> Vec<u8> {
        let mut builder = Builder::from((1, 4));
        let mut format = Format::new(if has_color { 2 } else { 0 }).unwrap();
        format.extra_bytes = extra_bytes;
        builder.point_format = format;
        let header = builder.into_header().unwrap();
        let mut writer = Writer::new(Cursor::new(Vec::new()), header).unwrap();
        for i in 0..3 {
            let normal: [f32; 3] = [0.0, 0.0, 1.0];
            let mut extra = bytemuck::cast_slice::<f32, u8>(&normal).to_vec();
            extra.resize(extra_bytes as usize, 0);
            writer
                .write_point(Point {
                    x: i as f64,
                    y: 0.0,
                    z: 0.0,
                    color: has_color.then_some(Color::new(65535, 0, 0)),
                    extra_bytes: extra,
                    ..Default::default()
                })
                .unwrap();
        }
        writer.into_inner().unwrap().into_inner()
    }

    fn colors(mesh: &Mesh) -> &Vec<[f32; 4]> {
        match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
            Some(VertexAttributeValues::Float32x4(colors)) => colors,
            other => panic!("unexpected colors: {other:?}"),
        }
    }

    fn normals(mesh: &Mesh) -> Option<&Vec<[f32; 3]>> {
        match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(normals)) => Some(normals),
            None => None,
            other => panic!("unexpected normals: {other:?}"),
        }
    }

    fn asset_loader_mesh(file: Vec<u8>, settings: &LasLoaderSettings) -> Mesh {
        let mut reader = las::Reader::new(Cursor::new(file)).unwrap();
        load_points_as_mesh(3, &mut reader, settings).unwrap()
    }

    /// Normals stored in exactly 12 extra bytes (3 × f32) are loaded.
    #[test]
    fn normals_in_exactly_twelve_extra_bytes_are_loaded() {
        let settings = LasLoaderSettings {
            load_normals: true,
            ..Default::default()
        };
        for extra_bytes in [12, 16] {
            let mesh = asset_loader_mesh(las_file(true, extra_bytes), &settings);
            assert_eq!(
                normals(&mesh).map(Vec::as_slice),
                Some(&[[0.0, 0.0, 1.0]; 3][..]),
                "{extra_bytes} extra bytes"
            );
        }
        let mesh = asset_loader_mesh(las_file(true, 8), &settings);
        assert_eq!(normals(&mesh), None, "8 extra bytes can't hold normals");
    }

    /// `load_colors: false` skips the colors of a file that has some.
    #[test]
    fn load_colors_false_skips_colors() {
        let settings = LasLoaderSettings {
            load_colors: false,
            ..Default::default()
        };
        let mesh = asset_loader_mesh(las_file(true, 0), &settings);
        assert!(mesh.attribute(Mesh::ATTRIBUTE_COLOR).is_none());

        let mesh = asset_loader_mesh(las_file(true, 0), &LasLoaderSettings::default());
        assert_eq!(colors(&mesh), &vec![[1.0, 0.0, 0.0, 1.0]; 3]);
    }

    /// Points without colors are opaque black, as in the COPC and Potree loaders: alpha 0 points
    /// are discarded by the normalize pass.
    #[test]
    fn octree_las_loader_without_colors_is_opaque() {
        let loader = LasLoader::from(las_file(false, 0));
        let mut builder = OctreeHierarchyBuilder::new();
        block_on(loader.load_initial_hierarchy(&mut builder)).unwrap();
        let chunk = block_on(loader.load_chunk(&3)).unwrap();
        let mesh = chunk.mesh.unwrap();
        assert_eq!(colors(&mesh), &vec![[0.0, 0.0, 0.0, 1.0]; 3]);
    }

    /// A truncated file is an error, not a panic.
    #[test]
    fn truncated_las_is_an_error() {
        let mut file = las_file(true, 0);
        file.truncate(file.len() - 10);
        let loader = LasLoader::from(file);
        let mut builder = OctreeHierarchyBuilder::new();
        assert!(block_on(loader.load_initial_hierarchy(&mut builder)).is_err());
    }
}
