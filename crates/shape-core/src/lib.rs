//! Geometry kernel for Atomesus Shape.
//!
//! Everything works on indexed triangle meshes ([`Mesh`]) in model units with
//! Z up: primitive constructors, rigid and affine transforms, boolean
//! operations, measurements, mesh repair and file formats.

pub mod analysis;
pub mod cleanup;
pub mod csg;
pub mod io;
pub mod mesh;
pub mod primitives;
pub mod transform;
mod vecmath;

pub use analysis::*;
pub use cleanup::*;
pub use csg::*;
pub use io::*;
pub use mesh::*;
pub use primitives::*;
