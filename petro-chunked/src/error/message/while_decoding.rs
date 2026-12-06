//! Context messages describing `"while decoding {}"`.

use std::fmt::{Display, Formatter, Result};

use crate::error::message::{DescribeType, Field, Index, field, index};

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

/// Context message that says index `idx` is being decoded.
pub fn decoding_index(idx: usize) -> WhileDecoding<Index> {
    WhileDecoding(index(idx))
}

/// Context message that says field `field` is being decoded.
pub fn decoding_field(name: &'static str) -> WhileDecoding<Field> {
    WhileDecoding(field(name))
}
