use std::fmt;

use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::ChunkError;
use petro_chunked::error::message::{FormatDescription, named_chunk};
use petro_chunked::mini_chunk_map;
use petro_chunked::wireformat::{Bool32, Usize32};
use tracing::warn;

use crate::context::DecodingConnection;
use crate::ids;
use crate::model::skeleton::Proxy;

/// Connections found in the ALO file.
pub(crate) struct Connections {
    pub(crate) objects: Vec<ObjectConnection>,
    pub(crate) proxies: Vec<ProxyConnection>,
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
        let mut objects = Vec::with_capacity(object_count);
        for idx in 0..object_count {
            let conn = cursor
                .take_chunk_data_ctx(DecodingConnection(Object, idx), ids::CONNECTION_OBJECT)?;
            objects.push(conn);
        }

        let mut proxies = Vec::with_capacity(proxy_count);
        for idx in 0..proxy_count {
            let proxy = cursor
                .take_chunk_data_ctx(DecodingConnection(Proxy, idx), ids::CONNECTION_PROXY)?;
            proxies.push(proxy);
        }

        if let Some(dazzle_count) = dazzle_count {
            warn!("Dazzles are not implemented and will be skipped");
            for idx in 0..dazzle_count {
                let chunk: Chunk = cursor.take_ctx(DecodingConnection(Dazzle, idx))?;
                if chunk.id() != ids::CONNECTION_DAZZLE {
                    return Err(chunk.expected(named_chunk(ids::CONNECTION_DAZZLE, "Dazzle")));
                }
            }
        }

        Ok(Self { objects, proxies })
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
    pub(crate) struct ProxyConnection("a proxy to connect to a bone") {
        pub(crate) name: required(ids::CONNECTION_PROXY_NAME) String,
        pub(crate) bone: required(ids::CONNECTION_PROXY_BONE) usize as Usize32,
        pub(crate) hidden: required(ids::CONNECTION_PROXY_HIDDEN) bool as Bool32,
        /// When the Alt level of a model is reduced, don't show this proxy. Only show it when the alt
        /// level is reached by increasing alt level.
        pub(crate) alt_decrease_stay_hidden: required(ids::CONNECTION_PROXY_ADSH) bool as Bool32,
    }
}

impl From<ProxyConnection> for Proxy {
    fn from(
        ProxyConnection {
            name, hidden, alt_decrease_stay_hidden, ..
        }: ProxyConnection,
    ) -> Self {
        Self { name, hidden, alt_decrease_stay_hidden }
    }
}
