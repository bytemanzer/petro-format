//! Shared quantization and track-decoding helpers for ALA animations.

use std::fmt;

use glam::{Quat, Vec3};
use petro_chunked::cursor::{Cursor, CursorPosContext as _, FromCursor};
use petro_chunked::error::ChunkError;
use petro_chunked::error::message::{FormatDescription, decoding_index};

use crate::visibility::Visibility;

use super::{AnimationTrack, StepMode};

/// Decodes a contiguous per-bone track chunk containing either `1` constant sample or `num_frames`
/// quantized samples of wire type `R`, collapsing uniform runs to [`AnimationTrack::Constant`]
/// without allocating a `Vec`.
pub(super) fn take_sampled_track<'b, R, T>(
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

/// Decodes a `0x0000_1007` per-frame visibility bitmask chunk (`1` = [`Visibility::Visible`],
/// `0` = [`Visibility::Hidden`]).
pub(super) fn take_visibility_track(
    cursor: &mut Cursor<'_>,
    num_frames: usize,
) -> Result<AnimationTrack<Visibility>, ChunkError> {
    take_bitmask_track(cursor, num_frames, |bit| {
        if bit {
            Visibility::Visible
        } else {
            Visibility::Hidden
        }
    })
}

/// Decodes a `0x0000_1008` per-frame step bitmask chunk (`1` = [`StepMode::Step`],
/// `0` = [`StepMode::Interpolate`]).
pub(super) fn take_step_track(
    cursor: &mut Cursor<'_>,
    num_frames: usize,
) -> Result<AnimationTrack<StepMode>, ChunkError> {
    take_bitmask_track(cursor, num_frames, |bit| {
        if bit {
            StepMode::Step
        } else {
            StepMode::Interpolate
        }
    })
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

/// Dequantizes a 16-bit `[x, y, z]` vector sample using the bone header's `offset` and `scale`.
pub(super) fn dequantize_vec3(raw: [u16; 3], offset: Vec3, scale: Vec3) -> Vec3 {
    offset + Vec3::new(raw[0] as f32, raw[1] as f32, raw[2] as f32) * scale
}

/// Dequantizes a signed 16-bit `[x, y, z, w]` quaternion sample (`i16::MAX == 1.0`).
pub(super) fn dequantize_quat(raw: [i16; 4]) -> Quat {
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
