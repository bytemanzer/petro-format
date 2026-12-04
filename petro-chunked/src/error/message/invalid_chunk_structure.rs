//! Provides error message types for various
//! [`InvalidChunkStructure`][crate::error::ChunkErrorKind::InvalidChunkStructure] errors.

use std::fmt::{Display, Formatter, Result};

use crate::chunk::ChunkContentKind;

/// Generic error message that just says `"unexpected {actual}, expected {expected}"`.
#[derive(Debug)]
pub struct Unexpected<E, A> {
    /// Message describing what we expected to find.
    pub expected: E,
    /// Message describing what we actually found.
    pub actual: A,
}

impl<E: Display, A: Display> Display for Unexpected<E, A> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "unexpected {}, expected {}", self.actual, self.expected)
    }
}

/// Error message reporting that a chunk had the wrong content kind.
#[derive(Debug)]
pub struct WrongChunkKind {
    /// The expected content kind.
    pub expected: ChunkContentKind,
    /// The actual content kind.
    pub actual: ChunkContentKind,
}

impl Display for WrongChunkKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(
            f,
            "chunk was expected to contain {} but it contained {}",
            self.expected, self.actual
        )
    }
}

/// Generic error message that just says `"missing required {0}"`.
#[derive(Debug)]
pub struct MissingRequired<M>(pub M);

impl<M: Display> Display for MissingRequired<M> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "missing required {}", self.0)
    }
}

/// Generic error message that just says `"duplicate {0}"`.
#[derive(Debug)]
pub struct Duplicate<M>(pub M);

impl<M: Display> Display for Duplicate<M> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "duplicate {}", self.0)
    }
}
