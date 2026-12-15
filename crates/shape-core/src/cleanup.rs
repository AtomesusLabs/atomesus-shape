//! Mesh repair: vertex welding and T-junction removal.

use crate::mesh::{Mesh, Vec3};
use crate::vecmath::{dot, scale, sub};
use std::collections::{HashMap, HashSet};

/// Upper bound on T-junction repair sweeps; each sweep splits one edge per
/// affected triangle, so real meshes settle after a handful.
const MAX_SWEEPS: usize = 32;

/// Assigns one index to all points that lie within `tol` of each other,
/// using a hash grid so each lookup only inspects neighbouring cells.
pub(crate) struct Welder {
    tol: f64,
    cells: HashMap<[i64; 3], Vec<u32>>,
    /// Representative position of every index handed out so far.
    pub(crate) points: Vec<Vec3>,
}

impl Welder {
    /// A tolerance of zero (or less) merges exactly equal positions only.
    pub(crate) fn new(tol: f64) -> Self {
        Welder { tol: tol.max(0.0), cells: HashMap::new(), points: Vec::new() }
    }

    /// Index of the representative for `p`, registering `p` if it is new.
    pub(crate) fn id(&mut self, p: Vec3) -> u32 {
        let exact = self.tol == 0.0;
        // Adding 0.0 folds -0.0 into +0.0 so both hash to the same cell.
        let key = p.map(|c| if exact { (c + 0.0).to_bits() as i64 } else { (c / self.tol).floor() as i64 });
        let reach = if exact { 0 } else { 1 };
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                for dz in -reach..=reach {
                    let cell = [key[0].wrapping_add(dx), key[1].wrapping_add(dy), key[2].wrapping_add(dz)];
                    let near = |i: &&u32| {
                        let d = sub(self.points[**i as usize], p);
                        dot(d, d) <= self.tol * self.tol
                    };
                    if let Some(&found) = self.cells.get(&cell).and_then(|c| c.iter().find(near)) {
                        return found;
                    }
                }
            }
        }
        let id = self.points.len() as u32;
        self.points.push(p);
        self.cells.entry(key).or_default().push(id);
        id
    }
}

/// Merges vertices closer than `tol` (exactly equal ones when `tol` is zero)
/// and drops triangles that collapse to a line or point as a result.
pub fn weld(mesh: &Mesh, tol: f64) -> Mesh {
    let mut welder = Welder::new(tol);
    let mut triangles = Vec::with_capacity(mesh.triangles.len());
    for i in 0..mesh.triangle_count() {
        let t = mesh.triangle(i).map(|p| welder.id(p));
        if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
            triangles.push(t);
        }
    }
    Mesh { positions: welder.points, triangles }
}

/// Repairs T-junctions: wherever a vertex lies on the interior of another
/// triangle's unmatched edge (within `tol`), that triangle is split so both
/// sides share the vertex. The mesh is welded with `tol` first.
pub fn fix_t_junctions(mesh: &Mesh, tol: f64) -> Mesh {
    let mut mesh = weld(mesh, tol);
    for _ in 0..MAX_SWEEPS {
        let edges: HashSet<(u32, u32)> =
            mesh.triangles.iter().flat_map(|t| (0..3).map(move |k| (t[k], t[(k + 1) % 3]))).collect();
        let is_open = |a: u32, b: u32| !edges.contains(&(b, a));
        let mut loose: Vec<u32> = edges.iter().filter(|e| is_open(e.0, e.1)).map(|e| e.0).collect();
        loose.sort_unstable();
        loose.dedup();

        let mut triangles = Vec::with_capacity(mesh.triangles.len());
        let mut changed = false;
        for t in &mesh.triangles {
            let split = (0..3).find_map(|k| {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let on = if is_open(a, b) { points_on_edge(&mesh.positions, a, b, &loose, tol) } else { Vec::new() };
                (!on.is_empty()).then_some((a, b, t[(k + 2) % 3], on))
            });
            let Some((a, b, apex, on)) = split else {
                triangles.push(*t);
                continue;
            };
            changed = true;
            let mut prev = a;
            for next in on.into_iter().chain([b]) {
                if prev != apex && next != apex {
                    triangles.push([prev, next, apex]);
                }
                prev = next;
            }
        }
        mesh.triangles = triangles;
        if !changed {
            break;
        }
    }
    drop_folded_pairs(&mut mesh);
    mesh
}

/// Removes pairs of triangles that cover the same three vertices with
/// opposite winding. Such zero-volume folds appear when a vertex is within
/// tolerance of two edges of a thin triangle and gets inserted into both.
fn drop_folded_pairs(mesh: &mut Mesh) {
    // Rotates a triangle so its smallest index comes first; winding is kept.
    let canonical = |t: &[u32; 3]| {
        let k = (0..3).min_by_key(|&k| t[k]).unwrap_or(0);
        [t[k], t[(k + 1) % 3], t[(k + 2) % 3]]
    };
    let mut unpaired: HashMap<[u32; 3], Vec<usize>> = HashMap::new();
    let mut keep = vec![true; mesh.triangles.len()];
    for (i, t) in mesh.triangles.iter().enumerate() {
        let [a, b, c] = canonical(t);
        if let Some(twin) = unpaired.get_mut(&[a, c, b]).and_then(Vec::pop) {
            keep[i] = false;
            keep[twin] = false;
        } else {
            unpaired.entry([a, b, c]).or_default().push(i);
        }
    }
    let mut flags = keep.into_iter();
    mesh.triangles.retain(|_| flags.next().unwrap_or(true));
}

/// Candidates strictly between `a` and `b` and within `tol` of the segment,
/// ordered from `a` to `b`.
fn points_on_edge(positions: &[Vec3], a: u32, b: u32, candidates: &[u32], tol: f64) -> Vec<u32> {
    let (pa, ab) = (positions[a as usize], sub(positions[b as usize], positions[a as usize]));
    let len2 = dot(ab, ab);
    let mut hits: Vec<(f64, u32)> = Vec::new();
    for &v in candidates.iter().filter(|&&v| v != a && v != b) {
        let ap = sub(positions[v as usize], pa);
        let t = dot(ap, ab) / len2;
        let off = sub(ap, scale(ab, t));
        if t > 0.0 && t < 1.0 && dot(off, off) <= tol * tol {
            hits.push((t, v));
        }
    }
    hits.sort_by(|x, y| x.0.total_cmp(&y.0));
    hits.into_iter().map(|h| h.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::topology;

    #[test]
    fn weld_merges_close_vertices_and_drops_collapsed_triangles() {
        let soup = Mesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1e-9, 0.0],
                [0.0, 1.0, 1e-9],
                [1.0, 1.0, 0.0],
                [0.0, 0.0, 1e-9],
            ],
            triangles: vec![[0, 1, 2], [3, 5, 4], [0, 6, 1]],
        };
        let welded = weld(&soup, 1e-6);
        assert_eq!((welded.vertex_count(), welded.triangle_count()), (4, 2));
        assert_eq!(weld(&soup, 0.0).vertex_count(), 7);
    }

    #[test]
    fn t_junction_is_split() {
        // A square whose right half is two triangles meeting the left
        // triangle's long edge at its midpoint.
        let mesh = Mesh {
            positions: vec![[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [-1.0, 1.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]],
            triangles: vec![[0, 1, 2], [0, 4, 3], [3, 4, 1]],
        };
        assert_eq!(topology(&mesh).boundary_edges, 7);
        let fixed = fix_t_junctions(&mesh, 1e-9);
        assert_eq!(fixed.triangle_count(), 4);
        assert_eq!(topology(&fixed).boundary_edges, 4);
    }
}
