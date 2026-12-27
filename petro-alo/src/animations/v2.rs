//! Format #2 (Forces of Corruption / Universe at War) shared packed-track animation decoding.

use petro_chunked::cursor::Cursor;
use petro_chunked::error::ChunkError;

use super::BoneAnimation;

/// Per-frame scalar counts declared in a Format #2 animation header.
pub(super) struct V2FrameSizes {
    pub rotation: usize,
    pub translation: usize,
    pub scale: usize,
}

/// Decodes Format #2 per-bone headers (`0x0000_1002`) and shared packed track buffers
/// (`0x0000_1009`..=`0x0000_100b`).
pub(super) fn take_bones(
    cursor: &mut Cursor<'_>,
    num_frames: usize,
    num_bones: usize,
    frame_sizes: V2FrameSizes,
) -> Result<Vec<BoneAnimation>, ChunkError> {
    let V2FrameSizes { rotation, translation, scale } = frame_sizes;
    let _ = (cursor, num_frames, num_bones, rotation, translation, scale);
    todo!("decode Format #2 bone headers and shared packed tracks")
}
