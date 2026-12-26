//! Provides support for reading (but not writing) Petroglyph's ALO model/particle files and ALA
//! animation files. Based on Mike Lankamp's excellent documentation of these formats at
//! [modtools.petrolution.net](https://modtools.petrolution.net/).
//!
//! This library is somewhat opinionated about how it parses. Rather than providing the full raw
//! format in the file, we interpret some fields and combine some sections that have multiple
//! versions to make things simpler for the reader. We also adjust some types occasionally, to
//! better match what is needed by Bevy (specifically, bone indices on a vertex are u16 instead of
//! u32 like on disk).
//!
//! ALO files (model or particle) are represented by [`AloFile`]. This type provides a single
//! [`parse`][AloFile::parse] function which works on in-memory bytes and can parse either models or
//! particle systems. Some model files provided by mods have trailing garbage data (likely due to a
//! bug in a community-developed model exporter), so `AloFile` also provides
//! [`parse_allow_trailing`][AloFile::parse_allow_trailing], which doesn't reject the trailing
//! garbage data.
//!
//! If you know for sure that the file you are trying to parse is a model or particle, you can also
//! directly parse as [`AloModel`] or [`AloParticles`], which each provide their own `parse`
//! functions.
//!
//! For ALA animation files, we have [`AlaFile`], which similarly provides a
//! [`parse`][AlaFile::parse] function.
//!
//! The parsed data is largely presented as structs with `pub` fields, so you can find and take the
//! data you need.

use std::fmt;

use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::ChunkError;
use petro_chunked::error::message::{FormatDescription, named_chunk, typed_chunk};
use petro_chunked::one_of;
use tracing::warn;

// use crate::animations::BoneAnimation;
use crate::model::AloModel;
use crate::model::skeleton::Skeleton;
use crate::particles::AloParticles;

// pub mod animations;
mod context;
mod ids;
pub mod model;
pub mod particles;

/// An ALO model or particle system.
#[derive(Debug)]
pub enum AloFile {
    Model(AloModel),
    Particles(AloParticles),
}

impl AloFile {
    /// Parse an AloFile from a slice containing the full file.
    pub fn parse(bytes: &[u8]) -> Result<Self, ChunkError> {
        petro_chunked::decode::<Self>(bytes)
    }

    /// Parse an AloFile from a slice containing the full file.
    ///
    /// This function allows the file to contain extra trailing bytes which are not part of the
    /// model. Some ALO files, likely coming from the Blender export plugin, have trailing bytes
    /// from prior exports, likely from failing to truncate files on overwrite. Some games may wish
    /// to accept such malformed files, so this variant of [`parse`][Self::parse] only logs a
    /// warning when there are unused trailing bytes rather than producing an error.
    pub fn parse_allow_trailing(bytes: &[u8]) -> Result<Self, ChunkError> {
        let mut cursor = Cursor::full_file(bytes);
        let res = cursor.take()?;
        if !cursor.is_empty() {
            warn!("file has {} unused bytes at end", cursor.len());
        }
        Ok(res)
    }
}

impl FormatDescription for AloFile {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an ALO model or particle system file"
        } else {
            "AloFile"
        })
    }
}

impl<'b> FromCursor<'b> for AloFile {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        // To peek the first chunk ID without advancing, clone the cursor.
        let chunk: Chunk = cursor.clone().take()?;
        match chunk.id() {
            ids::SKELETON => Ok(AloFile::Model(cursor.take()?)),
            ids::PARTICLES => Ok(AloFile::Particles(cursor.take()?)),
            _ => Err(chunk.expected(one_of![
                typed_chunk::<Skeleton>(ids::SKELETON),
                named_chunk(ids::PARTICLES, "Particles"),
            ])),
        }
    }
}

// /// An ALA animation file.
// #[derive(Debug)]
// pub struct AlaFile {
//     /// Number of animation frames per second.
//     pub fps: f32,
//     /// Animations to apply to various bones.
//     pub bone_animations: Vec<BoneAnimation>,
// }
//
// impl AlaFile {
//     pub fn parse(bytes: &[u8]) -> Result<Self, AloError> {
//         let mut chunks = iter_chunks(bytes);
//         let root = chunks
//             .expect_chunk(ids::ANIMATION_ROOT)
//             .context("Getting the root animation chunk from the ALA file")?;
//
//         chunks
//             .expect_empty()
//             .context("Expected only one top-level chunk")?;
//
//         let mut chunks = root
//             .children()
//             .context("Getting the children of the root chunk")?;
//
//         #[derive(Error, Debug, Copy, Clone)]
//         #[error("Getting the header (chunk 0x00001001")]
//         struct AnimationHeaderCtx;
//
//         let (
//             U32Usize(num_frames),
//             fps,
//             U32Usize(num_bones),
//             rot_frame_size,
//             tra_frame_size,
//             sca_frame_size,
//         ) = chunks
//             .expect_chunk(ids::ANIMATION_HEADER)
//             .context(AnimationHeaderCtx)?
//             .data()
//             .context(AnimationHeaderCtx)?
//             .as_mini_chunks()
//             .expect_sequence((
//                 minichunk::require(ids::ANIMATION_HEADER_NUM_FRAMES),
//                 minichunk::require::<f32>(ids::ANIMATION_HEADER_FPS),
//                 minichunk::require(ids::ANIMATION_HEADER_NUM_BONES),
//                 minichunk::opt(ids::ANIMATION_HEADER_ROT_FRAME_SIZE),
//                 minichunk::opt(ids::ANIMATION_HEADER_TRA_FRAME_SIZE),
//                 minichunk::opt(ids::ANIMATION_HEADER_SCA_FRAME_SIZE),
//             ))
//             .context(AnimationHeaderCtx)?;
//         Ok(match (rot_frame_size, tra_frame_size, sca_frame_size) {
//             (None, None, None) => Self::parse_v1(chunks, num_frames, fps, num_bones)?,
//             (
//                 Some(U32Usize(rot_frame_size)),
//                 Some(U32Usize(tra_frame_size)),
//                 Some(U32Usize(sca_frame_size)),
//             ) => Self::parse_v2(
//                 chunks,
//                 num_frames,
//                 fps,
//                 num_bones,
//                 rot_frame_size,
//                 tra_frame_size,
//                 sca_frame_size,
//             )?,
//             (_, _, _) => Err(FormatError::MixedAnimationFormats)?,
//         })
//     }
// }
//
