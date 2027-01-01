use std::fmt::{Display, Formatter, Result};

/// A message which says whether an object is a mesh or a light.
#[derive(Debug, Copy, Clone)]
pub(crate) enum ObjectKind {
    Mesh,
    Light,
}

impl Display for ObjectKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        f.write_str(match *self {
            Self::Mesh => "a mesh",
            Self::Light => "a light",
        })
    }
}

/// Context message for decoding the nth mesh or light in the file.
#[derive(Debug)]
pub(crate) struct DecodingObject {
    /// Index of the object being decoded.
    pub idx: usize,
    /// Which kind of object is being decoded.
    pub kind: ObjectKind,
}

impl Display for DecodingObject {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while decoding object {} ({})", self.idx, self.kind)
    }
}

/// Create context for decoding the nth object as a mesh.
pub(crate) fn decoding_mesh(idx: usize) -> DecodingObject {
    DecodingObject { idx, kind: ObjectKind::Mesh }
}

/// Create context for decoding the nth object as a light.
pub(crate) fn decoding_light(idx: usize) -> DecodingObject {
    DecodingObject { idx, kind: ObjectKind::Light }
}

/// Context message for validating the nth submesh in some parent mesh.
#[derive(Debug)]
pub(crate) struct ValidatingSubmesh(
    /// Index of the submesh being validated.
    pub usize,
);

impl Display for ValidatingSubmesh {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while validating submesh {}", self.0)
    }
}

/// Context message for validating the bone indices on a particular vertex.
#[derive(Debug)]
pub(crate) struct ValidatingVertexBoneIdx(
    /// Index of the vertex being validated.
    pub usize,
);

impl Display for ValidatingVertexBoneIdx {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while validating bone indices for vertex {}", self.0)
    }
}

/// Context message for validating a connection at the specified index.
#[derive(Debug)]
pub(crate) struct ValidatingConnection {
    /// Which kind of connection is being validated.
    kind: ConnectionKind,
    /// Index of the connection being validated.
    idx: usize,
}

impl Display for ValidatingConnection {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while validating {} connection {}", self.kind, self.idx)
    }
}

/// Create context for validating the nth object connection.
pub(crate) fn validating_object_connection(idx: usize) -> ValidatingConnection {
    ValidatingConnection { kind: ConnectionKind::Object, idx }
}

/// Create context for validating the nth proxy connection.
pub(crate) fn validating_proxy_connection(idx: usize) -> ValidatingConnection {
    ValidatingConnection { kind: ConnectionKind::Proxy, idx }
}

/// Create context for validating the nth dazzle connection.
pub(crate) fn validating_dazzle_connection(idx: usize) -> ValidatingConnection {
    ValidatingConnection { kind: ConnectionKind::Dazzle, idx }
}

/// Context message saying the bone index being decoded.
#[derive(Debug)]
pub(crate) struct DecodingBone(
    /// Index of the bone being decoded.
    pub usize,
);

impl Display for DecodingBone {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while decoding bone {}", self.0)
    }
}

/// Context message saying the submesh index being decoded.
#[derive(Debug)]
pub(crate) struct DecodingSubmesh(
    /// Index of the submesh being decoded.
    pub usize,
);

impl Display for DecodingSubmesh {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while decoding submesh {}", self.0)
    }
}

/// Context message saying the shader param index being decoded.
#[derive(Debug)]
pub(crate) struct DecodingShaderParam(
    /// Index of the shader param being decoded.
    pub usize,
);

impl Display for DecodingShaderParam {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while decoding shader param {}", self.0)
    }
}

/// Context message saying the primitive index being decoded.
#[derive(Debug)]
pub(crate) struct DecodingPrimitive(
    /// Index of the primitive being decoded.
    pub usize,
);

impl Display for DecodingPrimitive {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while decoding primitive {}", self.0)
    }
}

/// Context message saying the vertex index being decoded.
#[derive(Debug)]
pub(crate) struct DecodingVertex(
    /// Index of the vertex being decoded.
    pub usize,
);

impl Display for DecodingVertex {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while decoding vertex {}", self.0)
    }
}

#[derive(Debug, Copy, Clone)]
pub(crate) enum ConnectionKind {
    Object,
    Proxy,
    Dazzle,
}

impl Display for ConnectionKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        f.write_str(match self {
            Self::Object => "object",
            Self::Proxy => "proxy",
            Self::Dazzle => "dazzle",
        })
    }
}

/// Context message saying the connection index being decoded.
#[derive(Debug)]
pub(crate) struct DecodingConnection(
    pub ConnectionKind,
    /// Index of the connection being decoded.
    pub usize,
);

impl Display for DecodingConnection {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while decoding {} connection {}", self.0, self.1)
    }
}

/// Context message for validating connections on the nth particle emitter.
#[derive(Debug)]
pub(crate) struct ValidatingEmitter(
    /// Index of the emitter being validated.
    pub usize,
);

impl Display for ValidatingEmitter {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while validating emitter {}", self.0)
    }
}

/// Context message saying the bone animation index being decoded.
#[derive(Debug)]
pub(crate) struct DecodingBoneAnimation(
    /// Index of the bone animation being decoded.
    pub usize,
);

impl Display for DecodingBoneAnimation {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while decoding bone animation {}", self.0)
    }
}

/// Context message for validating packed track indices on the nth bone animation.
#[derive(Debug)]
pub(crate) struct ValidatingBoneAnimation(
    /// Index of the bone animation being validated.
    pub usize,
);

impl Display for ValidatingBoneAnimation {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "while validating bone animation {}", self.0)
    }
}
