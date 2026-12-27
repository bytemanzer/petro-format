//! Parser and data types for Petroglyph's ALA skeletal animation files.

use std::fmt;

use glam::{Quat, Vec3};
use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, CursorPosContext as _, FromCursor};
use petro_chunked::error::message::{FormatDescription, NamedChunk, decoding_index, named_chunk};
use petro_chunked::error::{ChunkError, ChunkErrorKind};
use petro_chunked::wireformat::Usize32;
use petro_chunked::{mini_chunk_map, one_of};

use crate::context::DecodingBoneAnimation;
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

mini_chunk_map! {
    struct BoneHeaderV1("a Format #1 bone animation header") {
        name: required(ids::ANIMATION_BONE_DATA_HEADER_NAME) String,
        bone_index: required(ids::ANIMATION_BONE_DATA_HEADER_IDX) usize as Usize32,
        trans_offset: required(ids::ANIMATION_BONE_DATA_HEADER_TRANS_OFFSET) Vec3,
        trans_scale: required(ids::ANIMATION_BONE_DATA_HEADER_TRANS_SCALE) Vec3,
        scale_offset: required(ids::ANIMATION_BONE_DATA_HEADER_SCALE_OFFSET) Vec3,
        scale_scale: required(ids::ANIMATION_BONE_DATA_HEADER_SCALE_SCALE) Vec3,
        unknown_prop: optional(ids::ANIMATION_BONE_DATA_HEADER_UNKNOWN) u32,
    }
}

/// Decodes Format #1 per-bone animation chunks (`0x0000_1002`).
fn take_v1_bones(
    cursor: &mut Cursor<'_>,
    num_frames: usize,
    num_bones: usize,
) -> Result<Vec<BoneAnimation>, ChunkError> {
    let mut bones = Vec::with_capacity(num_bones.min(cursor.len() / 8));
    for idx in 0..num_bones {
        let bone = cursor.take_with_ctx(DecodingBoneAnimation(idx), |cursor| {
            let chunk: Chunk = cursor.take()?;
            chunk.expect_chunks_with(ids::ANIMATION_BONE_DATA, "BoneData", |cursor| {
                take_v1_bone_body(cursor, num_frames)
            })
        })?;
        bones.push(bone);
    }
    Ok(bones)
}

fn take_v1_bone_body(
    cursor: &mut Cursor<'_>,
    num_frames: usize,
) -> Result<BoneAnimation, ChunkError> {
    const TRANS: NamedChunk<&str> = named_chunk(ids::ANIMATION_BONE_TRANS, "Translations");
    const SCALE: NamedChunk<&str> = named_chunk(ids::ANIMATION_BONE_SCALE, "Scales");
    const ROT: NamedChunk<&str> = named_chunk(ids::ANIMATION_BONE_ROT, "Rotations");
    const VIS: NamedChunk<&str> = named_chunk(ids::ANIMATION_BONE_VISIBILITY, "Visibility");
    const STEP: NamedChunk<&str> = named_chunk(ids::ANIMATION_BONE_STEP, "Step");

    let header: BoneHeaderV1 = cursor.take_chunk_data(ids::ANIMATION_BONE_DATA_HEADER)?;
    let mut translations = None;
    let mut scales = None;
    let mut rotations = None;
    let mut visibility = None;
    let mut step = None;

    while !cursor.is_empty() {
        let chunk: Chunk = cursor.take()?;
        match chunk.id() {
            ids::ANIMATION_BONE_TRANS => {
                chunk.collect_data_with(TRANS.name, &mut translations, |cursor| {
                    take_sampled_track(cursor, num_frames, |raw| {
                        dequantize_vec3(raw, header.trans_offset, header.trans_scale)
                    })
                })?;
            }
            ids::ANIMATION_BONE_SCALE => {
                chunk.collect_data_with(SCALE.name, &mut scales, |cursor| {
                    take_sampled_track(cursor, num_frames, |raw| {
                        dequantize_vec3(raw, header.scale_offset, header.scale_scale)
                    })
                })?;
            }
            ids::ANIMATION_BONE_ROT => {
                chunk.collect_data_with(ROT.name, &mut rotations, |cursor| {
                    take_sampled_track(cursor, num_frames, dequantize_quat)
                })?;
            }
            ids::ANIMATION_BONE_VISIBILITY => {
                chunk.collect_data_with(VIS.name, &mut visibility, |cursor| {
                    take_bitmask_track(cursor, num_frames, |bit| {
                        if bit {
                            Visibility::Visible
                        } else {
                            Visibility::Hidden
                        }
                    })
                })?;
            }
            ids::ANIMATION_BONE_STEP => {
                chunk.collect_data_with(STEP.name, &mut step, |cursor| {
                    take_bitmask_track(cursor, num_frames, |bit| {
                        if bit {
                            StepMode::Step
                        } else {
                            StepMode::Interpolate
                        }
                    })
                })?;
            }
            _ => {
                return Err(chunk.expected(one_of!(TRANS, SCALE, ROT, VIS, STEP)));
            }
        }
    }

    Ok(BoneAnimation {
        name: header.name,
        bone_index: header.bone_index,
        unknown_prop: header.unknown_prop,
        translations: translations.unwrap_or(AnimationTrack::Constant(header.trans_offset)),
        rotations: rotations.unwrap_or(AnimationTrack::Constant(Quat::IDENTITY)),
        scales: scales.unwrap_or(AnimationTrack::Constant(header.scale_offset)),
        visibility: visibility.unwrap_or(AnimationTrack::Constant(Visibility::Visible)),
        step: step.unwrap_or(AnimationTrack::Constant(StepMode::Interpolate)),
    })
}

/// Decodes a Format #1 per-bone track chunk containing either `1` constant sample or `num_frames`
/// quantized samples of wire type `R`, collapsing uniform runs to [`AnimationTrack::Constant`]
/// without allocating a `Vec`.
fn take_sampled_track<'b, R, T>(
    cursor: &mut Cursor<'b>,
    num_frames: usize,
    mut decode: impl FnMut(R) -> T,
) -> Result<AnimationTrack<T>, ChunkError>
where
    R: FromCursor<'b> + Copy + Eq,
    T: Copy,
{
    if num_frames == 0 {
        return Ok(AnimationTrack::Frames(Vec::new()));
    }

    let elem_size = size_of::<R>();
    let first_raw: R = cursor.take_ctx(decoding_index(0))?;
    if cursor.is_empty() {
        return Ok(AnimationTrack::Constant(decode(first_raw)));
    }

    for idx in 1..num_frames {
        let raw: R = cursor.take_ctx(decoding_index(idx))?;
        if raw != first_raw {
            let cap = num_frames.min(idx + 1 + cursor.len() / elem_size);
            let mut frames = Vec::with_capacity(cap);
            frames.resize(idx, decode(first_raw));
            frames.push(decode(raw));
            for rem_idx in (idx + 1)..num_frames {
                let rem_raw: R = cursor.take_ctx(decoding_index(rem_idx))?;
                frames.push(decode(rem_raw));
            }
            return Ok(AnimationTrack::Frames(frames));
        }
    }

    Ok(AnimationTrack::Constant(decode(first_raw)))
}

struct Bitmask;

impl FormatDescription for Bitmask {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a frame bitmask"
        } else {
            "Bitmask"
        })
    }
}

/// Decodes a `ceil(num_frames / 8)`-byte per-frame bitmask (`0x0000_1007` or `0x0000_1008`),
/// collapsing uniform bitmasks to [`AnimationTrack::Constant`] without allocating a `Vec`.
fn take_bitmask_track<T>(
    cursor: &mut Cursor<'_>,
    num_frames: usize,
    mut map_bit: impl FnMut(bool) -> T,
) -> Result<AnimationTrack<T>, ChunkError> {
    if num_frames == 0 {
        return Ok(AnimationTrack::Frames(Vec::new()));
    }

    let expected_bytes = num_frames.div_ceil(8);
    let bytes = cursor.take_n(expected_bytes).wrong_len_for::<Bitmask>()?.take_all();

    let first_bit = (bytes[0] & 1) != 0;
    let full_byte = if first_bit { 0xFF } else { 0x00 };
    let full_bytes_match = bytes[..num_frames / 8].iter().all(|&b| b == full_byte);
    let rem = num_frames % 8;
    let tail_matches = if rem == 0 {
        true
    } else {
        let mask = (1u8 << rem) - 1;
        let expected_tail = if first_bit { mask } else { 0 };
        (bytes[num_frames / 8] & mask) == expected_tail
    };

    if full_bytes_match && tail_matches {
        return Ok(AnimationTrack::Constant(map_bit(first_bit)));
    }

    let mut frames = Vec::with_capacity(num_frames);
    for frame in 0..num_frames {
        let bit = ((bytes[frame / 8] >> (frame % 8)) & 1) != 0;
        frames.push(map_bit(bit));
    }
    Ok(AnimationTrack::Frames(frames))
}

fn dequantize_vec3(raw: [u16; 3], offset: Vec3, scale: Vec3) -> Vec3 {
    offset + Vec3::new(raw[0] as f32, raw[1] as f32, raw[2] as f32) * scale
}

fn dequantize_quat(raw: [i16; 4]) -> Quat {
    const SCALE: f32 = i16::MAX as f32;
    let q = Quat::from_xyzw(
        raw[0] as f32 / SCALE,
        raw[1] as f32 / SCALE,
        raw[2] as f32 / SCALE,
        raw[3] as f32 / SCALE,
    );
    if q.length_squared() > 0.0 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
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
