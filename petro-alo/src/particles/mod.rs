use std::fmt;

use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::message::{FormatDescription, decoding_field, typed_chunk};
use petro_chunked::error::{ChunkError, RequireExt};
use petro_chunked::one_of;

use crate::ids;
use crate::particles::emitter::{Emitter, Emitters};

pub mod emitter;

/// An ALO particle system, as documented in
/// [Alamo Particle File
/// Format](https://modtools.petrolution.net/file-formats/alo-particle-format.html).
///
/// Like [`AloModel`][crate::model::AloModel], `AloParticles` flattens several container chunks into
/// direct fields and fills in format-version defaults for optional properties that were added in
/// later versions of the Alamo engine.
#[derive(Debug, Clone)]
pub struct AloParticles {
    /// Name of the particle system. This is supposed to match the filename without extension.
    pub name: String,
    /// Internal ID of the particle system, used by the editor. Can probably be disregarded.
    pub id: u32,
    /// If true, particles should finish their individual simulations even after the particle system
    /// is removed/stopped.
    pub persist: bool,
    /// Particle emitters used in the particle system.
    pub emitters: Vec<Emitter>,
}

impl AloParticles {
    /// Parse AloParticles from a slice containing the full file.
    pub fn parse(bytes: &[u8]) -> Result<Self, ChunkError> {
        petro_chunked::decode::<Self>(bytes)
    }
}

impl FormatDescription for AloParticles {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an ALO particle system file"
        } else {
            "AloParticles"
        })
    }
}

impl<'b> FromCursor<'b> for AloParticles {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let chunk: Chunk = cursor.take()?;
        chunk.expect_chunks_with(ids::PARTICLES, "Particles", |cursor| {
            let mut name = None;
            let mut id = None;
            let mut persist = None;
            let mut emitters = None;
            while !cursor.is_empty() {
                let chunk: Chunk = cursor.take()?;
                match chunk.id() {
                    ids::PARTICLE_SYSTEM_NAME => chunk.collect_data(&mut name)?,
                    ids::PARTICLE_SYSTEM_ID => chunk.collect_data(&mut id)?,
                    ids::PARTICLE_SYSTEM_PERSIST => chunk.collect_data(&mut persist)?,
                    ids::PARTICLE_EMITTERS => chunk.collect_chunks(&mut emitters)?,
                    _ => {
                        return Err(chunk.expected(one_of![
                            typed_chunk::<ParticleSystemName>(ids::PARTICLE_SYSTEM_NAME),
                            typed_chunk::<ParticleSystemId>(ids::PARTICLE_SYSTEM_ID),
                            typed_chunk::<ParticleSystemPersistence>(ids::PARTICLE_SYSTEM_PERSIST),
                            typed_chunk::<Emitters>(ids::PARTICLE_EMITTERS),
                        ]));
                    }
                }
            }
            let pos = cursor.pos();
            let ParticleSystemName(name) = name.require_chunk(ids::PARTICLE_SYSTEM_NAME, pos)?;
            let ParticleSystemId(id) = id.require_chunk(ids::PARTICLE_SYSTEM_ID, pos)?;
            let persist = persist.map(|p: ParticleSystemPersistence| p.0).unwrap_or(false);
            let Emitters { emitters } = emitters.require_chunk(ids::PARTICLE_EMITTERS, pos)?;
            Ok(Self { name, id, persist, emitters })
        })
    }
}

struct ParticleSystemName(String);

impl FormatDescription for ParticleSystemName {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the name of an ALO particle system"
        } else {
            "ParticleSystemName"
        })
    }
}

impl<'b> FromCursor<'b> for ParticleSystemName {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let name = cursor.take_ctx(decoding_field("name"))?;
        Ok(ParticleSystemName(name))
    }
}

struct ParticleSystemId(u32);

impl FormatDescription for ParticleSystemId {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the editor-internal ID of an ALO particle system"
        } else {
            "ParticleSystemId"
        })
    }
}

impl<'b> FromCursor<'b> for ParticleSystemId {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let id = cursor.take_ctx(decoding_field("id"))?;
        Ok(ParticleSystemId(id))
    }
}

struct ParticleSystemPersistence(bool);

impl FormatDescription for ParticleSystemPersistence {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the persistence setting of an ALO particle system"
        } else {
            "ParticleSystemPersistence"
        })
    }
}

impl<'b> FromCursor<'b> for ParticleSystemPersistence {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let persist: u8 = cursor.take_ctx(decoding_field("persist"))?;
        Ok(ParticleSystemPersistence(persist != 0))
    }
}
