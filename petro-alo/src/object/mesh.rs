use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use bitflags::bitflags;
use glam::Vec3;
use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::message::{
    DescribeType, FormatDescription, NamedChunk, WhileDecoding, decoding_field, named_chunk,
    typed_chunk,
};
use petro_chunked::error::{ChunkError, ChunkErrorKind, Message, RequireExt, with_context};
use petro_chunked::minichunk::MiniChunk;
use petro_chunked::wireformat::{Bool32, Usize32};
use petro_chunked::{named_mini_chunk_id, one_of};

use crate::context::{DecodingPrimitive, DecodingShaderParam, DecodingSubmesh};
use crate::ids;

/// A mesh in an ALO model.
#[derive(Debug)]
pub struct Mesh {
    /// Name of this mesh. If the mesh is an ALT or LOD, those are left as part of this name.
    pub name: String,
    /// Bounding box of the mesh.
    pub bounds: BoundingBox,
    /// Whether the mesh is (initially) hidden.
    pub hidden: bool,
    /// Whether this mesh is used for collision.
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
            hidden,
            collision_enabled,
        } = cursor.take_chunk_data_ctx("decoding mesh info", ids::MESH_INFO)?;
        let mut submeshes = Vec::new();
        for idx in 0..submesh_count {
            with_context(DecodingSubmesh(idx), cursor.pos(), || {
                let submesh = cursor.take()?;
                // TODO: Validation
                submeshes.push(submesh);
                Ok(())
            });
        }
        Ok(Mesh {
            name,
            bounds,
            hidden,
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
    /// Whether the mesh is initially hidden.
    hidden: bool,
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
        let Bool32(hidden) = cursor.take_ctx(decoding_field("hidden"))?;
        let Bool32(collision_enabled) = cursor.take_ctx(decoding_field("collision_enabled"))?;
        cursor.skip_ctx("while skipping trailing padding", 88)?;
        Ok(MeshInfo {
            submesh_count,
            bounds,
            hidden,
            collision_enabled,
        })
    }
}

/// Bounding box for a mesh.
#[derive(Default, Debug, Copy, Clone)]
pub struct BoundingBox {
    pub start: Vec3,
    pub end: Vec3,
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
        Ok(BoundingBox { start, end })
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
    /// Buffer of vertex indices. Each index points into all of the vertex buffers, sets of 3
    /// vertices make a triangle.
    pub primitives: Vec<[u16; 3]>,
    /// Interpreted vertex format.
    pub vertex_format: VertexFormat,
    /// Vertex data for this mesh.
    pub vertex_data: SubmeshVertexData,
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
        } = cursor.take_chunk_children(ids::SUBMESH_DATA)?;

        Ok(Self {
            shader,
            vertex_format,
            primitives,
            vertex_data,
            bone_mappings,
        })
    }
}

struct SubmeshData {
    vertex_format: VertexFormat,
    primitives: Vec<[u16; 3]>,
    vertex_data: SubmeshVertexData,
    bone_mappings: Vec<usize>,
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

        let SubmeshHeader {
            num_verts,
            num_primitives,
        } = cursor.take_chunk_data(ids::SUBMESH_INFO)?;
        let vertex_format = cursor.take_chunk_data(ids::SUBMESH_VERTEX_FORMAT)?;
        let mut primitives = None;
        let mut vertex_data = None;
        let mut bone_mappings = None;
        while !cursor.is_empty() {
            let chunk: Chunk = cursor.take()?;
            match chunk.id() {
                ids::SUBMESH_INDEX_BUF => {
                    chunk.collect_data_with_name(INDEX_BUF, &mut primitives, |cursor| {
                        let mut primitives = Vec::with_capacity(num_primitives);
                        for idx in 0..num_primitives {
                            primitives.push(cursor.take_ctx(DecodingPrimitive(idx))?);
                        }
                        Ok(primitives)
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
                    vertex_data =
                        Some(chunk.decode_data_with_ctx(WhileDecoding(BUF_V1), |cursor| {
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
                    vertex_data =
                        Some(chunk.decode_data_with_ctx(WhileDecoding(BUF_V2), |cursor| {
                            SubmeshVertexData::take_from::<true>(cursor, num_verts, vertex_format)
                        })?);
                }
                ids::SUBMESH_ANIM_MAP => todo!(),
                ids::SUBMESH_COLLISION => {
                    // We ignore collision for now.
                }
                _ => {
                    return Err(chunk.expected(one_of!(INDEX_BUF, BUF_V1, BUF_V2, ANIM_MAP, COL)));
                }
            }
        }
        Ok(Self {
            vertex_format,
            primitives: primitives.require_chunk(ids::SUBMESH_INDEX_BUF, cursor.pos())?,
            vertex_data: vertex_data.require(
                "a vertex buffer chunk (0x00010005 or 0x00010007)",
                cursor.pos(),
            )?,
            bone_mappings: bone_mappings.unwrap_or_default(),
        })
    }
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
        Ok(Self {
            num_verts,
            num_primitives,
        })
    }
}

bitflags! {
    /// Identifies which vertex fields should actually be bound.
    #[derive(Debug, Copy, Clone, Eq, PartialEq)]
    pub struct VertexFormat : u32 {
        const Positions = 0x01;
        const Normals = 0x02;
        const TexCoords = 0x04;
        const TangentBinormals = 0x08;
        const Colors = 0x10;
        const Bones = 0x20;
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
                // TODO: ????? what should this do
                VertexFormat::Positions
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

impl Submesh {
    /// Parse a Submesh from the materials and data chunks.
    fn parse(materials: ChunkContent, data: ChunkContent) -> anyhow::Result<Self> {
        let shader =
            Shader::parse(materials).context("parsing the submesh material information")?;

        let mut data = data.children()?;

        #[derive(Error, Debug, Copy, Clone)]
        #[error("parsing the submesh info (chunk 00010001)")]
        struct SubmeshInfoCtx;
        let (U32Usize(num_vertices), U32Usize(num_primitives), _padding): (_, _, &[u8; 120]) = data
            .expect_chunk(ids::SUBMESH_INFO)
            .context(SubmeshInfoCtx)?
            .data()
            .context(SubmeshInfoCtx)?
            .convert()
            .context(SubmeshInfoCtx)?;

        #[derive(Error, Debug, Copy, Clone)]
        #[error("parsing the submesh vertex format (chunk 00010002)")]
        struct VertexFmtCtx;
        let vertex_format_string: String = data
            .expect_chunk(ids::SUBMESH_VERTEX_FORMAT)
            .context(VertexFmtCtx)?
            .data()
            .context(VertexFmtCtx)?
            .convert()
            .context(VertexFmtCtx)?;
        let vertex_format = vertex_format_string.parse().context(VertexFmtCtx)?;

        let mut submesh = Submesh {
            shader,
            vertex_format_string,
            vertex_format,
            primitives: Vec::new(),
            bone_mappings: Vec::new(),
            vertex_data: SubmeshVertexData::with_capacity(num_vertices),
        };

        loop {
            let chunk = data.try_expect_chunk([
                ids::SUBMESH_INDEX_BUF,
                ids::SUBMESH_ANIM_MAP,
                ids::SUBMESH_VERTEX_BUF_V1,
                ids::SUBMESH_VERTEX_BUF_V2,
                ids::SUBMESH_COLLISION,
            ])?;
            let chunk = match chunk {
                Some(chunk) => chunk,
                None => break,
            };
            match chunk.id() {
                ids::SUBMESH_INDEX_BUF => {
                    submesh
                        .parse_index_buf(chunk.content(), num_primitives)
                        .context("parsing the submesh index buffer (chunk 00010004)")?;
                }
                ids::SUBMESH_ANIM_MAP => {
                    submesh
                        .parse_bone_mapping(chunk.content())
                        .context("parsing the submesh animation mapping (chunk 00010006)")?;
                }
                ids::SUBMESH_VERTEX_BUF_V1 => {
                    submesher
                        .vertex_data
                        .parse_v1(chunk.content(), num_vertices)
                        .context("parsing the submesh v1 vertex buffer (chunk 00010005)")?;
                }
                ids::SUBMESH_VERTEX_BUF_V2 => {
                    submesh
                        .vertex_data
                        .parse_v2(chunk.content(), num_vertices)
                        .context("parsing the submesh v1 vertex buffer (chunk 00010007)")?;
                }
                ids::SUBMESH_COLLISION => {}
                _ => unreachable!(),
            }
        }

        data.expect_empty()?;

        if submesh.primitives.is_empty() {
            Err(FormatError::MissingPrimitives)?;
        }
        if submesh.vertex_data.positions.is_empty() {
            Err(FormatError::MissingVertices)?;
        }
        for prim in &submesh.primitives {
            for &idx in prim {
                if idx as usize >= submesh.vertex_data.positions.len() {
                    Err(FormatError::PrimitiveIndexOutOfRange {
                        idx,
                        len: submesh.vertex_data.positions.len(),
                    })?;
                }
            }
        }
        if !submesh.bone_mappings.is_empty() {
            let bone_index_count = submesh.bone_mappings.len().min(u16::MAX as usize) as u16;
            for (bidx, &bwt) in submesh
                .vertex_data
                .bone_indices
                .iter_mut()
                .zip(submesh.vertex_data.bone_weights.iter())
            {
                *bidx = squash_bone_indices(*bidx, bwt, bone_index_count)?;
            }
        }

        Ok(submesh)
    }

    fn parse_index_buf(&mut self, data: ChunkContent, expected: usize) -> anyhow::Result<()> {
        if !self.primitives.is_empty() {
            Err(FormatError::DuplicateChunk {
                id: ids::SUBMESH_INDEX_BUF,
            })?;
        }
        self.primitives = data.data()?.convert()?;

        if self.primitives.len() != expected {
            Err(FormatError::WrongContentCount {
                expected,
                actual: self.primitives.len(),
            })?;
        }
        Ok(())
    }

    fn parse_bone_mapping(&mut self, data: ChunkContent) -> anyhow::Result<()> {
        if !self.bone_mappings.is_empty() {
            Err(FormatError::DuplicateChunk {
                id: ids::SUBMESH_ANIM_MAP,
            })?;
        }
        let U32UsizeVec(value) = data.data()?.convert()?;
        self.bone_mappings = value;
        Ok(())
    }
}

/// Contains data for each vertex in the submesh.
#[derive(Debug, Default)]
pub struct SubmeshVertexData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tex_coords: [Vec<[f32; 2]>; 4],
    pub tangents: Vec<[f32; 3]>,
    pub binormals: Vec<[f32; 3]>,
    pub colors: Vec<[f32; 4]>,
    /// Indexes into the bone_mappings array.
    pub bone_indices: Vec<[u16; 4]>,
    pub bone_weights: Vec<[f32; 4]>,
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
        }
    }

    /// Take vertex data for the given number of verts of the specified version from the cursor.
    fn take_from<const V2: bool>(
        cursor: &mut Cursor<'_>,
        num_verts: usize,
        vertex_format: VertexFormat,
    ) -> Result<Self, ChunkError> {
        let res = Self::with_capacity(num_verts, vertex_format);
        todo!()
    }
}

struct Vertex {
    positions: [f32; 3],
    normals: [f32; 3],
    tex_coords: [[f32; 2]; 4],
    tangents: [f32; 3],
    binormals: [f32; 3],
    colors: [f32; 4],
    // Indexes into the bone_mappings array.
    bone_indices: [u16; 4],
    bone_weights: [f32; 4],
}

//    /// Parse v1 vertex data into self, errors if self already contains vertex data or the amount of
//    /// data read doesn't match what is expected.
//    fn parse_v1(&mut self, data: ChunkContent, expected: usize) -> anyhow::Result<()> {
//        type VertexV1 = (
//            // Position
//            [f32; 3],
//            // Normal
//            [f32; 3],
//            // Tex coords
//            [[f32; 2]; 4],
//            // Tangent
//            [f32; 3],
//            // Binormal
//            [f32; 3],
//            // Color
//            [f32; 4],
//            // Bone indices
//            [u32; 4],
//            // Bone weights
//            [f32; 4],
//        );
//
//        if !self.positions.is_empty() {
//            Err(FormatError::DuplicateChunk {
//                id: ids::SUBMESH_VERTEX_BUF_V1,
//            })?;
//        }
//
//        let mut vert_data = data.data()?.as_data();
//        while !vert_data.is_empty() {
//            let (pos, norm, [t0, t1, t2, t3], tan, binorm, col, bidx, bwt): VertexV1 =
//                vert_data.take()?;
//            let bidx = squash_bone_indices(bidx, bwt, u16::MAX)?;
//            self.positions.push(pos);
//            self.normals.push(norm);
//            self.tex_coords[0].push(t0);
//            self.tex_coords[1].push(t1);
//            self.tex_coords[2].push(t2);
//            self.tex_coords[3].push(t3);
//            self.tangents.push(tan);
//            self.binormals.push(binorm);
//            self.colors.push(col);
//            self.bone_indices.push(bidx);
//            self.bone_weights.push(bwt);
//        }
//
//        if self.positions.len() != expected {
//            Err(FormatError::WrongContentCount {
//                expected,
//                actual: self.positions.len(),
//            })?;
//        }
//        Ok(())
//    }
//
//    /// Parse v2 vertex data into self, errors if self already contains vertex data or the amount of
//    /// data read doesn't match what is expected.
//    fn parse_v2(&mut self, data: ChunkContent, expected: usize) -> anyhow::Result<()> {
//        type VertexV2 = (
//            // Position
//            [f32; 3],
//            // Normal
//            [f32; 3],
//            // Tex coords
//            [[f32; 2]; 4],
//            // Tangent
//            [f32; 3],
//            // Binormal
//            [f32; 3],
//            // Color
//            [f32; 4],
//            // Unused.
//            [f32; 4],
//            // Bone indices
//            [u32; 4],
//            // Bone weights
//            [f32; 4],
//        );
//
//        if !self.positions.is_empty() {
//            Err(FormatError::DuplicateChunk {
//                id: ids::SUBMESH_VERTEX_BUF_V2,
//            })?;
//        }
//
//        let mut vert_data = data.data()?.as_data();
//        while !vert_data.is_empty() {
//            let (pos, norm, [t0, t1, t2, t3], tan, binorm, col, _unused, bidx, bwt): VertexV2 =
//                vert_data.take()?;
//            let bidx = squash_bone_indices(bidx, bwt, u16::MAX)?;
//            self.positions.push(pos);
//            self.normals.push(norm);
//            self.tex_coords[0].push(t0);
//            self.tex_coords[1].push(t1);
//            self.tex_coords[2].push(t2);
//            self.tex_coords[3].push(t3);
//            self.tangents.push(tan);
//            self.binormals.push(binorm);
//            self.colors.push(col);
//            self.bone_indices.push(bidx);
//            self.bone_weights.push(bwt);
//        }
//
//        if self.positions.len() != expected {
//            Err(FormatError::WrongContentCount {
//                expected,
//                actual: self.positions.len(),
//            })?;
//        }
//        Ok(())
//    }
//}

/// Squash an array of u32 values down to u16. Uses bone weights to decide whether to treat
/// out-of-bounds indexes as an error, as some models have invalid indices in zero-weight bones.
fn squash_bone_indices(
    [i1, i2, i3, i4]: [impl Into<u32>; 4],
    [w1, w2, w3, w4]: [f32; 4],
    index_count: u16,
) -> anyhow::Result<[u16; 4]> {
    Ok([
        squash_bone_idx(i1, w1, index_count)?,
        squash_bone_idx(i2, w2, index_count)?,
        squash_bone_idx(i3, w3, index_count)?,
        squash_bone_idx(i4, w4, index_count)?,
    ])
}

fn squash_bone_idx(idx: impl Into<u32>, weight: f32, index_count: u16) -> anyhow::Result<u16> {
    let idx = idx.into();
    if idx >= index_count as u32 {
        // Some models have index 3 set to a large number for unknown reason.
        if weight == 0.0 {
            Ok(0)
        } else {
            Err(FormatError::BoneNotMapped { idx }.into())
        }
    } else {
        Ok(idx as u16)
    }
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
impl<'b, T: FromCursor<'b> + 'static> FromCursor<'b> for ShaderParamChunk<T> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        named_mini_chunk_id!(Name = ids::SUBMESH_MATERIAL_PARAM_NAME, "name");
        named_mini_chunk_id!(Value = ids::SUBMESH_MATERIAL_PARAM_VALUE, "value");
        let (mut name, mut value) = (None, None);
        while !cursor.is_empty() {
            let chunk: MiniChunk = cursor.take()?;
            match chunk.id() {
                Name::ID => chunk.collect_named(Name, &mut name)?,
                Value::ID => chunk.collect_named(Value, &mut value)?,
                _ => return Err(chunk.expected(one_of!(Name, Value))),
            }
        }
        Ok(ShaderParamChunk {
            name: name.require(Name, cursor.pos())?,
            value: value.require(Value, cursor.pos())?,
        })
    }
}

/// Create a message describing ShaderParamChunk with the given chunk id.
// Just be lazy: use 'static since that's all we need, no need to go defining a custom description
// type for ShaderParamChunk.
fn shader_param<T: DescribeType + 'static>(chunk_id: u32) -> impl Message {
    typed_chunk::<ShaderParamChunk<T>>(chunk_id)
}
