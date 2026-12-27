//! Shared visibility state used across ALO models and ALA animations.

use std::fmt;

use petro_chunked::cursor::{Cursor, CursorPosContext as _, FromCursor};
use petro_chunked::error::message::{FormatDescription, invalid_bool_value};
use petro_chunked::error::{ChunkError, ChunkErrorKind};

/// Visibility state of a bone or attached object.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum Visibility {
    /// Item is visible.
    Visible,
    /// Item is hidden.
    Hidden,
}

impl Visibility {
    /// Returns `true` if `self` is [`Self::Visible`].
    pub const fn is_visible(self) -> bool {
        matches!(self, Self::Visible)
    }

    /// Returns `true` if `self` is [`Self::Hidden`].
    pub const fn is_hidden(self) -> bool {
        matches!(self, Self::Hidden)
    }
}

/// Wire helper for a 32-bit `0`/`1` flag where `1` means [`Visibility::Visible`] and `0` means
/// [`Visibility::Hidden`].
pub(crate) struct Visible32(pub Visibility);

impl From<Visible32> for Visibility {
    fn from(value: Visible32) -> Self {
        value.0
    }
}

impl FormatDescription for Visible32 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a 32-bit visible flag"
        } else {
            "Visible32"
        })
    }
}

impl<'b> FromCursor<'b> for Visible32 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let bytes = cursor.take_array().wrong_len_for::<Self>()?;
        match u32::from_le_bytes(*bytes) {
            0 => Ok(Self(Visibility::Hidden)),
            1 => Ok(Self(Visibility::Visible)),
            other => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                invalid_bool_value::<Self, u32>(other),
                pos,
            )),
        }
    }
}

/// Wire helper for a 32-bit `0`/`1` flag where `1` means [`Visibility::Hidden`] and `0` means
/// [`Visibility::Visible`].
pub(crate) struct Hidden32(pub Visibility);

impl From<Hidden32> for Visibility {
    fn from(value: Hidden32) -> Self {
        value.0
    }
}

impl FormatDescription for Hidden32 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a 32-bit hidden flag"
        } else {
            "Hidden32"
        })
    }
}

impl<'b> FromCursor<'b> for Hidden32 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let bytes = cursor.take_array().wrong_len_for::<Self>()?;
        match u32::from_le_bytes(*bytes) {
            0 => Ok(Self(Visibility::Visible)),
            1 => Ok(Self(Visibility::Hidden)),
            other => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                invalid_bool_value::<Self, u32>(other),
                pos,
            )),
        }
    }
}
