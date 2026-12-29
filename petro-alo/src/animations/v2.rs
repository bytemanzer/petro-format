//! Format #2 (Forces of Corruption / Universe at War) shared packed-track animation decoding.

use glam::Vec3;
use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::Cursor;
use petro_chunked::error::message::{NamedChunk, named_chunk};
use petro_chunked::error::{ChunkError, ChunkErrorKind, for_each_unanchored_ctx};
use petro_chunked::wireformat::{OptUsize16, Usize32};
use petro_chunked::{mini_chunk_map, one_of};
use tracing::warn;

use crate::context::{DecodingBoneAnimation, ValidatingBoneAnimation};
use crate::ids;
use crate::visibility::Visibility;

use super::tracks::{dequantize_quat, dequantize_vec3, take_step_track, take_visibility_track};
use super::{AnimationTrack, BoneAnimation, StepMode};

const SCALAR_BYTES: usize = size_of::<u16>();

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
        let pending = cursor.take_with_ctx(DecodingBoneAnimation(idx), |cursor| {
            let chunk: Chunk = cursor.take()?;
            chunk.expect_chunks_with(ids::ANIMATION_BONE_DATA, "BoneData", |cursor| {
                take_pending_bone(cursor, num_frames)
            })
        })?;
        pending_bones.push(pending);
    }

    // Exporters omit any packed track chunk whose component has no animated bones (and typically
    // emit `0x100a` translations before `0x1009` rotations when both are present).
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
        .unwrap_or_else(|| PackedBuffer::absent(end_pos, frame_sizes.rotation, "rotation"));
    let packed_trans = packed_trans
        .unwrap_or_else(|| PackedBuffer::absent(end_pos, frame_sizes.translation, "translation"));
    let packed_scale =
        packed_scale.unwrap_or_else(|| PackedBuffer::absent(end_pos, frame_sizes.scale, "scale"));

    let mut bones = Vec::with_capacity(num_bones);
    for_each_unanchored_ctx(pending_bones, ValidatingBoneAnimation, |pending| {
        bones.push(pending.resolve(num_frames, &packed_trans, &packed_rot, &packed_scale)?);
        Ok(())
    })?;
    Ok(bones)
}

fn take_pending_bone(
    cursor: &mut Cursor<'_>,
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
        header,
        visibility: visibility.unwrap_or(AnimationTrack::Constant(Visibility::Visible)),
        step: step.unwrap_or(AnimationTrack::Constant(StepMode::Interpolate)),
    })
}

struct PendingBone {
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
        let Self { header, visibility, step } = self;
        let translations = packed_trans.resolve_track::<3, _>(
            num_frames,
            header.translation_index,
            "translation",
            || header.trans_offset,
            |raw| dequantize_vec3(raw, header.trans_offset, header.trans_scale),
        )?;
        let rotations = packed_rot.resolve_track::<4, _>(
            num_frames,
            header.rotation_index,
            "rotation",
            || dequantize_quat(header.default_rotation),
            |raw| dequantize_quat(raw.map(|u| u as i16)),
        )?;
        let scales = packed_scale.resolve_track::<3, _>(
            num_frames,
            header.scale_index,
            "scale",
            || header.scale_offset,
            |raw| dequantize_vec3(raw, header.scale_offset, header.scale_scale),
        )?;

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
/// The header's declared `*_frame_size` is authoritative, with two special cases for known
/// community-exporter quirks:
/// - When a packed chunk is empty or absent, any non-zero declared `*_frame_size` (uninitialized
///   header memory in some community exports) is ignored with a warning.
/// - When the header declares a `0` `*_frame_size`, any non-empty packed chunk data (and any bone
///   track offset referencing it) is ignored with a warning and treated as un-animated.
struct PackedBuffer<'b> {
    scalars: &'b [[u8; SCALAR_BYTES]],
    pos: usize,
    frame_stride: usize,
    zero_declared_stride: bool,
}

impl<'b> PackedBuffer<'b> {
    /// Creates an empty [`PackedBuffer`] when the corresponding packed chunk was omitted from the
    /// file, warning if the header declared a non-zero frame size.
    fn absent(pos: usize, declared_stride: usize, kind_name: &'static str) -> Self {
        if declared_stride != 0 {
            warn!(
                "Format #2 header declared non-zero {kind_name} frame size ({declared_stride}), \
                but packed chunk is absent"
            );
        }
        Self {
            scalars: &[],
            pos,
            frame_stride: 0,
            zero_declared_stride: declared_stride == 0,
        }
    }

    /// Consumes a packed track chunk body as 16-bit little-endian scalars and validates its length
    /// against `num_frames` and `declared_stride`.
    fn take_from(
        cursor: &mut Cursor<'b>,
        num_frames: usize,
        declared_stride: usize,
        kind_name: &'static str,
    ) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let bytes = cursor.take_all();
        let (raw_scalars, remainder) = bytes.as_chunks::<SCALAR_BYTES>();
        if !remainder.is_empty() {
            return Err(ChunkError::new(
                ChunkErrorKind::WrongDataLength,
                format!(
                    "packed {kind_name} buffer byte length ({}) is not a multiple of {SCALAR_BYTES}",
                    bytes.len()
                ),
                pos,
            ));
        }

        let (scalars, frame_stride) =
            validate_packed_scalars(raw_scalars, pos, num_frames, declared_stride, kind_name)?;

        Ok(Self {
            scalars,
            pos,
            frame_stride,
            zero_declared_stride: declared_stride == 0,
        })
    }

    /// Resolves an optional per-bone `scalar_offset` into [`AnimationTrack::Constant`] (when
    /// `scalar_offset` is `None` or the header declared a `0` frame size) or
    /// [`AnimationTrack::Frames`] extracted across `num_frames` frames.
    fn resolve_track<const N: usize, T>(
        &self,
        num_frames: usize,
        scalar_offset: Option<usize>,
        kind_name: &'static str,
        default_value: impl FnOnce() -> T,
        decode: impl FnMut([u16; N]) -> T,
    ) -> Result<AnimationTrack<T>, ChunkError> {
        let Some(scalar_offset) = scalar_offset else {
            return Ok(AnimationTrack::Constant(default_value()));
        };
        if self.zero_declared_stride {
            warn!(
                "bone has {kind_name} track offset {scalar_offset}, but Format #2 header declared \
                0 {kind_name} frame size; treating track as constant"
            );
            return Ok(AnimationTrack::Constant(default_value()));
        }
        self.extract_track(num_frames, scalar_offset, kind_name, decode)
    }

    /// Extracts an `N`-scalar per-frame track starting at `scalar_offset` within each frame row of
    /// [`Self::scalars`], decoding each frame's `[u16; N]` block with `decode`.
    fn extract_track<const N: usize, T>(
        &self,
        num_frames: usize,
        scalar_offset: usize,
        kind_name: &'static str,
        mut decode: impl FnMut([u16; N]) -> T,
    ) -> Result<AnimationTrack<T>, ChunkError> {
        // end_offset is the index that the block ends at relative to the start of the frame.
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
                    "packed {kind_name} track slice {scalar_offset}..{end_offset} exceeds frame \
                    stride {}",
                    self.frame_stride
                ),
                self.pos,
            ));
        }

        let mut frames = Vec::with_capacity(num_frames);
        for frame in 0..num_frames {
            // The offset checks above (`end_offset <= self.frame_stride` with `N >= 1`, together
            // with `num_frames * self.frame_stride == self.scalars.len()`) guarantee this index
            // calculation won't overflow and `start + N <= self.scalars.len()`.
            let start = frame * self.frame_stride + scalar_offset;
            let raw_bytes: &[[u8; SCALAR_BYTES]; N] =
                self.scalars[start..].first_chunk().expect("validated track slice bounds");
            frames.push(decode(raw_bytes.map(u16::from_le_bytes)));
        }
        Ok(AnimationTrack::Frames(frames))
    }
}

/// Validates and slices a packed scalar buffer against `num_frames` and `declared_stride`,
/// returning `(active_scalars, effective_frame_stride)` such that when `num_frames > 0`,
/// `active_scalars.len() == num_frames * effective_frame_stride`.
fn validate_packed_scalars<'b>(
    scalars: &'b [[u8; SCALAR_BYTES]],
    pos: usize,
    num_frames: usize,
    declared_stride: usize,
    kind_name: &'static str,
) -> Result<(&'b [[u8; SCALAR_BYTES]], usize), ChunkError> {
    if scalars.is_empty() {
        if declared_stride != 0 {
            warn!(
                "Format #2 header declared non-zero {kind_name} frame size ({declared_stride}), \
                but packed chunk is empty"
            );
        }
        return Ok((scalars, 0));
    }

    if declared_stride == 0 {
        warn!(
            "Format #2 header declared 0 {kind_name} frame size, ignoring {} scalars in packed \
            chunk",
            scalars.len()
        );
        return Ok((&[], 0));
    }

    let expected_scalars = num_frames.checked_mul(declared_stride).ok_or_else(|| {
        ChunkError::new(
            ChunkErrorKind::InvalidValue,
            format!(
                "packed {kind_name} expected scalar count ({num_frames} * {declared_stride}) \
                overflows"
            ),
            pos,
        )
    })?;

    if scalars.len() < expected_scalars {
        return Err(ChunkError::new(
            ChunkErrorKind::WrongDataLength,
            format!(
                "packed {kind_name} buffer has {} scalars, fewer than num_frames ({num_frames}) * \
                frame_size ({declared_stride}) = {expected_scalars}",
                scalars.len()
            ),
            pos,
        ));
    }

    if scalars.len() > expected_scalars {
        warn!(
            "packed {kind_name} buffer has {} scalars, ignoring {} trailing scalars past \
            num_frames ({num_frames}) * frame_size ({declared_stride})",
            scalars.len(),
            scalars.len() - expected_scalars
        );
    }

    Ok((&scalars[..expected_scalars], declared_stride))
}
