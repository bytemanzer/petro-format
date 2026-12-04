use std::fmt;

use crate::cursor::{Cursor, FromCursor};
use crate::error::message::{
    DescribeType, Duplicate, MiniChunkBody, Unexpected, decoding_field, decoding_mini_chunk,
    decoding_typed_mini_chunk, mini_chunk, typed_mini_chunk,
};
use crate::error::{ChunkError, ChunkErrorKind, Message};
use crate::wireformat::Usize8;

/// Declares a type representing the ID of a named mini-chunk.
#[macro_export]
macro_rules! named_mini_chunk_id {
    ($vis:vis $Name:ident = $id:expr) => {
        $crate::named_mini_chunk_id!($vis $Name = $id, stringify!($Name))
    };
    ($vis:vis $Name:ident = $id:expr, $name:expr) => {
        #[derive(Copy, Clone)]
        $vis struct $Name;

        impl $Name {
            $vis const ID: u8 = $id;
            $vis const NAME: &str = $name;
        }

        impl std::fmt::Debug for $Name {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.debug_struct(stringify!($Name))
                    .field(stringify!($vis const ID), &Self::ID)
                    .field(stringify!($vis const NAME), &Self::NAME)
                    .finish()
            }
        }

        impl std::fmt::Display for $Name {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(f, "mini-chunk 0x{:0>2x} ({})", Self::ID, Self::NAME)
            }
        }

        impl $crate::minichunk::NamedMiniChunkId for $Name {
            fn id(&self) -> u8 {
                Self::ID
            }

            fn name(&self) -> &str {
                Self::NAME
            }
        }
    };
}

/// A typed mini-chunk name, usable in expectations that take a named mini chunk.
pub trait NamedMiniChunkId: Message + Copy + Clone {
    /// Id of the chunk to match and use in messages.
    fn id(&self) -> u8;

    /// Name of thie mini chunk.
    fn name(&self) -> &str;
}

/// Represents a single mini-chunk from a Petroglyph chunked file.
pub struct MiniChunk<'b> {
    /// Offset of the mini-chunk in the file.
    pos: usize,
    /// ID of this chunk.
    id: u8,
    /// Cursor for reading the body of the mini-chunk.
    body: Cursor<'b>,
}

impl<'b> MiniChunk<'b> {
    /// Get the offset of this mini-chunk within the file.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Gets the ID of the mini-chunk.
    pub fn id(&self) -> u8 {
        self.id
    }

    /// Creates a chunk error saying that this mini-chunk was unexpected, with the provided message
    /// saying what was expected here.
    pub fn expected<M: Message>(self, expected: M) -> ChunkError {
        ChunkError::new(
            ChunkErrorKind::InvalidChunkStructure,
            Unexpected {
                expected,
                actual: mini_chunk(self.id),
            },
            self.pos,
        )
    }

    /// Consume this mini-chunk, decoding the contents, using the given context message.
    ///
    /// The `decoder` function must use the entire mini-chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    fn decode_with_ctx<F, T>(self, message: impl Message, decoder: F) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        let mut body = self.body;
        body.take_with_ctx(message, |cursor| {
            let res = decoder(cursor)?;
            cursor.reject_unused(MiniChunkBody)?;
            Ok(res)
        })
    }

    /// Consume this mini-chunk, decoding the contents with the given `decoder` function. A context
    /// mesage saying what mini-chunk is being decoded will be automatically added.
    ///
    /// The `decoder` function must use the entire mini-chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    pub fn decode_with<F, T>(self, decoder: F) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        let id = self.id;
        self.decode_with_ctx(decoding_mini_chunk(id), decoder)
    }

    /// Consume this mini-chunk, decoding the contents as some [`FromCursor`] type. A context mesage
    /// saying what mini-chunk is being decoded will be automatically added.
    ///
    /// The `decoder` function must use the entire mini-chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    pub fn decode<T: FromCursor<'b>>(self) -> Result<T, ChunkError> {
        let id = self.id;
        self.decode_with_ctx(decoding_typed_mini_chunk::<T>(id), T::take_from)
    }

    /// Like [`decode`][MiniChunk::decode], but stores the result in `collector`. If the `collector`
    /// is already `Some`, produces an error reporting that the mini-chunk is duplicated.
    pub fn collect<T: FromCursor<'b>>(self, collector: &mut Option<T>) -> Result<(), ChunkError> {
        if collector.is_some() {
            return Err(ChunkError::new(
                ChunkErrorKind::InvalidChunkStructure,
                Duplicate(typed_mini_chunk::<T>(self.id)),
                self.pos,
            ));
        }
        *collector = Some(self.decode()?);
        Ok(())
    }

    /// Like [`expect_named`][MiniChunk::expect_named], but stores the result in `collector`. If the
    /// `collector` is already `Some`, produces an error reporting that the mini-chunk is
    /// duplicated.
    pub fn collect_named<T: FromCursor<'b>>(
        self,
        name: impl NamedMiniChunkId,
        collector: &mut Option<T>,
    ) -> Result<(), ChunkError> {
        if collector.is_some() {
            return Err(ChunkError::new(
                ChunkErrorKind::InvalidChunkStructure,
                Duplicate(name),
                self.pos,
            ));
        }
        *collector = Some(self.expect_named(name)?);
        Ok(())
    }

    /// Like [`decode`][MiniChunk::decode], but also checks that the current mini-chunk has the
    /// specified id.
    pub fn expect<T: FromCursor<'b>>(self, id: u8) -> Result<T, ChunkError> {
        if self.id == id {
            self.decode()
        } else {
            Err(self.expected(typed_mini_chunk::<T>(id)))
        }
    }

    /// Like [`decode`][MiniChunk::decode], but also checks that the current mini-chunk has the
    /// specified id, using the name in error messages.
    pub fn expect_named<T: FromCursor<'b>>(
        self,
        name: impl NamedMiniChunkId,
    ) -> Result<T, ChunkError> {
        if self.id == name.id() {
            self.decode_with_ctx(name, T::take_from)
        } else {
            Err(self.expected(name))
        }
    }
}

/// Type description for [`MiniChunk`].
#[derive(Debug)]
pub struct DescribeMiniChunk;

impl fmt::Display for DescribeMiniChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a mini-chunk"
        } else {
            "MiniChunk"
        })
    }
}

impl<'b> DescribeType for MiniChunk<'b> {
    type Description = DescribeMiniChunk;

    fn describe() -> Self::Description {
        DescribeMiniChunk
    }
}

impl<'b> FromCursor<'b> for MiniChunk<'b> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        #[derive(Debug)]
        struct DecodingMiniChunkHeader;
        impl fmt::Display for DecodingMiniChunkHeader {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("while decoding a mini-chunk header")
            }
        }

        #[derive(Debug)]
        struct WrongLenForMiniChunkBody {
            id: u8,
            want: usize,
            got: usize,
        }
        impl fmt::Display for WrongLenForMiniChunkBody {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    f,
                    "not enough bytes to decode body for mini-chunk 0x{:0>8x}, want {} got {}",
                    self.id, self.want, self.got
                )
            }
        }

        let pos = cursor.pos();
        let (id, len) = cursor.take_with_ctx(DecodingMiniChunkHeader, |cursor| {
            let id = cursor.take_ctx(decoding_field("id"))?;
            let Usize8(len) = cursor.take_ctx(decoding_field("len"))?;
            Ok((id, len))
        })?;
        let body = cursor.take_n(len).map_err(|err| {
            ChunkError::new(
                ChunkErrorKind::WrongDataLength,
                WrongLenForMiniChunkBody {
                    id,
                    want: err.want,
                    got: err.got,
                },
                err.pos,
            )
        })?;
        Ok(MiniChunk { pos, id, body })
    }
}
