use crate::context::ObjectKind;

use light::Light;
use mesh::Mesh;

pub mod light;
pub mod mesh;

/// An object defined in an ALO file.
#[derive(Debug, Clone)]
pub enum Object {
    /// Object is a mesh.
    Mesh(Mesh),
    /// Object is a light.
    Light(Light),
}

impl Object {
    /// Gets the [`ObjectKind`] of this object.
    pub(crate) fn kind(&self) -> ObjectKind {
        match self {
            Object::Mesh(_) => ObjectKind::Mesh,
            Object::Light(_) => ObjectKind::Light,
        }
    }

    /// Sets the index of the parent bone for this object.
    pub fn set_parent(&mut self, bone: usize) {
        match self {
            Object::Mesh(mesh) => mesh.parent_bone = bone,
            Object::Light(light) => light.parent_bone = bone,
        }
    }
}
