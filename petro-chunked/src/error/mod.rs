//! Provides the [`ChunkError`] type for reporting errors during chunk decoding and tracking
//! context.

use std::any::Any;
use std::fmt;
use std::iter::FusedIterator;

use thiserror::Error;

use crate::error::message::{DescribeType, MissingRequired, typed_chunk, typed_mini_chunk};
pub mod message;

/// Identifies the general category of a [`ChunkError`].
///
/// Currently this mainly differentiates strucutral issues (chunk order, number, presence, etc.)
/// from truncation/leftovers, and values of invalid format.
#[derive(Error, Debug, Copy, Clone, Eq, PartialEq)]
pub enum ChunkErrorKind {
    /// The chunk or mini chunk sequence was not in the expected format. This may indicate a
    /// required chunk was missing, chunks were not in the expected order, extra unrecognized chunks
    /// were found, etc. It may also indicate that a chunk contained data/mini-chunks when it was
    /// expected to contain child chunks, or vice-versa.
    #[error("InvalidChunkStructure")]
    InvalidChunkStructure,
    /// A data block was the wrong length. This could be the contents of a chunk or mini chunk, or
    /// the overall file. Something had a length that was different from what was expected. It might
    /// mean there were too few bytes, or that there were bytes left over after parsing something
    /// that was supposed to consume all of the available bytes.
    #[error("WrongDataLength")]
    WrongDataLength,
    /// The contents of some portion of the data did not have a valid value. For example, a boolean
    /// value which had a value other than 0 or 1.
    #[error("InvalidValue")]
    InvalidValue,
}

/// Error message for a [`ChunkError`]
pub trait Message: fmt::Display + fmt::Debug + Any + Send + Sync + 'static {}

impl<T: ?Sized + fmt::Display + fmt::Debug + Send + Sync + 'static> Message for T {}

impl dyn Message {
    /// Returns `true` if the inner type is the same as `T`.
    ///
    /// See [`Any::is`](https://doc.rust-lang.org/std/any/trait.Any.html#method.is)
    pub fn is<T: Message>(&self) -> bool {
        <dyn Any + Send + Sync>::is::<T>(self)
    }

    /// Returns some reference to the inner value if it is of type `T`, or `None` if it isn't.
    ///
    /// See [`Any::downcast_ref`](https://doc.rust-lang.org/std/any/trait.Any.html#method.downcast_ref)
    pub fn downcast_ref<T: Message>(&self) -> Option<&T> {
        <dyn Any + Send + Sync>::downcast_ref(self)
    }
}

/// Message and location within the file for a particular context layer.
#[derive(Debug)]
struct ContextData {
    /// Message describing this location.
    message: Box<dyn Message>,
    /// Byte-offset position in the file where this context is located.
    pos: Option<usize>,
}

impl fmt::Display for ContextData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(pos) = self.pos {
            write!(f, " at offset {pos}")?;
        }
        Ok(())
    }
}

/// Error produced from chunked parsing.
#[derive(Debug)]
pub struct ChunkError {
    /// General category of this error.
    kind: ChunkErrorKind,
    /// A list of error context identifying what was going on in the caller when a ChunkError
    /// happened. Context is stored in order from root cause to outermost context, inverse to error
    /// 'source' chain, so the root cause appears first in the message. This is similar to
    /// `absl::Status` rather than `anyhow::Error`.
    ///
    /// Always contains at least 1 element; index 0 is the root message, all subsequence elements
    /// are the contexts.
    ///
    /// The fact that the message and contexts are combined here is an implementation detail; most
    /// code should use access them separately using the provided methods.
    combined_message_and_context: Vec<ContextData>,
}

impl ChunkError {
    /// Create a new ChunkError of the specified kind, with given message and position within the
    /// chunked file.
    pub fn new(kind: ChunkErrorKind, message: impl Message, pos: usize) -> Self {
        Self {
            kind,
            combined_message_and_context: vec![ContextData {
                message: Box::new(message),
                pos: Some(pos),
            }],
        }
    }

    /// Create a new ChunkError of the specified kind, with given message. The error is un-anchored,
    /// meaning it does not trace to a specific byte offset in the file.
    pub fn new_unanchored(kind: ChunkErrorKind, message: impl Message) -> Self {
        Self {
            kind,
            combined_message_and_context: vec![ContextData {
                message: Box::new(message),
                pos: None,
            }],
        }
    }

    /// Gets the error kind.
    pub fn kind(&self) -> ChunkErrorKind {
        self.kind
    }

    /// Gets the context data for the message.
    fn message_data(&self) -> &ContextData {
        &self.combined_message_and_context[0]
    }

    /// Gets the message from this error.
    pub fn message(&self) -> &dyn Message {
        &self.message_data().message
    }

    /// Offset in the file where the error occurred, if known.
    pub fn pos(&self) -> Option<usize> {
        self.message_data().pos
    }

    /// Gets the context data for the contexts of the error.
    fn context_data(&self) -> &[ContextData] {
        &self.combined_message_and_context[1..]
    }

    /// Get an iterator over the context messages of this error. Iterates from the innermost context
    /// to the outermost.
    pub fn context(&self) -> ContextIter<'_> {
        ContextIter(self.context_data().iter())
    }

    /// Get an iterator over the context messages of this error, along with the corresponding file
    /// locations associated with those contexts. Iterates from innermost context to the outermost.
    pub fn context_positions(&self) -> ContextPosIter<'_> {
        ContextPosIter(self.context_data().iter())
    }

    /// Add a context message to this error with the given byte offset.
    pub fn with_context(mut self, message: impl Message, pos: usize) -> Self {
        self.combined_message_and_context.push(ContextData {
            message: Box::new(message),
            pos: Some(pos),
        });
        self
    }

    /// Add a context message to this error. The context is unanchored, meaning it does not trace to
    /// a specific byte offset in the file.
    pub fn with_unanchored_context(mut self, message: impl Message) -> Self {
        self.combined_message_and_context
            .push(ContextData { message: Box::new(message), pos: None });
        self
    }
}

impl fmt::Display for ChunkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind, self.message_data())?;
        let context = self.context_data();
        if f.alternate() {
            for (idx, ctx) in context.iter().enumerate() {
                let line = if idx == context.len() - 1 {
                    '\u{2570}'
                } else {
                    '\u{251c}'
                };
                write!(f, "\n    {line} {ctx}")?;
            }
        }
        Ok(())
    }
}

impl std::error::Error for ChunkError {}

/// Iterator over context messages of a [`ChunkError`].
pub struct ContextIter<'c>(std::slice::Iter<'c, ContextData>);

/// Mapper for [ContextIter] next messages.
fn ctx_msg(context: &ContextData) -> &dyn Message {
    &context.message
}

impl<'c> Iterator for ContextIter<'c> {
    type Item = &'c dyn Message;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(ctx_msg)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.0.nth(n).map(ctx_msg)
    }

    fn count(self) -> usize {
        self.0.count()
    }

    fn last(self) -> Option<Self::Item> {
        self.0.last().map(ctx_msg)
    }
}

impl<'c> DoubleEndedIterator for ContextIter<'c> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.next_back().map(ctx_msg)
    }

    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        self.0.nth_back(n).map(ctx_msg)
    }
}

impl<'c> ExactSizeIterator for ContextIter<'c> {
    fn len(&self) -> usize {
        self.0.len()
    }
}

impl<'c> FusedIterator for ContextIter<'c> {}

/// Iterator over context messages and context positions of a [`ChunkError`].
pub struct ContextPosIter<'c>(std::slice::Iter<'c, ContextData>);

/// Mapper for [ContextPosIter] next values.
fn ctx_msg_pos(context: &ContextData) -> (&dyn Message, Option<usize>) {
    (&context.message, context.pos)
}

impl<'c> Iterator for ContextPosIter<'c> {
    type Item = (&'c dyn Message, Option<usize>);

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(ctx_msg_pos)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.0.nth(n).map(ctx_msg_pos)
    }

    fn count(self) -> usize {
        self.0.count()
    }

    fn last(self) -> Option<Self::Item> {
        self.0.last().map(ctx_msg_pos)
    }
}

impl<'c> DoubleEndedIterator for ContextPosIter<'c> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.next_back().map(ctx_msg_pos)
    }

    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        self.0.nth_back(n).map(ctx_msg_pos)
    }
}

impl<'c> ExactSizeIterator for ContextPosIter<'c> {
    fn len(&self) -> usize {
        self.0.len()
    }
}

impl<'c> FusedIterator for ContextPosIter<'c> {}

/// Option extension trait for turning missing optionals into missing requird chunk errors.
pub trait RequireExt {
    type Output;

    /// Convert this `Option<T>` into `Result<T, ChunkError>`. If it is `None`, returns a
    /// [`ChunkError`] with kind [`InvalidChunkStructure`][ChunkErrorKind::InvalidChunkStructure]
    /// and a message that says `"missing required {message}"`.
    ///
    /// `pos` should be the cursor position that the error should be reported at, typically the end
    /// of the parent container.
    fn require(self, message: impl Message, pos: usize) -> Result<Self::Output, ChunkError>;

    /// Convert this `Option<T>` into `Result<T, ChunkError>`. If it is `None`, returns a
    /// [`ChunkError`] with kind [`InvalidChunkStructure`][ChunkErrorKind::InvalidChunkStructure]
    /// and a message that says `"missing required chunk {id} ({typename})"`.
    ///
    /// `pos` should be the cursor position that the error should be reported at, typically the end
    /// of the parent container.
    fn require_chunk(self, id: u32, pos: usize) -> Result<Self::Output, ChunkError>
    where
        Self: Sized,
        Self::Output: DescribeType,
    {
        self.require(typed_chunk::<Self::Output>(id), pos)
    }

    /// Convert this `Option<T>` into `Result<T, ChunkError>`. If it is `None`, returns a
    /// [`ChunkError`] with kind [`InvalidChunkStructure`][ChunkErrorKind::InvalidChunkStructure]
    /// and a message that says `"missing required mini-chunk {id} ({typename})"`.
    ///
    /// `pos` should be the cursor position that the error should be reported at, typically the end
    /// of the parent container.
    fn require_mini(self, id: u8, pos: usize) -> Result<Self::Output, ChunkError>
    where
        Self: Sized,
        Self::Output: DescribeType,
    {
        self.require(typed_mini_chunk::<Self::Output>(id), pos)
    }
}

impl<T> RequireExt for Option<T> {
    type Output = T;

    fn require(self, message: impl Message, pos: usize) -> Result<Self::Output, ChunkError> {
        match self {
            Some(val) => Ok(val),
            None => Err(ChunkError::new(
                ChunkErrorKind::InvalidChunkStructure,
                MissingRequired(message),
                pos,
            )),
        }
    }
}

/// Runs the given closure with extra context. If the closure produces a [`ChunkError`], the
/// provided context message will be attached to it. The message is unanchored, meaning it does not
/// trace to a specific byte offset in the file.
pub fn with_unanchored_context<F, T>(message: impl Message, func: F) -> Result<T, ChunkError>
where
    F: FnOnce() -> Result<T, ChunkError>,
{
    func().map_err(|err| err.with_unanchored_context(message))
}

/// Helper for running some operation on sequential items with per-index unanchored context.
pub fn for_each_unanchored_ctx<I, C, M, F>(
    iter: I,
    mut ctx: C,
    mut func: F,
) -> Result<(), ChunkError>
where
    I: IntoIterator,
    C: FnMut(usize) -> M,
    M: Message,
    F: FnMut(I::Item) -> Result<(), ChunkError>,
{
    for (idx, item) in iter.into_iter().enumerate() {
        func(item).map_err(|err| err.with_unanchored_context(ctx(idx)))?;
    }
    Ok(())
}
