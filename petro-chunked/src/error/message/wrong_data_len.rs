//! Provides error message types for various
//! [`WrongDataLength`][crate::error::ChunkErrorKind::WrongDataLength] errors.

use std::fmt::{Display, Formatter, Result};

use crate::cursor::WrongLen;
use crate::error::message::DescribeType;

/// Prints `"not enough bytes to skip {want} padding bytes, only {got} bytes are left"`.
#[derive(Debug)]
pub struct NotEnoughPadding {
    /// Requested number of padding bytes.
    pub want: usize,
    /// Number of available bytes left in the cursor.
    pub got: usize,
}

impl Display for NotEnoughPadding {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(
            f,
            "not enough bytes to skip {} padding bytes, only {} bytes are left",
            self.want, self.got
        )
    }
}

/// Prints `"not enough bytes to decode {typename}, want {want} got {got}"`.
#[derive(Debug)]
pub struct WrongLenFor<M> {
    typename: M,
    want: usize,
    got: usize,
}

impl<M: Display> Display for WrongLenFor<M> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(
            f,
            "not enough bytes to decode {:#}, want {} got {}",
            self.typename, self.want, self.got
        )
    }
}

/// Prints `"not enough bytes to decode {typename}, want {want} got {got}"`.
pub fn wrong_len_for<T: DescribeType>(err: WrongLen) -> WrongLenFor<T::Description> {
    WrongLenFor {
        typename: T::describe(),
        want: err.want,
        got: err.got,
    }
}

/// Prints `"{unused} unused bytes at end of {container}"`
#[derive(Debug)]
pub struct UnusedBytesIn<M> {
    /// Container that had bytes left over.
    container: M,
    /// Number of unused bytes.
    unused: usize,
}

impl<M: Display> Display for UnusedBytesIn<M> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(
            f,
            "{} unused bytes at end of {:#}",
            self.unused, self.container
        )
    }
}

/// Get an error message describing the number of unused bytes in some container.
pub fn unused_bytes_in<M>(container: M, unused: usize) -> UnusedBytesIn<M> {
    UnusedBytesIn { container, unused }
}
