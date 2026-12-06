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
    DescribeType, FormatDescription, NamedChunk, decoding_field, named_chunk, named_mini_chunk,
    typed_chunk,
};
use petro_chunked::error::{
    ChunkError, ChunkErrorKind, Message, RequireExt, for_each_unanchored_ctx,
    with_unanchored_context,
};
use petro_chunked::minichunk::MiniChunk;
use petro_chunked::one_of;
use petro_chunked::wireformat::{Bool32, Usize32, VecUsize32};

use crate::context::{
    DecodingPrimitive, DecodingShaderParam, DecodingSubmesh, DecodingVertex,
    ValidatingVertexBoneIdx,
};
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
            cursor.take_with_ctx(DecodingSubmesh(idx), |cursor| {
                let submesh = cursor.take()?;
                // TODO: Validation
                submeshes.push(submesh);
                Ok(())
            })?;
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

        let SubmeshHeader { num_verts, num_primitives } =
            cursor.take_chunk_data(ids::SUBMESH_INFO)?;
        let vertex_format = cursor.take_chunk_data(ids::SUBMESH_VERTEX_FORMAT)?;
        let mut primitives = None;
        let mut vertex_data = None;
        let mut bone_mappings = None;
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
                ids::SUBMESH_COLLISION => {
                    // We ignore collision for now.
                }
                _ => {
                    return Err(chunk.expected(one_of!(INDEX_BUF, BUF_V1, BUF_V2, ANIM_MAP, COL)));
                }
            }
        }

        let primitives = primitives.require_chunk(ids::SUBMESH_INDEX_BUF, cursor.pos())?;
        let vertex_data = vertex_data
            .require("a vertex buffer chunk (0x00010005 or 0x00010007)", cursor.pos())?;
        let bone_mappings = bone_mappings.unwrap_or_default();
        validate_bone_indices(&vertex_data.bone_indices, bone_mappings.len())?;

        Ok(Self {
            vertex_format,
            primitives,
            vertex_data,
            bone_mappings,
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
    /// Identifies which vertex fields should actually be bound.
    #[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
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
