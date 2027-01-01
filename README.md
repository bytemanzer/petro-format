# Petroglyph File Formats

`petro-format` is a Rust project to provide libraries for reading and in some cases
authoring legacy file formats used in older Petroglyph games, particularly *Star Wars:
Empire at War*.

It provides the following crates:

- `petro-meg`: parser and writer for MEGA files, an uncompressed bundle format used to
  pack game assets into a single file to improve loading performance.
- `petro-meg-cli`: CLI tool for listing and extracting files from MEGA archives.
- `petro-alo`: parser for ALO model files (including particle systems) and ALA animation
  files.
- `petro-chunked`: low level utility library intended to make it easier to write parsers
  for Petroglyph chunked file formats. Chunked files are the basis for several file
  formats, including ALO and ALA.
- `petro-format`: umbrella crate re-exporting `petro-alo`, `petro-meg`, and (optionally)
  `petro-chunked`.

These libraries are based on the excellent documentation by Mike Lankamp, available at
[modtools.petrolution.net](https://modtools.petrolution.net/)

# License

Licensed under either of

*   Apache License, Version 2.0, (LICENSE-APACHE or http://www.apache.org/licenses/LICENSE-2.0)
*   MIT license (LICENSE-MIT or http://opensource.org/licenses/MIT)

at your option.
