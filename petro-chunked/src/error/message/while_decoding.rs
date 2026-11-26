//! Context messages describing `"while decoding {}"`.

use std::fmt::{Display, Formatter, Result};

use crate::error::message::{
    Chunk, DescribeType, Field, Index, MiniChunk, NamedChunk, TypedMiniChunk, chunk, field, index,
    mini_chunk, typed_chunk, typed_mini_chunk,
};

/// Context message that says `"while decoding {0:#}"`
#[derive(Debug)]
pub struct WhileDecoding<M>(pub M);

impl<T: Display> Display for WhileDecoding<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while decoding {:#}", self.0)
    }
}

/// Context message that says `T` is being decoded.
pub fn while_decoding<T: DescribeType>() -> WhileDecoding<T::Description> {
    WhileDecoding(T::describe())
}

/// Context message that says chunk `id` is being decoded.
pub fn decoding_chunk(id: u32) -> WhileDecoding<Chunk> {
    WhileDecoding(chunk(id))
}

/// Context message that says chunk `id` is being decoded as type `T`.
pub fn decoding_typed_chunk<T: DescribeType>(id: u32) -> WhileDecoding<NamedChunk<T::Description>> {
    WhileDecoding(typed_chunk::<T>(id))
}

/// Context message that says mini-chunk `id` is being decoded.
pub fn decoding_mini_chunk(id: u8) -> WhileDecoding<MiniChunk> {
    WhileDecoding(mini_chunk(id))
}

/// Context message that says chunk `id` is being decoded as type `T`.
pub fn decoding_typed_mini_chunk<T: DescribeType>(
    id: u8,
) -> WhileDecoding<TypedMiniChunk<T::Description>> {
    WhileDecoding(typed_mini_chunk::<T>(id))
}

/// Context message that says index `idx` is being decoded.
pub fn decoding_index(idx: usize) -> WhileDecoding<Index> {
    WhileDecoding(index(idx))
}

/// Context message that says field `field` is being decoded.
pub fn decoding_field(name: &'static str) -> WhileDecoding<Field> {
    WhileDecoding(field(name))
}
