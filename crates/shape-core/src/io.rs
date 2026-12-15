//! File formats: STL and OBJ in both directions, binary glTF out.

use crate::analysis::face_normal;
use crate::cleanup::Welder;
use crate::mesh::{Mesh, Part, Scene, Vec3};
use serde_json::{json, Value};
use std::fmt::Write;

/// Size of the fixed binary STL preamble: 80-byte header plus a count.
const STL_PREAMBLE: usize = 84;
/// Size of one binary STL record: normal, three corners, attribute word.
const STL_RECORD: usize = 50;

/// Serialises a mesh as binary STL in model units.
pub fn write_stl(mesh: &Mesh) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    let title = b"Atomesus Shape binary STL";
    out[..title.len()].copy_from_slice(title);
    out.extend((mesh.triangle_count() as u32).to_le_bytes());
    for i in 0..mesh.triangle_count() {
        let corners = mesh.triangle(i);
        for v in [face_normal(&corners)].iter().chain(&corners) {
            out.extend(v.iter().flat_map(|c| (*c as f32).to_le_bytes()));
        }
        out.extend([0u8; 2]);
    }
    out
}

/// Builds an indexed mesh from a flat list of triangle corners, sharing
/// corners at exactly equal positions.
fn from_corners(corners: &[Vec3]) -> Mesh {
    let mut welder = Welder::new(0.0);
    let triangles = corners.chunks_exact(3).map(|t| [welder.id(t[0]), welder.id(t[1]), welder.id(t[2])]).collect();
    Mesh { positions: welder.points, triangles }
}

/// Reads binary or ASCII STL. Stored normals are ignored; corners at equal
/// positions are shared in the result.
pub fn read_stl(data: &[u8]) -> Result<Mesh, String> {
    let declared = data.get(80..STL_PREAMBLE).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let mut corners = Vec::new();
    if declared.is_some_and(|n| n.checked_mul(STL_RECORD) == Some(data.len() - STL_PREAMBLE)) {
        for record in data[STL_PREAMBLE..].chunks_exact(STL_RECORD) {
            let float =
                |at: usize| f64::from(f32::from_le_bytes([record[at], record[at + 1], record[at + 2], record[at + 3]]));
            corners.extend((1..4).map(|v| [float(v * 12), float(v * 12 + 4), float(v * 12 + 8)]));
        }
    } else {
        let text = String::from_utf8_lossy(data);
        let mut tokens = text.split_ascii_whitespace();
        while let Some(token) = tokens.next() {
            if token == "vertex" {
                let mut p = [0.0; 3];
                for c in &mut p {
                    let word = tokens.next().ok_or("STL: vertex with missing coordinates")?;
                    *c = word.parse().map_err(|_| format!("STL: bad coordinate '{word}'"))?;
                }
                corners.push(p);
            }
        }
        if corners.is_empty() || corners.len() % 3 != 0 {
            return Err("STL: neither valid binary nor ASCII with whole triangles".to_string());
        }
    }
    Ok(from_corners(&corners))
}

/// Serialises parts as Wavefront OBJ in model units: one `o` object per
/// part, with whitespace in names replaced by underscores.
pub fn write_obj(parts: &[Part]) -> String {
    let mut out = String::from("# Atomesus Shape\n");
    let mut base = 1;
    for part in parts {
        let name: String = part.name.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect();
        // Writing to a String cannot fail, so the results are discarded.
        let _ = writeln!(out, "o {name}");
        for p in &part.mesh.positions {
            let _ = writeln!(out, "v {} {} {}", p[0], p[1], p[2]);
        }
        for t in &part.mesh.triangles {
            let _ = writeln!(out, "f {} {} {}", base + t[0], base + t[1], base + t[2]);
        }
        base += part.mesh.vertex_count() as u32;
    }
    out
}

/// Reads the geometry of a Wavefront OBJ file into a single mesh. Faces may
/// be polygons (fan-triangulated) and may use `v/vt/vn` or negative
/// (relative) indices; everything but `v` and `f` lines is ignored.
pub fn read_obj(text: &str) -> Result<Mesh, String> {
    let mut mesh = Mesh::new();
    for (number, line) in text.lines().enumerate() {
        let fail = |what: &str| format!("OBJ line {}: {what}", number + 1);
        let mut words = line.split_whitespace();
        match words.next() {
            Some("v") => {
                let coords: Vec<f64> = words.take(3).map_while(|w| w.parse().ok()).collect();
                let p: Vec3 = coords.try_into().map_err(|_| fail("vertex needs three numbers"))?;
                mesh.positions.push(p);
            }
            Some("f") => {
                let count = mesh.positions.len() as i64;
                let corner = |word: &str| {
                    let index: i64 =
                        word.split('/').next().and_then(|w| w.parse().ok()).ok_or_else(|| fail("bad face index"))?;
                    let resolved = if index < 0 { count + index } else { index - 1 };
                    if (0..count).contains(&resolved) {
                        Ok(resolved as u32)
                    } else {
                        Err(fail("face index out of range"))
                    }
                };
                let face = words.map(corner).collect::<Result<Vec<u32>, String>>()?;
                if face.len() < 3 {
                    return Err(fail("face needs at least three corners"));
                }
                mesh.triangles.extend((1..face.len() - 1).map(|i| [face[0], face[i], face[i + 1]]));
            }
            _ => {}
        }
    }
    Ok(mesh)
}

/// Appends one GLB chunk, padded to a multiple of four bytes.
fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8], pad: u8) {
    let padded = data.len().div_ceil(4) * 4;
    out.extend((padded as u32).to_le_bytes());
    out.extend(kind);
    out.extend(data);
    out.resize(out.len() + padded - data.len(), pad);
}

/// Serialises a scene as binary glTF 2.0. Coordinates are converted from
/// Z-up model units to Y-up metres (x, y, z becomes x, z, -y). Every part
/// with geometry becomes one node, mesh and metallic-roughness material;
/// triangles get flat normals and unshared vertices, and triangles without
/// area are skipped.
pub fn write_glb(scene: &Scene) -> Vec<u8> {
    let metres = scene.unit.to_metres();
    let mut bin: Vec<u8> = Vec::new();
    let (mut nodes, mut meshes, mut materials) = (Vec::new(), Vec::new(), Vec::new());
    let (mut views, mut accessors) = (Vec::new(), Vec::new());
    for part in &scene.parts {
        let (mut positions, mut normals) = (Vec::new(), Vec::new());
        for i in 0..part.mesh.triangle_count() {
            let corners = part.mesh.triangle(i);
            let n = face_normal(&corners);
            if n != [0.0; 3] {
                positions
                    .extend(corners.map(|p| [(p[0] * metres) as f32, (p[2] * metres) as f32, (-p[1] * metres) as f32]));
                normals.extend([[n[0] as f32, n[2] as f32, -n[1] as f32]; 3]);
            }
        }
        if positions.is_empty() {
            continue;
        }
        for (data, with_range) in [(&positions, true), (&normals, false)] {
            let offset = bin.len();
            bin.extend(data.iter().flatten().flat_map(|c| c.to_le_bytes()));
            views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset, "target": 34962}));
            let mut accessor =
                json!({"bufferView": views.len() - 1, "componentType": 5126, "count": data.len(), "type": "VEC3"});
            if with_range {
                let fold = |pick: fn(f32, f32) -> f32| {
                    data.iter().fold(data[0], |acc, p| [pick(acc[0], p[0]), pick(acc[1], p[1]), pick(acc[2], p[2])])
                };
                accessor["min"] = json!(fold(f32::min));
                accessor["max"] = json!(fold(f32::max));
            }
            accessors.push(accessor);
        }
        let index = meshes.len();
        let [r, g, b] = part.material.color;
        materials.push(json!({
            "name": part.material.name,
            "pbrMetallicRoughness": {
                "baseColorFactor": [r, g, b, 1.0],
                "metallicFactor": part.material.metallic,
                "roughnessFactor": part.material.roughness,
            },
        }));
        meshes.push(json!({
            "name": part.name,
            "primitives": [{
                "attributes": {"POSITION": accessors.len() - 2, "NORMAL": accessors.len() - 1},
                "material": index,
                "mode": 4,
            }],
        }));
        nodes.push(json!({"name": part.name, "mesh": index}));
    }

    let mut root = json!({"asset": {"version": "2.0", "generator": "Atomesus Shape"}});
    if !nodes.is_empty() {
        // glTF forbids empty arrays, so geometry sections exist only when
        // at least one part has triangles.
        root["scene"] = json!(0);
        root["scenes"] = json!([{"nodes": (0..nodes.len()).collect::<Vec<_>>()}]);
        root["nodes"] = Value::Array(nodes);
        root["meshes"] = Value::Array(meshes);
        root["materials"] = Value::Array(materials);
        root["accessors"] = Value::Array(accessors);
        root["bufferViews"] = Value::Array(views);
        root["buffers"] = json!([{"byteLength": bin.len()}]);
    }
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend([0u8; 4]);
    push_chunk(&mut out, b"JSON", root.to_string().as_bytes(), b' ');
    if !bin.is_empty() {
        push_chunk(&mut out, b"BIN\0", &bin, 0);
    }
    let total = (out.len() as u32).to_le_bytes();
    out[8..12].copy_from_slice(&total);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{topology, volume};
    use crate::mesh::{Material, Unit};
    use crate::primitives::{cuboid, cylinder};

    fn part(name: &str, mesh: Mesh) -> Part {
        Part { name: name.to_string(), mesh, material: Material::default() }
    }

    fn word(bytes: &[u8], at: usize) -> usize {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
    }

    #[test]
    fn stl_binary_round_trip() {
        let mesh = cylinder(2.0, 3.0, 16);
        let bytes = write_stl(&mesh);
        assert_eq!(bytes.len(), 84 + 50 * mesh.triangle_count());
        let back = read_stl(&bytes).unwrap();
        assert_eq!(back.triangle_count(), mesh.triangle_count());
        assert_eq!(back.vertex_count(), mesh.vertex_count());
        assert!(topology(&back).watertight);
        assert!((volume(&back) - volume(&mesh)).abs() < 1e-4);
    }

    #[test]
    fn stl_ascii_is_read() {
        let text = "solid t\n facet normal 0 0 1\n  outer loop\n   vertex 0 0 0\n   vertex 1e0 0 0\n   \
                    vertex 0 1.5 0\n  endloop\n endfacet\nendsolid t\n";
        let mesh = read_stl(text.as_bytes()).unwrap();
        assert_eq!(mesh.triangles, vec![[0, 1, 2]]);
        assert_eq!(mesh.positions[2], [0.0, 1.5, 0.0]);
        assert!(read_stl(b"solid t\n vertex 0 0 zero\n").is_err());
        assert!(read_stl(b"not an stl file").is_err());
    }

    #[test]
    fn obj_round_trip_offsets_part_indices() {
        let parts =
            [part("base plate", cuboid(1.0, 2.0, 3.0)), part("lid", cuboid(1.0, 1.0, 1.0).translated([0.0, 0.0, 5.0]))];
        let text = write_obj(&parts);
        assert!(text.contains("o base_plate\n") && text.contains("o lid\n"));
        let back = read_obj(&text).unwrap();
        assert_eq!((back.vertex_count(), back.triangle_count()), (16, 24));
        assert!((volume(&back) - 7.0).abs() < 1e-12);
        assert_eq!(topology(&back).components, 2);
    }

    #[test]
    fn obj_reader_handles_polygons_slashes_and_relative_indices() {
        let text = "# quad\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvn 0 0 1\nf 1/1/1 2/1/1 3/1/1 4/1/1\nf -4//1 -3//1 -1//1\n";
        let mesh = read_obj(text).unwrap();
        assert_eq!(mesh.triangles, vec![[0, 1, 2], [0, 2, 3], [0, 1, 3]]);
        assert!(read_obj("v 0 0 0\nf 1 2 3\n").is_err());
        assert!(read_obj("v 0 0\n").is_err());
        assert!(read_obj("v 0 0 0\nv 1 0 0\nf 1 2\n").is_err());
    }

    #[test]
    fn glb_structure_and_contents() {
        let scene = Scene {
            parts: vec![
                part("body", cuboid(2.0, 4.0, 6.0)),
                part("empty", Mesh::new()),
                part("pin", cylinder(1.0, 2.0, 8)),
            ],
            unit: Unit::Millimetre,
        };
        let glb = write_glb(&scene);
        assert_eq!(&glb[..4], b"glTF");
        assert_eq!((word(&glb, 4), word(&glb, 8)), (2, glb.len()));
        let json_len = word(&glb, 12);
        assert_eq!((json_len % 4, &glb[16..20]), (0, &b"JSON"[..]));
        let root: Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
        assert_eq!(root["asset"]["version"], "2.0");
        assert_eq!(root["asset"]["generator"], "Atomesus Shape");
        for (key, count) in [("nodes", 2), ("meshes", 2), ("materials", 2), ("accessors", 4), ("bufferViews", 4)] {
            assert_eq!(root[key].as_array().unwrap().len(), count, "{key}");
        }
        assert_eq!(root["nodes"][1]["name"], "pin");
        assert_eq!(root["accessors"][0]["count"], 36);
        // 2 x 4 x 6 mm, Z up, becomes 2 x 6 x 4 mm in Y-up metres.
        let max: Vec<f64> =
            root["accessors"][0]["max"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        let expected = [0.001, 0.003, 0.002];
        assert!((0..3).all(|i| (max[i] - expected[i]).abs() < 1e-9), "{max:?}");

        let bin_at = 20 + json_len;
        let bin_len = word(&glb, bin_at);
        assert_eq!(&glb[bin_at + 4..bin_at + 8], b"BIN\0");
        assert_eq!(bin_len, (36 + 3 * cylinder(1.0, 2.0, 8).triangle_count()) * 24);
        assert_eq!(root["buffers"][0]["byteLength"], bin_len);
        assert_eq!(glb.len(), bin_at + 8 + bin_len);
    }

    #[test]
    fn glb_of_empty_scene_is_still_valid() {
        let glb = write_glb(&Scene::default());
        assert_eq!(word(&glb, 8), glb.len());
        let root: Value = serde_json::from_slice(&glb[20..]).unwrap();
        assert!(root.get("meshes").is_none());
    }
}
