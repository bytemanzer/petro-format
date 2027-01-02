use std::fmt;
use std::path::PathBuf;

use glam::{Mat4, UVec2, Vec3};
use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::message::{FormatDescription, decoding_field, typed_chunk};
use petro_chunked::error::{ChunkError, ChunkErrorKind};
use petro_chunked::hardening::cautious_vec;
use petro_chunked::one_of;
use petro_chunked::wireformat::{OptUsize32, TransformMat, Usize32};

use crate::context::DecodingBone;
use crate::ids;
use crate::visibility::{Visibility, Visible32};

/// The Skeleton from an ALO file.
#[derive(Default, Debug)]
pub(crate) struct Skeleton {
    /// The bones that make up the skeleton.
    pub bones: Vec<Bone>,
}

impl FormatDescription for Skeleton {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "an ALO skeleton"
        } else {
            "Skeleton"
        })
    }
}

impl<'b> FromCursor<'b> for Skeleton {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let chunk: Chunk = cursor.take()?;
        let SkeletonHeader { bone_count } = chunk.expect_data(ids::BONE_COUNT)?;

        let mut bones = cautious_vec(bone_count);
        for idx in 0..bone_count {
            cursor.take_with_ctx(DecodingBone(idx), |cursor| {
                let chunk: Chunk = cursor.take()?;
                let mut bone: Bone = chunk.expect_chunks(ids::BONE)?;
                match bone.parent {
                    None => {
                        if !bones.is_empty() {
                            return Err(ChunkError::new_unanchored(
                                ChunkErrorKind::InvalidValue,
                                format!(
                                    "bone {idx} has no parent but only bone 0 is allowed to be parentless"
                                ),
                            ));
                        }
                    }
                    Some(parent) => {
                        let parent: &Bone = match bones.get(parent) {
                            Some(parent) => parent,
                            None => {
                                return Err(ChunkError::new_unanchored(
                                    ChunkErrorKind::InvalidValue,
                                    format!(
                                        "bone {idx} tries to reference parent {parent}, but bones \
                                        can only refer to earlier bone indexes"
                                    ),
                                ));
                            }
                        };
                        bone.local_to_global = parent.local_to_global * bone.local_to_parent;
                    }
                }
                bones.push(bone);
                Ok(())
            })?;
        }

        Ok(Skeleton { bones })
    }
}

/// Header parser for the skeleton.
struct SkeletonHeader {
    /// Number of bones in the model.
    bone_count: usize,
}

impl FormatDescription for SkeletonHeader {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a skeleton header"
        } else {
            "SkeletonHeader"
        })
    }
}

impl<'b> FromCursor<'b> for SkeletonHeader {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let Usize32(bone_count) = cursor.take_ctx(decoding_field("bone_count"))?;
        cursor.skip_ctx("while skipping trailing padding", 124)?;
        Ok(Self { bone_count })
    }
}

/// A bone in an ALO model.
///
/// Bones define the structure of the model, as [`Mesh`es][crate::model::object::mesh::Mesh] and
/// [`Light`s][crate::model::object::light::Light] have no transform properties of their own.
#[derive(Debug, Clone)]
pub struct Bone {
    /// Name of the bone.
    pub name: String,
    /// Index of the parent bone, if any.
    ///
    /// Every bone other than the first (root) will have a parent, and that parent will be at a
    /// lower index than the index of the child bone.
    pub parent: Option<usize>,
    /// Initial visibility of things attached to this bone.
    pub visibility: Visibility,
    /// Billboard mode of this bone.
    pub billboard: BillboardMode,
    /// Matrix which transforms from this bone to the parent bone.
    pub local_to_parent: Mat4,
    /// Matrix which transforms from this bone to global space.
    pub local_to_global: Mat4,
    /// List of proxies that should attach to this bone.
    pub proxies: Vec<Proxy>,
    /// List of dazzles that should attach to this bone.
    pub dazzles: Vec<Dazzle>,
}

impl FormatDescription for Bone {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() { "a bone" } else { "Bone" })
    }
}

impl<'b> FromCursor<'b> for Bone {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let BoneName { name } =
            cursor.take_chunk_data_ctx(decoding_field("name"), ids::BONE_NAME)?;
        let BoneData {
            parent,
            visibility,
            billboard,
            local_to_parent,
        } = cursor.take_ctx("while decoding bone data")?;
        Ok(Bone {
            name,
            parent,
            visibility,
            billboard,
            local_to_parent,
            local_to_global: local_to_parent,
            proxies: Vec::new(),
            dazzles: Vec::new(),
        })
    }
}

/// Container to help parse a bone name chunk.
struct BoneName {
    name: String,
}

impl FormatDescription for BoneName {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the name of a bone"
        } else {
            "BoneName"
        })
    }
}

impl<'b> FromCursor<'b> for BoneName {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        Ok(Self { name: cursor.take()? })
    }
}

/// Chunk parser for Bone data. Extracts a chunk, decides whether it is v1 or v2 bone data and then
/// parses its content as data.
struct BoneData {
    /// Index of the parent bone, if any.
    ///
    /// Every bone other than the first (root) will have a parent.
    pub parent: Option<usize>,
    /// Initial visibility of things attached to the bone.
    pub visibility: Visibility,
    /// Billboard mode of the bone.
    pub billboard: BillboardMode,
    /// Matrix which transforms from this bone to the parent bone.
    pub local_to_parent: Mat4,
}

impl FormatDescription for BoneData {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a bone data chunk (v1 or v2)"
        } else {
            "BoneData"
        })
    }
}

impl<'b> FromCursor<'b> for BoneData {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let chunk: Chunk = cursor.take()?;
        match chunk.id() {
            ids::BONE_V1 => chunk.decode_data::<BoneDataV1>().map(|bd| bd.0),
            ids::BONE_V2 => chunk.decode_data::<BoneDataV2>().map(|bd| bd.0),
            _ => Err(chunk.expected(one_of![
                typed_chunk::<BoneDataV1>(ids::BONE_V1),
                typed_chunk::<BoneDataV2>(ids::BONE_V2)
            ])),
        }
    }
}

/// Parser for V1 bone data.
struct BoneDataV1(BoneData);

impl FormatDescription for BoneDataV1 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a v1 bone data struct"
        } else {
            "BoneDataV1"
        })
    }
}

impl<'b> FromCursor<'b> for BoneDataV1 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let OptUsize32(parent) = cursor.take_ctx(decoding_field("parent"))?;
        let Visible32(visibility) = cursor.take_ctx(decoding_field("visible"))?;
        let TransformMat(local_to_parent) = cursor.take_ctx(decoding_field("local_to_parent"))?;
        Ok(BoneDataV1(BoneData {
            parent,
            visibility,
            billboard: BillboardMode::Disable,
            local_to_parent,
        }))
    }
}

/// Parser for V2 bone data.
struct BoneDataV2(BoneData);

impl FormatDescription for BoneDataV2 {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a v2 bone data struct"
        } else {
            "BoneDataV2"
        })
    }
}

impl<'b> FromCursor<'b> for BoneDataV2 {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let OptUsize32(parent) = cursor.take_ctx(decoding_field("parent"))?;
        let Visible32(visibility) = cursor.take_ctx(decoding_field("visible"))?;
        let billboard = cursor.take_ctx(decoding_field("billboard"))?;
        let TransformMat(local_to_parent) = cursor.take_ctx(decoding_field("local_to_parent"))?;
        Ok(BoneDataV2(BoneData {
            parent,
            visibility,
            billboard,
            local_to_parent,
        }))
    }
}

/// A `Proxy` is an extra model that is automatically loaded and attached to a [`Bone`].
#[derive(Debug, Clone)]
pub struct Proxy {
    /// Name of the proxy object to attach.
    ///
    /// Proxy objects can use "alternatives", where they are only visible when the model is set to a
    /// particular alternative level. Proxy alternatives are documented
    /// [here](https://modtools.petrolution.net/file-formats/alo-model-format.html#proxy-alternatives).
    ///
    /// Basically a proxy name may have a suffix like `_ALT<N>` where `<N>` is an integer. This
    /// means that the proxy should only be shown when the model is placed in that alt level. This
    /// is typically used for things like smoke particle effects which are shown when the model is
    /// damaged, with higher alt numbers meaning more damage.
    pub name: String,
    /// Initial visibility of this proxy.
    pub visibility: Visibility,
    /// For an ALT proxy, don't make the proxy visible when the alt-level changes to the target alt
    /// by decreasing. This is often used for damage explosion effects; the explosion for damage
    /// level 2 should happen once when the object is damaged from alternate level 1 to alternate
    /// level 2, but you don't want it to explode again when repairing from alternate level 3 to 2.
    pub alt_decrease_stay_hidden: bool,
}

/// A blinking camera-facing 2D sprite attached to a [`Bone`], as documented in the
/// [Connections](https://modtools.petrolution.net/file-formats/alo-model-format.html#connections)
/// section of the ALO model format specification.
#[derive(Debug, Clone)]
pub struct Dazzle {
    /// Name of the dazzle.
    ///
    /// If the name starts with `FC_`, the dazzle should be faction-colorized by replacing its HSV
    /// hue with the owning faction's hue; see
    /// [Colorization](https://modtools.petrolution.net/file-formats/alo-model-format.html#colorization).
    pub name: String,
    /// Offset of the dazzle relative to its parent [`Bone`].
    pub position: Vec3,
    /// World-space radius (half the width and height of the square sprite).
    pub radius: f32,
    /// Base RGB color of the dazzle.
    pub color: [f32; 3],
    /// Texture used to render the dazzle sprite.
    pub texture: PathBuf,
    /// Number of tiles along each axis of the square texture grid (`num_tiles * num_tiles` total
    /// tiles).
    pub num_tiles: u32,
    /// 2D `(x, y)` tile coordinates within the `num_tiles * num_tiles` texture grid.
    pub tile_idx: UVec2,
    /// Periodic blink or steady visibility behavior of the dazzle.
    pub display: DazzleDisplay,
    /// Whether this dazzle is only shown during in-game night time.
    pub night_only: bool,
    /// Initial visibility of this dazzle.
    pub visibility: Visibility,
}

/// Periodic visibility behavior of a [`Dazzle`].
#[derive(Debug, Default, Copy, Clone, PartialEq)]
pub enum DazzleDisplay {
    /// Always shown at 100% visibility (corresponds to `frequency == 0.0` in the file).
    #[default]
    Steady,
    /// Blinking visibility following a gated sine wave over game time `t` (in seconds).
    ///
    /// The [format
    /// documentation](https://modtools.petrolution.net/file-formats/alo-model-format.html#connections)
    /// gives the visibility formula as `sin(a * pi)` when `a <= bias`, or `0.0` otherwise, where
    /// `a = (t * frequency + phase).rem_euclid(1.0)`.
    ///
    /// Note that the exact interaction between `phase`, `bias`, and the sine curve in the original
    /// engine is somewhat unclear from the documentation alone:
    ///
    /// *   Taken literally, adding `phase` inside `a` shifts both the sine wave and the
    ///     `a <= bias` visibility window together in time (staggering when each blink cycle starts
    ///     while still beginning every blink at `sin(0) = 0`), rather than shifting the sine wave's
    ///     starting angle relative to an unshifted `bias` cutoff.
    /// *   Similarly, literally evaluating `sin(a * pi)` for `a <= bias` when `bias < 1.0` (e.g.
    ///     `bias = 0.4`) would climb from `0.0` to `sin(0.4 * pi) ~= 0.95` and then cut abruptly to
    ///     `0.0`, rather than rescaling the half-sine pulse (`sin((a / bias) * pi)`) so it fades
    ///     smoothly back to `0.0` at `a = bias`.
    Sinusoidal {
        /// Blink frequency in cycles per second.
        frequency: f32,
        /// Blink phase offset in `0.0..=1.0`.
        phase: f32,
        /// Point in each blink phase (`0.0..=1.0`) after which the dazzle is hidden until the next
        /// cycle. Defaults to `1.0` when omitted in the file.
        bias: f32,
    },
}

/// How a bone should apply billboarding.
///
/// The billboard modes are described in more detail
/// [here](https://modtools.petrolution.net/articles/understanding-billboarding.html).
///
/// Note that the axes are in the terminology/format used in the ALO file. Your engine may swap or
/// invert one or more of these axes.
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub enum BillboardMode {
    /// No billboarding.
    #[default]
    Disable = 0,
    /// Rotate so the negative Y axis faces the camera.
    Parallel = 1,
    /// Effectively identical to Parallel.
    Face = 2,
    /// Rotate around only the Z-Axis to face the camera.
    ZAxisView = 3,
    /// Rotate only around the Z-Axis but face the light instead of the camera.
    ZAxisLight = 4,
    /// Rotate only around the Z-Axis, but parallel to the wind instead of the camera.
    ZAxisWind = 5,
    /// Used to orient the texture used for the "glow" of "atmosphere" on planets in e.g. the
    /// galactic view. Rotates around the root rather than its own center.
    SunlightGlow = 6,
    /// Rotates a plane positioned at <x, 0, 0> so that its local -Y faces the camera, then rotates
    /// around the parent Z and X to position it in the correct spot in the sky for the light
    /// direction.
    Sun = 7,
}

impl FormatDescription for BillboardMode {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a 32 bit billboard mode id"
        } else {
            "BillboardMode"
        })
    }
}

impl<'b> FromCursor<'b> for BillboardMode {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let mode: u32 = cursor.take_ctx("decoding billboard mode")?;
        let mode = match mode {
            0 => Self::Disable,
            1 => Self::Parallel,
            2 => Self::Face,
            3 => Self::ZAxisView,
            4 => Self::ZAxisLight,
            5 => Self::ZAxisWind,
            6 => Self::SunlightGlow,
            7 => Self::Sun,
            _ => {
                return Err(ChunkError::new(
                    ChunkErrorKind::InvalidValue,
                    format!("unrecognized billboard mode {mode}"),
                    pos,
                ));
            }
        };
        Ok(mode)
    }
}
