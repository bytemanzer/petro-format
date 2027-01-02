use std::fmt;
use std::path::PathBuf;

use glam::{UVec2, Vec3};
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::ChunkError;
use petro_chunked::error::message::FormatDescription;
use petro_chunked::hardening::cautious_vec;
use petro_chunked::mini_chunk_map;
use petro_chunked::wireformat::{Bool32, Usize32};

use crate::context::DecodingConnection;
use crate::ids;
use crate::model::skeleton::{Dazzle, DazzleDisplay, Proxy};
use crate::visibility::{Hidden32, Visibility};

/// Connections found in the ALO file.
pub(crate) struct Connections {
    pub(crate) objects: Vec<ObjectConnection>,
    pub(crate) proxies: Vec<ProxyConnection>,
    pub(crate) dazzles: Vec<DazzleConnection>,
}

impl FormatDescription for Connections {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the object, proxy, and dazzle connections"
        } else {
            "Connections"
        })
    }
}

impl<'b> FromCursor<'b> for Connections {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        use crate::context::ConnectionKind::*;

        let ConnectionCount { object_count, proxy_count, dazzle_count } =
            cursor.take_chunk_data(ids::CONNECTION_COUNT)?;
        let mut objects = cautious_vec(object_count);
        for idx in 0..object_count {
            let conn = cursor
                .take_chunk_data_ctx(DecodingConnection(Object, idx), ids::CONNECTION_OBJECT)?;
            objects.push(conn);
        }

        let mut proxies = cautious_vec(proxy_count);
        for idx in 0..proxy_count {
            let proxy = cursor
                .take_chunk_data_ctx(DecodingConnection(Proxy, idx), ids::CONNECTION_PROXY)?;
            proxies.push(proxy);
        }

        let dazzle_count = dazzle_count.unwrap_or(0);
        let mut dazzles = cautious_vec(dazzle_count);
        for idx in 0..dazzle_count {
            let dazzle = cursor
                .take_chunk_data_ctx(DecodingConnection(Dazzle, idx), ids::CONNECTION_DAZZLE)?;
            dazzles.push(dazzle);
        }

        Ok(Self { objects, proxies, dazzles })
    }
}

mini_chunk_map! {
    struct ConnectionCount("the number of connections of each type") {
        object_count: required(ids::CONNECTION_COUNT_OBJECT) usize as Usize32,
        proxy_count: required(ids::CONNECTION_COUNT_PROXY) usize as Usize32,
        dazzle_count: optional(ids::CONNECTION_COUNT_DAZZLE) usize as Usize32,
    }

    /// An object connection; attaches the object at index `object` to bone at index `bone`.
    pub(crate) struct ObjectConnection("a connection between an object and a bone") {
        pub(crate) object: required(ids::CONNECTION_OBJECT_OBJ) usize as Usize32,
        pub(crate) bone: required(ids::CONNECTION_OBJECT_BONE) usize as Usize32,
    }

    /// A proxy connection.
    ///
    /// Note that `visibility` (`0x07`, stored on disk as a hidden flag) and
    /// `alt_decrease_stay_hidden` (`0x08`) are omitted in older Empire at War models even though
    /// the format specification doesn't explicitly mark them optional; when absent, `visibility`
    /// defaults to [`Visibility::Visible`] and `alt_decrease_stay_hidden` defaults to `false`.
    pub(crate) struct ProxyConnection("a proxy to connect to a bone") {
        pub(crate) name: required(ids::CONNECTION_PROXY_NAME) String,
        pub(crate) bone: required(ids::CONNECTION_PROXY_BONE) usize as Usize32,
        pub(crate) visibility: optional(ids::CONNECTION_PROXY_HIDDEN) Visibility as Hidden32,
        /// When the Alt level of a model is reduced, don't show this proxy. Only show it when the alt
        /// level is reached by increasing alt level.
        pub(crate) alt_decrease_stay_hidden: optional(ids::CONNECTION_PROXY_ADSH) bool as Bool32,
    }

    /// A dazzle connection.
    pub(crate) struct DazzleConnection("a dazzle to connect to a bone") {
        pub(crate) color: required(ids::CONNECTION_DAZZLE_COLOR) [f32; 3],
        pub(crate) position: required(ids::CONNECTION_DAZZLE_POSITION) Vec3,
        pub(crate) radius: required(ids::CONNECTION_DAZZLE_RADIUS) f32,
        pub(crate) tile_x: required(ids::CONNECTION_DAZZLE_TILE_X) u32,
        pub(crate) tile_y: required(ids::CONNECTION_DAZZLE_TILE_Y) u32,
        pub(crate) texture: required(ids::CONNECTION_DAZZLE_TEXTURE) PathBuf,
        pub(crate) num_tiles: required(ids::CONNECTION_DAZZLE_NUM_TILES) u32,
        pub(crate) frequency: required(ids::CONNECTION_DAZZLE_FREQUENCY) f32,
        pub(crate) phase: required(ids::CONNECTION_DAZZLE_PHASE) f32,
        pub(crate) night_only: required(ids::CONNECTION_DAZZLE_NIGHT_ONLY) bool as Bool32,
        pub(crate) bone: required(ids::CONNECTION_DAZZLE_BONE) usize as Usize32,
        pub(crate) name: required(ids::CONNECTION_DAZZLE_NAME) String,
        pub(crate) visibility: required(ids::CONNECTION_DAZZLE_HIDDEN) Visibility as Hidden32,
        pub(crate) bias: optional(ids::CONNECTION_DAZZLE_BIAS) f32,
    }
}

impl From<ProxyConnection> for Proxy {
    fn from(
        ProxyConnection {
            name,
            visibility,
            alt_decrease_stay_hidden,
            ..
        }: ProxyConnection,
    ) -> Self {
        Self {
            name,
            visibility: visibility.unwrap_or(Visibility::Visible),
            alt_decrease_stay_hidden: alt_decrease_stay_hidden.unwrap_or(false),
        }
    }
}

impl From<DazzleConnection> for Dazzle {
    fn from(
        DazzleConnection {
            color,
            position,
            radius,
            tile_x,
            tile_y,
            texture,
            num_tiles,
            frequency,
            phase,
            night_only,
            name,
            visibility,
            bias,
            ..
        }: DazzleConnection,
    ) -> Self {
        let display = if frequency == 0.0 {
            DazzleDisplay::Steady
        } else {
            DazzleDisplay::Sinusoidal {
                frequency,
                phase,
                bias: bias.unwrap_or(1.0),
            }
        };
        Self {
            name,
            position,
            radius,
            color,
            texture,
            num_tiles,
            tile_idx: UVec2::new(tile_x, tile_y),
            display,
            night_only,
            visibility,
        }
    }
}
