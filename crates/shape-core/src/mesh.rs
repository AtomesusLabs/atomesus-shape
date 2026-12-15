//! Core data types shared by every crate in the workspace.

/// A point or direction in 3D space, in model units. Z is up.
pub type Vec3 = [f64; 3];

/// Surface appearance used by GLB export and the preview renderer.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    /// Linear RGB, each channel 0..=1.
    pub color: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
}

impl Default for Material {
    fn default() -> Self {
        Material { name: "default".to_string(), color: [0.72, 0.74, 0.78], metallic: 0.0, roughness: 0.6 }
    }
}

/// An indexed triangle mesh. Triangles are counter-clockwise when seen
/// from outside, so normals point outward.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

impl Mesh {
    pub fn new() -> Self {
        Mesh::default()
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Corner positions of triangle `i`.
    pub fn triangle(&self, i: usize) -> [Vec3; 3] {
        let [a, b, c] = self.triangles[i];
        [self.positions[a as usize], self.positions[b as usize], self.positions[c as usize]]
    }

    /// Appends another mesh without merging shared vertices.
    pub fn append(&mut self, other: &Mesh) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.triangles.extend(other.triangles.iter().map(|t| [t[0] + base, t[1] + base, t[2] + base]));
    }
}

/// A named mesh with a material. Scenes are lists of parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub mesh: Mesh,
    pub material: Material,
}

/// Length unit the model was authored in. GLB output is always metres.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Unit {
    #[default]
    Millimetre,
    Centimetre,
    Metre,
    Inch,
}

impl Unit {
    pub fn parse(s: &str) -> Option<Unit> {
        match s.to_ascii_lowercase().as_str() {
            "mm" | "millimetre" | "millimeter" => Some(Unit::Millimetre),
            "cm" | "centimetre" | "centimeter" => Some(Unit::Centimetre),
            "m" | "metre" | "meter" => Some(Unit::Metre),
            "in" | "inch" => Some(Unit::Inch),
            _ => None,
        }
    }

    /// How many metres one model unit is.
    pub fn to_metres(self) -> f64 {
        match self {
            Unit::Millimetre => 0.001,
            Unit::Centimetre => 0.01,
            Unit::Metre => 1.0,
            Unit::Inch => 0.0254,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Millimetre => "mm",
            Unit::Centimetre => "cm",
            Unit::Metre => "m",
            Unit::Inch => "in",
        }
    }
}

/// Everything a script produces: the parts to output and their unit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub parts: Vec<Part>,
    pub unit: Unit,
}
