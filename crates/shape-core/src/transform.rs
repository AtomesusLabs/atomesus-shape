//! Transforms that return a modified copy of a mesh.

use crate::mesh::{Mesh, Vec3};
use crate::vecmath::{add, cross, dot, normalized, scale};

impl Mesh {
    /// Applies `f` to every vertex; `flip` reverses the winding, which is
    /// needed whenever `f` turns the mesh inside out.
    fn mapped(&self, f: impl Fn(Vec3) -> Vec3, flip: bool) -> Mesh {
        let wind = |t: &[u32; 3]| if flip { [t[0], t[2], t[1]] } else { *t };
        Mesh {
            positions: self.positions.iter().map(|&p| f(p)).collect(),
            triangles: self.triangles.iter().map(wind).collect(),
        }
    }

    /// Moves the mesh by `v`.
    pub fn translated(&self, v: Vec3) -> Mesh {
        self.mapped(|p| add(p, v), false)
    }

    /// Rotates the mesh by `deg` degrees about `axis` through the origin,
    /// counter-clockwise when looking against the axis. The axis does not
    /// have to be a unit vector; a zero axis leaves the mesh unchanged.
    pub fn rotated_deg(&self, axis: Vec3, deg: f64) -> Mesh {
        let k = normalized(axis);
        let (sin, cos) = deg.to_radians().sin_cos();
        self.mapped(
            |p| {
                let turned = add(scale(p, cos), scale(cross(k, p), sin));
                add(turned, scale(k, dot(k, p) * (1.0 - cos)))
            },
            false,
        )
    }

    /// Scales the mesh about the origin, per axis. Negative factors mirror;
    /// the winding is corrected so normals keep pointing outward.
    pub fn scaled(&self, s: Vec3) -> Mesh {
        let flip = s.iter().filter(|c| **c < 0.0).count() % 2 == 1;
        self.mapped(|p| [p[0] * s[0], p[1] * s[1], p[2] * s[2]], flip)
    }

    /// Mirrors the mesh across the plane through the origin perpendicular to
    /// `axis` (0 = X, 1 = Y, 2 = Z) and fixes the winding. Any other axis
    /// index returns an unchanged copy.
    pub fn mirrored(&self, axis: usize) -> Mesh {
        if axis > 2 {
            return self.clone();
        }
        let mut s = [1.0; 3];
        s[axis] = -1.0;
        self.scaled(s)
    }
}

#[cfg(test)]
mod tests {
    use crate::analysis::{bounds, volume};
    use crate::primitives::cuboid;

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9)
    }

    #[test]
    fn translate_and_scale_move_bounds() {
        let b = bounds(&cuboid(2.0, 2.0, 2.0).translated([5.0, 0.0, -1.0])).unwrap();
        assert!(close(b.center(), [5.0, 0.0, -1.0]));
        let b = bounds(&cuboid(2.0, 2.0, 2.0).scaled([1.0, 2.0, 3.0])).unwrap();
        assert!(close(b.size(), [2.0, 4.0, 6.0]));
    }

    #[test]
    fn rotation_turns_x_into_y() {
        let m = cuboid(4.0, 2.0, 1.0).rotated_deg([0.0, 0.0, 10.0], 90.0);
        assert!(close(bounds(&m).unwrap().size(), [2.0, 4.0, 1.0]));
        assert!((volume(&m) - 8.0).abs() < 1e-9);
    }

    #[test]
    fn mirroring_keeps_volume_positive() {
        let m = cuboid(1.0, 2.0, 3.0).translated([4.0, 0.0, 0.0]);
        let mirrored = m.mirrored(0);
        assert!(close(bounds(&mirrored).unwrap().center(), [-4.0, 0.0, 0.0]));
        assert!((volume(&mirrored) - 6.0).abs() < 1e-9);
        assert!((volume(&m.scaled([-1.0, -1.0, -1.0])) - 6.0).abs() < 1e-9);
        assert_eq!(m.mirrored(7), m);
    }
}
