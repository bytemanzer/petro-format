//! Format #2 (Forces of Corruption / Universe at War) shared packed-track animation decoding.

use glam::Vec3;
use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::Cursor;
use petro_chunked::error::message::{NamedChunk, named_chunk};
use petro_chunked::error::{ChunkError, ChunkErrorKind, for_each_unanchored_ctx};
use petro_chunked::hardening::cautious_vec;
use petro_chunked::wireformat::{OptUsize16, Usize32};
use petro_chunked::{mini_chunk_map, one_of};
use tracing::warn;

use crate::context::{DecodingBoneAnimation, ValidatingBoneAnimation};
use crate::ids;
use crate::visibility::Visibility;

use super::tracks::{dequantize_quat, dequantize_vec3, take_step_track, take_visibility_track};
use super::{AnimationTrack, BoneAnimation, StepMode};

/// Size of individual scalar components of the packed Vec3/Quaternion values in the new v2 packed
/// track chunks.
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

    let mut pending_bones = cautious_vec(num_bones);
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

    let packed_rot = finalize_packed_chunk(packed_rot, frame_sizes.rotation, "rotation");
    let packed_trans = finalize_packed_chunk(packed_trans, frame_sizes.translation, "translation");
    let packed_scale = finalize_packed_chunk(packed_scale, frame_sizes.scale, "scale");

    let mut bones = Vec::with_capacity(num_bones);
    for_each_unanchored_ctx(pending_bones, ValidatingBoneAnimation, |pending| {
        bones.push(pending.resolve(
            num_frames,
            packed_trans.as_ref(),
            packed_rot.as_ref(),
            packed_scale.as_ref(),
        )?);
        Ok(())
    })?;
    Ok(bones)
}

/// Unwraps an optional packed chunk (`None` if omitted, `Some(None)` if empty or disabled),
/// warning if the chunk was omitted while the header declared a non-zero frame size.
fn finalize_packed_chunk<'b>(
    chunk: Option<Option<PackedBuffer<'b>>>,
    declared_stride: usize,
    kind_name: &'static str,
) -> Option<PackedBuffer<'b>> {
    match chunk {
        Some(buf) => buf,
        None => {
            if declared_stride != 0 {
                warn!(
                    "Format #2 header declared non-zero {kind_name} frame size \
                    ({declared_stride}), but packed chunk is absent"
                );
            }
            None
        }
    }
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
        packed_trans: Option<&PackedBuffer<'_>>,
        packed_rot: Option<&PackedBuffer<'_>>,
        packed_scale: Option<&PackedBuffer<'_>>,
    ) -> Result<BoneAnimation, ChunkError> {
        let Self { header, visibility, step } = self;
        let translations = match (header.translation_index, packed_trans) {
            (None, _) => AnimationTrack::Constant(header.trans_offset),
            (Some(offset), Some(buf)) => {
                buf.extract_track::<3, _>(num_frames, offset, "translation", |raw| {
                    dequantize_vec3(raw, header.trans_offset, header.trans_scale)
                })?
            }
            (Some(offset), None) => {
                warn!(
                    "bone has translation track offset {offset}, but no active packed translation \
                    buffer is present; treating track as constant"
                );
                AnimationTrack::Constant(header.trans_offset)
            }
        };
        let rotations = match (header.rotation_index, packed_rot) {
            (None, _) => AnimationTrack::Constant(dequantize_quat(header.default_rotation)),
            (Some(offset), Some(buf)) => {
                buf.extract_track::<4, _>(num_frames, offset, "rotation", |raw| {
                    dequantize_quat(raw.map(|u| u as i16))
                })?
            }
            (Some(offset), None) => {
                warn!(
                    "bone has rotation track offset {offset}, but no active packed rotation \
                    buffer is present; treating track as constant"
                );
                AnimationTrack::Constant(dequantize_quat(header.default_rotation))
            }
        };
        let scales = match (header.scale_index, packed_scale) {
            (None, _) => AnimationTrack::Constant(header.scale_offset),
            (Some(offset), Some(buf)) => {
                buf.extract_track::<3, _>(num_frames, offset, "scale", |raw| {
                    dequantize_vec3(raw, header.scale_offset, header.scale_scale)
                })?
            }
            (Some(offset), None) => {
                warn!(
                    "bone has scale track offset {offset}, but no active packed scale buffer is \
                    present; treating track as constant"
                );
                AnimationTrack::Constant(header.scale_offset)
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

/// Borrowed view of an active, non-empty Format #2 frame-interleaved 16-bit packed track chunk
/// (`0x0000_1009`, `0x0000_100a`, or `0x0000_100b`).
///
/// Invariant: `scalars.len() == num_frames * frame_stride` with both `num_frames > 0` and
/// `frame_stride > 0`.
struct PackedBuffer<'b> {
    scalars: &'b [[u8; SCALAR_BYTES]],
    pos: usize,
    frame_stride: usize,
}

impl<'b> PackedBuffer<'b> {
    /// Consumes a packed track chunk body as 16-bit little-endian scalars and validates its length
    /// against `num_frames` and `declared_stride`, returning `Ok(None)` when the chunk is empty or
    /// `num_frames * declared_stride == 0`.
    fn take_from(
        cursor: &mut Cursor<'b>,
        num_frames: usize,
        declared_stride: usize,
        kind_name: &'static str,
    ) -> Result<Option<Self>, ChunkError> {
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

        Ok(validate_packed_scalars(raw_scalars, pos, num_frames, declared_stride, kind_name)?.map(
            |scalars| Self {
                scalars,
                pos,
                frame_stride: declared_stride,
            },
        ))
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
            let raw_bytes: &[[u8; SCALAR_BYTES]; N] = self.scalars[start..]
                .first_chunk()
                .expect("should never happen - bounds were already validated");
            frames.push(decode(raw_bytes.map(u16::from_le_bytes)));
        }
        Ok(AnimationTrack::Frames(frames))
    }
}

/// Validates and slices a packed scalar buffer against `num_frames` and `declared_stride`.
///
/// Returns `Ok(None)` when the chunk is empty (ignoring non-zero `declared_stride` with a warning
/// for uninitialized community-exporter headers) or when `num_frames * declared_stride == 0`
/// (warning if trailing scalars were ignored). Otherwise returns `Ok(Some(active))` with
/// `active.len() == num_frames * declared_stride > 0`.
fn validate_packed_scalars<'b>(
    scalars: &'b [[u8; SCALAR_BYTES]],
    pos: usize,
    num_frames: usize,
    declared_stride: usize,
    kind_name: &'static str,
) -> Result<Option<&'b [[u8; SCALAR_BYTES]]>, ChunkError> {
    if scalars.is_empty() {
        if declared_stride != 0 {
            warn!(
                "Format #2 header declared non-zero {kind_name} frame size ({declared_stride}), \
                but packed chunk is empty"
            );
        }
        return Ok(None);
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

    if expected_scalars == 0 {
        return Ok(None);
    }

    Ok(Some(&scalars[..expected_scalars]))
}
