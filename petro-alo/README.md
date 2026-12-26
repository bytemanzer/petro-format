# Petroglyph ALO Model and ALA Animation Formats

`petro-alo` is a library for reading (but not authoring) Petroglyph's ALO model/particle file format
and ALA animation file format as used in Empire at War and Universe at War.

This library is somewhat opinionated, in a couple ways. It does not expose the full structure of the
raw ALO file. Instead, some file sections that have multiple versions are squashed down into a
single type for simplicity for the reader. Vertex formats are interpreted rather than presented as
raw strings. Packed animation data is expanded into full f32 vectors/quats. Some data, e.g. bone
indices, is switched to types which match what is used in Bevy.
