use std::fmt;

use crate::cursor::{Cursor, CursorPosContext as _, FromCursor};
use crate::error::message::{
    ChunkBody, DescribeType, Duplicate, FormatDescription, Unexpected, WhileDecoding,
    WrongChunkKind, chunk, decoding_chunk, decoding_field, decoding_typed_chunk, out_of_range_int,
    typed_chunk,
};
use crate::error::{ChunkError, ChunkErrorKind, Message};

/// Indicates whether a chunk had the 'child chunks' flag set.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ChunkContentKind {
    /// Chunk contains data or mini-chunks.
    Data,
    /// Chunk contains child chunks.
    Chunks,
}

impl fmt::Display for ChunkContentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Data => "data or mini-chunks",
            Self::Chunks => "child chunks",
        })
    }
}

/// Struct representing a single chunk from a chunked file.
pub struct Chunk<'b> {
    /// Offset in the file of this chunk.
    pos: usize,
    /// ID of this chunk.
    id: u32,
    /// Whether the chunk was flagged as containing child chunks or containing mini chunks.
    kind: ChunkContentKind,
    /// Cursor over the contents of the chunk.
    body: Cursor<'b>,
}

impl<'b> Chunk<'b> {
    /// Gets the offset of this chunk in the file.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Gets the ID of this chunk.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Gets the whether the chunk children flag was set.
    pub fn kind(&self) -> ChunkContentKind {
        self.kind
    }

    /// Creates a chunk error saying that this chunk was unexpected, with the provided message
    /// saying what was expected here.
    ///
    /// ```
    /// # use petro_chunked::chunk::Chunk;
    /// # // id = 0x1234,  len = 4, data = 9876 (0x2694)
    /// # let chunk: Chunk = petro_chunked::decode(&[
    /// #    0x34, 0x12, 0x00, 0x00,
    /// #    0x04, 0x00, 0x00, 0x00,
    /// #    0x94, 0x26, 0x00, 0x00,
    /// # ]).unwrap();
    /// let mut count: Option<u32> = None;
    /// let mut name: Option<String> = None;
    /// let res = match chunk.id() {
    ///     0x0001 => chunk.collect_data(&mut count),
    ///     0x0002 => chunk.collect_data(&mut name),
    ///     _ => Err(chunk.expected("chunk 0x0001 or 0x0002")),
    /// };
    /// # assert!(res.is_err());
    /// ```
    pub fn expected<M: Message>(self, expected: M) -> ChunkError {
        ChunkError::new(
            ChunkErrorKind::InvalidChunkStructure,
            Unexpected { expected, actual: chunk(self.id) },
            self.pos,
        )
    }

    /// Consume this chunk, decoding the contents, regardless of body type, adding the provided
    /// context message.
    ///
    /// The `decoder` function must use the entire chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    pub fn decode_with_ctx<F, T>(self, message: impl Message, decoder: F) -> Result<T, ChunkError>
    where
        F: FnOnce(ChunkContentKind, &mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        let mut body = self.body;
        body.take_with_ctx(message, |cursor| {
            let res = decoder(self.kind, cursor)?;
            cursor.reject_unused(ChunkBody)?;
            Ok(res)
        })
    }

    /// Consume this chunk, decoding the contents, regardless of body type. This will add a context
    /// message listing the chunk being decoded on error.
    ///
    /// The `decoder` function must use the entire chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    pub fn decode_with<F, T>(self, decoder: F) -> Result<T, ChunkError>
    where
        F: FnOnce(ChunkContentKind, &mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        let id = self.id;
        self.decode_with_ctx(decoding_chunk(id), decoder)
    }

    /// Like [`decode_with_ctx`][Chunk::decode_with_ctx], but also produces an error if the child
    /// chunks flag does not match the expected type.
    fn decode_kind_with_ctx<F, T>(
        self,
        message: impl Message,
        expected: ChunkContentKind,
        decoder: F,
    ) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        let pos = self.pos;
        self.decode_with_ctx(message, |actual, cursor| {
            // If the chunk body is empty, then it doesn't *actually* contain child chunks, so the
            // flag may be unset, but we are allowed to decode it as a chunk container.
            if actual == expected || (expected == ChunkContentKind::Chunks && cursor.is_empty()) {
                decoder(cursor)
            } else {
                Err(ChunkError::new(
                    ChunkErrorKind::InvalidChunkStructure,
                    WrongChunkKind { expected, actual },
                    pos,
                ))
            }
        })
    }

    /// Like [`decode_with`][Chunk::decode_with], but also produces an error if the child
    /// chunks flag does not match the expected type.
    fn decode_kind_with<F, T>(self, expected: ChunkContentKind, decoder: F) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        let id = self.id;
        self.decode_kind_with_ctx(decoding_chunk(id), expected, decoder)
    }

    fn decode_kind<T: FromCursor<'b>>(self, expected: ChunkContentKind) -> Result<T, ChunkError> {
        let id = self.id;
        self.decode_kind_with_ctx(decoding_typed_chunk::<T>(id), expected, T::take_from)
    }

    /// Like [`decode_kind`][Chunk::decode_kind], but stores the result in `collector`. If the
    /// `collector` is already `Some`, produces an error reporting that the chunk is duplicated.
    fn collect_kind_with_name<F, T>(
        self,
        chunk_name: impl Message,
        collector: &mut Option<T>,
        expected: ChunkContentKind,
        decoder: F,
    ) -> Result<(), ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        if collector.is_some() {
            return Err(ChunkError::new(
                ChunkErrorKind::InvalidChunkStructure,
                Duplicate(chunk_name),
                self.pos,
            ));
        }
        *collector =
            Some(self.decode_kind_with_ctx(WhileDecoding(chunk_name), expected, decoder)?);
        Ok(())
    }

    /// Like [`decode_kind`][Chunk::decode_kind], but stores the result in `collector`. If the
    /// `collector` is already `Some`, produces an error reporting that the chunk is duplicated.
    fn collect_kind<T: FromCursor<'b>>(
        self,
        collector: &mut Option<T>,
        expected: ChunkContentKind,
    ) -> Result<(), ChunkError> {
        let id = self.id;
        self.collect_kind_with_name(typed_chunk::<T>(id), collector, expected, T::take_from)
    }

    /// Like [`decode_kind`][Chunk::decode_kind], but also checks that the current chunk has the
    /// specified id.
    fn expect_kind<T: FromCursor<'b>>(
        self,
        id: u32,
        kind: ChunkContentKind,
    ) -> Result<T, ChunkError> {
        if self.id == id {
            self.decode_kind(kind)
        } else {
            Err(self.expected(typed_chunk::<T>(id)))
        }
    }

    /// Ensures the the chunk's content is data or mini chunks, and if so applies a `decoder`
    /// function to it, otherwise produces an
    /// [`InvaldChunkStructure`][ChunkErrorKind::InvalidChunkStructure] error.
    ///
    /// A context will be added naming the ID of the chunk being decoded.
    ///
    /// The `decoder` function must use the entire chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    pub fn decode_data_with<F, T>(self, decoder: F) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        self.decode_kind_with(ChunkContentKind::Data, decoder)
    }

    /// Like [`decode_data_with`][Chunk::decode_data_with] but with custom context.
    pub fn decode_data_with_ctx<F, T>(
        self,
        context: impl Message,
        decoder: F,
    ) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        self.decode_kind_with_ctx(context, ChunkContentKind::Data, decoder)
    }

    /// Ensures the the chunk's content is data or mini chunks, and if so, decodes it as `T`,
    /// otherwise produces an [`InvaldChunkStructure`][ChunkErrorKind::InvalidChunkStructure] error.
    ///
    /// A context will be added naming the ID of the chunk and type being decoded.
    ///
    /// The [`FromCursor`] must use the entire chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    pub fn decode_data<T: FromCursor<'b>>(self) -> Result<T, ChunkError> {
        self.decode_kind(ChunkContentKind::Data)
    }

    /// Like [`decode_data`][Chunk::decode_data], but also checks that the current chunk has the
    /// specified ID before decoding.
    pub fn expect_data<T: FromCursor<'b>>(self, id: u32) -> Result<T, ChunkError> {
        self.expect_kind(id, ChunkContentKind::Data)
    }

    /// Like [`decode_data`][Chunk::decode_data], but stores the result in `collector`. If the
    /// `collector` is already `Some`, produces an error reporting that the chunk is duplicated.
    pub fn collect_data<T: FromCursor<'b>>(
        self,
        collector: &mut Option<T>,
    ) -> Result<(), ChunkError> {
        self.collect_kind(collector, ChunkContentKind::Data)
    }

    /// Like [`collect_data`][Chunk::collect_data], but with a custom chunk name and custom
    /// decoder.
    pub fn collect_data_with_name<F, T>(
        self,
        chunk_name: impl Message,
        collector: &mut Option<T>,
        decoder: F,
    ) -> Result<(), ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        self.collect_kind_with_name(chunk_name, collector, ChunkContentKind::Data, decoder)
    }

    /// Ensures the the chunk's content is child chunkd, and if so applies a `decoder` function to
    /// it, otherwise produces an [`InvaldChunkStructure`][ChunkErrorKind::InvalidChunkStructure]
    /// error.
    ///
    /// A context will be added naming the ID of the chunk being decoded.
    ///
    /// The `decoder` function must use the entire chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    pub fn decode_chunks_with<F, T>(self, decoder: F) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        self.decode_kind_with(ChunkContentKind::Chunks, decoder)
    }

    /// Like [`decode_chunks_with`][Chunk::decode_chunks_with] but with custom context.
    pub fn decode_chunks_with_ctx<F, T>(
        self,
        context: impl Message,
        decoder: F,
    ) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        self.decode_kind_with_ctx(context, ChunkContentKind::Chunks, decoder)
    }

    /// Ensures the the chunk's content is child chunks, and if so, decodes it as `T`, otherwise
    /// produces an [`InvaldChunkStructure`][ChunkErrorKind::InvalidChunkStructure] error.
    ///
    /// A context will be added naming the ID of the chunk and type being decoded.
    ///
    /// The [`FromCursor`] must use the entire chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    pub fn decode_chunks<T: FromCursor<'b>>(self) -> Result<T, ChunkError> {
        self.decode_kind(ChunkContentKind::Chunks)
    }

    /// Like [`decode_chunks`][Chunk::decode_chunks], but also checks that the current chunk has the
    /// specified ID before decoding.
    pub fn expect_chunks<T: FromCursor<'b>>(self, id: u32) -> Result<T, ChunkError> {
        self.expect_kind(id, ChunkContentKind::Chunks)
    }

    /// Like [`decode_chunks`][Chunk::decode_chunks], but stores the result in `collector`. If the
    /// `collector` is already `Some`, produces an error reporting that the chunk is duplicated.
    pub fn collect_chunks<T: FromCursor<'b>>(
        self,
        collector: &mut Option<T>,
    ) -> Result<(), ChunkError> {
        self.collect_kind(collector, ChunkContentKind::Chunks)
    }

    /// Like [`collect_chunks`][Chunk::collect_chunks], but with a custom chunk name and custom
    /// decoder.
    pub fn collect_chunks_with_name<F, T>(
        self,
        chunk_name: impl Message,
        collector: &mut Option<T>,
        decoder: F,
    ) -> Result<(), ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        self.collect_kind_with_name(chunk_name, collector, ChunkContentKind::Chunks, decoder)
    }

    /// Wraps this chunk in additional context that will be added on error, before proceeding with
    /// inner handling.
    pub fn with_ctx<F, T>(self, context: impl Message, func: F) -> Result<T, ChunkError>
    where
        F: FnOnce(Chunk) -> Result<T, ChunkError>,
    {
        let pos = self.pos;
        func(self).map_err(|err| err.with_context(context, pos))
    }
}

/// Type description for [`Chunk`].
#[derive(Debug)]
pub struct DescribeChunk;

impl fmt::Display for DescribeChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if f.alternate() { "a chunk" } else { "Chunk" })
    }
}

impl<'b> DescribeType for Chunk<'b> {
    type Description = DescribeChunk;

    fn describe() -> Self::Description {
        DescribeChunk
    }
}

impl<'b> FromCursor<'b> for Chunk<'b> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        #[derive(Debug)]
        struct DecodingChunkHeader;
        impl fmt::Display for DecodingChunkHeader {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("while decoding a chunk header")
            }
        }

        #[derive(Debug)]
        struct WrongLenForChunkBody {
            id: u32,
            want: usize,
            got: usize,
        }
        impl fmt::Display for WrongLenForChunkBody {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    f,
                    "not enough bytes to decode body for chunk 0x{:0>8x}, want {} got {}",
                    self.id, self.want, self.got
                )
            }
        }

        let pos = cursor.pos();
        let (id, len, kind) = cursor.take_with_ctx(DecodingChunkHeader, |cursor| {
            let id = cursor.take_ctx(decoding_field("id"))?;
            let LenKind { len, kind } = cursor.take_ctx(decoding_field("len_kind"))?;
            Ok((id, len, kind))
        })?;
        let body = cursor.take_n(len).map_err(|err| {
            ChunkError::new(
                ChunkErrorKind::WrongDataLength,
                WrongLenForChunkBody { id, want: err.want, got: err.got },
                err.pos,
            )
        })?;
        Ok(Chunk { pos, id, kind, body })
    }
}

/// Helper to unpack the chunk kind from the chunk length.
struct LenKind {
    len: usize,
    kind: ChunkContentKind,
}

impl FormatDescription for LenKind {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a 32 bit length field with child chunks flag"
        } else {
            "LenKind"
        })
    }
}

impl<'b> FromCursor<'b> for LenKind {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let bytes = cursor.take_array().wrong_len_for::<Self>()?;
        let field = u32::from_le_bytes(*bytes);
        let len = field & 0x7fff_ffff;
        let len = len.try_into().map_err(|_| {
            ChunkError::new(ChunkErrorKind::InvalidValue, out_of_range_int::<Self, u32>(len), pos)
        })?;
        let kind = if field & 0x8000_0000 != 0 {
            ChunkContentKind::Chunks
        } else {
            ChunkContentKind::Data
        };
        Ok(LenKind { len, kind })
    }
}
