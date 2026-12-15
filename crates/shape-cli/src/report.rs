//! Run reports and file output shared by the CLI and the MCP server.

use std::path::Path;

use serde_json::{json, Value};
use shape_core::{analysis, io, Mesh, Part, Scene};
use shape_lang::Output;

/// Facts about one output part.
pub struct PartReport {
    pub name: String,
    pub triangles: usize,
    pub volume: f64,
    pub size: [f64; 3],
    pub watertight: bool,
}

impl PartReport {
    pub fn new(part: &Part) -> Self {
        let size = analysis::bounds(&part.mesh).map(|b| b.size()).unwrap_or([0.0; 3]);
        PartReport {
            name: part.name.clone(),
            triangles: part.mesh.triangle_count(),
            volume: analysis::volume(&part.mesh),
            size,
            watertight: analysis::topology(&part.mesh).watertight,
        }
    }
}

/// The result of running a script, ready to print as text or JSON.
pub struct Report {
    pub unit: &'static str,
    pub parts: Vec<PartReport>,
    pub prints: Vec<String>,
}

impl Report {
    pub fn new(output: &Output) -> Self {
        Report {
            unit: output.scene.unit.symbol(),
            parts: output.scene.parts.iter().map(PartReport::new).collect(),
            prints: output.prints.clone(),
        }
    }

    pub fn all_watertight(&self) -> bool {
        self.parts.iter().all(|p| p.watertight)
    }

    pub fn to_text(&self) -> String {
        let mut s = String::new();
        for line in &self.prints {
            s.push_str(line);
            s.push('\n');
        }
        for p in &self.parts {
            s.push_str(&format!(
                "part {}: {} triangles, size {} x {} x {} {u}, volume {} {u}3, {}\n",
                p.name,
                p.triangles,
                fmt(p.size[0]),
                fmt(p.size[1]),
                fmt(p.size[2]),
                fmt(p.volume),
                if p.watertight { "watertight" } else { "NOT watertight" },
                u = self.unit,
            ));
        }
        if self.parts.is_empty() {
            s.push_str("no parts to output\n");
        }
        s
    }

    pub fn to_json(&self) -> Value {
        json!({
            "ok": true,
            "unit": self.unit,
            "watertight": self.all_watertight(),
            "prints": self.prints,
            "parts": self.parts.iter().map(|p| json!({
                "name": p.name,
                "triangles": p.triangles,
                "size": p.size.map(round),
                "volume": round(p.volume),
                "watertight": p.watertight,
            })).collect::<Vec<_>>(),
        })
    }
}

fn round(x: f64) -> f64 {
    (x * 1e4).round() / 1e4
}

/// Formats a number with up to four decimals and no trailing zeros.
pub fn fmt(x: f64) -> String {
    let s = format!("{:.4}", round(x));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

fn extension(path: &str) -> String {
    Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Writes the scene in the format named by the file extension.
pub fn write_output(scene: &Scene, path: &str) -> Result<(), String> {
    if scene.parts.is_empty() {
        return Err(format!("nothing to write to {path}: the script has no parts"));
    }
    let bytes = match extension(path).as_str() {
        "glb" => io::write_glb(scene),
        "obj" => io::write_obj(&scene.parts).into_bytes(),
        "stl" => {
            let mut all = Mesh::new();
            for p in &scene.parts {
                all.append(&p.mesh);
            }
            io::write_stl(&all)
        }
        other => return Err(format!("cannot write '.{other}' files; use .glb, .stl or .obj")),
    };
    std::fs::write(path, bytes).map_err(|e| format!("cannot write {path}: {e}"))
}

/// Renders the 4-view preview and writes it as PNG.
pub fn write_render(scene: &Scene, path: &str, size: u32) -> Result<(), String> {
    if extension(path) != "png" {
        return Err(format!("preview file must end in .png: {path}"));
    }
    std::fs::write(path, render_bytes(scene, size)).map_err(|e| format!("cannot write {path}: {e}"))
}

/// The 4-view preview as PNG bytes.
pub fn render_bytes(scene: &Scene, size: u32) -> Vec<u8> {
    let opts = shape_render::RenderOptions { size, ..Default::default() };
    shape_render::render_png(&scene.parts, &opts)
}

/// Reads an .stl or .obj file and describes it.
pub fn inspect_file(path: &Path) -> Result<String, String> {
    let shown = path.display();
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let mesh = match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("stl") => io::read_stl(&bytes)?,
        Some("obj") => io::read_obj(&String::from_utf8_lossy(&bytes))?,
        _ => return Err(format!("cannot read {shown}: use an .stl or .obj file")),
    };
    let topo = analysis::topology(&mesh);
    let size = analysis::bounds(&mesh).map(|b| b.size()).unwrap_or([0.0; 3]);
    Ok(format!(
        "{shown}\n  triangles: {}\n  vertices: {}\n  size: {} x {} x {}\n  volume: {}\n  area: {}\n  watertight: {}\n  boundary edges: {}\n  non-manifold edges: {}\n  components: {}\n",
        mesh.triangle_count(),
        mesh.vertex_count(),
        fmt(size[0]),
        fmt(size[1]),
        fmt(size[2]),
        fmt(analysis::volume(&mesh)),
        fmt(analysis::surface_area(&mesh)),
        if topo.watertight { "yes" } else { "no" },
        topo.boundary_edges,
        topo.non_manifold_edges,
        topo.components,
    ))
}
