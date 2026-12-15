//! Measurements: bounding box, volume, surface area and topology checks.

use crate::cleanup::Welder;
use crate::mesh::{Mesh, Vec3};
use crate::vecmath::{add, cross, dot, length, normalized, scale, sub};
use std::collections::HashMap;

/// Axis-aligned bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    /// Extent along each axis.
    pub fn size(&self) -> Vec3 {
        sub(self.max, self.min)
    }

    /// Midpoint of the box.
    pub fn center(&self) -> Vec3 {
        scale(add(self.min, self.max), 0.5)
    }
}

/// Bounding box of all vertices, or `None` for a mesh without vertices.
pub fn bounds(mesh: &Mesh) -> Option<Bounds> {
    let first = *mesh.positions.first()?;
    let start = Bounds { min: first, max: first };
    Some(mesh.positions.iter().fold(start, |mut b, p| {
        for (i, &c) in p.iter().enumerate() {
            b.min[i] = b.min[i].min(c);
            b.max[i] = b.max[i].max(c);
        }
        b
    }))
}

/// Enclosed volume, summed from signed tetrahedra between each triangle and
/// the origin (divergence theorem). Only meaningful for closed meshes;
/// inside-out meshes give a negative value.
pub fn volume(mesh: &Mesh) -> f64 {
    let signed = |i| {
        let [a, b, c] = mesh.triangle(i);
        dot(a, cross(b, c))
    };
    (0..mesh.triangle_count()).map(signed).sum::<f64>() / 6.0
}

/// Total area of all triangles.
pub fn surface_area(mesh: &Mesh) -> f64 {
    let area = |i| {
        let [a, b, c] = mesh.triangle(i);
        length(cross(sub(b, a), sub(c, a))) / 2.0
    };
    (0..mesh.triangle_count()).map(area).sum()
}

/// Unit normal of a triangle (counter-clockwise corners), or zero when the
/// triangle has no area.
pub fn face_normal(tri: &[Vec3; 3]) -> Vec3 {
    normalized(cross(sub(tri[1], tri[0]), sub(tri[2], tri[0])))
}

/// Connectivity summary of a mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Topology {
    /// Edges used by exactly one triangle.
    pub boundary_edges: usize,
    /// Edges used by more than two triangles.
    pub non_manifold_edges: usize,
    /// True when the mesh is non-empty and every edge joins two triangles.
    pub watertight: bool,
    /// Number of pieces connected through shared vertices.
    pub components: usize,
}

/// Counts edge uses and connected components. Vertices at exactly the same
/// position count as one, so unindexed triangle soup is analysed correctly;
/// triangles with two identical corners are ignored.
pub fn topology(mesh: &Mesh) -> Topology {
    let mut welder = Welder::new(0.0);
    let ids: Vec<u32> = mesh.positions.iter().map(|&p| welder.id(p)).collect();
    let mut parent: Vec<u32> = (0..welder.points.len() as u32).collect();
    let mut used = vec![false; parent.len()];
    let mut edge_uses: HashMap<(u32, u32), usize> = HashMap::new();
    for t in &mesh.triangles {
        let t = t.map(|i| ids[i as usize]);
        if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
            continue;
        }
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *edge_uses.entry((a.min(b), a.max(b))).or_default() += 1;
            used[a as usize] = true;
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            parent[ra as usize] = rb;
        }
    }
    let boundary_edges = edge_uses.values().filter(|&&n| n == 1).count();
    let non_manifold_edges = edge_uses.values().filter(|&&n| n > 2).count();
    let is_root = |v: &u32| used[*v as usize] && parent[*v as usize] == *v;
    Topology {
        boundary_edges,
        non_manifold_edges,
        watertight: !edge_uses.is_empty() && boundary_edges + non_manifold_edges == 0,
        components: (0..parent.len() as u32).filter(is_root).count(),
    }
}

/// Union-find root lookup with path halving.
fn find(parent: &mut [u32], mut v: u32) -> u32 {
    while parent[v as usize] != v {
        parent[v as usize] = parent[parent[v as usize] as usize];
        v = parent[v as usize];
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::cuboid;

    #[test]
    fn cuboid_measurements() {
        let m = cuboid(2.0, 3.0, 4.0);
        assert!((volume(&m) - 24.0).abs() < 1e-12);
        assert!((surface_area(&m) - 52.0).abs() < 1e-12);
        let b = bounds(&m).unwrap();
        assert_eq!(b.size(), [2.0, 3.0, 4.0]);
        assert_eq!(b.center(), [0.0; 3]);
        assert!(bounds(&Mesh::new()).is_none());
    }

    #[test]
    fn topology_counts_components_and_open_edges() {
        let mut two = cuboid(1.0, 1.0, 1.0);
        two.append(&cuboid(1.0, 1.0, 1.0).translated([5.0, 0.0, 0.0]));
        let t = topology(&two);
        assert!(t.watertight);
        assert_eq!(t.components, 2);

        let mut open = cuboid(1.0, 1.0, 1.0);
        open.triangles.pop();
        let t = topology(&open);
        assert_eq!((t.boundary_edges, t.watertight, t.components), (3, false, 1));
        assert!(!topology(&Mesh::new()).watertight);
    }

    #[test]
    fn face_normal_is_unit_or_zero() {
        let n = face_normal(&[[0.0; 3], [2.0, 0.0, 0.0], [0.0, 3.0, 0.0]]);
        assert_eq!(n, [0.0, 0.0, 1.0]);
        assert_eq!(face_normal(&[[1.0; 3], [1.0; 3], [2.0; 3]]), [0.0; 3]);
    }
}
