//! Provides helpers for unpacking certain Rust types from alternate wire-format types.
//!
//! For these helpers, typical usage is like: `let Helper(foo) =
//! cursor.take_ctx(decoding_field("foo"))?;`

use std::fmt;

use crate::cursor::{Cursor, CursorPosContext, FromCursor};
use crate::error::message::{
    FormatDescription, decoding_index, invalid_bool_value, out_of_range_int, while_decoding,
};
use crate::error::{ChunkError, ChunkErrorKind};

#[cfg(feature = "glam")]
#[doc(inline)]
pub use self::glam::*;

/// A boolean storead as an 8-bit 0 or 1 on the wire.
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct Bool8(pub bool);

impl From<bool> for Bool8 {
    fn from(value: bool) -> Self {
        Self(value)
    }
}

impl From<Bool8> for bool {
    fn from(value: Bool8) -> Self {
        value.0
    }
}

impl FormatDescription for Bool8 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an 8-bit bool value"
        } else {
            "Bool8"
        })
    }
}

impl<'b> FromCursor<'b> for Bool8 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let [byte] = cursor.take_array().wrong_len_for::<Self>()?;
        match *byte {
            0 => Ok(Bool8(false)),
            1 => Ok(Bool8(true)),
            other => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                invalid_bool_value::<Self, u8>(other),
                pos,
            )),
        }
    }
}

/// A boolean stored as a 32-bit 0 or 1.
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct Bool32(pub bool);

impl From<bool> for Bool32 {
    fn from(value: bool) -> Self {
        Self(value)
    }
}

impl From<Bool32> for bool {
    fn from(value: Bool32) -> Self {
        value.0
    }
}

impl FormatDescription for Bool32 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an 32-bit bool value"
        } else {
            "Bool32"
        })
    }
}

impl<'b> FromCursor<'b> for Bool32 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let bytes = cursor.take_array().wrong_len_for::<Self>()?;
        match u32::from_le_bytes(*bytes) {
            0 => Ok(Bool32(false)),
            1 => Ok(Bool32(true)),
            other => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                invalid_bool_value::<Self, u32>(other),
                pos,
            )),
        }
    }
}

/// A Usize packed as 8 bits on the wire.
///
/// This type is handy to make it explicit that a field should consume 8 bits while decoding, but
/// that it will be used as an index, and so you want to expand it to `usize`. You can of course do
/// this with an `as` cast from u8, like `let foo = cursor.take::<u8>()? as usize;`, but it can be
/// clearer and simpler to write `let Usize8(foo) = cursor.take()?;` in many cases. Plus doing it
/// this way gets you clearer error messages if decoding fails, since it will report that the type
/// is an index-like rather than just any u8.
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct Usize8(pub usize);

impl From<usize> for Usize8 {
    fn from(value: usize) -> Self {
        Self(value)
    }
}

impl From<Usize8> for usize {
    fn from(value: Usize8) -> Self {
        value.0
    }
}

impl FormatDescription for Usize8 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a usize packed as an 8-bit integer"
        } else {
            "Usize8"
        })
    }
}

impl<'b> FromCursor<'b> for Usize8 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let [byte] = cursor.take_array().wrong_len_for::<Self>()?;
        Ok(Usize8((*byte).into()))
    }
}

/// A Usize packed as 16 bits on the wire.
///
/// This type is handy to make it explicit that a field should consume 16 bits while decoding, but
/// that it will be used as an index, and so you want to expand it to `usize`. You can of course do
/// this with an `as` cast from u16, like `let foo = cursor.take::<u16>()? as usize;`, but it can be
/// clearer and simpler to write `let Usize16(foo) = cursor.take()?;` in many cases. Plus doing it
/// this way gets you clearer error messages if decoding fails, since it will report that the type
/// is an index-like rather than just any u16.
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct Usize16(pub usize);

impl From<usize> for Usize16 {
    fn from(value: usize) -> Self {
        Self(value)
    }
}

impl From<Usize16> for usize {
    fn from(value: Usize16) -> Self {
        value.0
    }
}

impl FormatDescription for Usize16 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a usize packed as a 16-bit integer"
        } else {
            "Usize16"
        })
    }
}

impl<'b> FromCursor<'b> for Usize16 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let bytes = cursor.take_array().wrong_len_for::<Self>()?;
        let val = u16::from_le_bytes(*bytes);
        Ok(Usize16(val.into()))
    }
}

/// A Usize packed as 32 bits on the wire.
///
/// This helper isn't that necessary on most systems, since you could just use `u32`'s
/// implementation of [`FromCursor`] an then upcast to `usize`, but this type exists for
/// technical-compatibility with 16 bit pointers (rarely necessary) and explicit documentation (nice
/// to have). It's also useful because you can decode like `let Usize32(field) = cursor.take()?;` and
/// then you don't need a cast later on.
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct Usize32(pub usize);

impl From<usize> for Usize32 {
    fn from(value: usize) -> Self {
        Self(value)
    }
}

impl From<Usize32> for usize {
    fn from(value: Usize32) -> Self {
        value.0
    }
}

impl FormatDescription for Usize32 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a usize packed as a 32-bit integer"
        } else {
            "Usize32"
        })
    }
}

impl<'b> FromCursor<'b> for Usize32 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let bytes = cursor.take_array().wrong_len_for::<Self>()?;
        let val = u32::from_le_bytes(*bytes);
        match val.try_into() {
            Ok(val) => Ok(Usize32(val)),
            // This is unreachable in practice on all platforms we care about.
            Err(_) => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                out_of_range_int::<Self, u32>(val),
                pos,
            )),
        }
    }
}

/// A vector of usize indices packed as 32 bites on the wire.
#[derive(Debug, Default, Clone, Eq, PartialEq)]
pub struct VecUsize32(pub Vec<usize>);

impl From<Vec<usize>> for VecUsize32 {
    fn from(value: Vec<usize>) -> Self {
        Self(value)
    }
}

impl From<VecUsize32> for Vec<usize> {
    fn from(value: VecUsize32) -> Self {
        value.0
    }
}

impl FormatDescription for VecUsize32 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a vector of usize values that are packed as 32-bit integers"
        } else {
            "VecUsize32"
        })
    }
}

impl<'b> FromCursor<'b> for VecUsize32 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        cursor.take_with_ctx(while_decoding::<Self>(), |cursor| {
            let mut res = Vec::new();
            while !cursor.is_empty() {
                let Usize32(value) = cursor.take_ctx(decoding_index(res.len()))?;
                res.push(value);
            }
            Ok(VecUsize32(res))
        })
    }
}

/// An optional index, packed as 16 bits on the wire. As a special case, a value of `0xFFFF`
/// (`u16::MAX` / `-1i16`) means `None`.
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct OptUsize16(pub Option<usize>);

impl From<Option<usize>> for OptUsize16 {
    fn from(value: Option<usize>) -> Self {
        Self(value)
    }
}

impl From<OptUsize16> for Option<usize> {
    fn from(value: OptUsize16) -> Self {
        value.0
    }
}

impl FormatDescription for OptUsize16 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an optional usize packed as a 16-bit integer, with u16::MAX meaning None"
        } else {
            "OptUsize16"
        })
    }
}

impl<'b> FromCursor<'b> for OptUsize16 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let bytes = cursor.take_array().wrong_len_for::<Self>()?;
        let val = u16::from_le_bytes(*bytes);
        if val == u16::MAX {
            Ok(OptUsize16(None))
        } else {
            Ok(OptUsize16(Some(val.into())))
        }
    }
}

/// An optional index, packed as 32 bits on the wire. As a special case, a value of 0xFFFFFFFF means
/// `None`.
///
/// This type is useful for handling some packed 32-bit index values used in some chunked formats,
/// where `-1` or equivalently `u32::MAX` represents an "absent" value. Handling these values would
/// take multiple steps if done manually, since you'd probalby want to check for MAX before casting
/// to `usize`. With this type, you can just write `let OptUsize32(foo) = cursor.take()?;` and you
/// get an `Option<usize>` straight from a 32 bit value.
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct OptUsize32(pub Option<usize>);

impl From<Option<usize>> for OptUsize32 {
    fn from(value: Option<usize>) -> Self {
        Self(value)
    }
}

impl From<OptUsize32> for Option<usize> {
    fn from(value: OptUsize32) -> Self {
        value.0
    }
}

impl FormatDescription for OptUsize32 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an optional usize packed as a 32-bit integer, with u32::MAX meaning None"
        } else {
            "OptUsize32"
        })
    }
}

impl<'b> FromCursor<'b> for OptUsize32 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let bytes = cursor.take_array().wrong_len_for::<Self>()?;
        let val = u32::from_le_bytes(*bytes);
        if val == u32::MAX {
            return Ok(OptUsize32(None));
        }
        match val.try_into() {
            Ok(val) => Ok(OptUsize32(Some(val))),
            // This is unreachable in practice on all platforms we care about.
            Err(_) => Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                out_of_range_int::<Self, u32>(val),
                pos,
            )),
        }
    }
}

#[cfg(feature = "glam")]
mod glam {
    use std::fmt;

    use glam::{Mat4, Vec4};

    use crate::cursor::{Cursor, FromCursor};
    use crate::error::ChunkError;
    use crate::error::message::FormatDescription;

    /// A 4x4 transform matrix stored as 3 rows of four columns.
    #[derive(Debug, Default, Copy, Clone, PartialEq)]
    pub struct TransformMat(pub Mat4);

    impl From<Mat4> for TransformMat {
        fn from(value: Mat4) -> Self {
            Self(value)
        }
    }

    impl From<TransformMat> for Mat4 {
        fn from(value: TransformMat) -> Self {
            value.0
        }
    }

    impl FormatDescription for TransformMat {
        fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str(if f.alternate() {
                "a 4x4 transform matrix stored as the first three rows"
            } else {
                "TransformMat"
            })
        }
    }

    impl<'b> FromCursor<'b> for TransformMat {
        fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
            cursor.take_with_ctx("while decoding 3 packed rows of a transform matrix", |cursor| {
                let row0 = cursor.take_ctx("decoding row 0")?;
                let row1 = cursor.take_ctx("decoding row 1")?;
                let row2 = cursor.take_ctx("decoding row 2")?;
                Ok(TransformMat(Mat4::from_rows(row0, row1, row2, Vec4::new(0.0, 0.0, 0.0, 1.0))))
            })
        }
    }
}
