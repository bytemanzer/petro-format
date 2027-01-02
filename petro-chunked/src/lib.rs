//! # Petroglyph Chunked File Formats
//!
//! Petroglyph games use a variety of file formats, which are based on "chunked" files, as described
//! [here](https://modtools.petrolution.net/file-formats/chunk-format.html). This library provides
//! tools to make it easier to create hand-written parsers for these chunked formats, with error
//! message context tracking.
//!
//! Parsing is based on two core types: the [`Cursor`] type, which tracks file offsets and provides
//! methods for taking sub-slices that preserve file-position context, and [`FromCursor`], a trait
//! for pulling types out of a `Cursor`.
//!
//! To parse a chunked file, typically you'll start by creating some types to represent the
//! top-level types of the file format:
//!
//! ```
//! pub struct FooFile {
//!     bar: Bar,
//!     baz: Baz,
//! }
//!
//! pub struct Bar {
//!     val: u32
//! }
//!
//! pub struct Baz {
//!     val: String,
//! }
//! ```
//!
//! Then you'd implement `FromCursor` for the top-level type. This requires also implementing
//! [`DescribeType`][error::message::DescribeType]. The easiest way to do that for a `'static` type
//! is to implement [`FormatDescription`][error::message::FormatDescription].
//!
//! ```
//! # use std::fmt;
//! # use petro_chunked::{cursor::{Cursor, FromCursor}, error::{ChunkError, message::FormatDescription}};
//! # pub struct FooFile { bar: Bar, baz: Baz }
//! # pub struct Bar { val: u32 }
//! # pub struct Baz { val: String }
//! impl FormatDescription for FooFile {
//!     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
//!         f.write_str(if f.alternate() { "a foo file" } else { "FooFile" })
//!     }
//! }
//!
//! impl<'b> FromCursor<'b> for FooFile {
//!     fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
//!         // ...
//!         # todo!()
//!     }
//! }
//! ```
//!
//! In chunked formats, a file is made up of chunks, which may contain more child chunks, or data.
//! When decoding child chunks (or the chunks in the file root), there are two different ways you
//! can handle this.
//!
//! One option is for your child types to represent a single chunk and know how to take their whole
//! chunk from the cursor:
//!
//! ```
//! # use std::fmt;
//! # use petro_chunked::{chunk::Chunk, cursor::{Cursor, FromCursor}, error::{ChunkError, message::{FormatDescription, decoding_field}}};
//! # pub struct FooFile { bar: Bar, baz: Baz }
//! # pub struct Bar { val: u32 }
//! # pub struct Baz { val: String }
//! # impl FormatDescription for FooFile {
//! #     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
//! #         f.write_str(if f.alternate() { "a foo file" } else { "FooFile" })
//! #     }
//! # }
//! #
//! # impl FormatDescription for Bar {
//! #     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
//! #         f.write_str("Bar")
//! #     }
//! # }
//! # impl FormatDescription for Baz {
//! #     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
//! #         f.write_str("Baz")
//! #     }
//! # }
//! impl<'b> FromCursor<'b> for FooFile {
//!     fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
//!         // Adding contextual information is optional, but can be helpful on errors. If you don't
//!         // want to add context, you can just use `take`.
//!         //
//!         // You can find these helper messages in petro_chunked::error::message. They're lazily
//!         // evaluated, so you can pass them into `take_ctx` without formatting a string every
//!         // time.
//!         let bar = cursor.take_ctx(decoding_field("bar"))?;
//!         let baz = cursor.take_ctx(decoding_field("baz"))?;
//!         Ok(FooFile { bar, baz })
//!     }
//! }
//!
//! impl Bar {
//!     const CHUNK_ID: u32 = 0x0001;
//! }
//!
//! impl<'b> FromCursor<'b> for Bar {
//!     fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
//!         let chunk: Chunk = cursor.take()?;
//!         // `expect` fails decoding if the chunk does not have the expected ID.
//!         // `_data` means that we expect this chunk to contain plain data or mini-chunks, rather
//!         // than child chunks. The chunk has a flag on the wire which indicates whether it
//!         // contains child chunks or not, so the decoding methods for chunks have different
//!         // variants for data vs child chunks so you can assert that the chunk is the correct
//!         // type.
//!         //
//!         // Most of the methods for parsing a chunk, and any method with `decode` in the name,
//!         // requires that the decoder consume all data in the chunk, or else an error is
//!         // produced. This is generally different from the plain `take` methods, which are meant
//!         // to split data off while leaving the rest to be consumed later.
//!         let val = chunk.expect_data(Bar::CHUNK_ID)?;
//!         Ok(Bar { val })
//!     }
//! }
//!
//! impl Baz {
//!     const CHUNK_ID: u32 = 0x0002;
//! }
//!
//! impl<'b> FromCursor<'b> for Baz {
//!     fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
//!         // take_chunk_data is a shorthand for taking a chunk then decoding it as data with the
//!         // given expected chunk ID. Note that that means it peels only one chunk off the current
//!         // cursor, but the value decoded from that chunk must still consume the entire chunk.
//!         let val = cursor.take_chunk_data(Baz::CHUNK_ID)?;
//!         Ok(Baz { val })
//!     }
//! }
//! ```
//!
//! Having a chunked type decode its own chunk like this works fine when chunks appear in a
//! known order, however it makes it harder to deal with chunks that may appear in arbitrary order
//! (e.g. behaving more like a Map than a sequence), or if chunks may be optional. Additionally,
//! [`Chunk::decode_data`][chunk::Chunk::decode_data],
//! [`Chunk::decode_chunks`][chunk::Chunk::decode_chunks], and their corresponding `expect_*` and
//! `collect_*` variants use the type name of the type being decoded in error context messages as if
//! it were the type of the chunk, e.g. `Baz` above might include error context that says `"while
//! decoding chunk 0x00000002 (String)"`, since the type of `val` is `String`. This is not the most
//! helpful when it comes to understanding error messages/error context. It would be much clearer if
//! the error context said `"while decoding chunk 0x00000002 (Baz)"`, since then you'd more easily
//! be able to tell the chunk being decoded was `Baz`.
//!
//! The easiest way to do this is to have chunk types which implement `FromCursor` to decode the
//! contents of their chunk, rather than taking the whole chunk and then decoding it. Here's what
//! that approach looks like:
//!
//! ```
//! # use std::fmt;
//! # use petro_chunked::{chunk::Chunk, cursor::{Cursor, FromCursor}, error::{ChunkError, message::{FormatDescription, decoding_field}}};
//! # pub struct FooFile { bar: Bar, baz: Baz }
//! # pub struct Bar { val: u32 }
//! # pub struct Baz { val: String }
//! # impl FormatDescription for FooFile {
//! #     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
//! #         f.write_str(if f.alternate() { "a foo file" } else { "FooFile" })
//! #     }
//! # }
//! #
//! # impl FormatDescription for Bar {
//! #     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
//! #         f.write_str("Bar")
//! #     }
//! # }
//! # impl FormatDescription for Baz {
//! #     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
//! #         f.write_str("Baz")
//! #     }
//! # }
//! impl<'b> FromCursor<'b> for FooFile {
//!     fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
//!         // Since we decode the chunk as `Bar` instead of having `Bar` decode a chunk internally,
//!         // the error messages will say `"while decoding chunk 0x00000001 (Bar)"`
//!         let chunk: Chunk = cursor.take()?;
//!         // This is inferred to be `Bar` because  that is the type of the field `bar` in
//!         // `FooFile`.
//!         let bar = chunk.expect_data(Bar::CHUNK_ID)?;
//!         // Again, `take_chunk_data` is shorthand for taking a chunk and then decoding it with
//!         // `expect_data`.
//!         let baz = cursor.take_chunk_data(Baz::CHUNK_ID)?;
//!         Ok(FooFile { bar, baz })
//!     }
//! }
//!
//! impl Bar {
//!     const CHUNK_ID: u32 = 0x0001;
//! }
//!
//! impl<'b> FromCursor<'b> for Bar {
//!     fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
//!         // Since `FooFile` handles pulling the containing chunk, `Bar` can focus on just
//!         // decoding its child fields. this makes it much easier to decode a struct with several
//!         // fields.
//!         let val = cursor.take_ctx(decoding_field("val"))?;
//!         Ok(Bar { val })
//!     }
//! }
//!
//! impl Baz {
//!     const CHUNK_ID: u32 = 0x0002;
//! }
//!
//! impl<'b> FromCursor<'b> for Baz {
//!     fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
//!         // take_ctx is optional, but encouraged. The difference is that `take_ctx` adds a
//!         // context message if there is an error, but `take` doesn't.
//!         let val = cursor.take()?;
//!         Ok(Baz { val })
//!     }
//! }
//! ```
//!
//! I generally recommend using the format where a chunk type decodes only its own children or data,
//! so that it can be used with `decode_data`/`decode_chunks` (the second option), for better error
//! messages and composability -- let the parent worry about what the container chunk for that data
//! is. Just be aware there is a little bit of cross-container information leakage with this
//! approach; the parent has to know whether the child type expects to decode further child chunks
//! (so the parent needs to call `decode_chunks`) or the child type is plain data/mini-chunks (so
//! the parent needs to call `decode_data`). Which it is is well defined by the format though, so I
//! consider this a reasonable tradeoff for a parser that I'll generally only need to write once.
//!
//! Having the parent decide what the child chunks are allows the parent to handle chunks which may
//! behave more like a map than a sequence, by matching on the chunk ID.
//!
//! ```
//! # use std::fmt;
//! # use petro_chunked::{chunk::Chunk, cursor::{Cursor, FromCursor}, error::{ChunkError, message::{FormatDescription, decoding_field}}};
//! # pub struct FooFile { bar: Bar, baz: Baz }
//! # #[derive(Default)]
//! # pub struct Bar { val: u32 }
//! # pub struct Baz { val: String }
//! # impl FormatDescription for FooFile {
//! #     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
//! #         f.write_str(if f.alternate() { "a foo file" } else { "FooFile" })
//! #     }
//! # }
//! #
//! # impl FormatDescription for Bar {
//! #     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
//! #         f.write_str("Bar")
//! #     }
//! # }
//! # impl FormatDescription for Baz {
//! #     fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
//! #         f.write_str("Baz")
//! #     }
//! # }
//! // Helper extension trait for turning missing optionals into chunk structure errors.
//! use petro_chunked::error::RequireExt;
//! // Message helper macro for listing expected chunk ids.
//! use petro_chunked::one_of;
//! // Helper message fragment to refer to a chunk containing a particular type.
//! use petro_chunked::error::message::typed_chunk;
//!
//! impl<'b> FromCursor<'b> for FooFile {
//!     fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
//!         let mut bar = None;
//!         let mut baz = None;
//!         while !cursor.is_empty() {
//!             let chunk: Chunk = cursor.take()?;
//!             match chunk.id() {
//!                 Bar::CHUNK_ID => chunk.collect_data(&mut bar)?,
//!                 Baz::CHUNK_ID => chunk.collect_data(&mut baz)?,
//!                 _ => return Err(chunk.expected(one_of![
//!                     typed_chunk::<Bar>(Bar::CHUNK_ID),
//!                     typed_chunk::<Baz>(Baz::CHUNK_ID),
//!                 ])),
//!             }
//!         }
//!         Ok(FooFile {
//!             bar: bar.unwrap_or_default(),
//!             // If a chunk is required, there's a helper to do essentially `Option::ok` but
//!             // directly to a `ChunkError` with an appropriate message.
//!             baz: baz.require_chunk(Baz::CHUNK_ID, cursor.pos())?,
//!          })
//!     }
//! }
//! # impl Bar {
//! #     const CHUNK_ID: u32 = 0x0001;
//! # }
//! # impl<'b> FromCursor<'b> for Bar {
//! #     fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
//! #         // Since `FooFile` handles pulling the containing chunk, `Bar` can focus on just
//! #         // decoding its child fields. this makes it much easier to decode a struct with several
//! #         // fields.
//! #         let val = cursor.take_ctx(decoding_field("val"))?;
//! #         Ok(Bar { val })
//! #     }
//! # }
//! # impl Baz {
//! #     const CHUNK_ID: u32 = 0x0002;
//! # }
//! # impl<'b> FromCursor<'b> for Baz {
//! #     fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
//! #         // take_ctx is optional, but encouraged. The difference is that `take_ctx` adds a
//! #         // context message if there is an error, but `take` doesn't.
//! #         let val = cursor.take()?;
//! #         Ok(Baz { val })
//! #     }
//! # }
//! ```
//!
//! For chunks that appear multiple times, you can just do similar to above, but instead of
//! `collect_data` on an `Option<Bar>`, you would declare a `Vec<Bar>` and just write something like
//! `Bar::CHUNK_ID => bars.push(chunk.decode_data()?),`.
//!
//! Mini-chunks work very similarly to Chunks, though they never contain children, so there's no
//! distinction between chunks and data. Furthermore, most mini-chunks typically contain only a
//! single data type, or occasionally a very small struct, so it usually doesn't make sense to
//! declare a container struct for every field. Since most mini-chunks are effectively a map of
//! optional, required, and repeated data fields, we provide a helper macro that declares a type
//! which will take the specified mini chunks as the specified types. It will use the names of the
//! struct fields as the names of the mini-chunks.
//!
//! ```
//! use petro_chunked::mini_chunk_map;
//! use petro_chunked::wireformat::Bool32;
//!
//! mini_chunk_map! {
//!     pub struct MyMiniChunks {
//!         name: required(0x01) String,
//!         some_required_field: required(0x02) bool as Bool32,
//!         some_optional_field: optional(0x03) u32,
//!         some_repeated_field: repeated(0x04) f32,
//!     }
//! }
//! ```
//!
//! See the [`mini_chunk_map!`] documentation for more information on exactly how to use this.
//!
//! A corresponding map macro is not provided for regular chunks, because regular chunks generally
//! have stricter and more complicated structural requirements and interactions than just an
//! arbitrary map, and the mini_chunk_map macro is a bit complicated for a `macro_rules` macro, so
//! it's not worth writing a version that works for regular chunks. Just use the loop pattern shown
//! above manually (that's the same thing the `mini_chunk_map!` macro does internally).
#![cfg_attr(docsrs, feature(doc_cfg))]

use crate::cursor::{Cursor, FromCursor};
use crate::error::ChunkError;
use crate::error::message::typed_input;

pub mod chunk;
pub mod cursor;
pub mod error;
pub mod minichunk;
pub mod wireformat;

/// Decode a slice representing a complete input as some value T.
pub fn decode<'b, T: FromCursor<'b>>(bytes: &'b [u8]) -> Result<T, ChunkError> {
    let mut cursor = Cursor::full_file(bytes);
    let res = cursor.take()?;
    cursor.reject_unused(typed_input::<T>())?;
    Ok(res)
}

/// Creates a [`Vec`] preallocated for up to `count` elements, capped to at most 1 MiB of initial
/// capacity.
///
/// Useful when preallocating from an untrusted count read from a file header: typical tables fit
/// in a single allocation (and larger ones still grow normally via doubling), while corrupt counts
/// cannot trigger a multi-gigabyte allocation abort before the parser hits EOF.
pub fn cautious_vec<T>(count: usize) -> Vec<T> {
    const MAX_PREALLOC_BYTES: usize = 1024 * 1024;
    let max_elems = MAX_PREALLOC_BYTES / size_of::<T>().max(1);
    Vec::with_capacity(count.min(max_elems))
}

#[cfg(test)]
mod tests {
    use super::cautious_vec;

    #[test]
    fn cautious_vec_caps_huge_counts() {
        let small: Vec<u64> = cautious_vec(16);
        assert_eq!(small.capacity(), 16);

        let huge: Vec<u64> = cautious_vec(usize::MAX);
        assert_eq!(huge.capacity(), (1024 * 1024) / size_of::<u64>());

        let zst: Vec<()> = cautious_vec(usize::MAX);
        assert!(zst.is_empty());
    }
}
