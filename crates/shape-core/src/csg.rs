//! Boolean operations on closed meshes.
//!
//! Each operand is turned into a binary space partition whose leaves are
//! either solid or empty. The polygons of the other operand are pushed
//! through that tree, cut where they cross its planes and sorted into an
//! inside and an outside set; a boolean is then a choice of which sets to
//! keep. Pieces that end up on the same side are merged back into the
//! polygon they came from, so only faces that really cross the other solid
//! are cut. The kept polygons are triangulated, welded and cleared of
//! T-junctions (see [`crate::cleanup`]), which makes typical results watertight.
//!
//! Operands must be closed, outward-facing meshes. An empty operand acts as
//! empty space.

use crate::analysis::bounds;
use crate::cleanup::fix_t_junctions;
use crate::mesh::{Mesh, Vec3};
use crate::vecmath::{add, cross, dot, length, scale, sub};

/// Plane tolerance relative to the size of the model.
const RELATIVE_EPSILON: f64 = 1e-7;
/// Weld and T-junction tolerances as multiples of the plane tolerance. The
/// tight first pass joins the exact matches; only what is still open is
/// then matched more loosely, which keeps nearby vertices from being
/// attached to the wrong edge.
const CLEANUP_STEPS: [f64; 3] = [0.01, 1.0, 10.0];
/// Child marker: empty space in front of a plane.
const OUTSIDE: i32 = -1;
/// Child marker: solid material behind a plane.
const INSIDE: i32 = -2;

/// The plane `dot(n, p) == w` with unit normal `n`; front is where `n` points.
#[derive(Clone, Copy)]
struct Plane {
    n: Vec3,
    w: f64,
}

/// A convex polygon with the plane of the face it was cut from.
#[derive(Clone)]
struct Polygon {
    points: Vec<Vec3>,
    plane: Plane,
}

/// Where a polygon lies relative to a plane.
enum Cut {
    Front,
    Back,
    Coplanar,
    /// Front and back piece of a polygon that crosses the plane.
    Split(Polygon, Polygon),
}

fn cut(polygon: &Polygon, plane: &Plane, eps: f64) -> Cut {
    let dist: Vec<f64> = polygon.points.iter().map(|&p| dot(plane.n, p) - plane.w).collect();
    let has_front = dist.iter().any(|&d| d > eps);
    let has_back = dist.iter().any(|&d| d < -eps);
    match (has_front, has_back) {
        (false, false) => return Cut::Coplanar,
        (true, false) => return Cut::Front,
        (false, true) => return Cut::Back,
        (true, true) => {}
    }
    let (mut front, mut back) = (Vec::new(), Vec::new());
    for i in 0..dist.len() {
        let j = (i + 1) % dist.len();
        let (p, q, dp, dq) = (polygon.points[i], polygon.points[j], dist[i], dist[j]);
        if dp >= -eps {
            front.push(p);
        }
        if dp <= eps {
            back.push(p);
        }
        if (dp > eps && dq < -eps) || (dp < -eps && dq > eps) {
            // Interpolate from the lexicographically smaller end so the two
            // faces sharing this edge compute bit-identical crossing points.
            let (p, q, dp, dq) = if p < q { (p, q, dp, dq) } else { (q, p, dq, dp) };
            let crossing = add(p, scale(sub(q, p), dp / (dp - dq)));
            front.push(crossing);
            back.push(crossing);
        }
    }
    let piece = |points| Polygon { points, plane: polygon.plane };
    Cut::Split(piece(front), piece(back))
}

struct Node {
    plane: Plane,
    front: i32,
    back: i32,
}

/// Solid-leaf partition of one operand, stored as a flat node list.
struct Tree {
    nodes: Vec<Node>,
    min: Vec3,
    max: Vec3,
    eps: f64,
}

impl Tree {
    /// Builds the tree with an explicit work list, so deep trees (convex
    /// solids produce one level per face) cannot overflow the stack.
    fn build(polygons: Vec<Polygon>, eps: f64) -> Tree {
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in polygons.iter().flat_map(|polygon| &polygon.points) {
            for i in 0..3 {
                min[i] = min[i].min(p[i] - eps);
                max[i] = max[i].max(p[i] + eps);
            }
        }
        let mut nodes: Vec<Node> = Vec::new();
        // Each entry: polygons of a subspace, the parent node and its side.
        let mut work = vec![(polygons, None)];
        while let Some((list, parent)) = work.pop() {
            let Some(plane) = list.first().map(|polygon| polygon.plane) else {
                continue;
            };
            let id = nodes.len();
            match parent {
                Some((node, true)) => nodes[node as usize].back = id as i32,
                Some((node, false)) => nodes[node as usize].front = id as i32,
                None => {}
            }
            let (mut front, mut back) = (Vec::new(), Vec::new());
            for polygon in list.into_iter().skip(1) {
                match cut(&polygon, &plane, eps) {
                    Cut::Front => front.push(polygon),
                    Cut::Back => back.push(polygon),
                    Cut::Coplanar => {}
                    Cut::Split(f, b) => {
                        front.push(f);
                        back.push(b);
                    }
                }
            }
            nodes.push(Node { plane, front: OUTSIDE, back: INSIDE });
            work.push((front, Some((id as i32, false))));
            work.push((back, Some((id as i32, true))));
        }
        Tree { nodes, min, max, eps }
    }

    /// Sorts polygons into those outside and those inside the solid.
    /// `coplanar_back` says whether a polygon lying on a face of the solid
    /// counts as inside, for (same, opposite) facing directions.
    fn sort(&self, polygons: Vec<Polygon>, coplanar_back: (bool, bool)) -> (Vec<Polygon>, Vec<Polygon>) {
        let (mut outside, mut inside) = (Vec::new(), Vec::new());
        for polygon in polygons {
            let apart = |i: usize| {
                polygon.points.iter().all(|p| p[i] < self.min[i]) || polygon.points.iter().all(|p| p[i] > self.max[i])
            };
            if self.nodes.is_empty() || (0..3).any(apart) {
                outside.push(polygon);
            } else {
                self.classify(0, polygon, coplanar_back, &mut outside, &mut inside);
            }
        }
        (outside, inside)
    }

    /// Walks one polygon down the tree. Recursion only happens where the
    /// polygon is actually cut; if both pieces land on the same side the
    /// cut is undone.
    fn classify(
        &self,
        mut node: i32,
        polygon: Polygon,
        coplanar_back: (bool, bool),
        outside: &mut Vec<Polygon>,
        inside: &mut Vec<Polygon>,
    ) {
        loop {
            if node < 0 {
                let side = if node == INSIDE { inside } else { outside };
                return side.push(polygon);
            }
            let current = &self.nodes[node as usize];
            node = match cut(&polygon, &current.plane, self.eps) {
                Cut::Front => current.front,
                Cut::Back => current.back,
                Cut::Coplanar => {
                    let same = dot(polygon.plane.n, current.plane.n) > 0.0;
                    let to_back = if same { coplanar_back.0 } else { coplanar_back.1 };
                    if to_back {
                        current.back
                    } else {
                        current.front
                    }
                }
                Cut::Split(front, back) => {
                    let (outside_before, inside_before) = (outside.len(), inside.len());
                    self.classify(current.front, front, coplanar_back, outside, inside);
                    self.classify(current.back, back, coplanar_back, outside, inside);
                    if inside.len() == inside_before {
                        outside.truncate(outside_before);
                        outside.push(polygon);
                    } else if outside.len() == outside_before {
                        inside.truncate(inside_before);
                        inside.push(polygon);
                    }
                    return;
                }
            };
        }
    }
}

/// One polygon per triangle with usable area.
fn polygons(mesh: &Mesh, eps: f64) -> Vec<Polygon> {
    let mut list = Vec::with_capacity(mesh.triangle_count());
    for i in 0..mesh.triangle_count() {
        let [a, b, c] = mesh.triangle(i);
        let normal = cross(sub(b, a), sub(c, a));
        let len = length(normal);
        if len > eps * eps {
            let n = scale(normal, 1.0 / len);
            list.push(Polygon { points: vec![a, b, c], plane: Plane { n, w: dot(n, a) } });
        }
    }
    list
}

/// Fan-triangulates convex polygons into `mesh`, optionally reversed.
fn emit(mesh: &mut Mesh, polygons: &[Polygon], flip: bool) {
    for polygon in polygons {
        let base = mesh.positions.len() as u32;
        mesh.positions.extend_from_slice(&polygon.points);
        for i in 1..polygon.points.len() as u32 - 1 {
            let (b, c) = if flip { (i + 1, i) } else { (i, i + 1) };
            mesh.triangles.push([base, base + b, base + c]);
        }
    }
}

/// Keeps the part of `a` that is inside or outside `b` and vice versa. The
/// part of `b` kept inside `a` while `a` is kept outside is the wall of a
/// cut, so it is turned to face the removed material.
fn boolean(a: &Mesh, b: &Mesh, keep_a_inside: bool, keep_b_inside: bool) -> Mesh {
    let extent = |m: &Mesh| bounds(m).map_or(0.0, |b| b.size().into_iter().fold(0.0, f64::max));
    let eps = RELATIVE_EPSILON * extent(a).max(extent(b));
    let (polys_a, polys_b) = (polygons(a, eps), polygons(b, eps));
    let (tree_a, tree_b) = (Tree::build(polys_a.clone(), eps), Tree::build(polys_b.clone(), eps));
    // Where faces of both solids coincide, exactly one copy must survive
    // when it bounds the result and none otherwise: `a` decides, and the
    // copy from `b` is always discarded.
    let union = !keep_a_inside && !keep_b_inside;
    let (a_outside, a_inside) = tree_b.sort(polys_a, (!union, union));
    let (b_outside, b_inside) = tree_a.sort(polys_b, (union, union));
    let mut result = Mesh::new();
    emit(&mut result, if keep_a_inside { &a_inside } else { &a_outside }, false);
    emit(&mut result, if keep_b_inside { &b_inside } else { &b_outside }, keep_b_inside && !keep_a_inside);
    CLEANUP_STEPS.iter().fold(result, |mesh, step| fix_t_junctions(&mesh, step * eps))
}

/// Everything that is in `a` or in `b`.
pub fn union(a: &Mesh, b: &Mesh) -> Mesh {
    boolean(a, b, false, false)
}

/// Everything that is in `a` but not in `b`.
pub fn difference(a: &Mesh, b: &Mesh) -> Mesh {
    boolean(a, b, false, true)
}

/// Everything that is in both `a` and `b`.
pub fn intersection(a: &Mesh, b: &Mesh) -> Mesh {
    boolean(a, b, true, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{topology, volume};
    use crate::primitives::{cuboid, cylinder, sphere, torus};
    use std::f64::consts::PI;

    /// Asserts a closed result whose volume is within `tolerance` (relative).
    fn assert_solid(name: &str, mesh: &Mesh, expected: f64, tolerance: f64) {
        let t = topology(mesh);
        assert!(t.watertight, "{name}: {t:?}");
        let v = volume(mesh);
        assert!((v - expected).abs() <= tolerance * expected, "{name}: volume {v}, expected {expected}");
    }

    #[test]
    fn box_minus_cylinder_through_hole() {
        let block = cuboid(20.0, 20.0, 10.0);
        let expected = 4000.0 - PI * 16.0 * 10.0;
        let drilled = difference(&block, &cylinder(4.0, 30.0, 32));
        assert_solid("long drill", &drilled, expected, 0.03);
        assert_eq!(topology(&drilled).components, 1);
        // Drill exactly as tall as the block: its caps lie on the faces.
        assert_solid("flush drill", &difference(&block, &cylinder(4.0, 10.0, 32)), expected, 0.03);
    }

    #[test]
    fn overlapping_boxes() {
        let a = cuboid(2.0, 2.0, 2.0);
        let b = a.translated([1.0, 1.0, 1.0]);
        assert_solid("union", &union(&a, &b), 15.0, 1e-9);
        assert_solid("difference", &difference(&a, &b), 7.0, 1e-9);
        assert_solid("intersection", &intersection(&a, &b), 1.0, 1e-9);
        // Shifted along one axis only, so four side faces are coplanar.
        let c = a.translated([1.0, 0.0, 0.0]);
        assert_solid("coplanar union", &union(&a, &c), 12.0, 1e-9);
        assert_solid("coplanar difference", &difference(&a, &c), 4.0, 1e-9);
        assert_solid("coplanar intersection", &intersection(&a, &c), 4.0, 1e-9);
    }

    #[test]
    fn boxes_sharing_a_face_fuse() {
        let a = cuboid(2.0, 2.0, 2.0);
        let b = a.translated([2.0, 0.0, 0.0]);
        let fused = union(&a, &b);
        assert_solid("fused", &fused, 16.0, 1e-9);
        assert_eq!(topology(&fused).components, 1);
        assert_solid("untouched", &difference(&a, &b), 8.0, 1e-9);
        assert!(intersection(&a, &b).is_empty());
    }

    #[test]
    fn sphere_intersection_box() {
        let ball = sphere(1.0, 32, 16);
        // The box cuts the sphere into a slab between z = -0.5 and 0.5.
        let slab = intersection(&ball, &cuboid(4.0, 4.0, 1.0));
        assert_solid("slab", &slab, PI * (1.0 - 0.25 / 3.0), 0.03);
        // A box far inside the sphere is returned whole, and vice versa.
        assert_solid("inner box", &intersection(&ball, &cuboid(0.5, 0.5, 0.5)), 0.125, 1e-9);
        let corner = intersection(&ball, &cuboid(2.0, 2.0, 2.0).translated([1.0, 1.0, 1.0]));
        assert_solid("octant", &corner, PI / 6.0, 0.03);
    }

    #[test]
    fn plate_with_four_holes() {
        let mut plate = cuboid(40.0, 30.0, 4.0);
        let drill = cylinder(3.0, 10.0, 24);
        for (x, y) in [(-12.0, -8.0), (12.0, -8.0), (12.0, 8.0), (-12.0, 8.0)] {
            plate = difference(&plate, &drill.translated([x, y, 0.0]));
            assert!(topology(&plate).watertight);
        }
        assert_solid("plate", &plate, 4800.0 - 4.0 * PI * 9.0 * 4.0, 0.03);
        assert_eq!(topology(&plate).components, 1);
    }

    #[test]
    fn curved_solids_combine() {
        let ball = sphere(1.0, 24, 12);
        let both = union(&ball, &ball.translated([1.0, 0.3, 0.2]));
        assert!(topology(&both).watertight);
        let ring = torus(2.0, 0.5, 24, 12);
        let notched = difference(&ring, &cuboid(2.0, 2.0, 2.0).translated([2.0, 0.0, 0.0]));
        assert!(topology(&notched).watertight);
        assert!(volume(&notched) < volume(&ring));
        // A slab through a finer torus leaves two arcs with thin cap slivers.
        let arcs = intersection(&torus(10.0, 3.0, 64, 32), &cuboid(30.0, 8.0, 30.0));
        let t = topology(&arcs);
        assert!(t.watertight && t.components == 2, "{t:?}");
    }

    #[test]
    fn empty_operands() {
        let a = cuboid(1.0, 2.0, 3.0);
        let empty = Mesh::new();
        assert_solid("a - empty", &difference(&a, &empty), 6.0, 1e-12);
        assert_solid("a + empty", &union(&a, &empty), 6.0, 1e-12);
        assert_solid("empty + a", &union(&empty, &a), 6.0, 1e-12);
        assert!(intersection(&a, &empty).is_empty());
        assert!(difference(&empty, &a).is_empty());
        assert!(union(&empty, &empty).is_empty());
    }
}
