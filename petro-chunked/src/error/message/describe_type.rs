//! Provides traits and utility types for getting the names of types.

use std::fmt::{self, Formatter, Result};
use std::marker::PhantomData;

use crate::error::Message;

/// Trait for types that have a readable description that can be produced as a [`Message`].
///
/// The description may be briefer and easier to read than [`std::any::type_name<Self>()`].
pub trait DescribeType {
    /// Message type used for this type.
    type Description: Message;

    /// Get a `'static` type which prints a message that describes this type.
    fn describe() -> Self::Description;
}

/// Trait for a type which is self-describing. A type which implements `FormatDescription`
/// implements [`DescribeType`] using [`Describe<Self>`] as its description.
///
/// Typical usage:
///
/// ```
/// # use std::fmt;
/// # use petro_chunked::error::message::FormatDescription;
/// struct Foo;
///
/// impl FormatDescription for Foo {
///     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
///         f.write_str("a foo")
///     }
/// }
/// ```
pub trait FormatDescription {
    /// Formats a readable description of the type.
    ///
    /// This should be the short form of the type name, unless the alternate flag is specified,
    /// then it may be a singular prose description.
    fn fmt(f: &mut Formatter) -> Result;
}

impl<T: FormatDescription + 'static> DescribeType for T {
    type Description = Describe<Self>;

    fn describe() -> Self::Description {
        describe()
    }
}

/// Implements [`fmt::Display`] via [`FormatDescription::fmt`].
pub struct Describe<T>(PhantomData<fn() -> T>);

impl<T: FormatDescription> fmt::Debug for Describe<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "Describe<{}>", std::any::type_name::<T>())
    }
}

impl<T: FormatDescription> fmt::Display for Describe<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        <T as FormatDescription>::fmt(f)
    }
}

/// Gets a description for a self-describing type.
pub fn describe<T: FormatDescription>() -> Describe<T> {
    Describe(PhantomData)
}
