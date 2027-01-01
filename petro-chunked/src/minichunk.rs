use std::fmt;

use crate::cursor::{Cursor, FromCursor};
use crate::error::message::{
    DescribeType, Duplicate, MiniChunkBody, Unexpected, WhileDecoding, decoding_field, mini_chunk,
    named_mini_chunk,
};
use crate::error::{ChunkError, ChunkErrorKind, Message};
use crate::wireformat::Usize8;

/// Declares a struct which decodes as a map of mini-chunks.
///
/// Only supports `'static` types.
///
/// Basic usage:
///
/// ```
/// use petro_chunked::mini_chunk_map;
/// use petro_chunked::wireformat::Bool32;
///
/// mini_chunk_map! {
///     /// Decodes the contents of the MyMiniChunks chunk.
///     pub struct MyMiniChunks {
///         pub name: required(0x01) String,
///         pub some_required_field: required(0x02) bool as Bool32,
///         pub some_optional_field: optional(0x03) u32,
///         pub some_repeated_field: repeated(0x04) f32,
///     }
/// }
/// ```
///
/// Inside of `mini_chunk_map` you can declare one or more structs. They must used braced/named
/// fields form, not tuple struct form. For each field of the struct, you provide a "cardinality"
/// specifier, which must be `required`, `optional`, or `repeated`, followed by the parenthesized
/// mini-chunk ID, then the type of the data in the mini-chunk. Finally, you can optionally provide
/// a wire format for the mini-chunk data.
///
/// The cardinality specifier is the number of times the mini-chunk may appear. It also changes the
/// type of the final field in the struct.
///
/// -   `required` means the mini-chunk with that ID must appear exactly once. In the example above,
///     the type of `name` is `String`.
/// -   `optional` means the mini-chunk with that ID must appear 0 or 1 times. The type of the
///     mini-chunk will be wrapped in `Option<T>`. In the example above, the type of
///     `some_optional_field` is actually `Option<u32>`bove, the type of `some_optional_field` is
///     actually `Option<u32>`
/// -   `repeated` means the mini-chunk with that ID may appear any number of times. The type of the
///     mini-chunk will be wrapped in `Vec<T>`. In the example above, the type of
///     `some_repeated_field` is `Vec<f32>`.
///
/// You may be wondeirng, why does the macro add `Option` or `Vec`, rather than guessing it from the
/// type? Two reasons; one it's a `macro_rules` macro and doing detections like that properly is
/// hard, and two because these mean different things:
///
/// ```ignore
/// foo: repeated(0x01) u32,
/// bar: required(0x02) Vec<u32>,
/// baz: optional(0x03) Vec<u32>,
/// zat: repeated(0x04) Vec<u32>,
/// ```
///
/// -   `foo` is a mini-chunk which always contains precisely 1 u32, however that mini-chunk may
///     appear 0 or more times to contribute multiple values to the `foo` field of the struct.
/// -   `bar` is a mini-chunk which contains 0 or more u32 values all packed together, however that
///     mini-chunk must always be present exactly once, even if it is empty.
/// -   `baz` is a mini-chunk which contains 0 or more u32 values all packed together, and that
///     mini-chunk may appear 0 or 1 times. It is an error if it appears more than once.
/// -   `zat` is a mini-chunk contains 0 or more u32 values all packed together, and that mini-chunk
///     may appear any number of times. The field `zat` has type `Vec<Vec<u32>>`, with the outer
///     vector representing repetitions of the mini-chunk itself, and the inner vectors representing
///     the number of items packed in each instance of the mini-chunk.
///
/// The mini-chunk ID can be anything that is usable as a u8 pattern and expression. Generally,
/// literal numeric values and `u8` constants are acceptable.
///
/// Finally, the optional `as WireFormat` specifier provides an alternate type which will be used
/// when decoding the field. The decoded value will be converted into the actual field type using
/// [`Into`].
///
/// You can also provide an optional alternate description for the type just after the struct name,
/// which will be uesd when the type's name is formatted using alternate formatting. E.g. `struct
/// Foo("a foo") { ... `. When `Foo::describe()` is formatted with `{:#}`, the provided string will
/// be written instead of the bare type name.
#[macro_export]
macro_rules! mini_chunk_map {
    ($($(#[$meta:meta])* $vis:vis struct $Name:ident $(($desc:literal))? {
        $( $(#[$fmeta:meta])* $fvis:vis $fname:ident : $cardinality:ident ($($id:tt)+) $fty:ty $(as $decty:ty)? ),+
        $(,)?
    })*) => {$(
        $crate::mini_chunk_map!(@struct
            [$(#[$meta])* $vis $Name]
            []
            [$($(#[$fmeta])* $fvis $fname : $cardinality $fty,)+]
        );

        impl $crate::error::message::FormatDescription for $Name {
            fn fmt(f: &mut std::fmt::Formatter) -> std::fmt::Result {
                $crate::mini_chunk_map!(@desc f, $Name $(=> $desc)?)
            }
        }

        impl<'b> $crate::cursor::FromCursor<'b> for $Name {
            fn take_from(cursor: &mut $crate::cursor::Cursor<'b>) -> std::result::Result<Self, $crate::error::ChunkError> {
                $($crate::mini_chunk_map!(@declare_collector
                    $fname : $cardinality $fty $(as $decty)?
                );)+

                while !cursor.is_empty() {
                    let chunk: $crate::minichunk::MiniChunk = cursor.take()?;
                    match chunk.id() {
                        $($($id)+ => $crate::mini_chunk_map!(@collect chunk, $fname : $cardinality $fty $(as $decty)?),)+
                        _ => return std::result::Result::Err(chunk.expected($crate::one_of![$(
                                $crate::error::message::named_mini_chunk($($id)+, stringify!($fname)),
                        )+])),
                    }
                }

                Ok($Name {$(
                    $fname: $crate::mini_chunk_map!(@finalize
                        cursor.pos(), $fname : $cardinality ($($id)+) $fty $(as $decty)?
                    ),
                )+})
            }
        }
    )*};

    // Selector to provide the alternative stringify
    (@desc $f:ident, $Name:ident) => {
        $f.write_str(stringify!($Name))
    };
    (@desc $f:ident, $Name:ident => $desc:literal) => {
        $f.write_str(if $f.alternate() {
            $desc
        } else {
            stringify!($Name)
        })
    };

    // Muncher tree to build out the struct fields.
    (@struct
        [$(#[$meta:meta])* $vis:vis $Name:ident]
        [$($fields:tt)*]
        []
    ) => {
        $(#[$meta])*
        $vis struct $Name {
            $($fields)*
        }
    };
    (@struct
        [$($decl:tt)*]
        [$($fields:tt)*]
        [$(#[$fmeta:meta])* $fvis:vis $fname:ident : required $fty:ty, $($rest:tt)*]
    ) => {
        $crate::mini_chunk_map!(@struct
            [$($decl)*]
            [$($fields)* $(#[$fmeta])* $fvis $fname: $fty,]
            [$($rest)*]
        );
    };
    (@struct
        [$($decl:tt)*]
        [$($fields:tt)*]
        [$(#[$fmeta:meta])* $fvis:vis $fname:ident : optional $fty:ty, $($rest:tt)*]
    ) => {
        $crate::mini_chunk_map!(@struct
            [$($decl)*]
            [$($fields)* $(#[$fmeta])* $fvis $fname: std::option::Option<$fty>,]
            [$($rest)*]
        );
    };
    (@struct
        [$($decl:tt)*]
        [$($fields:tt)*]
        [$(#[$fmeta:meta])* $fvis:vis $fname:ident : repeated $fty:ty, $($rest:tt)*]
    ) => {
        $crate::mini_chunk_map!(@struct
            [$($decl)*]
            [$($fields)* $(#[$fmeta])* $fvis $fname: std::vec::Vec<$fty>,]
            [$($rest)*]
        );
    };
    (@struct
        [$($decl:tt)*]
        [$($fields:tt)*]
        [$(#[$fmeta:meta])* $fvis:vis $fname:ident : $cardinality:ident $fty:ty, $($rest:tt)*]
    ) => {
        compile_error!(concat!(
            "unknonw cardinality ",
            stringify!($cardinality),
            " for field ",
            stringify!($fname),
            "; expected required, optional, or repeated."
        ));
    };

    // Helpers to declare the collectors for the various fields.
    // Repeated fields always collect to the field type, not the the intermediate type.
    (@declare_collector $fname:ident : repeated $fty:ty as $decty:ty) => {
        let mut $fname = std::vec::Vec::<$fty>::new();
    };
    (@declare_collector $fname:ident : repeated $fty:ty) => {
        let mut $fname = std::vec::Vec::<$fty>::new();
    };
    // Opt and req fields always collect to an Option of the decoder type.
    (@declare_collector $fname:ident : $cardinality:ident $fty:ty as $decty:ty) => {
        let mut $fname = std::option::Option::<$decty>::None;
    };
    (@declare_collector $fname:ident : $cardinality:ident $fty:ty) => {
        let mut $fname = std::option::Option::<$fty>::None;
    };

    // Helpers to collect the value of a particular chunk.
    // Note that this block of helpers doesn't need $fty at all, but it's included to make the above
    // calls to this part of the macro less confusing by having them keep the usual fty as decty
    // structure.
    // For repeated fields, we need to know the decoder type now to be able to decode correctly.
    (@collect $chunk:ident, $fname:ident : repeated $fty:ty as $decty:ty) => {
        $fname.push($chunk.decode_named::<$decty>(stringify!($fname))?.into())
    };
    (@collect $chunk:ident, $fname:ident : repeated $fty:ty) => {
        $fname.push($chunk.decode_named(stringify!($fname))?)
    };
    // Requrired and optional decoders infer the type from the collector (local var $fname), so
    // don't care about the decoder type.
    (@collect $chunk:ident, $fname:ident : $cardinality:ident $fty:ty $(as $decty:ty)?) => {
        $chunk.collect_named(stringify!($fname), &mut $fname)?
    };

    // Helpers to finish collecting a type.
    // As in @collect, $fty is not really needed here, it's provided to keep the call-site
    // consistent with others to reduce confusion.
    // Since repeated fields convert early, we can just use the field directly at this stage,
    // regardless of the types.
    (@finalize $pos:expr, $fname:ident : repeated($($id:tt)+) $fty:ty $(as $decty:ty)?) => {
        $fname
    };
    // Optionals with a detype need to convert, ones with out are used directly.
    (@finalize $pos:expr, $fname:ident : optional($($id:tt)+) $fty:ty as $decty:ty) => {
        $fname.map(std::convert::Into::into)
    };
    (@finalize $pos:expr, $fname:ident : optional($($id:tt)+) $fty:ty) => {
        $fname
    };
    // Required fields always need work and optional format conversion.
    (@finalize $pos:expr, $fname:ident : required($($id:tt)+) $fty:ty as $decty:ty) => {{
        let unwrapped = $crate::error::RequireExt::require(
            $fname,
            $crate::error::message::named_mini_chunk($($id)+, stringify!($fname)),
            $pos,
        )?;
        std::convert::Into::into(unwrapped)
    }};
    (@finalize $pos:expr, $fname:ident : required($($id:tt)+) $fty:ty) => {
        $crate::error::RequireExt::require(
            $fname,
            $crate::error::message::named_mini_chunk($($id)+, stringify!($fname)),
            $pos,
        )?
    };
}

/// Represents a single mini-chunk from a Petroglyph chunked file.
pub struct MiniChunk<'b> {
    /// Offset of the mini-chunk in the file.
    pos: usize,
    /// ID of this chunk.
    id: u8,
    /// Cursor for reading the body of the mini-chunk.
    body: Cursor<'b>,
}

impl<'b> MiniChunk<'b> {
    /// Get the offset of this mini-chunk within the file.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Gets the ID of the mini-chunk.
    pub fn id(&self) -> u8 {
        self.id
    }

    /// Creates a chunk error saying that this mini-chunk was unexpected, with the provided message
    /// saying what was expected here.
    pub fn expected<M: Message>(self, expected: M) -> ChunkError {
        ChunkError::new(
            ChunkErrorKind::InvalidChunkStructure,
            Unexpected { expected, actual: mini_chunk(self.id) },
            self.pos,
        )
    }

    /// Consume this mini-chunk, decoding the contents as some [`FromCursor`] type. A context mesage
    /// saying what mini-chunk is being decoded will be automatically added, using the type as the
    /// name of the chunk.
    ///
    /// The `decoder` function must use the entire mini-chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    pub fn decode<T: FromCursor<'b>>(self) -> Result<T, ChunkError> {
        self.decode_named(T::describe())
    }

    /// Like [`decode`][Self::decode], but lets you set the "name" of the mini-chunk, instead of
    /// inferring it from the type of `T`.
    pub fn decode_named<T: FromCursor<'b>>(self, name: impl Message) -> Result<T, ChunkError> {
        self.decode_with(name, T::take_from)
    }

    /// Consume this mini-chunk, decoding the contents, using the given name as the name of the
    /// mini-chunk.
    ///
    /// The `decoder` function must use the entire mini-chunk body, or else a
    /// [`WrongDataLength`][ChunkErrorKind::WrongDataLength] error will be produced.
    pub fn decode_with<F, T>(self, name: impl Message, decoder: F) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        let id = self.id;
        let mut body = self.body;
        body.take_with_ctx(WhileDecoding(named_mini_chunk(id, name)), |cursor| {
            let res = decoder(cursor)?;
            cursor.reject_unused(MiniChunkBody)?;
            Ok(res)
        })
    }

    /// Like [`decode`][MiniChunk::decode], but stores the result in `collector`. If the `collector`
    /// is already `Some`, produces an error reporting that the mini-chunk is duplicated.
    pub fn collect<T: FromCursor<'b>>(self, collector: &mut Option<T>) -> Result<(), ChunkError> {
        self.collect_named(T::describe(), collector)
    }

    /// Like [`collect`][Self::collect], but lets you override the name of the mini-chunk instead of
    /// using the type's description.
    pub fn collect_named<T: FromCursor<'b>>(
        self,
        name: impl Message,
        collector: &mut Option<T>,
    ) -> Result<(), ChunkError> {
        self.collect_with(name, collector, T::take_from)
    }

    /// Like [`expect_named`][MiniChunk::expect_named], but stores the result in `collector`. If the
    /// `collector` is already `Some`, produces an error reporting that the mini-chunk is
    /// duplicated.
    pub fn collect_with<F, T>(
        self,
        name: impl Message,
        collector: &mut Option<T>,
        decoder: F,
    ) -> Result<(), ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        if collector.is_some() {
            return Err(ChunkError::new(
                ChunkErrorKind::InvalidChunkStructure,
                Duplicate(named_mini_chunk(self.id, name)),
                self.pos,
            ));
        }
        *collector = Some(self.decode_with(name, decoder)?);
        Ok(())
    }

    /// Like [`decode`][MiniChunk::decode], but also checks that the current mini-chunk has the
    /// specified id.
    pub fn expect<T: FromCursor<'b>>(self, id: u8) -> Result<T, ChunkError> {
        self.expect_named(T::describe(), id)
    }

    /// Like [`decode`][MiniChunk::decode], but also checks that the current mini-chunk has the
    /// specified id, using the provided mini-chunk name in error messages instead of the type name.
    pub fn expect_named<T: FromCursor<'b>>(
        self,
        name: impl Message,
        id: u8,
    ) -> Result<T, ChunkError> {
        self.expect_with(name, id, T::take_from)
    }

    /// Like [`decode_with`][MiniChunk::decode_with], but also checks that the current mini-chunk
    /// has the specified id, using the provided mini-chunk name in error messages instead of the
    /// type name.
    pub fn expect_with<F, T>(self, name: impl Message, id: u8, decoder: F) -> Result<T, ChunkError>
    where
        F: FnOnce(&mut Cursor<'b>) -> Result<T, ChunkError>,
    {
        if self.id == id {
            self.decode_with(name, decoder)
        } else {
            Err(self.expected(named_mini_chunk(id, name)))
        }
    }
}

/// Type description for [`MiniChunk`].
#[derive(Debug)]
pub struct DescribeMiniChunk;

impl fmt::Display for DescribeMiniChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a mini-chunk"
        } else {
            "MiniChunk"
        })
    }
}

impl<'b> DescribeType for MiniChunk<'b> {
    type Description = DescribeMiniChunk;

    fn describe() -> Self::Description {
        DescribeMiniChunk
    }
}

impl<'b> FromCursor<'b> for MiniChunk<'b> {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        #[derive(Debug)]
        struct DecodingMiniChunkHeader;
        impl fmt::Display for DecodingMiniChunkHeader {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("while decoding a mini-chunk header")
            }
        }

        #[derive(Debug)]
        struct WrongLenForMiniChunkBody {
            id: u8,
            want: usize,
            got: usize,
        }
        impl fmt::Display for WrongLenForMiniChunkBody {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    f,
                    "not enough bytes to decode body for mini-chunk 0x{:0>2x}, want {} got {}",
                    self.id, self.want, self.got
                )
            }
        }

        let pos = cursor.pos();
        let (id, len) = cursor.take_with_ctx(DecodingMiniChunkHeader, |cursor| {
            let id = cursor.take_ctx(decoding_field("id"))?;
            let Usize8(len) = cursor.take_ctx(decoding_field("len"))?;
            Ok((id, len))
        })?;
        let body = cursor.take_n(len).map_err(|err| {
            ChunkError::new(
                ChunkErrorKind::WrongDataLength,
                WrongLenForMiniChunkBody { id, want: err.want, got: err.got },
                err.pos,
            )
        })?;
        Ok(MiniChunk { pos, id, body })
    }
}

#[cfg(test)]
mod tests {
    use crate::decode;

    mini_chunk_map! {
        /// Test struct verifying field attributes and doc comments are preserved on all
        /// cardinalities.
        struct WithFieldAttrs {
            /// Required field doc comment.
            #[expect(dead_code)]
            req: required(0x01) u8,
            /// Optional field doc comment.
            #[expect(dead_code)]
            opt: optional(0x02) u8,
            /// Repeated field doc comment.
            #[expect(dead_code)]
            rep: repeated(0x03) u8,
        }
    }

    #[test]
    fn field_attributes_are_preserved() {
        // `#[expect(dead_code)]` on each unread field only compiles without
        // `unfulfilled_lint_expectations` or `dead_code` warnings if `mini_chunk_map!` forwards
        // `$(#[$fmeta])*` onto all three generated struct fields.
        let _parsed: WithFieldAttrs = decode(&[0x01, 0x01, 0x2a, 0x03, 0x01, 0x07]).unwrap();
    }
}
