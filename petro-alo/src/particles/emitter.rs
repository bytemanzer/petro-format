use std::fmt;

use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::ChunkError;
use petro_chunked::error::message::{FormatDescription, decoding_index};

use crate::ids;

/// Parses the particle emitters chunk contents.
#[derive(Debug)]
pub(super) struct Emitters {
    pub emitters: Vec<Emitter>,
}

impl FormatDescription for Emitters {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a particle system emitter list"
        } else {
            "Emitters"
        })
    }
}

impl<'b> FromCursor<'b> for Emitters {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let mut emitters = Vec::new();
        while !cursor.is_empty() {
            let emitter = cursor
                .take_chunk_children_ctx(decoding_index(emitters.len()), ids::PARTICLE_EMITTER)?;
            // TODO: If relationships are always backwards-looking, we can validate them here.
            emitters.push(emitter);
        }
        // TODO: If relationships are potentially forwards-looking, we have to wait to validate them
        // here.
        Ok(Self { emitters })
    }
}

#[derive(Debug)]
pub struct Emitter {}

impl FormatDescription for Emitter {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a particle system emitter"
        } else {
            "Emitter"
        })
    }
}

impl<'b> FromCursor<'b> for Emitter {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        todo!()
    }
}
