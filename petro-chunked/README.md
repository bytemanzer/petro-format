# Petroglyph Chunked File Formats

`petro-chunked` is a library for building parsers for the "chunked" file formats used in several
Petroglyph games. The general format is described
[here](https://modtools.petrolution.net/file-formats/chunk-format.html).

This library is designed to simplify creating hand-written parsers for these kinds of file formats,
it does not parse them automatically or generate parsers for them.

The core type is the `Cursor`, which provides the ability to transactionally pull bytes from a
source slice while also tracking the overall offset within the file. It also provides helpers for
adding error-message context while parsing.

See the crate documentation for more.
