use crate::chunk::Chunk;
use crate::error::message::{DescribeType, NotEnoughPadding, unused_bytes_in, wrong_len_for};
use crate::error::{ChunkError, ChunkErrorKind, Message};
use crate::minichunk::MiniChunk;

use thiserror::Error;

#[doc(inline)]
pub use fromcursor::FromCursor;

mod fromcursor;

/// Holds a reference to the source bytes being parsed and tracks the current location in the
/// source so that error messages can point to particular byte offsets.
#[derive(Clone)]
#[must_use]
pub struct Cursor<'b> {
    /// The current view of the original input data. This may be sliced down from the original file
    /// on either end.
    view: &'b [u8],
    /// Offset within the full file that the current view starts at.
    pos: usize,
}

impl<'b> Cursor<'b> {
    /// Create a `Cursor` that treats the given bytes as a view of the full file.
    pub fn full_file(file: &'b [u8]) -> Self {
        Self { view: file, pos: 0 }
    }

    ///
    pub fn is_empty(&self) -> bool {
        self.view.is_empty()
    }

    /// Gets the number of bytes in the current view.
    pub fn len(&self) -> usize {
        self.view.len()
    }

    /// Gets the current position of this cursor within the original file.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Takes all remaining bytes from this cursor, leaving it empty.
    pub fn take_all(&mut self) -> &'b [u8] {
        let res = std::mem::take(&mut self.view);
        self.pos += res.len();
        res
    }

    /// Lets other decoders in this crate get direct access to the underlying view, e.g. for
    /// `CString` decoding which needs to scan for a stopping point.
    pub(crate) fn view(&self) -> &'b [u8] {
        self.view
    }

    /// Lets decoders in this crate (such as `CString`) skip bytes from this cursor.
    pub(crate) fn skip_unchecked(&mut self, n: usize) {
        self.view = &self.view[n..];
    }

    /// Try to skip some unused bytes, producing an error if the requested number of bytes are not
    /// available.
    pub fn skip(&mut self, n: usize) -> Result<(), ChunkError> {
        match self.take_n(n) {
            Ok(_) => Ok(()),
            Err(err) => Err(err.to_padding_error()),
        }
    }

    /// Try to skip some unused bytes, producing an error if the requested number of bytes are not
    /// available.
    pub fn skip_ctx(&mut self, context: impl Message, n: usize) -> Result<(), ChunkError> {
        self.take_with_ctx(context, |cursor| cursor.skip(n))
    }

    /// Take the given number of bytes from this cursor, producing a new child cursor with a reduced
    /// view of the original file, and advancing the `self` cursor by the corresponding amount. If
    /// the current view of the file does not have enough bytes to take the requested amount, an
    /// error will be produced and the cursor will not be modified.
    pub fn take_n(&mut self, n: usize) -> Result<Cursor<'b>, WrongLen> {
        match self.view.split_at_checked(n) {
            None => Err(WrongLen {
                pos: self.pos,
                want: n,
                got: self.len(),
            }),
            Some((child_view, rest)) => {
                let child = Cursor {
                    view: child_view,
                    pos: self.pos,
                };
                self.view = rest;
                self.pos += n;
                Ok(child)
            }
        }
    }

    /// Take the given number of bytes from this cursor, producing a borrowed array of the specified
    /// length and advancing the s`self` cursor by the corresponding amount. If the current view of
    /// the file does not have enough bytes to take the requested amount, an error will be produced
    /// and the cursor will not be modified.
    pub fn take_array<const N: usize>(&mut self) -> Result<&'b [u8; N], WrongLen> {
        match self.view.split_first_chunk::<N>() {
            None => Err(WrongLen {
                pos: self.pos,
                want: N,
                got: self.len(),
            }),
            Some((arr, rest)) => {
                self.view = rest;
                self.pos += N;
                Ok(arr)
            }
        }
    }

    /// Take some bytes from this cursor with the given function.
    ///
    /// This operation is transactional: if the given `taker` function produces an error, this
    /// cursor will be unmodified. If the inner `taker` function succeeds, all take operations done
    /// to the cursor passed to the `taker` function will be applied to `self`.
    pub fn take_with<F, T>(&mut self, taker: F) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        let mut ephemeral_cursor = self.clone();
        let res = taker(&mut ephemeral_cursor);
        if res.is_ok() {
            *self = ephemeral_cursor;
        }
        res
    }

    /// Like [`Cursor::take_with`], but attaches the given context [`Message`] and the current (from
    /// before the call) cursor position on error.
    pub fn take_with_ctx<F, T>(&mut self, message: impl Message, taker: F) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        self.take_with(taker)
            // Since use used transactional take, self.pos is the original position.
            .map_err(|err| err.with_context(message, self.pos))
    }

    /// Take some type which implements [`FromCursor`] from this cursor.
    ///
    /// The operation is transactional; if taking the value fails, this cursor is unmodified.
    pub fn take<T: FromCursor<'b>>(&mut self) -> Result<T, ChunkError> {
        self.take_with(T::take_from)
    }

    /// Take some type which implements [`FromCursor`] from this cursor.
    ///
    /// The operation is transactional; if taking the value fails, this cursor is unmodified. If the
    /// operation fails, add the given context message with the current cursor position.
    pub fn take_ctx<T: FromCursor<'b>>(&mut self, message: impl Message) -> Result<T, ChunkError> {
        self.take_with_ctx(message, T::take_from)
    }

    /// Check that this cursor is empty. If not, produces a [`ChunkError`] with kind
    /// [`ChunkErrorKind::WrongDataLength`] using mesage [`UnusedBytesIn`] filled with the provided
    /// `container`.
    pub fn reject_unused(&self, container: impl Message) -> Result<(), ChunkError> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(ChunkError::new(
                ChunkErrorKind::WrongDataLength,
                unused_bytes_in(container, self.len()),
                self.pos(),
            ))
        }
    }

    /// Tries to take the next chunk from the cursor, checking that the ID matches the given ID and
    /// then decode it as a data chunk with the requested type.
    pub fn take_chunk_data<T: FromCursor<'b>>(&mut self, id: u32) -> Result<T, ChunkError> {
        self.take_with(|cursor| {
            let chunk: Chunk = cursor.take()?;
            chunk.expect_data(id)
        })
    }

    /// Tries to take the next chunk from the cursor, checking that the ID matches the given ID and
    /// then decode it as a data chunk with the requested type.
    ///
    /// Adds the given context message on failure.
    pub fn take_chunk_data_ctx<T: FromCursor<'b>>(
        &mut self,
        context: impl Message,
        id: u32,
    ) -> Result<T, ChunkError> {
        self.take_with_ctx(context, |cursor| {
            let chunk: Chunk = cursor.take()?;
            chunk.expect_data(id)
        })
    }

    /// Tries to take the next chunk from the cursor, checking that the ID matches the given ID and
    /// then decode it as a chunk of child chunks with the requested type.
    pub fn take_chunk_children<T: FromCursor<'b>>(&mut self, id: u32) -> Result<T, ChunkError> {
        self.take_with(|cursor| {
            let chunk: Chunk = cursor.take()?;
            chunk.expect_chunks(id)
        })
    }

    /// Tries to take the next chunk from the cursor, checking that the ID matches the given ID and
    /// then decode it as a chunk of child chunks with the requested type.
    ///
    /// Adds the given context message on failure.
    pub fn take_chunk_children_ctx<T: FromCursor<'b>>(
        &mut self,
        context: impl Message,
        id: u32,
    ) -> Result<T, ChunkError> {
        self.take_with_ctx(context, |cursor| {
            let chunk: Chunk = cursor.take()?;
            chunk.expect_chunks(id)
        })
    }

    /// Tries to take the next mini-chunk from the cursor, checking that the ID matches the given ID
    /// and then decode it with the requested type.
    pub fn take_mini_chunk<T: FromCursor<'b>>(&mut self, id: u8) -> Result<T, ChunkError> {
        self.take_with(|cursor| {
            let chunk: MiniChunk = cursor.take()?;
            chunk.expect(id)
        })
    }

    /// Tries to take the next mini-chunk from the cursor, checking that the ID matches the given ID
    /// and then decode it with the requested type.
    ///
    /// Adds the given context message on failure.
    pub fn take_mini_chunk_ctx<T: FromCursor<'b>>(
        &mut self,
        context: impl Message,
        id: u8,
    ) -> Result<T, ChunkError> {
        self.take_with_ctx(context, |cursor| {
            let chunk: MiniChunk = cursor.take()?;
            chunk.expect(id)
        })
    }
}

/// Error produced when `take_exact` or `take_exact_array` fails.
#[derive(Error, Debug, Copy, Clone)]
#[error("Wrong number of bytes at offest {pos}; want {want}, got {got}")]
pub struct WrongLen {
    /// Offset within the overall file where the cursor was when this error occurred.
    pub pos: usize,
    /// Number of bytes requested.
    pub want: usize,
    /// Number of bytes in the cursor at the time.
    pub got: usize,
}

impl WrongLen {
    /// Create a [`ChunkError`] with kind [`ChunkErrorKind::WrongDataLength`] and the current
    /// cursor position from this error.
    pub fn wrong_len_for<T: DescribeType>(self) -> ChunkError {
        ChunkError::new(
            ChunkErrorKind::WrongDataLength,
            wrong_len_for::<T>(self),
            self.pos,
        )
    }

    /// Convert a WrontLen error into a ChunkError reporting not enough padding.
    pub fn to_padding_error(self) -> ChunkError {
        ChunkError::new(
            ChunkErrorKind::WrongDataLength,
            NotEnoughPadding {
                want: self.want,
                got: self.got,
            },
            self.pos,
        )
    }
}

mod private {
    pub trait Sealed {}
}

/// Context trait for turning [`CursorPos`] into a [`ChunkError`].
pub trait CursorPosContext: private::Sealed {
    type Output;

    /// Create a [`ChunkError`] with kind [`ChunkErrorKind::WrongDataLength`] and the current
    /// `CursorPos` from the source error.
    ///
    /// The error will get message `"cannot decode {typename}, want {want} bytes but got {got}
    /// bytes"`.
    fn wrong_len_for<T: DescribeType>(self) -> Result<Self::Output, ChunkError>;
}

impl<O> private::Sealed for Result<O, WrongLen> {}
impl<O> CursorPosContext for Result<O, WrongLen> {
    type Output = O;

    fn wrong_len_for<T: DescribeType>(self) -> Result<Self::Output, ChunkError> {
        self.map_err(|err| err.wrong_len_for::<T>())
    }
}
