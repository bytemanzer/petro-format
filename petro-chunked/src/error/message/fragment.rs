//! Message fragments such as `"field {name}"`, `"chunk {id}"`, etc.

use std::fmt::{Display, Formatter, Result};

use crate::error::message::DescribeType;

/// Message fragment that prints `"index {0}"`
#[derive(Debug, Copy, Clone)]
pub struct Index(pub usize);

impl Display for Index {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "index {}", self.0)
    }
}

/// Gets a message fragment that prints `"index {idx}"`.
pub fn index(idx: usize) -> Index {
    Index(idx)
}

/// Message fragment that prints `"field {0}"`.
#[derive(Debug, Copy, Clone)]
pub struct Field {
    pub name: &'static str,
}

impl Display for Field {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "field {}", self.name)
    }
}

/// Gets a message fragment that prints `"field {name}"`.
pub fn field(name: &'static str) -> Field {
    Field { name }
}

/// Partial context fragment which prints `"chunk 0x{id:0>8x}"`.
#[derive(Debug, Copy, Clone)]
pub struct Chunk {
    /// Id of the chunk.
    pub id: u32,
}

impl Display for Chunk {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "chunk 0x{:0>8x}", self.id)
    }
}

/// Gets a message fragment that prints `"chunk 0x{id:0>8x}"`.
pub fn chunk(id: u32) -> Chunk {
    Chunk { id }
}

/// Partial context fragment which prints `"chunk 0x{id:0>8x} ({name})"`.
#[derive(Debug, Copy, Clone)]
pub struct NamedChunk<M> {
    /// Id of the chunk.
    pub id: u32,
    /// Type of the type being used as the chunk body.
    pub name: M,
}

impl<M: Display> Display for NamedChunk<M> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "chunk 0x{:0>8x} ({})", self.id, self.name)
    }
}

/// Gets a message fragment which prints `"chunk 0x{id:0>8x} ({typename})"`.
pub const fn named_chunk<N>(id: u32, name: N) -> NamedChunk<N> {
    NamedChunk { id, name }
}

/// Gets a message fragment which prints `"chunk 0x{id:0>8x} ({typename})"`.
pub fn typed_chunk<T: DescribeType>(id: u32) -> NamedChunk<T::Description> {
    NamedChunk { id, name: T::describe() }
}

/// Fragment that just prints `"chunk body"`.
#[derive(Debug, Copy, Clone)]
pub struct ChunkBody;

impl Display for ChunkBody {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        f.write_str("chunk body")
    }
}

/// Partial context fragment which prints `"mini-chunk 0x{id:0>2x}"`.
#[derive(Debug)]
pub struct MiniChunk {
    /// Id of the mini-chunk.
    pub id: u8,
}

impl Display for MiniChunk {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "mini-chunk 0x{:0>2x}", self.id)
    }
}

/// Gets a message fragment that prints `"mini-chunk 0x{id:0>2x}"`.
pub fn mini_chunk(id: u8) -> MiniChunk {
    MiniChunk { id }
}

/// Partial context fragment which prints `"mini-chunk 0x{id:0>2x} ({typename})"`.
#[derive(Debug)]
pub struct NamedMiniChunk<M> {
    /// Id of the mini-chunk.
    pub id: u8,
    /// Type of the type being used as the chunk body.
    pub name: M,
}

impl<M: Display> Display for NamedMiniChunk<M> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "mini-chunk 0x{:0>2x} ({})", self.id, self.name)
    }
}

/// Gets a message fragment which prints `"mini-chunk 0x{id:0>2x} ({typename})"`.
pub const fn named_mini_chunk<N>(id: u8, name: N) -> NamedMiniChunk<N> {
    NamedMiniChunk { id, name }
}

/// Gets a message fragment which prints `"mini-chunk 0x{id:0>2x} ({typename})"`.
pub fn typed_mini_chunk<T: DescribeType>(id: u8) -> NamedMiniChunk<T::Description> {
    NamedMiniChunk { id, name: T::describe() }
}

/// Fragment that just prints `"mini-chunk body"`.
#[derive(Debug)]
pub struct MiniChunkBody;

impl Display for MiniChunkBody {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        f.write_str("mini-chunk body")
    }
}

/// Partial context fragment that prints `"input while decoding {typename:#}"`
#[derive(Debug)]
pub struct TypedInput<M> {
    /// Name of the type that input was decoded as.
    pub typename: M,
}

impl<M: Display> Display for TypedInput<M> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "input while decoding {:#}", self.typename)
    }
}

/// Gets a message fragment that prints `"input while decoding {typename:#}"`
pub fn typed_input<T: DescribeType>() -> TypedInput<T::Description> {
    TypedInput { typename: T::describe() }
}
