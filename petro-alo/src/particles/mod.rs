use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::ChunkError;
use petro_chunked::error::message::{FormatDescription, named_chunk};
use tracing::warn;

use crate::ids;

/// An ALO particle system, as documented in
/// [Alamo Particle File
/// Format](https://modtools.petrolution.net/file-formats/alo-particle-format.html).
#[derive(Debug)]
pub struct AloParticles {}

impl AloParticles {
    /// Parse AloParticles from a slice containing the full file.
    pub fn parse(bytes: &[u8]) -> Result<Self, ChunkError> {
        petro_chunked::decode::<Self>(bytes)
    }
}

impl FormatDescription for AloParticles {
    fn fmt(f: &mut std::fmt::Formatter) -> std::fmt::Result {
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
        if chunk.id() != ids::PARTICLES {
            return Err(chunk.expected(named_chunk(ids::PARTICLES, "Particles")));
        }
        warn!("AloParticles is not yet implemented");
        Ok(Self {})
    }
}
