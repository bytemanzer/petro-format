//! Provides error message types for various
//! [`InvalidValue`][crate::error::ChunkErrorKind::InvalidValue] errors.

use std::ffi::FromBytesUntilNulError;
use std::fmt::{Display, Formatter, Result};
use std::str::Utf8Error;

use crate::error::message::DescribeType;

/// Message struct which states that some string type is missing a nul byte.
#[derive(Debug)]
pub struct StrMissingNul<T> {
    typename: T,
    err: FromBytesUntilNulError,
}

impl<T: Display> Display for StrMissingNul<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "unable to decode {:#}, {}", self.typename, self.err)
    }
}

/// Create a message which says `"unable to decode {typename}, {err}"`.
pub fn str_missing_nul<T: DescribeType>(
    err: FromBytesUntilNulError,
) -> StrMissingNul<T::Description> {
    StrMissingNul {
        typename: T::describe(),
        err,
    }
}

/// Message struct which states that some string type is not valid UTF-8
#[derive(Debug)]
pub struct StrInvalidUtf8<T> {
    typename: T,
    err: Utf8Error,
}

impl<T: Display> Display for StrInvalidUtf8<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "unable to decode {:#}, {}", self.typename, self.err)
    }
}

/// Create a message which says `"unable to decode {typename}, {err}"`
pub fn str_invalid_utf8<T: DescribeType>(err: Utf8Error) -> StrInvalidUtf8<T::Description> {
    StrInvalidUtf8 {
        typename: T::describe(),
        err,
    }
}

/// Reports that a bool value had an invalid format.
#[derive(Debug)]
pub struct InvalidBoolValue<T, I> {
    typename: T,
    intval: I,
}

impl<T, I> Display for InvalidBoolValue<T, I>
where
    T: Display,
    I: Display,
{
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(
            f,
            "unable to decode {:#}, {} is not a valid boolean (expected 0 or 1)",
            self.typename, self.intval
        )
    }
}

/// Creates a message that says `"unable to decode {typename}, {val} is not a valid boolean
/// (expected 0 or 1)".
pub fn invalid_bool_value<T: DescribeType, I>(intval: I) -> InvalidBoolValue<T::Description, I> {
    InvalidBoolValue {
        typename: T::describe(),
        intval,
    }
}

/// Reports that a bool value had an invalid format.
#[derive(Debug)]
pub struct OutOfRangeInt<T, I> {
    typename: T,
    val: I,
}

impl<T, I> Display for OutOfRangeInt<T, I>
where
    I: Display,
    T: Display,
{
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(
            f,
            "unable to decode {:#}, {} is out of range for type",
            self.typename, self.val,
        )
    }
}

/// Creates a message that says `"unable to decode {typename}, {val} is not a valid boolean
/// (expected 0 or 1)"`.
pub fn out_of_range_int<T: DescribeType, I>(val: I) -> OutOfRangeInt<T::Description, I> {
    OutOfRangeInt {
        typename: T::describe(),
        val,
    }
}
