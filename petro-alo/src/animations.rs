//! Parser and data types for Petroglyph's ALA skeletal animation files.

use std::fmt;

use glam::{Quat, Vec3};
use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::message::FormatDescription;
use petro_chunked::error::{ChunkError, ChunkErrorKind};
use petro_chunked::mini_chunk_map;
use petro_chunked::wireformat::Usize32;

use crate::ids;
use crate::visibility::Visibility;

/// An ALA skeletal animation file, as documented in
/// [Alamo Animation File
/// Format](https://modtools.petrolution.net/file-formats/ala-animation-format.html).
///
/// Supports both Format #1 (Star Wars: Empire at War, per-bone track chunks) and Format #2
/// (Forces of Corruption and Universe at War, shared packed track chunks), normalizing both
/// representations into per-bone [`BoneAnimation`] tracks.
#[derive(Debug)]
pub struct AlaFile {
    /// Total number of animation frames in this clip.
    pub num_frames: usize,
    /// Playback rate in frames per second.
    pub fps: f32,
    /// Per-bone animation tracks.
    pub bone_animations: Vec<BoneAnimation>,
}

impl AlaFile {
    /// Parse an [`AlaFile`] from a slice containing the full file.
    pub fn parse(bytes: &[u8]) -> Result<Self, ChunkError> {
        petro_chunked::decode::<Self>(bytes)
    }
}

impl FormatDescription for AlaFile {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an ALA animation file"
        } else {
            "AlaFile"
        })
    }
}

impl<'b> FromCursor<'b> for AlaFile {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let chunk: Chunk = cursor.take()?;
        chunk.expect_chunks_with(ids::ANIMATION_ROOT, "Animation", |cursor| {
            let header: AnimationHeader = cursor.take_chunk_data(ids::ANIMATION_HEADER)?;
            let bone_animations = match header.v2_fields()? {
                None => take_v1_bones(cursor, header.num_frames, header.num_bones)?,
                Some(v2) => take_v2_bones(cursor, header.num_frames, header.num_bones, v2)?,
            };

            Ok(Self {
                num_frames: header.num_frames,
                fps: header.fps,
                bone_animations,
            })
        })
    }
}

/// Animation tracks for a single skeleton bone in an [`AlaFile`].
#[derive(Debug)]
pub struct BoneAnimation {
    /// Name of the target bone.
    pub name: String,
    /// Index of the target bone in [`AloModel::skeleton`][crate::model::AloModel::skeleton].
    ///
    /// Per the format specification, animations should be linked to skeleton bones by index rather
    /// than [`Self::name`].
    pub bone_index: usize,
    /// Optional undocumented 32-bit property (`0x0a`) from the bone animation header.
    ///
    /// Across Empire at War and Forces of Corruption assets, this mini-chunk is either absent or
    /// set to `0` or `1`.
    pub unknown_prop: Option<u32>,
    /// Translation track in parent-bone space.
    pub translations: AnimationTrack<Vec3>,
    /// Rotation track in parent-bone space.
    pub rotations: AnimationTrack<Quat>,
    /// Scale track in parent-bone space.
    pub scales: AnimationTrack<Vec3>,
    /// Visibility track for this bone across the clip.
    ///
    /// When the `0x0000_1007` visibility bitmask chunk is omitted on disk, this defaults to
    /// `AnimationTrack::Constant(Visibility::Visible)` (overriding the bone's default visibility in
    /// the `.alo` skeleton for the duration of the clip).
    pub visibility: AnimationTrack<Visibility>,
    /// Per-frame step/interpolation track across the clip.
    ///
    /// When the `0x0000_1008` step bitmask chunk is omitted on disk, this defaults to
    /// `AnimationTrack::Constant(StepMode::Interpolate)`.
    pub step: AnimationTrack<StepMode>,
}

/// Controls how a bone's transform transitions across an animation frame boundary when sampling
/// between frames.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum StepMode {
    /// Smoothly interpolate between frames (linear for translation/scale, spherical for rotation).
    Interpolate,
    /// Snap/hold discretely without interpolating across the frame transition.
    Step,
}

/// Keyframe values for a bone transform component across an animation clip.
#[derive(Debug, PartialEq)]
pub enum AnimationTrack<T> {
    /// A single value held constant across every frame of the animation.
    Constant(T),
    /// One value per frame (with length equal to [`AlaFile::num_frames`]).
    Frames(Vec<T>),
}

mini_chunk_map! {
    struct AnimationHeader("an ALA animation header") {
        num_frames: required(ids::ANIMATION_HEADER_NUM_FRAMES) usize as Usize32,
        fps: required(ids::ANIMATION_HEADER_FPS) f32,
        num_bones: required(ids::ANIMATION_HEADER_NUM_BONES) usize as Usize32,
        rot_frame_size: optional(ids::ANIMATION_HEADER_ROT_FRAME_SIZE) usize as Usize32,
        tra_frame_size: optional(ids::ANIMATION_HEADER_TRA_FRAME_SIZE) usize as Usize32,
        sca_frame_size: optional(ids::ANIMATION_HEADER_SCA_FRAME_SIZE) usize as Usize32,
    }
}

impl AnimationHeader {
    fn v2_fields(&self) -> Result<Option<V2FrameSizes>, ChunkError> {
        match (self.rot_frame_size, self.tra_frame_size, self.sca_frame_size) {
            (None, None, None) => Ok(None),
            (Some(rotation), Some(translation), Some(scale)) => {
                Ok(Some(V2FrameSizes { rotation, translation, scale }))
            }
            _ => Err(ChunkError::new_unanchored(
                ChunkErrorKind::InvalidChunkStructure,
                "animation header mixes Format #1 and Format #2 frame-size fields",
            )),
        }
    }
}

/// Per-frame scalar counts declared in a Format #2 [`AnimationHeader`].
struct V2FrameSizes {
    rotation: usize,
    translation: usize,
    scale: usize,
}

/// Decodes Format #1 per-bone animation chunks (`0x0000_1002`).
fn take_v1_bones(
    cursor: &mut Cursor<'_>,
    num_frames: usize,
    num_bones: usize,
) -> Result<Vec<BoneAnimation>, ChunkError> {
    let _ = (cursor, num_frames, num_bones);
    todo!("decode Format #1 per-bone animation chunks")
}

/// Decodes Format #2 per-bone headers (`0x0000_1002`) and shared packed track buffers
/// (`0x0000_1009`..=`0x0000_100b`).
fn take_v2_bones(
    cursor: &mut Cursor<'_>,
    num_frames: usize,
    num_bones: usize,
    frame_sizes: V2FrameSizes,
) -> Result<Vec<BoneAnimation>, ChunkError> {
    let V2FrameSizes { rotation, translation, scale } = frame_sizes;
    let _ = (cursor, num_frames, num_bones, rotation, translation, scale);
    todo!("decode Format #2 bone headers and shared packed tracks")
}
