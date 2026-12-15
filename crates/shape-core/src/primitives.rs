//! Closed primitive solids, centred on the origin with Z up.
//!
//! Constructors never panic. Segment counts below the minimum are raised to
//! it (3 around an axis, 2 rings for a sphere), and non-positive or
//! non-finite sizes yield an empty mesh.

use crate::mesh::{Mesh, Vec3};
use std::f64::consts::{PI, TAU};

/// True when every value is a usable, strictly positive size.
fn positive(sizes: &[f64]) -> bool {
    sizes.iter().all(|s| *s > 0.0 && s.is_finite())
}

/// Adds the quad `a b c d` (counter-clockwise from outside) as two triangles.
fn quad(mesh: &mut Mesh, a: u32, b: u32, c: u32, d: u32) {
    mesh.triangles.extend([[a, b, c], [a, c, d]]);
}

/// Appends `n` points of a circle of radius `r` at height `z`; returns the
/// index of the first one.
fn ring(mesh: &mut Mesh, n: u32, r: f64, z: f64) -> u32 {
    let start = mesh.positions.len() as u32;
    mesh.positions.extend((0..n).map(|i| {
        let (sin, cos) = (TAU * f64::from(i) / f64::from(n)).sin_cos();
        [r * cos, r * sin, z]
    }));
    start
}

/// Box with edge lengths `x`, `y`, `z`.
pub fn cuboid(x: f64, y: f64, z: f64) -> Mesh {
    let mut mesh = Mesh::new();
    if !positive(&[x, y, z]) {
        return mesh;
    }
    let half = |bit: u32, size: f64| if bit == 0 { -size / 2.0 } else { size / 2.0 };
    mesh.positions = (0..8u32).map(|i| [half(i & 1, x), half(i & 2, y), half(i & 4, z)]).collect();
    for [a, b, c, d] in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
        quad(&mut mesh, a, b, c, d);
    }
    mesh
}

/// Cylinder of radius `r` and height `h` along Z with `segments` sides.
pub fn cylinder(r: f64, h: f64, segments: u32) -> Mesh {
    cone(r, r, h, segments)
}

/// Cone or frustum along Z: radius `r_bottom` at `-h/2` and `r_top` at
/// `+h/2`. One radius may be zero (a pointed cone); negative radii, both
/// radii zero or a non-positive height give an empty mesh.
pub fn cone(r_bottom: f64, r_top: f64, h: f64, segments: u32) -> Mesh {
    let mut mesh = Mesh::new();
    let radii_ok = r_bottom >= 0.0 && r_top >= 0.0 && positive(&[r_bottom + r_top]);
    if !(radii_ok && positive(&[h])) {
        return mesh;
    }
    let n = segments.max(3);
    // Each end is a centre vertex plus, unless it is a point, a rim.
    let mut end = |r: f64, z: f64| {
        mesh.positions.push([0.0, 0.0, z]);
        let centre = mesh.positions.len() as u32 - 1;
        (centre, (r > 0.0).then(|| ring(&mut mesh, n, r, z)))
    };
    let (bottom_centre, bottom) = end(r_bottom, -h / 2.0);
    let (top_centre, top) = end(r_top, h / 2.0);
    for i in 0..n {
        let j = (i + 1) % n;
        match (bottom, top) {
            (Some(b), Some(t)) => quad(&mut mesh, b + i, b + j, t + j, t + i),
            (Some(b), None) => mesh.triangles.push([b + i, b + j, top_centre]),
            (None, Some(t)) => mesh.triangles.push([bottom_centre, t + j, t + i]),
            (None, None) => {}
        }
        if let Some(b) = bottom {
            mesh.triangles.push([bottom_centre, b + j, b + i]);
        }
        if let Some(t) = top {
            mesh.triangles.push([top_centre, t + i, t + j]);
        }
    }
    mesh
}

/// UV sphere of radius `r` with `segments` slices around Z and `rings`
/// bands from pole to pole.
pub fn sphere(r: f64, segments: u32, rings: u32) -> Mesh {
    let mut mesh = Mesh::new();
    if !positive(&[r]) {
        return mesh;
    }
    let (n, bands) = (segments.max(3), rings.max(2));
    mesh.positions.push([0.0, 0.0, -r]);
    for k in 1..bands {
        let latitude = PI * f64::from(k) / f64::from(bands) - PI / 2.0;
        ring(&mut mesh, n, r * latitude.cos(), r * latitude.sin());
    }
    mesh.positions.push([0.0, 0.0, r]);
    let top = mesh.positions.len() as u32 - 1;
    let row = |k: u32| 1 + (k - 1) * n;
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.triangles.push([0, row(1) + j, row(1) + i]);
        for k in 1..bands - 1 {
            quad(&mut mesh, row(k) + i, row(k) + j, row(k + 1) + j, row(k + 1) + i);
        }
        mesh.triangles.push([row(bands - 1) + i, row(bands - 1) + j, top]);
    }
    mesh
}

/// Torus around Z: `major` is the distance from the axis to the tube centre,
/// `minor` the tube radius. The surface self-intersects when `minor` is not
/// smaller than `major`.
pub fn torus(major: f64, minor: f64, seg_major: u32, seg_minor: u32) -> Mesh {
    let mut mesh = Mesh::new();
    if !positive(&[major, minor]) {
        return mesh;
    }
    let (n, m) = (seg_major.max(3), seg_minor.max(3));
    for i in 0..n {
        let (su, cu) = (TAU * f64::from(i) / f64::from(n)).sin_cos();
        for k in 0..m {
            let (sv, cv) = (TAU * f64::from(k) / f64::from(m)).sin_cos();
            let reach = major + minor * cv;
            mesh.positions.push([reach * cu, reach * su, minor * sv]);
        }
    }
    for i in 0..n {
        for k in 0..m {
            let (i2, k2) = ((i + 1) % n, (k + 1) % m);
            quad(&mut mesh, i * m + k, i2 * m + k, i2 * m + k2, i * m + k2);
        }
    }
    mesh
}

/// Extrudes a simple 2D polygon (either winding, optionally repeating the
/// first point at the end) by `h` along Z. The solid spans `-h/2..=h/2`; X
/// and Y stay as given. Fewer than three points, zero area or a non-positive
/// height give an empty mesh. Self-intersecting outlines are not supported.
pub fn prism(points: &[[f64; 2]], h: f64) -> Mesh {
    let mut outline = points.to_vec();
    if outline.len() > 1 && outline.first() == outline.last() {
        outline.pop();
    }
    let n = outline.len();
    let area: f64 = (0..n).map(|i| cross2([0.0; 2], outline[i], outline[(i + 1) % n])).sum();
    let mut mesh = Mesh::new();
    if n < 3 || !positive(&[area.abs(), h]) {
        return mesh;
    }
    if area < 0.0 {
        outline.reverse();
    }
    let layer = |z: f64| outline.iter().map(move |p| -> Vec3 { [p[0], p[1], z] });
    mesh.positions = layer(-h / 2.0).chain(layer(h / 2.0)).collect();
    let n = n as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        quad(&mut mesh, i, j, n + j, n + i);
    }
    for [a, b, c] in ear_clip(&outline) {
        mesh.triangles.extend([[n + a, n + b, n + c], [c, b, a]]);
    }
    mesh
}

/// Twice the signed area of triangle `a b c`; positive when counter-clockwise.
fn cross2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Triangulates a counter-clockwise simple polygon by repeatedly cutting off
/// a convex corner that contains no other outline point.
fn ear_clip(p: &[[f64; 2]]) -> Vec<[u32; 3]> {
    let mut left: Vec<usize> = (0..p.len()).collect();
    let mut triangles = Vec::with_capacity(p.len() - 2);
    while left.len() >= 3 {
        let k = left.len();
        let corner = |i: usize| [left[(i + k - 1) % k], left[i], left[(i + 1) % k]];
        let is_ear = |i: &usize| {
            let [a, b, c] = corner(*i).map(|v| p[v]);
            let blocks = |q: [f64; 2]| {
                q != a && q != b && q != c && cross2(a, b, q) >= 0.0 && cross2(b, c, q) >= 0.0 && cross2(c, a, q) >= 0.0
            };
            cross2(a, b, c) > 0.0 && !left.iter().any(|&v| blocks(p[v]))
        };
        // Degenerate outlines may offer no clean ear; cut anyway to finish.
        let ear = (0..k).find(is_ear).unwrap_or(0);
        triangles.push(corner(ear).map(|v| v as u32));
        left.remove(ear);
    }
    triangles
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{bounds, topology, volume};

    fn assert_solid(name: &str, mesh: &Mesh, expected_volume: f64) {
        let t = topology(mesh);
        assert!(t.watertight && t.components == 1, "{name}: {t:?}");
        let v = volume(mesh);
        assert!((v - expected_volume).abs() <= 0.02 * expected_volume, "{name}: {v} vs {expected_volume}");
        let centre = bounds(mesh).unwrap().center();
        assert!(centre[2].abs() < 1e-9, "{name}: not centred in z");
    }

    #[test]
    fn primitives_are_closed_with_analytic_volume() {
        assert_solid("cuboid", &cuboid(2.0, 3.0, 4.0), 24.0);
        assert_solid("cylinder", &cylinder(2.0, 5.0, 48), PI * 4.0 * 5.0);
        assert_solid("cone", &cone(3.0, 0.0, 6.0, 48), PI * 9.0 * 6.0 / 3.0);
        assert_solid("inverted cone", &cone(0.0, 3.0, 6.0, 48), PI * 9.0 * 6.0 / 3.0);
        assert_solid("frustum", &cone(3.0, 1.0, 6.0, 48), PI * 6.0 * (9.0 + 3.0 + 1.0) / 3.0);
        assert_solid("sphere", &sphere(2.0, 48, 24), 4.0 / 3.0 * PI * 8.0);
        assert_solid("torus", &torus(5.0, 1.5, 48, 24), 2.0 * PI * PI * 5.0 * 1.5 * 1.5);
    }

    #[test]
    fn prism_handles_concave_outlines_in_either_winding() {
        let ell = [[0.0, 0.0], [4.0, 0.0], [4.0, 1.0], [2.0, 1.0], [1.0, 1.0], [1.0, 3.0], [0.0, 3.0]];
        assert_solid("L prism", &prism(&ell, 2.0), 12.0);
        let mut clockwise = ell.to_vec();
        clockwise.reverse();
        clockwise.push(clockwise[0]);
        assert_solid("clockwise L prism", &prism(&clockwise, 2.0), 12.0);
    }

    #[test]
    fn bad_arguments_are_clamped_or_give_empty_meshes() {
        assert_eq!(cylinder(1.0, 1.0, 0).triangle_count(), 12);
        assert_eq!(sphere(1.0, 1, 1).triangle_count(), 6);
        assert!(topology(&torus(3.0, 1.0, 0, 0)).watertight);
        assert!(cuboid(1.0, 0.0, 1.0).is_empty());
        assert!(cylinder(-1.0, 1.0, 16).is_empty());
        assert!(cone(0.0, 0.0, 1.0, 16).is_empty());
        assert!(sphere(f64::NAN, 16, 8).is_empty());
        assert!(torus(1.0, 0.0, 16, 8).is_empty());
        assert!(prism(&[[0.0, 0.0], [1.0, 0.0]], 1.0).is_empty());
        assert!(prism(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]], 1.0).is_empty());
    }
}
