//! Format #1 (Star Wars: Empire at War) per-bone animation chunk decoding.

use glam::Vec3;
use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::Cursor;
use petro_chunked::error::message::{NamedChunk, named_chunk};
use petro_chunked::error::{ChunkError, RequireExt as _};
use petro_chunked::hardening::cautious_vec;
use petro_chunked::wireformat::Usize32;
use petro_chunked::{mini_chunk_map, one_of};

use crate::context::DecodingBoneAnimation;
use crate::ids;
use crate::visibility::Visibility;

use super::tracks::{
    dequantize_quat, dequantize_vec3, take_sampled_track, take_step_track, take_visibility_track,
};
use super::{AnimationTrack, BoneAnimation, StepMode};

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
pub(super) fn take_bones(
    cursor: &mut Cursor<'_>,
    num_frames: usize,
    num_bones: usize,
) -> Result<Vec<BoneAnimation>, ChunkError> {
    let mut bones = cautious_vec(num_bones);
    for idx in 0..num_bones {
        let bone = cursor.take_with_ctx(DecodingBoneAnimation(idx), |cursor| {
            let chunk: Chunk = cursor.take()?;
            chunk.expect_chunks_with(ids::ANIMATION_BONE_DATA, "BoneData", |cursor| {
                take_bone_body(cursor, num_frames)
            })
        })?;
        bones.push(bone);
    }
    Ok(bones)
}

fn take_bone_body(cursor: &mut Cursor<'_>, num_frames: usize) -> Result<BoneAnimation, ChunkError> {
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
                    take_visibility_track(cursor, num_frames)
                })?;
            }
            ids::ANIMATION_BONE_STEP => {
                chunk.collect_data_with(STEP.name, &mut step, |cursor| {
                    take_step_track(cursor, num_frames)
                })?;
            }
            _ => {
                return Err(chunk.expected(one_of![TRANS, SCALE, ROT, VIS, STEP]));
            }
        }
    }

    Ok(BoneAnimation {
        name: header.name,
        bone_index: header.bone_index,
        unknown_prop: header.unknown_prop,
        translations: translations.unwrap_or(AnimationTrack::Constant(header.trans_offset)),
        rotations: rotations.require(ROT, cursor.pos())?,
        scales: scales.unwrap_or(AnimationTrack::Constant(header.scale_offset)),
        visibility: visibility.unwrap_or(AnimationTrack::Constant(Visibility::Visible)),
        step: step.unwrap_or(AnimationTrack::Constant(StepMode::Interpolate)),
    })
}
