use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::path::PathBuf;
use std::range::Range;
use std::str::FromStr;

use bitflags::bitflags;
use glam::Vec3;
use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::message::{
    DescribeType, FormatDescription, NamedChunk, decoding_field, decoding_index, named_chunk,
    named_mini_chunk, typed_chunk,
};
use petro_chunked::error::{
    ChunkError, ChunkErrorKind, Message, RequireExt, for_each_unanchored_ctx,
    with_unanchored_context,
};
use petro_chunked::minichunk::MiniChunk;
use petro_chunked::wireformat::{Bool32, Usize16, Usize32, VecUsize32};
use petro_chunked::{mini_chunk_map, one_of};
use tracing::warn;

use crate::context::{
    DecodingPrimitive, DecodingShaderParam, DecodingSubmesh, DecodingVertex,
    ValidatingVertexBoneIdx,
};
use crate::ids;
use crate::visibility::{Hidden32, Visibility};

/// A mesh in an ALO model.
///
/// Meshes may consist of multiple "submeshes" which each have their own material, though in
/// practice, most meshes have exactly one submesh.
#[derive(Debug)]
pub struct Mesh {
    /// Name of this mesh.
    ///
    /// The mesh name may contain suffixes which are meant to control what level of detail and
    /// alternative level it is shown at; these will be in the format `_LOD<N>` or `_ALT<N>` where
    /// `<N>` is an integer. ALT and LOD are documented in more detail
    /// [here](https://modtools.petrolution.net/file-formats/alo-model-format.html#mesh-lods-and-alternatives).
    ///
    /// Higher LOD numbers mean more detailed, while higher ALT numbers typically mean more
    /// "damaged".
    pub name: String,
    /// Bounding box of the mesh.
    pub bounds: BoundingBox,
    /// Initial visibility of the mesh.
    pub visibility: Visibility,
    /// Whether this mesh is used for collision. If true, the submeshes will have collision trees.
    pub collision_enabled: bool,
    /// Submeshes which make up this mesh.
    pub submeshes: Vec<Submesh>,
    /// Bone to attach this mesh to.
    pub parent_bone: usize,
}

impl FormatDescription for Mesh {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() { "a mesh" } else { "Mesh" })
    }
}

impl<'b> FromCursor<'b> for Mesh {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let MeshName { name } =
            cursor.take_chunk_data_ctx(decoding_field("name"), ids::MESH_NAME)?;
        let MeshInfo {
            submesh_count,
            bounds,
            visibility,
            collision_enabled,
        } = cursor.take_chunk_data_ctx("decoding mesh info", ids::MESH_INFO)?;
        let mut submeshes = Vec::new();
        for idx in 0..submesh_count {
            cursor.take_with_ctx(DecodingSubmesh(idx), |cursor| {
                let pos = cursor.pos();
                let submesh: Submesh = cursor.take()?;
                if collision_enabled != submesh.collision_tree.is_some() {
                    return Err(ChunkError::new(
                        ChunkErrorKind::InvalidValue,
                        if collision_enabled {
                            "Mesh had collision_enabled but submesh was missing collision_tree"
                        } else {
                            "Mesh had collision disabled but submesh had a collision_tree"
                        },
                        pos,
                    ));
                }
                submeshes.push(submesh);
                Ok(())
            })?;
        }
        Ok(Mesh {
            name,
            bounds,
            visibility,
            collision_enabled,
            submeshes,
            // Parent bones will be attached later, when reading the connections chunk.
            parent_bone: 0,
        })
    }
}

/// Name chunk body for the mesh.
struct MeshName {
    /// Name of the mesh.
    name: String,
}

impl FormatDescription for MeshName {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the name for a mesh"
        } else {
            "MeshName"
        })
    }
}

impl<'b> FromCursor<'b> for MeshName {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let name = cursor.take()?;
        Ok(Self { name })
    }
}

/// Mesh info for a mesh.
struct MeshInfo {
    /// Number of submeshes/materials.
    submesh_count: usize,
    /// Bounding box of the mesh.
    bounds: BoundingBox,
    /// Initial visibility of the mesh.
    visibility: Visibility,
    /// Whether the mesh supports collision (submeshes have collision trees).
    collision_enabled: bool,
}

impl FormatDescription for MeshInfo {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the metadata for a mesh"
        } else {
            "MeshInfo"
        })
    }
}

impl<'b> FromCursor<'b> for MeshInfo {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let Usize32(submesh_count) = cursor.take_ctx(decoding_field("submesh_count"))?;
        let bounds = cursor.take_ctx(decoding_field("bounds"))?;
        cursor.skip_ctx("while skipping unused middle field", 4)?;
        let Hidden32(visibility) = cursor.take_ctx(decoding_field("hidden"))?;
        let Bool32(collision_enabled) = cursor.take_ctx(decoding_field("collision_enabled"))?;
        cursor.skip_ctx("while skipping trailing padding", 88)?;
        Ok(MeshInfo {
            submesh_count,
            bounds,
            visibility,
            collision_enabled,
        })
    }
}

/// Bounding box for a mesh.
///
/// This is a basic AABB. I assume, but haven't checked, that if the mesh is rotated by being
/// attached to a bone, the bounding mox would have to rotate with it. IDK; I have no use for the
/// mesh bounding box, it is provided for completeness.
#[derive(Default, Debug, Copy, Clone)]
pub struct BoundingBox {
    /// Lower corner of the bounding box. Each of `x`, `y`, and `z` of the bounding box start will
    /// be less than or equal to the corresponding point in `end`.
    pub start: Vec3,
    /// Upper corner of the bounding box.
    pub end: Vec3,
}

impl BoundingBox {
    /// Create a new BoundingBox from two vectors. Unlike the struct literal, this constructor will
    /// flip the min and max if they are out of order.
    pub fn new(start: Vec3, end: Vec3) -> Self {
        let raw_start = start;
        let raw_end = end;
        // This min-max is probably not needed for well-formed models, but we do it to ensure
        // maximum correctness of the output. We could alternately reject malformed bounding boxes.
        let start = Vec3::new(
            raw_start.x.min(raw_end.x),
            raw_start.y.min(raw_end.y),
            raw_start.z.min(raw_end.z),
        );
        let end = Vec3::new(
            raw_start.x.max(raw_end.x),
            raw_start.y.max(raw_end.y),
            raw_start.z.max(raw_end.z),
        );
        Self { start, end }
    }
}

impl FormatDescription for BoundingBox {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the bounding box for a mesh"
        } else {
            "BoundingBox"
        })
    }
}

impl<'b> FromCursor<'b> for BoundingBox {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let start = cursor.take_ctx(decoding_field("start"))?;
        let end = cursor.take_ctx(decoding_field("end"))?;
        Ok(BoundingBox::new(start, end))
    }
}

/// Holds properties of a SubMesh.
#[derive(Debug)]
pub struct Submesh {
    /// Shader to use for this mesh.
    pub shader: Shader,
    /// The vertex buffer's bone_indicies are actually an indirection, the indicies in bone_indices
    /// point to the bone_mappings vector stored here. The indices here then refer to actual bone
    /// indicies from the model's bones.
    pub bone_mappings: Vec<usize>,
    /// Buffer of vertex indices. Each index here points into the vertex buffers, sets of 3
    /// vertices here make a triangle.
    pub primitives: Vec<[u16; 3]>,
    /// Interpreted vertex format.
    ///
    /// ALO files store vertex formats as a string. When parsing, we lossily convert those strings
    /// to a set of bitflags indicating which actual vertex data fields are set.
    ///
    /// If an exported submesh specifies a skinned vertex format (e.g. `alD3dVertRSkin*`) without an
    /// animation bone mapping chunk (`0x00010006`), [`VertexFormat::Bones`] is stripped and a
    /// warning is logged so the submesh is treated as unskinned/rigid (even though [`Self::shader`]
    /// may still name an `RSkin*.fx` shader).
    pub vertex_format: VertexFormat,
    /// Vertex data buffers for this mesh.
    pub vertex_data: SubmeshVertexData,
    /// Collision tree of a Submesh.
    pub collision_tree: Option<CollisionTree>,
}

impl FormatDescription for Submesh {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a submesh"
        } else {
            "Submesh"
        })
    }
}

impl<'b> FromCursor<'b> for Submesh {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let shader = cursor.take_chunk_children(ids::SUBMESH_MATERIAL)?;
        let SubmeshData {
            vertex_format,
            primitives,
            vertex_data,
            bone_mappings,
            collision_tree,
        } = cursor.take_chunk_children(ids::SUBMESH_DATA)?;

        Ok(Self {
            shader,
            vertex_format,
            primitives,
            vertex_data,
            bone_mappings,
            collision_tree,
        })
    }
}

#[derive(Debug)]
struct SubmeshData {
    vertex_format: VertexFormat,
    primitives: Vec<[u16; 3]>,
    vertex_data: SubmeshVertexData,
    bone_mappings: Vec<usize>,
    collision_tree: Option<CollisionTree>,
}

impl FormatDescription for SubmeshData {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the submesh data"
        } else {
            "SubmeshData"
        })
    }
}

impl<'b> FromCursor<'b> for SubmeshData {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        const INDEX_BUF: NamedChunk<&str> = named_chunk(ids::SUBMESH_INDEX_BUF, "IndexBuffer");
        const BUF_V1: NamedChunk<&str> = named_chunk(ids::SUBMESH_VERTEX_BUF_V1, "VertexBufferV1");
        const BUF_V2: NamedChunk<&str> = named_chunk(ids::SUBMESH_VERTEX_BUF_V2, "VertexBufferV2");
        const ANIM_MAP: NamedChunk<&str> = named_chunk(ids::SUBMESH_ANIM_MAP, "AnimationMapping");
        const COL: NamedChunk<&str> = named_chunk(ids::SUBMESH_COLLISION, "CollisionTree");

        let SubmeshHeader { num_verts, num_primitives } =
            cursor.take_chunk_data(ids::SUBMESH_INFO)?;
        let mut vertex_format = cursor.take_chunk_data(ids::SUBMESH_VERTEX_FORMAT)?;
        let mut primitives = None;
        let mut vertex_data = None;
        let mut bone_mappings = None;
        let mut collision_tree: Option<CollisionTree> = None;
        while !cursor.is_empty() {
            let chunk: Chunk = cursor.take()?;
            match chunk.id() {
                ids::SUBMESH_INDEX_BUF => {
                    chunk.collect_data_with(INDEX_BUF.name, &mut primitives, |cursor| {
                        take_index_buf(cursor, num_verts, num_primitives)
                    })?
                }
                ids::SUBMESH_VERTEX_BUF_V1 => {
                    if vertex_data.is_some() {
                        return Err(ChunkError::new(
                            ChunkErrorKind::InvalidChunkStructure,
                            format!(
                                "found {}, but a vertex data chunk ({} or {}) was already found",
                                BUF_V1, BUF_V1, BUF_V2
                            ),
                            chunk.pos(),
                        ));
                    }
                    vertex_data = Some(chunk.decode_data_with(BUF_V1.name, |cursor| {
                        SubmeshVertexData::take_from::<false>(cursor, num_verts, vertex_format)
                    })?);
                }
                ids::SUBMESH_VERTEX_BUF_V2 => {
                    if vertex_data.is_some() {
                        return Err(ChunkError::new(
                            ChunkErrorKind::InvalidChunkStructure,
                            format!(
                                "found {}, but a vertex data chunk ({} or {}) was already found",
                                BUF_V2, BUF_V1, BUF_V2
                            ),
                            chunk.pos(),
                        ));
                    }
                    vertex_data = Some(chunk.decode_data_with(BUF_V2.name, |cursor| {
                        SubmeshVertexData::take_from::<true>(cursor, num_verts, vertex_format)
                    })?);
                }
                ids::SUBMESH_ANIM_MAP => {
                    chunk.collect_data_with(ANIM_MAP.name, &mut bone_mappings, |cursor| {
                        let VecUsize32(mappings) = cursor.take()?;
                        Ok(mappings)
                    })?
                }
                ids::SUBMESH_COLLISION => chunk.collect_chunks(&mut collision_tree)?,
                _ => {
                    return Err(chunk.expected(one_of!(INDEX_BUF, BUF_V1, BUF_V2, ANIM_MAP, COL)));
                }
            }
        }

        let primitives = primitives.require_chunk(ids::SUBMESH_INDEX_BUF, cursor.pos())?;
        let mut vertex_data = vertex_data
            .require("a vertex buffer chunk (0x00010005 or 0x00010007)", cursor.pos())?;
        let bone_mappings = bone_mappings.unwrap_or_default();
        if vertex_format.contains(VertexFormat::Bones) && bone_mappings.is_empty() {
            warn!("skinned submesh has no bone mapping table (0x00010006); demoting to unskinned");
            vertex_format.remove(VertexFormat::Bones);
            vertex_data.bone_indices = Vec::new();
            vertex_data.bone_weights = Vec::new();
        } else {
            validate_bone_indices(&vertex_data.bone_indices, bone_mappings.len())?;
        }
        if let Some(ref collision_tree) = collision_tree {
            validate_collision_triangles(&collision_tree.triangle_mapping, primitives.len())?;
        }

        Ok(Self {
            vertex_format,
            primitives,
            vertex_data,
            bone_mappings,
            collision_tree,
        })
    }
}

/// Decode the index buffer.
fn take_index_buf(
    cursor: &mut Cursor<'_>,
    num_verts: usize,
    num_primitives: usize,
) -> Result<Vec<[u16; 3]>, ChunkError> {
    let mut primitives = Vec::with_capacity(num_primitives);
    for idx in 0..num_primitives {
        let prim = cursor.take_with_ctx(DecodingPrimitive(idx), |cursor| {
            let pos = cursor.pos();
            let prim: [u16; 3] = cursor.take()?;
            for vert in prim {
                if vert as usize >= num_verts {
                    return Err(ChunkError::new(
                        ChunkErrorKind::InvalidValue,
                        format!(
                            "primitive {prim:?} refers to vertex {vert} but only {num_verts} verts \
                            are defined"
                        ),
                        pos,
                    ));
                }
            }
            Ok(prim)
        })?;
        primitives.push(prim);
    }
    Ok(primitives)
}

/// Header for a submesh chunk, contained in its own child chunk.
struct SubmeshHeader {
    /// Number of verticies in the mesh.
    num_verts: usize,
    /// Number of primitives in the mesh.
    num_primitives: usize,
}

impl FormatDescription for SubmeshHeader {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a submesh header"
        } else {
            "SubmeshHeader"
        })
    }
}

impl<'b> FromCursor<'b> for SubmeshHeader {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let Usize32(num_verts) = cursor.take_ctx(decoding_field("num_verts"))?;
        let Usize32(num_primitives) = cursor.take_ctx(decoding_field("num_primitives"))?;
        cursor.skip_ctx("while skipping trailing padding", 120)?;
        Ok(Self { num_verts, num_primitives })
    }
}

bitflags! {
    /// Identifies which vertex fields in an ALO submesh are actually used, and bound.
    ///
    /// Only those [`SubmeshVertexData`] fields corresponding to the vertex format will be populated
    /// when parsing.
    ///
    /// ALO files actually store their vertex format as a string. `petro-alo` interprets a specific
    /// set of known vertex format strings in order to provide this vertex format flag-set.
    /// Supported vertex format strings are:
    /// *   `"alD3dVertN"`
    /// *   `"alD3dVertNU2"`
    /// *   `"alD3dVertNU2C"`
    /// *   `"alD3dVertNU2U3U3"`
    /// *   `"alD3dVertNU2U3U3C"`
    /// *   `"alD3dVertRSkinNU2"`
    /// *   `"alD3dVertB4I4NU2"`
    /// *   `"alD3dVertRSkinNU2U3U3"`
    /// *   `"alD3dVertB4I4NU2U3U3"`
    /// *   `"alD3dVertGrass"`
    #[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
    pub struct VertexFormat : u32 {
        /// Mesh should bind vertex positions. Every known vertex format string includes Positions.
        const Positions = 0x01;
        /// Mesh should bind vertex normals. Every known vertex format string includes Normals.
        const Normals = 0x02;
        /// Mesh should bind vertex texture coordinates (UVs).
        const TexCoords = 0x04;
        /// Mesh should bind vertex tangents and binormals. In newer engines, these are often
        /// combined into a single 4D "bitangent" vector, though `petro-meg` does not force this.
        const TangentBinormals = 0x08;
        /// Mesh should bind per-vertex colors.
        const Colors = 0x10;
        /// Mesh should bind bone indices and bone weights.
        const Bones = 0x20;
        /// Mesh should bind per-quad grass card centroids (stored in the first 3 floats of the
        /// on-disk `bone_weights` slot by `"alD3dVertGrass"` meshes).
        const GrassCentroids = 0x40;
    }
}

impl FromStr for VertexFormat {
    type Err = ChunkError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let vertex_format = match s {
            "alD3dVertN" => VertexFormat::Positions | VertexFormat::Normals,
            "alD3dVertNU2" => {
                VertexFormat::Positions | VertexFormat::Normals | VertexFormat::TexCoords
            }
            "alD3dVertNU2C" => {
                VertexFormat::Positions
                    | VertexFormat::Normals
                    | VertexFormat::TexCoords
                    | VertexFormat::Colors
            }
            "alD3dVertNU2U3U3" => {
                VertexFormat::Positions
                    | VertexFormat::Normals
                    | VertexFormat::TexCoords
                    | VertexFormat::TangentBinormals
            }
            "alD3dVertNU2U3U3C" => {
                VertexFormat::Positions
                    | VertexFormat::Normals
                    | VertexFormat::TexCoords
                    | VertexFormat::TangentBinormals
                    | VertexFormat::Colors
            }
            "alD3dVertRSkinNU2" | "alD3dVertB4I4NU2" => {
                VertexFormat::Positions
                    | VertexFormat::Normals
                    | VertexFormat::TexCoords
                    | VertexFormat::Bones
            }
            "alD3dVertRSkinNU2U3U3" | "alD3dVertB4I4NU2U3U3" => {
                VertexFormat::Positions
                    | VertexFormat::Normals
                    | VertexFormat::TexCoords
                    | VertexFormat::TangentBinormals
                    | VertexFormat::Bones
            }
            "alD3dVertGrass" => {
                VertexFormat::Positions
                    | VertexFormat::Normals
                    | VertexFormat::TexCoords
                    | VertexFormat::Colors
                    | VertexFormat::GrassCentroids
            }
            _ => {
                return Err(ChunkError::new_unanchored(
                    ChunkErrorKind::InvalidValue,
                    format!("unknown vertex format {s:?}"),
                ));
            }
        };
        Ok(vertex_format)
    }
}

impl FormatDescription for VertexFormat {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a vertex format string"
        } else {
            "VertexFormat"
        })
    }
}

impl<'b> FromCursor<'b> for VertexFormat {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let name: &str = cursor.take_ctx("while decoding the raw vertex format string")?;
        name.parse()
    }
}

/// Vertex data buffers for a [`Submesh`]. Only the buffers specified in the [`VertexFormat`] will
/// be populated here; all others will be empty.
#[derive(Debug, Default)]
pub struct SubmeshVertexData {
    /// Positions of the vertices.
    pub positions: Vec<[f32; 3]>,
    /// Normal vectors for the vertices.
    pub normals: Vec<[f32; 3]>,
    /// Texture coordinates for the vertices. Up to 4 distinct texture coordinates are supported,
    /// allowing for 4 different texture layers on the same submesh with different layouts. Unclear
    /// how many are actually used in practice; not all engines support this many tex coords.
    pub tex_coords: [Vec<[f32; 2]>; 4],
    /// Tangent vectors for the vertices.
    pub tangents: Vec<[f32; 3]>,
    /// Binormal vectors for the vertices.
    pub binormals: Vec<[f32; 3]>,
    /// RGBA colors per vertex.
    pub colors: Vec<[f32; 4]>,
    /// Indexes into the `bone_mappings` veector of the submesh, which identify which bones each
    /// vertex is associated with.
    ///
    /// Note: in the on-disk format of ALO files, these are 32 bits, but the file format only
    /// supports up to 24 bone mappings, according to [this
    /// documentation](https://modtools.petrolution.net/file-formats/alo-model-format.html#sub-mesh-data),
    /// so `u16` is plenty. The real reason we squash down to `u16` though is that Bevy uses `u16`
    /// for its bone mappings, so this allows the data to be injected into a Bevy mesh without
    /// copying or reallocating.
    pub bone_indices: Vec<[u16; 4]>,
    /// Weight for how strongly each vertex should follow each of its four bones.
    pub bone_weights: Vec<[f32; 4]>,
    /// Per-quad 3D centroid of the grass card each vertex belongs to, used by `"alD3dVertGrass"`
    /// meshes (e.g. for per-card wind sway or fade).
    ///
    /// On disk, `"alD3dVertGrass"` reuses the 16-byte `bone_weights` slot of the fixed vertex
    /// layout, storing `[cx, cy, cz, 0.0]`.
    pub grass_centroids: Vec<[f32; 3]>,
}

impl SubmeshVertexData {
    /// Create buffers for the submesh vertex data with the expected capacity.
    fn with_capacity(capacity: usize, format: VertexFormat) -> Self {
        let cap = |field| {
            if format.contains(field) { capacity } else { 0 }
        };
        Self {
            positions: Vec::with_capacity(cap(VertexFormat::Positions)),
            normals: Vec::with_capacity(cap(VertexFormat::Normals)),
            tex_coords: [
                Vec::with_capacity(cap(VertexFormat::TexCoords)),
                Vec::with_capacity(cap(VertexFormat::TexCoords)),
                Vec::with_capacity(cap(VertexFormat::TexCoords)),
                Vec::with_capacity(cap(VertexFormat::TexCoords)),
            ],
            tangents: Vec::with_capacity(cap(VertexFormat::TangentBinormals)),
            binormals: Vec::with_capacity(cap(VertexFormat::TangentBinormals)),
            colors: Vec::with_capacity(cap(VertexFormat::Colors)),
            bone_indices: Vec::with_capacity(cap(VertexFormat::Bones)),
            bone_weights: Vec::with_capacity(cap(VertexFormat::Bones)),
            grass_centroids: Vec::with_capacity(cap(VertexFormat::GrassCentroids)),
        }
    }

    /// Take vertex data for the given number of verts of the specified version from the cursor.
    fn take_from<const V2: bool>(
        cursor: &mut Cursor<'_>,
        num_verts: usize,
        vertex_format: VertexFormat,
    ) -> Result<Self, ChunkError> {
        let mut res = Self::with_capacity(num_verts, vertex_format);
        for idx in 0..num_verts {
            cursor.take_with_ctx(DecodingVertex(idx), |cursor| {
                res.push_vertex(Vertex::take_from::<V2>(cursor)?, vertex_format)?;
                Ok(())
            })?;
        }
        Ok(res)
    }

    /// Push a vertex to the vertex buffer, only copying fields indicated by the vertex format.
    fn push_vertex(&mut self, vertex: Vertex, format: VertexFormat) -> Result<(), ChunkError> {
        trait PushIf<T> {
            fn push_if(&mut self, cond: bool, val: T);
        }
        impl<T> PushIf<T> for Vec<T> {
            fn push_if(&mut self, cond: bool, val: T) {
                if cond {
                    self.push(val)
                }
            }
        }
        self.positions.push_if(format.contains(VertexFormat::Positions), vertex.position);
        self.normals.push_if(format.contains(VertexFormat::Normals), vertex.normal);
        for (uv, coords) in vertex.tex_coords.into_iter().zip(&mut self.tex_coords) {
            coords.push_if(format.contains(VertexFormat::TexCoords), uv);
        }
        self.tangents.push_if(format.contains(VertexFormat::TangentBinormals), vertex.tangent);
        self.binormals.push_if(format.contains(VertexFormat::TangentBinormals), vertex.binormal);
        self.colors.push_if(format.contains(VertexFormat::Colors), vertex.color);
        if format.contains(VertexFormat::Bones) {
            self.bone_indices.push(squash_bone_indices(vertex.bone_indices)?);
        }
        self.bone_weights.push_if(format.contains(VertexFormat::Bones), vertex.bone_weights);
        let [cx, cy, cz, _] = vertex.bone_weights;
        self.grass_centroids.push_if(format.contains(VertexFormat::GrassCentroids), [cx, cy, cz]);
        Ok(())
    }
}

/// Squashes bone indices from 32 bits to 16. Only 24 bone mappings are allowed per submesh anyway,
/// so there's no loss, but we could hit out-of-range values.
fn squash_bone_indices([a, b, c, d]: [u32; 4]) -> Result<[u16; 4], ChunkError> {
    fn squash(val: u32) -> Result<u16, ChunkError> {
        val.try_into().map_err(|_| {
            ChunkError::new_unanchored(
                ChunkErrorKind::InvalidValue,
                format!("bone index {val} too large to fit into u16"),
            )
        })
    }
    Ok([squash(a)?, squash(b)?, squash(c)?, squash(d)?])
}

struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    tex_coords: [[f32; 2]; 4],
    tangent: [f32; 3],
    binormal: [f32; 3],
    color: [f32; 4],
    // Indexes into the bone_mappings array.
    bone_indices: [u32; 4],
    // Reused as `[cx, cy, cz, 0.0]` grass card centroid in `alD3dVertGrass` submeshes.
    bone_weights: [f32; 4],
}

impl Vertex {
    /// Take a single vertex from the input data.
    fn take_from<const V2: bool>(cursor: &mut Cursor<'_>) -> Result<Self, ChunkError> {
        let position = cursor.take_ctx(decoding_field("position"))?;
        let normal = cursor.take_ctx(decoding_field("normal"))?;
        let tex_coords = cursor.take_ctx(decoding_field("tex_coords"))?;
        let tangent = cursor.take_ctx(decoding_field("tangent"))?;
        let binormal = cursor.take_ctx(decoding_field("binormal"))?;
        let color = cursor.take_ctx(decoding_field("color"))?;
        if V2 {
            cursor.skip_ctx(
                "while skipping unused float4 field in v2 vertex",
                std::mem::size_of::<[f32; 4]>(),
            )?;
        }
        let bone_indices = cursor.take_ctx(decoding_field("bone_indices"))?;
        let bone_weights = cursor.take_ctx(decoding_field("bone_weights"))?;
        Ok(Self {
            position,
            normal,
            tex_coords,
            tangent,
            binormal,
            color,
            bone_indices,
            bone_weights,
        })
    }
}

/// Bone indices in the vertex buffers point to the bone mapping table, which points to the
/// skeleton. We check here that the mapped indices are in range for the number of mapped bones in
/// that middle table.
fn validate_bone_indices(
    bone_indices: &[[u16; 4]],
    num_mapped_bones: usize,
) -> Result<(), ChunkError> {
    with_unanchored_context("while validating per-vertex bone indices", || {
        for_each_unanchored_ctx(bone_indices, ValidatingVertexBoneIdx, |bone_indices| {
            for (idx, &bone_idx) in bone_indices.iter().enumerate() {
                if bone_idx as usize >= num_mapped_bones {
                    return Err(ChunkError::new_unanchored(
                        ChunkErrorKind::InvalidValue,
                        format!(
                            "bone index {idx} refers to mapped bone {bone_idx}, but only \
                            {num_mapped_bones} are mapped"
                        ),
                    ));
                }
            }
            Ok(())
        })
    })
}

/// Submesh shader configuration.
#[derive(Debug, Clone)]
pub struct Shader {
    /// Name of the shader. This is typically the filename of the shader to use.
    pub name: String,
    /// Shader parameters for this submesh's shader.
    pub params: HashMap<String, ShaderParam>,
}

impl FormatDescription for Shader {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a submesh shader definition"
        } else {
            "Shader"
        })
    }
}

impl<'b> FromCursor<'b> for Shader {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let ShaderName { name } = cursor.take_chunk_data(ids::SUBMESH_MATERIAL_SHADER_NAME)?;
        let mut params = HashMap::new();

        while !cursor.is_empty() {
            cursor.take_with_ctx(DecodingShaderParam(params.len()), |cursor| {
                let chunk: Chunk = cursor.take()?;
                let mut add_param = |name: String, value: ShaderParam| -> Result<(), ChunkError> {
                    match params.entry(name) {
                        Entry::Occupied(entry) => Err(ChunkError::new_unanchored(
                            ChunkErrorKind::InvalidValue,
                            format!("shader param {} defined more than once", entry.key()),
                        )),
                        Entry::Vacant(entry) => {
                            entry.insert(value);
                            Ok(())
                        }
                    }
                };
                match chunk.id() {
                    ids::SUBMESH_MATERIAL_INT_PARAM => {
                        let ShaderParamChunk { name, value } = chunk.decode_data()?;
                        add_param(name, ShaderParam::Int(value))
                    }
                    ids::SUBMESH_MATERIAL_FLOAT_PARAM => {
                        let ShaderParamChunk { name, value } = chunk.decode_data()?;
                        add_param(name, ShaderParam::Float(value))
                    }
                    ids::SUBMESH_MATERIAL_FLOAT3_PARAM => {
                        let ShaderParamChunk { name, value } = chunk.decode_data()?;
                        add_param(name, ShaderParam::Float3(value))
                    }
                    ids::SUBMESH_MATERIAL_TEX_PARAM => {
                        let ShaderParamChunk { name, value } = chunk.decode_data()?;
                        add_param(name, ShaderParam::Texture(value))
                    }
                    ids::SUBMESH_MATERIAL_FLOAT4_PARAM => {
                        let ShaderParamChunk { name, value } = chunk.decode_data()?;
                        add_param(name, ShaderParam::Float4(value))
                    }
                    _ => Err(chunk.expected(one_of!(
                        shader_param::<i32>(ids::SUBMESH_MATERIAL_INT_PARAM),
                        shader_param::<f32>(ids::SUBMESH_MATERIAL_FLOAT_PARAM),
                        shader_param::<[f32; 3]>(ids::SUBMESH_MATERIAL_FLOAT3_PARAM),
                        shader_param::<PathBuf>(ids::SUBMESH_MATERIAL_TEX_PARAM),
                        shader_param::<[f32; 4]>(ids::SUBMESH_MATERIAL_FLOAT4_PARAM),
                    ))),
                }
            })?;
        }
        Ok(Shader { name, params })
    }
}

/// Name chunk contents for a submesh shader.
struct ShaderName {
    /// The name of the shader.
    name: String,
}

impl FormatDescription for ShaderName {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a submesh shader file name"
        } else {
            "ShaderName"
        })
    }
}

impl<'b> FromCursor<'b> for ShaderName {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let name = cursor.take_ctx(decoding_field("name"))?;
        Ok(Self { name })
    }
}

/// A value passed to an ALO shader.
#[derive(Debug, Clone)]
pub enum ShaderParam {
    Int(i32),
    Float(f32),
    Float3([f32; 3]),
    Texture(PathBuf),
    Float4([f32; 4]),
}

/// Chunk body for a shader param.
struct ShaderParamChunk<T> {
    /// Name of the param.
    name: String,
    /// Value of the param.
    value: T,
}

impl<T: DescribeType> FormatDescription for ShaderParamChunk<T> {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        if f.alternate() {
            write!(f, "a {} shader param", T::describe())
        } else {
            write!(f, "ShaderParam<{}>", T::describe())
        }
    }
}

// Just be lazy: use 'static since that's all we need, no need to go defining a custom description
// type for ShaderParamChunk.
// mini_chunk_map doesn't suport generics, so we hand-write the unapcking loop.
impl<'b, T: FromCursor<'b> + 'static> FromCursor<'b> for ShaderParamChunk<T> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        const NAME: u8 = ids::SUBMESH_MATERIAL_PARAM_NAME;
        const VAL: u8 = ids::SUBMESH_MATERIAL_PARAM_VALUE;
        let (mut name, mut value) = (None, None);
        while !cursor.is_empty() {
            let chunk: MiniChunk = cursor.take()?;
            match chunk.id() {
                NAME => chunk.collect_named("name", &mut name)?,
                VAL => chunk.collect_named("value", &mut value)?,
                _ => {
                    return Err(chunk.expected(one_of![
                        named_mini_chunk(NAME, "name"),
                        named_mini_chunk(VAL, "value"),
                    ]));
                }
            }
        }
        Ok(ShaderParamChunk {
            name: name.require(named_mini_chunk(NAME, "name"), cursor.pos())?,
            value: value.require(named_mini_chunk(VAL, "value"), cursor.pos())?,
        })
    }
}

/// Create a message describing ShaderParamChunk with the given chunk id.
// Just be lazy: use 'static since that's all we need, no need to go defining a custom description
// type for ShaderParamChunk.
fn shader_param<T: DescribeType + 'static>(chunk_id: u32) -> impl Message {
    typed_chunk::<ShaderParamChunk<T>>(chunk_id)
}

/// A Collision tree is a structure intended to allow fast collision checking using integer
/// comparisions. It is documented in the [sub-mesh
/// data](https://modtools.petrolution.net/file-formats/alo-model-format.html#sub-mesh-data) section
/// of the ALO format documentation.
///
/// Even with the documentation, it's not immediately clear to me how exactly you would use this
/// thing. I assume you would transform a point to be checked into local space of the model, then
/// start from the collision bounding box and work your way down the tree. At each layer of the
/// tree, I guess you transform the float point into integer local space of the node and then check
/// it against the bounding boxes of the two children.
///
/// Some things that aren't super clear to me:
///
/// *   Do I treat the integers as section numbers or as fence-posts? The doc says that (0, 255)
///     means the same box as the parent, which implies that the bounds are fence-post numbers:
///     ```text
///     |---|---| ... |---|
///     0   1   2    254 255
///     ```
///     Though I think that makes the float normalization a bit more complicated? Because if you
///     just do `(v - start) / (end - start)` and then truncate, that means that numbers larger than
///     `end` end up being included in the bound. `round` nearest has a similar problem, you get
///     half a range outside on both start and end. The most consistent way I can think of would be
///     to use `floor` when comparing against start and `ceil` when comparing against end, but that
///     would seem to cause extra floating-point ops, and avoidning extra floating point ops seems
///     to be the whole point of this tree.
///
///     If we instead treat the bounds as fence segment numbers:
///     ```text
///     |-0-|-1-|-2-| ... |254|255|
///     ```
///     then a simple normalization `(v - start) / (end  - start)` with truncation or floor (they
///     should be equivalent as long as `start < end`) would get you the correct bucket. But then
///     it's a bit less clear how you map from parent boxes to children. If I say the child is
///     10-187, does that mean I take the lower-bound of box 10 and the upper bound of box 187 or
///     what? I think that's the only way for that to work while maintaining the rule that 255 end
///     means the same as the parent box. This child scheme would also have the nice side effect
///     that 0..0 and 255..255 (and any single value range for that matter) is still a valid,
///     non-empty child box. However, this scheme also means that if one child ends at 10 and the
///     other child starts at 10, those ranges overlap by one box.
///
///     Perhaps testing different visualizations of the collision tree using different alternative
///     assumptions would make it clearer what is actually being used.
/// *   Are the bounds inclusive or exclusive? Like if a box is (10, 20) and after whatever
///     normalization scheme I choose I get 10, does that count as inside the box? What about 20?
/// *   Is this still actually faster than just doing floating point comparisons? A log tree is a
///     nice theoretical speedup, but it also creates a lot of branches. Is it really better to
///     spend time converting to integers at each tree level before doing comparsions, or on modern
///     float hardware and with CPU SIMD, is it faster to just use float or even skip the tree
///     entirely? (I don't know how modern physics engines work in enough though, maybe they all
///     build trees like this internally? BVH?)
#[derive(Debug)]
pub struct CollisionTree {
    /// Bounding box of the root of the collision tree. The bounds of the root tree node are
    /// relative to this box.
    pub collision_bounds: BoundingBox,
    /// A vector of collision tree nodes. The first node is the root of the collision tree, its box
    /// is relative to `collision_bounds`. Every child below that is sized relative to its parent.
    pub nodes: Vec<Node>,
    /// A vector of triangle indices which will be referenced from the collision tree nodes. These
    /// indices refer to triangles defined in [`Submesh::primitives`].
    pub triangle_mapping: Vec<usize>,
}

impl FormatDescription for CollisionTree {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a collision tree"
        } else {
            "CollisionTree"
        })
    }
}

impl<'b> FromCursor<'b> for CollisionTree {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let header: CollisionHeader = cursor.take_chunk_data(ids::SUBMESH_COLLISION_HEADER)?;
        let mut nodes = Vec::with_capacity(header.num_nodes);
        let chunk: Chunk = cursor.take()?;
        chunk.expect_data_with(ids::SUBMESH_COLLISION_NODES, "CollisionNodes", |cursor| {
            for idx in 0..header.num_nodes {
                let node: Node = cursor.take_ctx(decoding_index(idx))?;
                nodes.push(node);
            }
            Ok(())
        })?;
        let mut triangle_mapping = Vec::with_capacity(header.num_primitives);
        let chunk: Chunk = cursor.take()?;
        chunk.expect_data_with(ids::SUBMESH_COLLISION_MAPPING, "CollisionMapping", |cursor| {
            for idx in 0..header.num_primitives {
                let Usize16(triangle_idx) = cursor.take_ctx(decoding_index(idx))?;
                triangle_mapping.push(triangle_idx);
            }
            Ok(())
        })?;
        for (idx, node) in nodes.iter().enumerate() {
            match node.link {
                // Since we got to this point, nodes.len() > 0, so there's no chance of underflow.
                // We need both first_child and second_child = first_child + 1 to be less than
                // nodes.len().
                NodeLink::Children(first_child) => {
                    if first_child >= nodes.len() - 1 {
                        // Wrapping is unlikely -- impossible on most platforms since we widen from u16
                        // to usize -- but we'll just write this defensively since it is for an error
                        // message only, so there's no reason to risk a debug build crash.
                        let second_child = first_child.wrapping_add(1);
                        return Err(ChunkError::new_unanchored(
                            ChunkErrorKind::InvalidValue,
                            format!(
                                "collision node {idx} references children {first_child} and \
                                {second_child}, but there are only {} collision nodes",
                                nodes.len()
                            ),
                        ));
                    }
                }
                NodeLink::Triangles(range) => {
                    if triangle_mapping.get(range).is_none() {
                        return Err(ChunkError::new_unanchored(
                            ChunkErrorKind::InvalidValue,
                            format!(
                                "collision node {idx} references triangles {range:?}, but there \
                                are only {} collision triangles mapped",
                                triangle_mapping.len()
                            ),
                        ));
                    }
                }
            }
        }
        Ok(CollisionTree {
            collision_bounds: BoundingBox::new(header.collision_box_min, header.collision_box_max),
            nodes,
            triangle_mapping,
        })
    }
}

/// Validates that all indices in [`CollisionTree::triangle_mapping`] refer to valid entries in
/// [`Submesh::primitives`].
fn validate_collision_triangles(
    triangle_mapping: &[usize],
    num_primitives: usize,
) -> Result<(), ChunkError> {
    with_unanchored_context("while validating collision tree triangle mapping", || {
        for (idx, &triangle_idx) in triangle_mapping.iter().enumerate() {
            if triangle_idx >= num_primitives {
                return Err(ChunkError::new_unanchored(
                    ChunkErrorKind::InvalidValue,
                    format!(
                        "collision triangle mapping {idx} references primitive {triangle_idx}, \
                        but submesh only defines {num_primitives} primitives"
                    ),
                ));
            }
        }
        Ok(())
    })
}

mini_chunk_map! {
    struct CollisionHeader {
        collision_box_min: required(ids::COLLISION_HEADER_MIN) Vec3,
        collision_box_max: required(ids::COLLISION_HEADER_MAX) Vec3,
        num_nodes: required(ids::COLLISION_HEADER_NODES) usize as Usize32,
        num_primitives: required(ids::COLLISION_HEADER_PRIMS) usize as Usize32,
    }
}

/// A node within the collision tree.
#[derive(Debug, Copy, Clone)]
pub struct Node {
    /// Minimum coordinates of the node relative to its parent's bounds.
    pub min: [u8; 3],
    /// Maximum coordinates of the node relative to its parent's bounds.
    pub max: [u8; 3],
    /// Link to either the child nodes or the triangles this box encloses, if it is a leaf.
    pub link: NodeLink,
}

impl FormatDescription for Node {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a collision tree node"
        } else {
            "Node"
        })
    }
}

impl<'b> FromCursor<'b> for Node {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let [minx, miny, minz]: [u8; 3] = cursor.take_ctx(decoding_field("min"))?;
        let [maxx, maxy, maxz]: [u8; 3] = cursor.take_ctx(decoding_field("max"))?;
        // This min-max is probably not needed for well-formed models, but we do it to ensure
        // maximum correctness of the output. We could alternately reject malformed bounding boxes.
        let min = [minx.min(maxx), miny.min(maxy), minz.min(maxz)];
        let max = [minx.max(maxx), miny.max(maxy), minz.max(maxz)];
        let link = cursor.take_ctx(decoding_field("link"))?;
        Ok(Node { min, max, link })
    }
}

/// Link from a collision tree node referencing either the child nodes or the triangles included in
/// that node.
#[derive(Debug, Copy, Clone)]
pub enum NodeLink {
    /// The node is a non-leaf, with two children. The first child is at the provided index. The
    /// second child is index + 1.
    Children(usize),
    /// The node is a leaf, which refers to a range of triangles from the
    /// [`CollisionTree::triangle_mapping`].
    Triangles(Range<usize>),
}

impl FormatDescription for NodeLink {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a link to child collision nodes or contained triangles"
        } else {
            "NodeLink"
        })
    }
}

impl<'b> FromCursor<'b> for NodeLink {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let Usize16(num_primitives) = cursor.take_ctx(decoding_field("num_primitives"))?;
        let Usize16(offset) = cursor.take_ctx(decoding_field("offset"))?;
        if num_primitives == 0 {
            Ok(NodeLink::Children(offset))
        } else {
            // We're using the new range types so we use struct syntax instead of the range
            // operator.
            Ok(NodeLink::Triangles(Range {
                start: offset,
                end: offset + num_primitives,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use petro_chunked::decode;

    use super::*;

    fn data_chunk(id: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn container_chunk(id: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(0x8000_0000 | payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn mini_chunk(id: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(2 + payload.len());
        out.push(id);
        out.push(payload.len() as u8);
        out.extend_from_slice(payload);
        out
    }

    fn encode_node(min: [u8; 3], max: [u8; 3], num_primitives: u16, offset: u16) -> [u8; 10] {
        let [n0, n1] = num_primitives.to_le_bytes();
        let [o0, o1] = offset.to_le_bytes();
        [
            min[0], min[1], min[2], max[0], max[1], max[2], n0, n1, o0, o1,
        ]
    }

    fn encode_collision_tree_body(nodes: &[[u8; 10]], mapping: &[u16]) -> Vec<u8> {
        let mut header_minis = Vec::new();
        header_minis.extend_from_slice(&mini_chunk(ids::COLLISION_HEADER_MIN, &[0u8; 12]));
        header_minis.extend_from_slice(&mini_chunk(ids::COLLISION_HEADER_MAX, &[0u8; 12]));
        header_minis.extend_from_slice(&mini_chunk(
            ids::COLLISION_HEADER_NODES,
            &(nodes.len() as u32).to_le_bytes(),
        ));
        header_minis.extend_from_slice(&mini_chunk(
            ids::COLLISION_HEADER_PRIMS,
            &(mapping.len() as u32).to_le_bytes(),
        ));

        let mut node_bytes = Vec::with_capacity(nodes.len() * 10);
        for node in nodes {
            node_bytes.extend_from_slice(node);
        }

        let mut map_bytes = Vec::with_capacity(mapping.len() * 2);
        for &idx in mapping {
            map_bytes.extend_from_slice(&idx.to_le_bytes());
        }

        let mut body = Vec::new();
        body.extend_from_slice(&data_chunk(ids::SUBMESH_COLLISION_HEADER, &header_minis));
        body.extend_from_slice(&data_chunk(ids::SUBMESH_COLLISION_NODES, &node_bytes));
        body.extend_from_slice(&data_chunk(ids::SUBMESH_COLLISION_MAPPING, &map_bytes));
        body
    }

    fn encode_submesh_data_body(collision_mapping: &[u16]) -> Vec<u8> {
        let num_verts = 3u32;
        let num_primitives = 1u32;

        let mut info = Vec::with_capacity(128);
        info.extend_from_slice(&num_verts.to_le_bytes());
        info.extend_from_slice(&num_primitives.to_le_bytes());
        info.extend_from_slice(&[0u8; 120]);

        let index_buf: [u8; 6] = [0, 0, 1, 0, 2, 0];
        let vertex_buf = vec![0u8; 128 * num_verts as usize];
        let leaf = encode_node([0, 0, 0], [255, 255, 255], collision_mapping.len() as u16, 0);
        let col_body = encode_collision_tree_body(&[leaf], collision_mapping);

        let mut body = Vec::new();
        body.extend_from_slice(&data_chunk(ids::SUBMESH_INFO, &info));
        body.extend_from_slice(&data_chunk(ids::SUBMESH_VERTEX_FORMAT, b"alD3dVertN\0"));
        body.extend_from_slice(&data_chunk(ids::SUBMESH_INDEX_BUF, &index_buf));
        body.extend_from_slice(&data_chunk(ids::SUBMESH_VERTEX_BUF_V1, &vertex_buf));
        body.extend_from_slice(&container_chunk(ids::SUBMESH_COLLISION, &col_body));
        body
    }

    #[test]
    fn node_max_field_error_context_names_max() {
        // 3 bytes of `min` followed by only 2 bytes of `max`.
        let err = decode::<Node>(&[0, 0, 0, 255, 255]).unwrap_err();
        assert_eq!(err.kind(), ChunkErrorKind::WrongDataLength);
        let rendered = format!("{err:#}");
        assert!(rendered.contains("while decoding field max"), "got: {rendered}");
    }

    #[test]
    fn collision_tree_triangle_range_error_reports_mapped_triangle_count() {
        // 3 nodes vs 1 mapped triangle so `nodes.len() != triangle_mapping.len()`.
        let nodes = [
            encode_node([0, 0, 0], [255, 255, 255], 0, 1),
            encode_node([0, 0, 0], [127, 255, 255], 1, 0),
            encode_node([128, 0, 0], [255, 255, 255], 2, 0),
        ];
        let body = encode_collision_tree_body(&nodes, &[0]);
        let err = decode::<CollisionTree>(&body).unwrap_err();
        assert_eq!(err.kind(), ChunkErrorKind::InvalidValue);
        let rendered = err.to_string();
        assert!(rendered.contains("only 1 collision triangles mapped"), "got: {rendered}");
    }

    #[test]
    fn collision_tree_triangle_mapping_validates_against_submesh_primitives() {
        let valid = encode_submesh_data_body(&[0]);
        let parsed: SubmeshData = decode(&valid).unwrap();
        assert_eq!(parsed.collision_tree.unwrap().triangle_mapping, vec![0]);

        // Primitive index 1 is out of range for a 1-primitive submesh.
        let invalid = encode_submesh_data_body(&[1]);
        let err = decode::<SubmeshData>(&invalid).unwrap_err();
        assert_eq!(err.kind(), ChunkErrorKind::InvalidValue);
        let rendered = format!("{err:#}");
        assert!(
            rendered.contains("collision triangle mapping 0 references primitive 1"),
            "got: {rendered}"
        );
        assert!(rendered.contains("only defines 1 primitives"), "got: {rendered}");
    }
}
