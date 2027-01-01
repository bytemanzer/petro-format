use std::fmt;

use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::message::{
    FormatDescription, MissingRequired, NamedChunk, named_chunk, typed_chunk,
};
use petro_chunked::error::{
    ChunkError, ChunkErrorKind, for_each_unanchored_ctx, with_unanchored_context,
};
use petro_chunked::one_of;
use tracing::warn;

use crate::context::{
    ValidatingSubmesh, decoding_light, decoding_mesh, validating_dazzle_connection,
    validating_object_connection, validating_proxy_connection,
};
use crate::ids;
use crate::model::connections::{Connections, DazzleConnection, ObjectConnection, ProxyConnection};
use crate::model::object::Object;
use crate::model::object::light::Light;
use crate::model::object::mesh::Mesh;
use crate::model::skeleton::{Bone, Skeleton};

mod connections;
pub mod object;
pub mod skeleton;

/// An ALO model, as documented in the
/// [Alamo Object Model Format](https://modtools.petrolution.net/file-formats/alo-model-format.html).
///
/// An ALO model consists of a skeleton, to which everything else is attached, and a set of lights
/// and meshes (objects) which are attached to particular bones. Each mesh in a model consists of a
/// set of sub-meshes which each have a single material.
///
/// `AloModel` does not try to perfectly represent the full file format of an ALO file. Instead, it
/// is intended to load the model in a state that's mostly ready to load into a game engine, with
/// some bias towards structures that are compatible with [Bevy](https://bevy.org).
///
/// Major differences from the ALO file format include:
///
/// *   Many chunks are flattened into a single structure, e.g.
///     [`Submesh`es][object::mesh::Submesh] in the wire format consist of a pair of
///     chunks containing child-chunks for vertex data and materials. `petro-alo` places most of
///     that structure directly in the `Submesh` for simplicity.
/// *   Chunks with more than one format are unified with default or optional values, e.g.
///     [`Bone`s][Bone] have two formats, `0x206` or `0x206` depending on whether the bone has a
///     billboard mode. In `petro-alo`, all bones are `Bone`, with 0x205 bonees filled in with
///     [`BillboardMode::Disable`][skeleton::BillboardMode::Disable].
/// *   Some structural information is move into the bones and meshes. Specifically, the entire
///     "connection" chunk is turned into fields on the objects and bones:
///     *   [`Mesh`es][object::mesh::Mesh] and [`Light`s][object::light::Light] directly store the
///         index of their parent bone.
///     *   [`Proxy`][skeleton::Proxy] connection points are stored directly on the [`Bone`s][Bone].
/// *   Some field types are adjusted to bias towards Bevy. For example, per-vertex bone indices are
///     held as `[u16; 4]` to match the input for Bery, rather than `[u32; 4]` as stored on-disk.
/// *   Some extra data is pre-computed, e.g. we precompute local-to-global matricies for each bone,
///     to make it easier to compute inverse-bindposes.
#[derive(Debug, Clone)]
pub struct AloModel {
    /// The skeleton of the model. The first bone in the vector is the root, which has no parent.
    /// All other bones specify a parent index, which is a bone defined earlier in the vector that
    /// they should attach to.
    pub skeleton: Vec<Bone>,
    /// Objects (meshes and lights) which make up the model. Each object is attached to exactly one
    /// bone, which controls its transform matrix, as meshes and lights have no transform properties
    /// on their own.
    pub objects: Vec<Object>,
}

impl AloModel {
    /// Parse an AloModel from a slice containing the full file.
    pub fn parse(bytes: &[u8]) -> Result<Self, ChunkError> {
        petro_chunked::decode::<Self>(bytes)
    }

    /// Parse an AloModel from a slice containing the full file.
    ///
    /// This function allows the file to contain extra trailing bytes which are not part of the
    /// model. Some ALO files, likely coming from the Blender export plugin, have trailing bytes
    /// from prior exports, likely from failing to truncate files on overwrite. Some games may wish
    /// to accept such malformed files, so this variant of [`parse`][Self::parse] only logs a
    /// warning when there are unused trailing bytes rather than producing an error.
    pub fn parse_allow_trailing(bytes: &[u8]) -> Result<Self, ChunkError> {
        let mut cursor = Cursor::full_file(bytes);
        let res = cursor.take()?;
        if !cursor.is_empty() {
            warn!("file has {} unused bytes at end", cursor.len());
        }
        Ok(res)
    }
}

impl FormatDescription for AloModel {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an ALO model file"
        } else {
            "AloModel"
        })
    }
}

impl<'b> FromCursor<'b> for AloModel {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        const CONNECTIONS_CHUNK: NamedChunk<&str> = named_chunk(ids::CONNECTION, "Connections");

        let Skeleton { bones: mut skeleton } = cursor.take_chunk_children(ids::SKELETON)?;
        let mut objects = Vec::new();
        let mut has_connections = false;
        while !cursor.is_empty() {
            let chunk: Chunk = cursor.take()?;
            match chunk.id() {
                ids::MESH => chunk.with_ctx(decoding_mesh(objects.len()), |chunk| {
                    let mesh = chunk.decode_chunks()?;
                    validate_submesh_bone_mappings(&mesh, &skeleton)?;
                    objects.push(Object::Mesh(mesh));
                    Ok(())
                })?,
                ids::LIGHT => chunk.with_ctx(decoding_light(objects.len()), |chunk| {
                    let light = chunk.decode_chunks()?;
                    objects.push(Object::Light(light));
                    Ok(())
                })?,
                ids::CONNECTION => {
                    chunk.decode_chunks_with(CONNECTIONS_CHUNK.name, |cursor| {
                        let connections = cursor.take()?;
                        // The connections we put in the Option<Connections> variable outside
                        // the loop is a hollowed-out shell which only serves as a marker that we've already seen a
                        validate_and_apply_connections(connections, &mut skeleton, &mut objects)?;
                        Ok(())
                    })?;
                    has_connections = true;
                    // Stop parsing after encountering a single connections chunk, assume this marks
                    // the end of the model.
                    break;
                }
                _ => {
                    return Err(chunk.expected(one_of![
                        typed_chunk::<Mesh>(ids::MESH),
                        typed_chunk::<Light>(ids::LIGHT),
                        CONNECTIONS_CHUNK,
                    ]));
                }
            }
        }
        if !objects.is_empty() && !has_connections {
            return Err(ChunkError::new(
                ChunkErrorKind::InvalidChunkStructure,
                MissingRequired(CONNECTIONS_CHUNK),
                cursor.pos(),
            )
            .with_unanchored_context(
                "note: required because the model has at least one mesh or light",
            ));
        }

        Ok(AloModel { skeleton, objects })
    }
}

/// Validate submesh bone mappings. Requires skeleton to have been defined already.
fn validate_submesh_bone_mappings(mesh: &Mesh, skeleton: &[Bone]) -> Result<(), ChunkError> {
    for_each_unanchored_ctx(&mesh.submeshes, ValidatingSubmesh, |submesh| {
        if submesh.bone_mappings.is_empty() {
            return Ok(());
        }
        for &bone_idx in submesh.bone_mappings.iter() {
            if bone_idx >= skeleton.len() {
                return Err(ChunkError::new_unanchored(
                    ChunkErrorKind::InvalidValue,
                    format!(
                        "mapped bone index {bone_idx} out of range; skeleton has {} bones",
                        skeleton.len()
                    ),
                ));
            }
        }
        Ok(())
    })
}

/// Validate and apply all connections.
fn validate_and_apply_connections(
    connections: Connections,
    skeleton: &mut [Bone],
    objects: &mut [Object],
) -> Result<(), ChunkError> {
    with_unanchored_context("while validating and applying connections", || {
        attach_objects(&connections.objects, skeleton, objects)?;
        attach_proxies(connections.proxies, skeleton)?;
        attach_dazzles(connections.dazzles, skeleton)?;
        Ok(())
    })
}

/// Validates the parent indicies for the object and light connections and applies them to the
/// corresponding mesh/light.
fn attach_objects(
    connections: &[ObjectConnection],
    skeleton: &[Bone],
    objects: &mut [Object],
) -> Result<(), ChunkError> {
    let mut num_parented_objects = 0;
    let mut parented_objects = vec![false; objects.len()];
    for_each_unanchored_ctx(connections, validating_object_connection, |obj_conn| {
        if obj_conn.bone >= skeleton.len() {
            return Err(ChunkError::new_unanchored(
                ChunkErrorKind::InvalidValue,
                format!(
                    "connection bone target {} out of range; skeleton has {} bones",
                    obj_conn.bone,
                    skeleton.len()
                ),
            ));
        }
        match objects.get_mut(obj_conn.object) {
            None => {
                return Err(ChunkError::new_unanchored(
                    ChunkErrorKind::InvalidValue,
                    format!(
                        "connection object target {} out of range; file defines {} objects",
                        obj_conn.object,
                        objects.len(),
                    ),
                ));
            }
            Some(obj) => {
                if parented_objects[obj_conn.object] {
                    return Err(ChunkError::new_unanchored(
                        ChunkErrorKind::InvalidValue,
                        format!(
                            "object {} ({}) was connected to a bone more than once",
                            obj_conn.object,
                            obj.kind(),
                        ),
                    ));
                }
                parented_objects[obj_conn.object] = true;
                num_parented_objects += 1;
                obj.set_parent(obj_conn.bone);
            }
        }
        Ok(())
    })?;
    if num_parented_objects < objects.len() {
        return Err(ChunkError::new_unanchored(
            ChunkErrorKind::InvalidValue,
            format!(
                "{} objects were not attached to any bone",
                objects.len() - num_parented_objects,
            ),
        ));
    }
    Ok(())
}

/// Attach proxies to the corresponding bones in the skeleton.
fn attach_proxies(proxies: Vec<ProxyConnection>, skeleton: &mut [Bone]) -> Result<(), ChunkError> {
    for_each_unanchored_ctx(proxies, validating_proxy_connection, |proxy_conn| {
        let bone = match skeleton.get_mut(proxy_conn.bone) {
            Some(bone) => bone,
            None => {
                return Err(ChunkError::new_unanchored(
                    ChunkErrorKind::InvalidValue,
                    format!(
                        "proxy connection refers to bone {} but the skeleton only defines {} bones",
                        proxy_conn.bone,
                        skeleton.len(),
                    ),
                ));
            }
        };
        bone.proxies.push(proxy_conn.into());
        Ok(())
    })
}

/// Attach dazzles to the corresponding bones in the skeleton.
fn attach_dazzles(dazzles: Vec<DazzleConnection>, skeleton: &mut [Bone]) -> Result<(), ChunkError> {
    for_each_unanchored_ctx(dazzles, validating_dazzle_connection, |dazzle_conn| {
        let bone = match skeleton.get_mut(dazzle_conn.bone) {
            Some(bone) => bone,
            None => {
                return Err(ChunkError::new_unanchored(
                    ChunkErrorKind::InvalidValue,
                    format!(
                        "dazzle connection refers to bone {} but the skeleton only defines {} bones",
                        dazzle_conn.bone,
                        skeleton.len(),
                    ),
                ));
            }
        };
        bone.dazzles.push(dazzle_conn.into());
        Ok(())
    })
}
