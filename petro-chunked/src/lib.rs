//! Provides helpers for working with Petroglyph chunked files.

use crate::cursor::{Cursor, FromCursor};
use crate::error::ChunkError;
use crate::error::message::typed_input;

pub mod chunk;
pub mod cursor;
pub mod error;
pub mod minichunk;
pub mod wireformat;

/// Decode a slice representing a complete input as some value T.
pub fn decode<'b, T: FromCursor<'b>>(bytes: &'b [u8]) -> Result<T, ChunkError> {
    let mut cursor = Cursor::full_file(bytes);
    let res = cursor.take()?;
    cursor.reject_unused(typed_input::<T>())?;
    Ok(res)
}
