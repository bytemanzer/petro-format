//! Provides the [`FromCursor`] trait for pulling out structured data from a [`Cursor`], along with
//! implementations for many common base types.

use std::ffi::{CStr, CString};
use std::fmt;
use std::mem::{ManuallyDrop, MaybeUninit};
use std::path::{Path, PathBuf};

use crate::cursor::{Cursor, CursorPosContext as _};
use crate::error::message::{
    DescribeType, FormatDescription, decoding_field, decoding_index, str_invalid_utf8,
    str_missing_nul, while_decoding,
};
use crate::error::{ChunkError, ChunkErrorKind, Message};

/// Trait for types that can be created by taking bytes from a [`Cursor`].
pub trait FromCursor<'b>: DescribeType {
    /// Take this item from the given [`Cursor`], advancing the cursor by the number of bytes
    /// used.
    ///
    /// Implementations need not be transactional. Users should not call `take_from` directly,
    /// instead they should use [`Cursor::take`], which handles `take_from` transactionally.
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError>
    where
        Self: Sized;
}

macro_rules! le_takeable {
    ($art:literal; $($t:ty),* $(,)?) => { $(
        impl FormatDescription for $t {
            fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
                if f.alternate() {
                    f.write_str(concat!($art, " "))?;
                }
                f.write_str(stringify!($t))
            }
        }

        impl<'b> FromCursor<'b> for $t {
            fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
                let bytes = cursor.take_array::<{std::mem::size_of::<$t>()}>()
                    .wrong_len_for::<Self>()?;
                Ok(<$t>::from_le_bytes(*bytes))
            }
        }
    )* };
}

le_takeable!("a"; u8, u16, u32, u64);
le_takeable!("an"; i8, i16, i32, f32, i64, f64);

/// Provides the type description for `&[u8; N]`.
pub struct DescribeByteArrayRef<const N: usize>;

impl<const N: usize> fmt::Debug for DescribeByteArrayRef<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DescribeByteArrayRef<{N}>")
    }
}

impl<const N: usize> fmt::Display for DescribeByteArrayRef<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if f.alternate() {
            write!(f, "an array of {N} bytes")
        } else {
            write!(f, "&[u8; {N}]")
        }
    }
}

impl<const N: usize> DescribeType for &[u8; N] {
    type Description = DescribeByteArrayRef<N>;

    fn describe() -> Self::Description {
        DescribeByteArrayRef::<N>
    }
}

impl<'b, const N: usize> FromCursor<'b> for &'b [u8; N] {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        cursor.take_array().wrong_len_for::<Self>()
    }
}

/// Provides the type description for `[T; N]`.
pub struct DescribeArray<M, const N: usize>(M);

impl<M: Message, const N: usize> fmt::Debug for DescribeArray<M, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DescribeArray<{ty:?}, {N}>", ty = self.0)
    }
}

impl<M: Message, const N: usize> fmt::Display for DescribeArray<M, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if f.alternate() {
            write!(f, "an array of {N} {}", self.0)
        } else {
            write!(f, "[{ty}; {N}]", ty = self.0)
        }
    }
}

impl<T: DescribeType, const N: usize> DescribeType for [T; N] {
    type Description = DescribeArray<T::Description, N>;

    fn describe() -> Self::Description {
        DescribeArray(T::describe())
    }
}

impl<'b, T, const N: usize> FromCursor<'b> for [T; N]
where
    T: FromCursor<'b>,
{
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        struct Guard<T, const N: usize> {
            /// The array being constructed.
            array: MaybeUninit<[T; N]>,
            /// Number of initialized elements starting from the front of the array.
            initialized: usize,
        }
        impl<T, const N: usize> Guard<T, N> {
            /// Initialize the next value in the array.
            fn set_next(&mut self, value: T) {
                let array: &mut [MaybeUninit<T>; N] = self.array.as_mut();
                array[self.initialized].write(value);
                self.initialized += 1;
            }

            /// Returns true if all values are initialized.
            fn done(&self) -> bool {
                debug_assert!(self.initialized <= N, "initialized counter past end of array");
                self.initialized == N
            }

            /// Finishes initializing the array, consuming the guard and returning the value.
            fn finish(self) -> [T; N] {
                assert!(self.done(), "initialization not finished");
                // The destructor drops all initialized elements, so prevent it from running.
                let this = ManuallyDrop::new(self);
                // SAFETY: we checked that everything is initialized.
                unsafe { this.array.assume_init_read() }
            }
        }
        impl<T, const N: usize> Drop for Guard<T, N> {
            fn drop(&mut self) {
                if std::mem::needs_drop::<T>() {
                    let array: &mut [MaybeUninit<T>; N] = self.array.as_mut();
                    array[..self.initialized]
                        .iter_mut()
                        // SAFETY: we have initialized every value up to `initialized`, exclusive.
                        .for_each(|val| unsafe {
                            val.assume_init_drop();
                        })
                }
            }
        }

        cursor.take_with_ctx(while_decoding::<Self>(), |cursor| {
            let mut guard = Guard {
                array: MaybeUninit::uninit(),
                initialized: 0,
            };
            while !guard.done() {
                let next = cursor.take_ctx(decoding_index(guard.initialized))?;
                guard.set_next(next);
            }
            Ok(guard.finish())
        })
    }
}

#[cfg(feature = "glam")]
mod glam {
    use std::fmt;

    use glam::{Vec2, Vec3, Vec4};

    use super::FromCursor;
    use crate::cursor::Cursor;
    use crate::error::ChunkError;
    use crate::error::message::{FormatDescription, decoding_field, while_decoding};

    impl FormatDescription for Vec2 {
        fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str(if f.alternate() {
                "a vector of 2 floats"
            } else {
                stringify!(Vec2)
            })
        }
    }

    impl<'b> FromCursor<'b> for Vec2 {
        fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
            cursor.take_with_ctx(while_decoding::<Self>(), |cursor| {
                let x = cursor.take_ctx(decoding_field("x"))?;
                let y = cursor.take_ctx(decoding_field("y"))?;
                Ok(Vec2::new(x, y))
            })
        }
    }

    impl FormatDescription for Vec3 {
        fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str(if f.alternate() {
                "a vector of 3 floats"
            } else {
                stringify!(Vec3)
            })
        }
    }

    impl<'b> FromCursor<'b> for Vec3 {
        fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
            cursor.take_with_ctx(while_decoding::<Self>(), |cursor| {
                let x = cursor.take_ctx(decoding_field("x"))?;
                let y = cursor.take_ctx(decoding_field("y"))?;
                let z = cursor.take_ctx(decoding_field("z"))?;
                Ok(Vec3::new(x, y, z))
            })
        }
    }

    impl FormatDescription for Vec4 {
        fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str(if f.alternate() {
                "a vector of 4 floats"
            } else {
                stringify!(Vec4)
            })
        }
    }

    impl<'b> FromCursor<'b> for Vec4 {
        fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
            cursor.take_with_ctx(while_decoding::<Self>(), |cursor| {
                let x = cursor.take_ctx(decoding_field("x"))?;
                let y = cursor.take_ctx(decoding_field("y"))?;
                let z = cursor.take_ctx(decoding_field("z"))?;
                let w = cursor.take_ctx(decoding_field("w"))?;
                Ok(Vec4::new(x, y, z, w))
            })
        }
    }
}

/// Provides the type description for `Vec<T>`.
pub struct DescribeVec<M>(M);

impl<M: Message> fmt::Debug for DescribeVec<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DescribeVec<{:?}>", self.0)
    }
}

impl<M: Message> fmt::Display for DescribeVec<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if f.alternate() {
            write!(f, "a vector of {}", self.0)
        } else {
            write!(f, "Vec<{}>", self.0)
        }
    }
}

impl<T: DescribeType> DescribeType for Vec<T> {
    type Description = DescribeVec<T::Description>;

    fn describe() -> Self::Description {
        DescribeVec(T::describe())
    }
}

impl<'b, T: FromCursor<'b>> FromCursor<'b> for Vec<T> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        cursor.take_with_ctx(while_decoding::<Self>(), |cursor| {
            let mut res = Vec::new();
            while !cursor.is_empty() {
                res.push(cursor.take_ctx(decoding_index(res.len()))?);
            }
            Ok(res)
        })
    }
}

/// Helper for string decoding which lets you specify which type the error message says.
fn take_cstr<'b, T: DescribeType>(cursor: &mut Cursor<'b>) -> Result<&'b CStr, ChunkError> {
    let s = CStr::from_bytes_until_nul(cursor.view()).map_err(|err| {
        ChunkError::new(ChunkErrorKind::InvalidValue, str_missing_nul::<T>(err), cursor.pos())
    })?;
    cursor.skip_unchecked(s.to_bytes_with_nul().len());
    Ok(s)
}

/// Description to use for a String types.
pub struct DescribeString {
    /// Bare name to use for the type.
    bare_name: &'static str,
    /// Whether the contents are required to be utf-8.
    utf8: bool,
}

impl fmt::Debug for DescribeString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StringDesc<{}>", self.bare_name)
    }
}

impl fmt::Display for DescribeString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if f.alternate() {
            f.write_str("a nul-terminated string")?;
            if self.utf8 {
                f.write_str(" of utf-8 bytes")?;
            }
            Ok(())
        } else {
            f.write_str(self.bare_name)
        }
    }
}

impl DescribeType for &CStr {
    type Description = DescribeString;

    fn describe() -> Self::Description {
        DescribeString {
            bare_name: stringify!(&CStr),
            utf8: false,
        }
    }
}

impl<'b> FromCursor<'b> for &'b CStr {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        take_cstr::<Self>(cursor)
    }
}

impl DescribeType for CString {
    type Description = DescribeString;

    fn describe() -> Self::Description {
        DescribeString {
            bare_name: stringify!(CString),
            utf8: false,
        }
    }
}

impl<'b> FromCursor<'b> for CString {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let s = take_cstr::<Self>(cursor)?;
        Ok(s.to_owned())
    }
}

/// Helper for utf-8 string decoding which lets you specify which type the error message says.
fn take_str<'b, T: DescribeType>(cursor: &mut Cursor<'b>) -> Result<&'b str, ChunkError> {
    let cstr = CStr::from_bytes_until_nul(cursor.view()).map_err(|err| {
        ChunkError::new(ChunkErrorKind::InvalidValue, str_missing_nul::<T>(err), cursor.pos())
    })?;
    let s = cstr.to_str().map_err(|err| {
        ChunkError::new(ChunkErrorKind::InvalidValue, str_invalid_utf8::<T>(err), cursor.pos())
    })?;
    cursor.skip_unchecked(cstr.to_bytes_with_nul().len());
    Ok(s)
}

impl DescribeType for &str {
    type Description = DescribeString;

    fn describe() -> Self::Description {
        DescribeString { bare_name: stringify!(&str), utf8: true }
    }
}

impl<'b> FromCursor<'b> for &'b str {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        take_str::<Self>(cursor)
    }
}

impl DescribeType for String {
    type Description = DescribeString;

    fn describe() -> Self::Description {
        DescribeString {
            bare_name: stringify!(String),
            utf8: true,
        }
    }
}

impl<'b> FromCursor<'b> for String {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let s = take_str::<Self>(cursor)?;
        Ok(s.to_owned())
    }
}

impl DescribeType for &Path {
    type Description = DescribeString;

    fn describe() -> Self::Description {
        DescribeString { bare_name: stringify!(&Path), utf8: true }
    }
}

impl<'b> FromCursor<'b> for &'b Path {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let s = take_str::<Self>(cursor)?;
        Ok(Path::new(s))
    }
}

impl DescribeType for PathBuf {
    type Description = DescribeString;

    fn describe() -> Self::Description {
        DescribeString {
            bare_name: stringify!(PathBuf),
            utf8: true,
        }
    }
}

impl<'b> FromCursor<'b> for PathBuf {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let s = take_str::<Self>(cursor)?;
        Ok(s.into())
    }
}

/// Provides the type description for `Option<T>`.
pub struct DescribeOption<M>(M);

impl<M: Message> fmt::Debug for DescribeOption<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DescribeOption<{:?}>", self.0)
    }
}

impl<M: Message> fmt::Display for DescribeOption<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if f.alternate() {
            write!(f, "an optional {}", self.0)
        } else {
            write!(f, "Option<{}>", self.0)
        }
    }
}

impl<T: DescribeType> DescribeType for Option<T> {
    type Description = DescribeOption<T::Description>;

    fn describe() -> Self::Description {
        DescribeOption(T::describe())
    }
}

impl<'b, T: FromCursor<'b>> FromCursor<'b> for Option<T> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        if cursor.is_empty() {
            Ok(None)
        } else {
            Ok(Some(cursor.take()?))
        }
    }
}

/// Description type for tuples.
pub struct DescribeTuple<M>(M);

macro_rules! tuple_takeable {
    ($($t:ident $idx:tt),*) => {
        impl<$($t,)*> fmt::Debug for DescribeTuple<( $($t,)* )>
        where $( $t: Message, )*
        {
            fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
                tuple_takeable!(@debug self, f, ( $($idx,)* ));
                Ok(())
            }
        }

        impl<$($t,)*> fmt::Display for DescribeTuple<( $($t,)* )>
        where $( $t: Message, )*
        {
            fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
                if f.alternate() {
                    tuple_takeable!(@alternate self, f, ( $($idx,)* ));
                    Ok(())
                } else {
                    tuple_takeable!(@display self, f, ( $($idx,)* ));
                    Ok(())
                }
            }
        }

        impl<$($t,)*> DescribeType for ( $($t,)* )
        where $( $t: DescribeType, )*
        {
            type Description = DescribeTuple<( $(<$t>::Description,)* )>;

            fn describe() -> Self::Description {
                DescribeTuple(( $($t::describe(),)* ))
            }
        }


        impl<'b, $($t,)*> FromCursor<'b> for ( $($t,)* )
        where
        $(
            $t: FromCursor<'b>,
        )*
        {
            #[allow(unused)]
            fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
                cursor.take_with_ctx(while_decoding::<Self>(), |cursor| {
                    Ok(($(
                        cursor.take_ctx(decoding_field(stringify!($idx)))?,
                    )*))
                })
            }
        }
    };

    (@debug $self:ident, $f:ident, ()) => {
        $f.write_str("DescribeTuple<()>")?;
    };
    (@debug $self:ident, $f:ident, ($idx:tt,)) => {
        write!($f, "DescribeTuple<({:?},)>", $self.0.$idx)?;
    };
    (@debug $self:ident, $f:ident, ( $first:tt, $($rest:tt,)+ )) => {
        write!($f, "DescribeTuple<({:?}", $self.0.$first)?;
        $( write!($f, ", {:?}", $self.0.$rest)?; )+
        $f.write_str(")>")?;
    };

    (@display $self:ident, $f:ident, ()) => {
        $f.write_str("()")?;
    };
    (@display $self:ident, $f:ident, ($idx:tt,)) => {
        write!($f, "({},)", $self.0.$idx)?;
    };
    (@display $self:ident, $f:ident, ( $first:tt, $($rest:tt,)+ )) => {
        write!($f, "({}", $self.0.$first)?;
        $( write!($f, ", {}", $self.0.$rest)?; )+
        $f.write_str(")")?;
    };

    (@alternate $self:ident, $f:ident, ()) => {
        $f.write_str("an empty tuple")?;
    };
    (@alternate $self:ident, $f:ident, ($idx:tt,)) => {
        write!($f, "a single-element tuple containing {:#}", $self.0.$idx)?;
    };
    (@alternate $self:ident, $f:ident, ( $first:tt, $($rest:tt,)+ )) => {
        write!($f, "a tuple of {:#}", $self.0.$first)?;
        tuple_takeable!(@alternate-tail $self, $f, ( $($rest,)+ ));
    };
    (@alternate-tail $self:ident, $f:ident, ( $first:tt, )) => {
        write!($f, ", and {:#}", $self.0.$first)?;
    };
    (@alternate-tail $self:ident, $f:ident, ( $first:tt, $($rest:tt,)+ )) => {
        write!($f, ", {:#}", $self.0.$first)?;
        tuple_takeable!(@alternate-tail $self, $f, ( $($rest,)+ ));
    };
}

tuple_takeable!();
tuple_takeable!(A 0);
tuple_takeable!(A 0, B 1);
tuple_takeable!(A 0, B 1, C 2);
tuple_takeable!(A 0, B 1, C 2, D 3);
tuple_takeable!(A 0, B 1, C 2, D 3, E 4);
tuple_takeable!(A 0, B 1, C 2, D 3, E 4, F 5);
tuple_takeable!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
tuple_takeable!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
tuple_takeable!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8);
tuple_takeable!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9);
tuple_takeable!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10);
tuple_takeable!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11);
tuple_takeable!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11, M 12);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn take_bytes_test() {
        let mut cursor = Cursor::full_file(b"Hello World");
        let child = cursor.take_n(5).unwrap();
        assert_eq!(child.view(), b"Hello");
        assert_eq!(cursor.view(), b" World");
        assert_eq!(cursor.pos(), 5);

        let Err(err) = cursor.take_n(7) else {
            panic!("expected WrongLen");
        };
        assert_eq!((err.pos, err.want, err.got), (5, 7, 6));
        assert_eq!(cursor.view(), b" World");
        assert_eq!(cursor.pos(), 5);
    }

    #[test]
    fn int_take_test() {
        let mut cursor = Cursor::full_file(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc]);
        assert_eq!(cursor.take::<u8>().unwrap(), 0x12);
        assert_eq!(cursor.take::<i8>().unwrap(), 0x34);
        assert_eq!(cursor.take::<u16>().unwrap(), 0x7856);
        assert_eq!(cursor.take::<i16>().unwrap(), -0x4366);
        assert!(cursor.is_empty());

        let mut cursor = Cursor::full_file(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0]);
        assert_eq!(cursor.take::<u32>().unwrap(), 0x78563412);
        assert_eq!(cursor.take::<i32>().unwrap(), -0x0f214366);
        assert!(cursor.is_empty());

        let mut cursor = Cursor::full_file(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0]);
        assert_eq!(cursor.take::<u64>().unwrap(), 0xf0debc9a78563412);
        assert!(cursor.is_empty());

        let mut cursor = Cursor::full_file(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0]);
        assert_eq!(cursor.take::<i64>().unwrap(), -0x0f21436587a9cbee);
        assert!(cursor.is_empty());
    }

    #[test]
    fn tuple_take_test() {
        let mut cursor = Cursor::full_file(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc]);
        let res: (u8, u16, i16, i8) = cursor.take().unwrap();
        assert_eq!(res, (0x12, 0x5634, -0x6588, -0x44));
        assert!(cursor.is_empty());
    }

    #[test]
    fn array_take_test() {
        let mut cursor = Cursor::full_file(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0]);
        let res: [u32; 2] = cursor.take().unwrap();
        assert_eq!(res, [0x78563412, 0xf0debc9a]);
        assert!(cursor.is_empty());

        // Transactional rollback on partial array failure
        let mut short = Cursor::full_file(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc]);
        let err = short.take::<[u32; 2]>().unwrap_err();
        assert_eq!(err.kind(), ChunkErrorKind::WrongDataLength);
        assert_eq!(err.pos(), Some(4));
        assert_eq!(short.pos(), 0);
        assert_eq!(short.len(), 6);
    }

    #[test]
    fn vec_take_test() {
        let mut cursor = Cursor::full_file(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0]);
        let res: Vec<u16> = cursor.take().unwrap();
        assert_eq!(res, [0x3412, 0x7856, 0xbc9a, 0xf0de]);
        assert!(cursor.is_empty());
    }

    #[test]
    fn string_take_advances_pos() {
        let mut cursor = Cursor::full_file(b"Root\0Next\0");
        let first: &str = cursor.take().unwrap();
        assert_eq!(first, "Root");
        assert_eq!(cursor.pos(), 5);

        let second: CString = cursor.take().unwrap();
        assert_eq!(second.to_bytes(), b"Next");
        assert_eq!(cursor.pos(), 10);
        assert!(cursor.is_empty());
    }
}
