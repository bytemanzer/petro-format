use std::fmt;

use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::message::{FormatDescription, decoding_field};
use petro_chunked::error::{ChunkError, ChunkErrorKind};

use crate::ids;

/// A light in an ALO model.
#[derive(Debug)]
pub struct Light {
    /// Name of this light.
    pub name: String,
    /// Kind of light source.
    pub light_type: LightType,
    /// RGB color of the light.
    pub color: [f32; 3],
    /// Intensity multiplier of the light.
    pub intensity: f32,
    /// Distance at which far attenuation ends. Probably only applies to omni and spot lights.
    pub far_attenuation_end: f32,
    /// Distance at which far attenuation begins. Probably only applies to omni and spot lights.
    pub far_attenuation_start: f32,
    /// Inner cone angle (hotspot size) in radians. Probably only applies to spot lights.
    pub hotspot_size: f32,
    /// Outer cone angle (falloff size) in radians. Probably only applies to spot lights.
    pub falloff_size: f32,
    /// Bone to attach this light to.
    pub parent_bone: usize,
}

impl FormatDescription for Light {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() { "a light" } else { "Light" })
    }
}

impl<'b> FromCursor<'b> for Light {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let LightName { name } =
            cursor.take_chunk_data_ctx(decoding_field("name"), ids::LIGHT_NAME)?;
        let LightInfo {
            light_type,
            color,
            intensity,
            far_attenuation_end,
            far_attenuation_start,
            hotspot_size,
            falloff_size,
        } = cursor.take_chunk_data_ctx("decoding light info", ids::LIGHT_DATA)?;
        Ok(Self {
            name,
            light_type,
            color,
            intensity,
            far_attenuation_end,
            far_attenuation_start,
            hotspot_size,
            falloff_size,
            // Parent bones will be attached later, when reading the connections chunk.
            parent_bone: 0,
        })
    }
}

/// Name chunk body for a light.
struct LightName {
    name: String,
}

impl FormatDescription for LightName {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the name for a light"
        } else {
            "LightName"
        })
    }
}

impl<'b> FromCursor<'b> for LightName {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        Ok(Self { name: cursor.take()? })
    }
}

/// Light properties stored in chunk `0x00001302`.
struct LightInfo {
    light_type: LightType,
    color: [f32; 3],
    intensity: f32,
    far_attenuation_end: f32,
    far_attenuation_start: f32,
    hotspot_size: f32,
    falloff_size: f32,
}

impl FormatDescription for LightInfo {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the properties for a light"
        } else {
            "LightInfo"
        })
    }
}

impl<'b> FromCursor<'b> for LightInfo {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let light_type = cursor.take_ctx(decoding_field("light_type"))?;
        let color = cursor.take_ctx(decoding_field("color"))?;
        let intensity = cursor.take_ctx(decoding_field("intensity"))?;
        let far_attenuation_end = cursor.take_ctx(decoding_field("far_attenuation_end"))?;
        let far_attenuation_start = cursor.take_ctx(decoding_field("far_attenuation_start"))?;
        let hotspot_size = cursor.take_ctx(decoding_field("hotspot_size"))?;
        let falloff_size = cursor.take_ctx(decoding_field("falloff_size"))?;
        Ok(Self {
            light_type,
            color,
            intensity,
            far_attenuation_end,
            far_attenuation_start,
            hotspot_size,
            falloff_size,
        })
    }
}

/// Kind of light source in an ALO model.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum LightType {
    /// Omnidirectional point light.
    Omni = 0,
    /// Directional light.
    Directional = 1,
    /// Spot light.
    Spot = 2,
}

impl FormatDescription for LightType {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a 32 bit light type id"
        } else {
            "LightType"
        })
    }
}

impl<'b> FromCursor<'b> for LightType {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        let pos = cursor.pos();
        let light_type: u32 = cursor.take_ctx("decoding light type")?;
        let light_type = match light_type {
            0 => Self::Omni,
            1 => Self::Directional,
            2 => Self::Spot,
            _ => {
                return Err(ChunkError::new(
                    ChunkErrorKind::InvalidValue,
                    format!("unrecognized light type {light_type}"),
                    pos,
                ));
            }
        };
        Ok(light_type)
    }
}

#[cfg(test)]
mod tests {
    use crate::ids;
    use crate::object::light::{Light, LightType};

    fn data_chunk(id: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn decode_spot_light() {
        let mut light_info = Vec::with_capacity(28);
        light_info.extend_from_slice(&2u32.to_le_bytes()); // Spot
        for v in [0.25f32, 0.5, 1.0, 2.5, 200.0, 10.0, 0.5, 0.75] {
            light_info.extend_from_slice(&v.to_le_bytes());
        }
        let children = [
            data_chunk(ids::LIGHT_NAME, b"Headlight\0"),
            data_chunk(ids::LIGHT_DATA, &light_info),
        ]
        .concat();

        let light: Light = petro_chunked::decode(&children).expect("valid light chunks");
        assert_eq!(light.name, "Headlight");
        assert_eq!(light.light_type, LightType::Spot);
        assert_eq!(light.color, [0.25, 0.5, 1.0]);
        assert_eq!(light.intensity, 2.5);
        assert_eq!(light.far_attenuation_end, 200.0);
        assert_eq!(light.far_attenuation_start, 10.0);
        assert_eq!(light.hotspot_size, 0.5);
        assert_eq!(light.falloff_size, 0.75);
        assert_eq!(light.parent_bone, 0);
    }
}
