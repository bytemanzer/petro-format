use std::fmt;

use petro_chunked::chunk::Chunk;
use petro_chunked::cursor::{Cursor, FromCursor};
use petro_chunked::error::message::{FormatDescription, named_chunk};
use petro_chunked::error::{ChunkError, RequireExt};
use petro_chunked::minichunk::MiniChunk;
use petro_chunked::wireformat::{Bool32, Usize32};
use petro_chunked::{named_mini_chunk_id, one_of};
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
        if dazzle_count > 0 {
            warn!("Dazzles are not implemented and will be skipped");
        }
        for idx in 0..dazzle_count {
            let chunk: Chunk = cursor.take_ctx(DecodingConnection(Dazzle, idx))?;
            if chunk.id() != ids::CONNECTION_DAZZLE {
                return Err(chunk.expected(named_chunk(ids::CONNECTION_DAZZLE, "Dazzle")));
            }
        }

        Ok(Self { objects, proxies })
    }
}

struct ConnectionCount {
    object_count: usize,
    proxy_count: usize,
    dazzle_count: usize,
}

impl FormatDescription for ConnectionCount {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "the counts for number of object, proxy, and dazzle connections"
        } else {
            "ConnectionCount"
        })
    }
}

impl<'b> FromCursor<'b> for ConnectionCount {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        named_mini_chunk_id!(ObjectCount = ids::CONNECTION_COUNT_OBJECT);
        named_mini_chunk_id!(ProxyCount = ids::CONNECTION_COUNT_PROXY);
        named_mini_chunk_id!(DazzleCount = ids::CONNECTION_COUNT_DAZZLE);
        let mut object_count = None::<Usize32>;
        let mut proxy_count = None::<Usize32>;
        let mut dazzle_count = None::<Usize32>;
        while !cursor.is_empty() {
            let chunk: MiniChunk = cursor.take()?;
            match chunk.id() {
                ObjectCount::ID => chunk.collect_named(ObjectCount, &mut object_count)?,
                ProxyCount::ID => chunk.collect_named(ProxyCount, &mut proxy_count)?,
                DazzleCount::ID => chunk.collect_named(DazzleCount, &mut dazzle_count)?,
                _ => return Err(chunk.expected(one_of![ObjectCount, ProxyCount, DazzleCount])),
            }
        }
        Ok(Self {
            object_count: object_count.require(ObjectCount, cursor.pos())?.0,
            proxy_count: proxy_count.require(ProxyCount, cursor.pos())?.0,
            dazzle_count: dazzle_count.unwrap_or_default().0,
        })
    }
}

/// An object connection.
pub(crate) struct ObjectConnection {
    pub(crate) object: usize,
    pub(crate) bone: usize,
}

impl FormatDescription for ObjectConnection {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a connection between an object and a bone"
        } else {
            "ObjectConnection"
        })
    }
}

impl<'b> FromCursor<'b> for ObjectConnection {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        named_mini_chunk_id!(ObjectIdx = ids::CONNECTION_OBJECT_OBJ);
        named_mini_chunk_id!(BoneIdx = ids::CONNECTION_OBJECT_BONE);
        let mut object = None::<Usize32>;
        let mut bone = None::<Usize32>;
        while !cursor.is_empty() {
            let chunk: MiniChunk = cursor.take()?;
            match chunk.id() {
                ObjectIdx::ID => chunk.collect_named(ObjectIdx, &mut object)?,
                BoneIdx::ID => chunk.collect_named(BoneIdx, &mut bone)?,
                _ => return Err(chunk.expected(one_of![ObjectIdx, BoneIdx])),
            }
        }
        Ok(Self {
            object: object.require(ObjectIdx, cursor.pos())?.0,
            bone: bone.require(BoneIdx, cursor.pos())?.0,
        })
    }
}

/// A proxy connection.
pub(crate) struct ProxyConnection {
    pub(crate) name: String,
    pub(crate) bone: usize,
    pub(crate) hidden: bool,
    /// When the Alt level of a model is reduced, don't show this proxy. Only show it when the alt
    /// level is reached by increasing alt level.
    pub(crate) alt_decrease_stay_hidden: bool,
}

impl FormatDescription for ProxyConnection {
    fn fmt(f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if f.alternate() {
            "a proxy to connect to a bone"
        } else {
            "ProxyConnection"
        })
    }
}

impl<'b> FromCursor<'b> for ProxyConnection {
    fn take_from(cursor: &mut Cursor<'b>) -> Result<Self, ChunkError> {
        named_mini_chunk_id!(ProxyName = ids::CONNECTION_PROXY_NAME);
        named_mini_chunk_id!(ProxyBone = ids::CONNECTION_PROXY_BONE);
        named_mini_chunk_id!(ProxyHidden = ids::CONNECTION_PROXY_HIDDEN);
        named_mini_chunk_id!(AltDecreaseStayHidden = ids::CONNECTION_PROXY_ADSH);
        let mut name = None;
        let mut bone = None::<Usize32>;
        let mut hidden = None::<Bool32>;
        let mut alt_decrease_stay_hidden = None::<Bool32>;
        while !cursor.is_empty() {
            let chunk: MiniChunk = cursor.take()?;
            match chunk.id() {
                ProxyName::ID => chunk.collect_named(ProxyName, &mut name)?,
                ProxyBone::ID => chunk.collect_named(ProxyBone, &mut bone)?,
                ProxyHidden::ID => chunk.collect_named(ProxyHidden, &mut hidden)?,
                AltDecreaseStayHidden::ID => {
                    chunk.collect_named(AltDecreaseStayHidden, &mut alt_decrease_stay_hidden)?
                }
                _ => {
                    return Err(chunk.expected(one_of![
                        ProxyName,
                        ProxyBone,
                        ProxyHidden,
                        AltDecreaseStayHidden
                    ]));
                }
            }
        }
        Ok(Self {
            name: name.require(ProxyName, cursor.pos())?,
            bone: bone.require(ProxyBone, cursor.pos())?.0,
            hidden: hidden.require(ProxyHidden, cursor.pos())?.0,
            alt_decrease_stay_hidden: alt_decrease_stay_hidden
                .require(AltDecreaseStayHidden, cursor.pos())?
                .0,
        })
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
