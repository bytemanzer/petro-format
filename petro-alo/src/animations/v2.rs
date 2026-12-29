//! Format #2 (Forces of Corruption / Universe at War) shared packed-track animation decoding.

use std::fmt;

use glam::Vec3;
use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, CursorPosContext as _, FromCursor};
use petro_chunked::error::message::{FormatDescription, NamedChunk, named_chunk};
use petro_chunked::error::{ChunkError, ChunkErrorKind};
use petro_chunked::wireformat::Usize32;
use petro_chunked::{mini_chunk_map, one_of};

use crate::context::{DecodingBoneAnimation, ValidatingBoneAnimation};
use crate::ids;
use crate::visibility::Visibility;

use super::tracks::{dequantize_quat, dequantize_vec3, take_step_track, take_visibility_track};
use super::{AnimationTrack, BoneAnimation, StepMode};

/// Per-frame scalar counts declared in a Format #2 animation header.
pub(super) struct FrameSizes {
    pub rotation: usize,
    pub translation: usize,
    pub scale: usize,
}

mini_chunk_map! {
    struct BoneHeaderV2("a Format #2 bone animation header") {
        name: required(ids::ANIMATION_BONE_DATA_HEADER_NAME) String,
        bone_index: required(ids::ANIMATION_BONE_DATA_HEADER_IDX) usize as Usize32,
        trans_offset: required(ids::ANIMATION_BONE_DATA_HEADER_TRANS_OFFSET) Vec3,
        trans_scale: required(ids::ANIMATION_BONE_DATA_HEADER_TRANS_SCALE) Vec3,
        scale_offset: required(ids::ANIMATION_BONE_DATA_HEADER_SCALE_OFFSET) Vec3,
        scale_scale: required(ids::ANIMATION_BONE_DATA_HEADER_SCALE_SCALE) Vec3,
        unknown_prop: optional(ids::ANIMATION_BONE_DATA_HEADER_UNKNOWN) u32,
        translation_index: required(ids::ANIMATION_BONE_DATA_HEADER_TRANS_IDX) Option<usize> as OptUsize16,
        scale_index: required(ids::ANIMATION_BONE_DATA_HEADER_SCALE_IDX) Option<usize> as OptUsize16,
        rotation_index: required(ids::ANIMATION_BONE_DATA_HEADER_ROT_IDX) Option<usize> as OptUsize16,
        default_rotation: required(ids::ANIMATION_BONE_DATA_HEADER_DEFAULT_ROT) [i16; 4],
    }
}

/// Decodes Format #2 per-bone headers (`0x0000_1002`) and shared packed track buffers
/// (`0x0000_1009`..=`0x0000_100b`).
pub(super) fn take_bones(
    cursor: &mut Cursor<'_>,
    num_frames: usize,
    num_bones: usize,
    frame_sizes: FrameSizes,
) -> Result<Vec<BoneAnimation>, ChunkError> {
    const PACKED_ROT: NamedChunk<&str> = named_chunk(ids::ANIMATION_PACKED_ROT, "PackedRotations");
    const PACKED_TRANS: NamedChunk<&str> =
        named_chunk(ids::ANIMATION_PACKED_TRANS, "PackedTranslations");
    const PACKED_SCALE: NamedChunk<&str> = named_chunk(ids::ANIMATION_PACKED_SCALE, "PackedScales");

    let mut pending_bones = Vec::with_capacity(num_bones);
    for idx in 0..num_bones {
        let pos = cursor.pos();
        let pending = cursor.take_with_ctx(DecodingBoneAnimation(idx), |cursor| {
            let chunk: Chunk = cursor.take()?;
            chunk.expect_chunks_with(ids::ANIMATION_BONE_DATA, "BoneData", |cursor| {
                take_pending_bone(cursor, pos, num_frames)
            })
        })?;
        pending_bones.push(pending);
    }

    let mut packed_rot = None;
    let mut packed_trans = None;
    let mut packed_scale = None;

    while !cursor.is_empty() {
        let chunk: Chunk = cursor.take()?;
        match chunk.id() {
            ids::ANIMATION_PACKED_ROT => {
                chunk.collect_data_with(PACKED_ROT.name, &mut packed_rot, |cursor| {
                    PackedBuffer::take_from(cursor, num_frames, frame_sizes.rotation, "rotation")
                })?;
            }
            ids::ANIMATION_PACKED_TRANS => {
                chunk.collect_data_with(PACKED_TRANS.name, &mut packed_trans, |cursor| {
                    PackedBuffer::take_from(
                        cursor,
                        num_frames,
                        frame_sizes.translation,
                        "translation",
                    )
                })?;
            }
            ids::ANIMATION_PACKED_SCALE => {
                chunk.collect_data_with(PACKED_SCALE.name, &mut packed_scale, |cursor| {
                    PackedBuffer::take_from(cursor, num_frames, frame_sizes.scale, "scale")
                })?;
            }
            _ => {
                return Err(chunk.expected(one_of![PACKED_ROT, PACKED_TRANS, PACKED_SCALE]));
            }
        }
    }

    let end_pos = cursor.pos();
    let packed_rot = packed_rot
        .unwrap_or_else(|| PackedBuffer::empty(end_pos, frame_sizes.rotation, "rotation"));
    let packed_trans = packed_trans
        .unwrap_or_else(|| PackedBuffer::empty(end_pos, frame_sizes.translation, "translation"));
    let packed_scale =
        packed_scale.unwrap_or_else(|| PackedBuffer::empty(end_pos, frame_sizes.scale, "scale"));

    let mut bones = Vec::with_capacity(num_bones);
    for (idx, pending) in pending_bones.into_iter().enumerate() {
        let pos = pending.pos;
        let bone = pending
            .resolve(num_frames, &packed_trans, &packed_rot, &packed_scale)
            .map_err(|err| err.with_context(ValidatingBoneAnimation(idx), pos))?;
        bones.push(bone);
    }
    Ok(bones)
}

fn take_pending_bone(
    cursor: &mut Cursor<'_>,
    pos: usize,
    num_frames: usize,
) -> Result<PendingBone, ChunkError> {
    const VIS: NamedChunk<&str> = named_chunk(ids::ANIMATION_BONE_VISIBILITY, "Visibility");
    const STEP: NamedChunk<&str> = named_chunk(ids::ANIMATION_BONE_STEP, "Step");

    let header: BoneHeaderV2 = cursor.take_chunk_data(ids::ANIMATION_BONE_DATA_HEADER)?;
    let mut visibility = None;
    let mut step = None;

    while !cursor.is_empty() {
        let chunk: Chunk = cursor.take()?;
        match chunk.id() {
            ids::ANIMATION_BONE_VISIBILITY => {
                chunk.collect_data_with(VIS.name, &mut visibility, |cursor| {
                    take_visibility_track(cursor, num_frames)
                })?;
            }
            ids::ANIMATION_BONE_STEP => {
                chunk.collect_data_with(STEP.name, &mut step, |cursor| {
                    take_step_track(cursor, num_frames)
                })?;
            }
            _ => {
                return Err(chunk.expected(one_of![VIS, STEP]));
            }
        }
    }

    Ok(PendingBone {
        pos,
        header,
        visibility: visibility.unwrap_or(AnimationTrack::Constant(Visibility::Visible)),
        step: step.unwrap_or(AnimationTrack::Constant(StepMode::Interpolate)),
    })
}

struct PendingBone {
    pos: usize,
    header: BoneHeaderV2,
    visibility: AnimationTrack<Visibility>,
    step: AnimationTrack<StepMode>,
}

impl PendingBone {
    fn resolve(
        self,
        num_frames: usize,
        packed_trans: &PackedBuffer<'_>,
        packed_rot: &PackedBuffer<'_>,
        packed_scale: &PackedBuffer<'_>,
    ) -> Result<BoneAnimation, ChunkError> {
        let Self { header, visibility, step, .. } = self;
        let translations = match header.translation_index {
            None => AnimationTrack::Constant(header.trans_offset),
            Some(offset) => {
                packed_trans.extract_track::<3, _>(num_frames, offset, "translation", |raw| {
                    dequantize_vec3(raw, header.trans_offset, header.trans_scale)
                })?
            }
        };
        let rotations = match header.rotation_index {
            None => AnimationTrack::Constant(dequantize_quat(header.default_rotation)),
            Some(offset) => {
                packed_rot.extract_track::<4, _>(num_frames, offset, "rotation", |raw| {
                    dequantize_quat(raw.map(|u| u as i16))
                })?
            }
        };
        let scales = match header.scale_index {
            None => AnimationTrack::Constant(header.scale_offset),
            Some(offset) => {
                packed_scale.extract_track::<3, _>(num_frames, offset, "scale", |raw| {
                    dequantize_vec3(raw, header.scale_offset, header.scale_scale)
                })?
            }
        };

        Ok(BoneAnimation {
            name: header.name,
            bone_index: header.bone_index,
            unknown_prop: header.unknown_prop,
            translations,
            rotations,
            scales,
            visibility,
            step,
        })
    }
}

/// Borrowed view of a Format #2 frame-interleaved 16-bit packed track chunk (`0x0000_1009`,
/// `0x0000_100a`, or `0x0000_100b`).
///
/// Community ALA exporters sometimes emit incorrect or uninitialized `*_frame_size` counts in the
/// Format #2 file header, so `frame_stride` is derived from `bytes.len() / 2 / num_frames` and a
/// warning is logged when the header disagrees.
struct PackedBuffer<'b> {
    bytes: &'b [u8],
    pos: usize,
    frame_stride: usize,
}

impl<'b> PackedBuffer<'b> {
    fn empty(pos: usize, declared_stride: usize, kind_name: &'static str) -> Self {
        if declared_stride != 0 {
            tracing::warn!(
                declared = declared_stride,
                "Format #2 header declared non-zero {kind_name} frame size, but packed chunk is absent",
            );
        }
        Self { bytes: &[], pos, frame_stride: 0 }
    }

    fn take_from(
        cursor: &mut Cursor<'b>,
        num_frames: usize,
        declared_stride: usize,
        kind_name: &'static str,
    ) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let bytes = cursor.take_all();
        if !bytes.len().is_multiple_of(2) {
            return Err(ChunkError::new(
                ChunkErrorKind::WrongDataLength,
                format!(
                    "packed {kind_name} buffer byte length ({}) is not a multiple of 2",
                    bytes.len()
                ),
                pos,
            ));
        }

        let total_scalars = bytes.len() / 2;
        let frame_stride = if num_frames == 0 {
            if total_scalars != 0 {
                return Err(ChunkError::new(
                    ChunkErrorKind::WrongDataLength,
                    format!(
                        "packed {kind_name} buffer has {total_scalars} scalars, but num_frames is 0"
                    ),
                    pos,
                ));
            }
            0
        } else {
            if !total_scalars.is_multiple_of(num_frames) {
                return Err(ChunkError::new(
                    ChunkErrorKind::WrongDataLength,
                    format!(
                        "packed {kind_name} buffer has {total_scalars} scalars, which is not divisible by num_frames ({num_frames})"
                    ),
                    pos,
                ));
            }
            total_scalars / num_frames
        };

        if frame_stride != declared_stride {
            tracing::warn!(
                declared = declared_stride,
                actual = frame_stride,
                "Format #2 header {kind_name} frame size does not match packed buffer stride; using actual stride",
            );
        }

        Ok(Self { bytes, pos, frame_stride })
    }

    fn extract_track<const N: usize, T>(
        &self,
        num_frames: usize,
        scalar_offset: usize,
        kind_name: &'static str,
        mut decode: impl FnMut([u16; N]) -> T,
    ) -> Result<AnimationTrack<T>, ChunkError> {
        let end_offset = scalar_offset.checked_add(N).ok_or_else(|| {
            ChunkError::new(
                ChunkErrorKind::InvalidValue,
                format!("packed {kind_name} track offset {scalar_offset} overflows"),
                self.pos,
            )
        })?;
        if num_frames == 0 {
            return Ok(AnimationTrack::Frames(Vec::new()));
        }
        if end_offset > self.frame_stride {
            return Err(ChunkError::new(
                ChunkErrorKind::InvalidValue,
                format!(
                    "packed {kind_name} track slice {scalar_offset}..{end_offset} exceeds frame stride {}",
                    self.frame_stride
                ),
                self.pos,
            ));
        }

        let mut frames = Vec::with_capacity(num_frames);
        for frame in 0..num_frames {
            let base_byte = (frame * self.frame_stride + scalar_offset) * 2;
            let raw = std::array::from_fn(|i| {
                let b0 = self.bytes[base_byte + i * 2];
                let b1 = self.bytes[base_byte + i * 2 + 1];
                u16::from_le_bytes([b0, b1])
            });
            frames.push(decode(raw));
        }
        Ok(AnimationTrack::Frames(frames))
    }
}

/// An optional index packed as 16 bits on the wire, with `u16::MAX` (`-1i16`) meaning `None`.
struct OptUsize16(Option<usize>);

impl From<OptUsize16> for Option<usize> {
    fn from(value: OptUsize16) -> Self {
        value.0
    }
}

impl FormatDescription for OptUsize16 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an optional usize packed as a 16-bit integer, with u16::MAX meaning None"
        } else {
            "OptUsize16"
        })
    }
}

impl<'b> FromCursor<'b> for OptUsize16 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let bytes = cursor.take_array().wrong_len_for::<Self>()?;
        let val = u16::from_le_bytes(*bytes);
        if val == u16::MAX {
            Ok(Self(None))
        } else {
            Ok(Self(Some(val.into())))
        }
    }
}
