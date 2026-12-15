//! Zero-GPU preview renderer for Atomesus Shape.
//!
//! A small software rasterizer that turns a list of parts into a PNG contact
//! sheet of orthographic views, so scripts and agents can check a model
//! without a graphics card or a window system.
//!
//! # Image layout
//!
//! The requested views are placed row by row in a grid that is
//! `cols = ceil(sqrt(n))` cells wide and `rows = ceil(n / cols)` cells high.
//! Each cell is `size` x `size` pixels and neighbouring cells are separated
//! by a one pixel divider, so the image measures
//! `cols * size + cols - 1` by `rows * size + rows - 1` pixels. The default
//! options give a 2x2 sheet of 1025 x 1025 pixels:
//!
//! ```text
//! Front | Right
//! ------+------
//! Top   | Iso
//! ```
//!
//! Every view uses the same scale, fitted to the bounding sphere of the whole
//! scene with an 8% margin, so sizes can be compared between views.

use shape_core::{Part, Vec3};

/// Supersampling factor per axis; the result is box-filtered back down.
const SS: usize = 2;
const _: () = assert!(SS == 2, "the resolve step averages 2x2 blocks");
/// Fraction of each view's half-width left empty around the bounding sphere.
const MARGIN: f64 = 0.08;
/// Largest accepted `RenderOptions::size`; bigger requests are clamped.
const MAX_SIZE: u32 = 2048;
/// Neighbouring faces whose normals differ by more than about 30 degrees
/// get an outline between them.
const CREASE_COS: f32 = 0.866;
const EDGE_RGB: [u8; 3] = [36, 40, 48];
const LABEL_RGB: [u8; 3] = [118, 122, 128];
/// View-space light directions (x right, y up, z towards the camera).
const KEY_LIGHT: [f32; 3] = [-0.45, 0.60, 0.66];
const FILL_LIGHT: [f32; 3] = [0.70, -0.30, 0.65];
const NO_FACE: u32 = u32::MAX;
/// Tolerance on barycentric weights so shared edges never leave pinholes.
const EPS: f64 = 1e-7;

/// A fixed orthographic camera direction. Z is up in every view but `Top`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Camera at -Y looking along +Y; X to the right.
    Front,
    /// Camera at +Y looking along -Y; X to the left.
    Back,
    /// Camera at -X looking along +X; Y to the left.
    Left,
    /// Camera at +X looking along -X; Y to the right.
    Right,
    /// Camera at +Z looking down; X to the right, Y up the image.
    Top,
    /// Camera in the (+1, -1, +1) direction; Z up the image.
    Iso,
}

impl View {
    /// Caption drawn in the top-left corner of the view.
    pub fn label(self) -> &'static str {
        match self {
            View::Front => "FRONT",
            View::Back => "BACK",
            View::Left => "LEFT",
            View::Right => "RIGHT",
            View::Top => "TOP",
            View::Iso => "ISO",
        }
    }

    /// World-space axes of the image: `[right, up, towards camera]`.
    fn basis(self) -> [Vec3; 3] {
        let (s2, s3) = (0.5f64.sqrt(), (1.0f64 / 3.0).sqrt());
        let (toward, right) = match self {
            View::Front => ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0]),
            View::Back => ([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]),
            View::Left => ([-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
            View::Right => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            View::Top => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            View::Iso => ([s3, -s3, s3], [s2, s2, 0.0]),
        };
        [right, cross(toward, right), toward]
    }
}

/// Settings for [`render_png`] and [`render_rgba`].
#[derive(Clone, Debug, PartialEq)]
pub struct RenderOptions {
    /// Width and height of each view in pixels (clamped to 1..=2048).
    pub size: u32,
    /// Views to draw, laid out row by row as described in the crate docs.
    pub views: Vec<View>,
    /// Background colour as sRGB bytes.
    pub background: [u8; 3],
}

impl Default for RenderOptions {
    /// 512 px views of Front, Right, Top and Iso in a 2x2 grid on light grey.
    fn default() -> Self {
        RenderOptions {
            size: 512,
            views: vec![View::Front, View::Right, View::Top, View::Iso],
            background: [236, 237, 240],
        }
    }
}

/// Renders `parts` and returns the encoded PNG (8-bit RGB) bytes.
pub fn render_png(parts: &[Part], opts: &RenderOptions) -> Vec<u8> {
    let (w, h, rgb) = render_rgb(parts, opts);
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().expect("writing a PNG header to memory cannot fail");
    writer.write_image_data(&rgb).expect("writing PNG data to memory cannot fail");
    drop(writer);
    out
}

/// Renders `parts` and returns `(width, height, pixels)` where `pixels` is
/// tightly packed opaque RGBA, row by row from the top.
pub fn render_rgba(parts: &[Part], opts: &RenderOptions) -> (u32, u32, Vec<u8>) {
    let (w, h, rgb) = render_rgb(parts, opts);
    let mut rgba = vec![255u8; rgb.len() / 3 * 4];
    for (dst, src) in rgba.chunks_exact_mut(4).zip(rgb.chunks_exact(3)) {
        dst[..3].copy_from_slice(src);
    }
    (w, h, rgba)
}

/// One valid triangle of the scene with its part's linear colour.
struct Tri {
    p: [Vec3; 3],
    color: [f32; 3],
}

/// What the edge pass needs to know about a rasterized face.
struct Face {
    /// Unit normal in view space, flipped to face the camera.
    normal: [f32; 3],
    rgb: [u8; 3],
}

/// Supersampled depth and face-id buffers for a single view.
struct Canvas {
    n: usize,
    depth: Vec<f32>,
    face: Vec<u32>,
    edge: Vec<bool>,
    faces: Vec<Face>,
}

fn render_rgb(parts: &[Part], opts: &RenderOptions) -> (u32, u32, Vec<u8>) {
    let size = opts.size.clamp(1, MAX_SIZE) as usize;
    let count = opts.views.len();
    let cols = ((count as f64).sqrt().ceil() as usize).max(1);
    let rows = count.div_ceil(cols).max(1);
    let (w, h) = (cols * size + cols - 1, rows * size + rows - 1);

    let bg = opts.background;
    let mut img = vec![0u8; w * h * 3];
    img.chunks_exact_mut(3).for_each(|px| px.copy_from_slice(&bg));
    let divider = bg.map(|c| (c as u16 * 3 / 4) as u8);
    let mut line = |x: usize, y: usize| img[(y * w + x) * 3..][..3].copy_from_slice(&divider);
    (1..cols).for_each(|c| (0..h).for_each(|y| line(c * (size + 1) - 1, y)));
    (1..rows).for_each(|r| (0..w).for_each(|x| line(x, r * (size + 1) - 1)));

    let tris = collect_triangles(parts);
    let (center, radius) = bounding_sphere(&tris);
    let n = size * SS;
    let scale = n as f64 * 0.5 * (1.0 - MARGIN) / radius;
    // One worker per view; a view is drawn inline if its thread cannot start.
    let draw = |view: View| Canvas::new(n).render(&tris, view, center, scale, bg);
    let tiles: Vec<Vec<u8>> = match tris.is_empty() {
        true => Vec::new(),
        false => std::thread::scope(|s| {
            let spawn = |&v| std::thread::Builder::new().spawn_scoped(s, move || draw(v));
            let workers: Vec<_> = opts.views.iter().map(spawn).collect();
            let finish = |(worker, &v): (std::io::Result<std::thread::ScopedJoinHandle<_>>, _)| {
                let done = worker.ok().and_then(|handle| handle.join().ok());
                done.unwrap_or_else(|| draw(v))
            };
            workers.into_iter().zip(&opts.views).map(finish).collect()
        }),
    };
    let text_scale = (size / 200).max(1);
    for (i, &view) in opts.views.iter().enumerate() {
        let (ox, oy) = ((i % cols) * (size + 1), (i / cols) * (size + 1));
        if let Some(tile) = tiles.get(i) {
            for (y, row) in tile.chunks_exact(size * 3).enumerate() {
                img[((oy + y) * w + ox) * 3..][..size * 3].copy_from_slice(row);
            }
        }
        if size >= 48 {
            let pad = 4 * text_scale;
            draw_text(&mut img, w, ox + pad, oy + pad, text_scale, view.label());
        }
    }
    (w as u32, h as u32, img)
}

/// Flattens all parts into triangles, dropping any that reference missing
/// vertices or contain non-finite coordinates.
fn collect_triangles(parts: &[Part]) -> Vec<Tri> {
    let mut out = Vec::new();
    for part in parts {
        let pos = &part.mesh.positions;
        let color = part.material.color.map(|c| c.clamp(0.0, 1.0));
        for t in &part.mesh.triangles {
            let corner = |i: u32| pos.get(i as usize).copied();
            if let (Some(a), Some(b), Some(c)) = (corner(t[0]), corner(t[1]), corner(t[2])) {
                let p = [a, b, c];
                if p.iter().flatten().all(|v| v.is_finite()) {
                    out.push(Tri { p, color });
                }
            }
        }
    }
    out
}

/// Centre of the bounding box and the radius that encloses every vertex.
fn bounding_sphere(tris: &[Tri]) -> (Vec3, f64) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in tris.iter().flat_map(|t| t.p.iter()) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if tris.is_empty() {
        return ([0.0; 3], 1.0);
    }
    let center = [0, 1, 2].map(|k| (lo[k] + hi[k]) * 0.5);
    let r2 = tris.iter().flat_map(|t| t.p.iter()).map(|&p| dot(sub(p, center), sub(p, center))).fold(0.0, f64::max);
    let radius = r2.sqrt();
    (center, if radius > 0.0 { radius } else { 1.0 })
}

impl Canvas {
    fn new(n: usize) -> Canvas {
        Canvas {
            n,
            depth: vec![f32::NEG_INFINITY; n * n],
            face: vec![NO_FACE; n * n],
            edge: vec![false; n * n],
            faces: Vec::new(),
        }
    }

    /// Draws one view and returns it as `n / SS` square sRGB pixels.
    fn render(mut self, tris: &[Tri], view: View, center: Vec3, scale: f64, bg: [u8; 3]) -> Vec<u8> {
        self.rasterize(tris, view, center, scale);
        self.mark_edges();
        self.resolve(bg)
    }

    /// Draws every triangle with a depth test.
    fn rasterize(&mut self, tris: &[Tri], view: View, center: Vec3, scale: f64) {
        let [right, up, toward] = view.basis();
        let (n, half) = (self.n, self.n as f64 * 0.5);
        for tri in tris {
            // Screen position (x right, y down) and depth (larger is nearer).
            let v = tri.p.map(|p| {
                let q = sub(p, center);
                [half + dot(q, right) * scale, half - dot(q, up) * scale, dot(q, toward) * scale]
            });
            let area = edge_fn(v[0], v[1], v[2][0], v[2][1]);
            let wn = cross(sub(tri.p[1], tri.p[0]), sub(tri.p[2], tri.p[0]));
            let len = dot(wn, wn).sqrt();
            if area.abs() < 1e-9 || len <= 0.0 || !len.is_finite() {
                continue;
            }
            // Shade both sides so inverted or open meshes still read well.
            let flip = if dot(wn, toward) < 0.0 { -1.0 } else { 1.0 } / len;
            let normal = [right, up, toward].map(|axis| (dot(wn, axis) * flip) as f32);
            let id = self.faces.len() as u32;
            self.faces.push(Face { normal, rgb: shade(tri.color, normal) });

            let span = |k: usize| {
                let lo = v[0][k].min(v[1][k]).min(v[2][k]).floor().max(0.0);
                let hi = v[0][k].max(v[1][k]).max(v[2][k]).ceil().min(n as f64);
                (lo as usize, hi as usize)
            };
            let ((x0, x1), (y0, y1)) = (span(0), span(1));
            // Barycentric weights and depth are affine in x, so each row
            // solves for its covered span and then only steps the depth.
            let inv = 1.0 / area;
            let (dw0, dw1) = ((v[1][1] - v[2][1]) * inv, (v[2][1] - v[0][1]) * inv);
            let (z0, z1) = (v[0][2] - v[2][2], v[1][2] - v[2][2]);
            let dz = (dw0 * z0 + dw1 * z1) as f32;
            let steps = [dw0, dw1, -dw0 - dw1];
            let inv_steps = steps.map(|d| if d == 0.0 { 0.0 } else { 1.0 / d });
            for y in y0..y1 {
                let (px, py) = (x0 as f64 + 0.5, y as f64 + 0.5);
                let w0 = edge_fn(v[1], v[2], px, py) * inv;
                let w1 = edge_fn(v[2], v[0], px, py) * inv;
                let (mut lo, mut hi) = (0.0f64, (x1 - x0) as f64 - 1.0);
                for (k, w) in [w0, w1, 1.0 - w0 - w1].into_iter().enumerate() {
                    // Keep the steps t where w + t * steps[k] >= -EPS.
                    let t = (-EPS - w) * inv_steps[k];
                    if steps[k] > 0.0 {
                        lo = lo.max(t);
                    } else if steps[k] < 0.0 {
                        hi = hi.min(t);
                    } else if w < -EPS {
                        hi = -1.0;
                    }
                }
                // `lo` is never negative, so truncation plus a fix-up is ceil.
                let first = lo as usize + ((lo as usize as f64) < lo) as usize;
                if hi < first as f64 {
                    continue;
                }
                let z_row = (v[2][2] + w0 * z0 + w1 * z1) as f32;
                let row = y * n + x0;
                for k in first..=hi as usize {
                    let z = z_row + k as f32 * dz;
                    if z > self.depth[row + k] {
                        self.depth[row + k] = z;
                        self.face[row + k] = id;
                    }
                }
            }
        }
    }

    /// Flags pixels on silhouettes, creases and depth steps by comparing
    /// each pixel with its right and lower neighbour.
    fn mark_edges(&mut self) {
        let n = self.n;
        for (step, axis) in [(1, 0), (n, 1)] {
            // Along x the last column has no right neighbour in its row.
            let width = if axis == 0 { n - 1 } else { n };
            for row in (0..n * n - step).step_by(n) {
                for i in row..row + width {
                    if self.face[i] != self.face[i + step] && self.is_edge(i, i + step, axis) {
                        self.edge[i] = true;
                        self.edge[i + step] = true;
                    }
                }
            }
        }
    }

    /// True when an outline belongs between pixels `a` and `b`, which are
    /// neighbours along image axis `axis` (0 = x, 1 = y).
    #[inline(always)]
    fn is_edge(&self, a: usize, b: usize, axis: usize) -> bool {
        let (fa, fb) = (self.face[a], self.face[b]);
        if fa == NO_FACE || fb == NO_FACE {
            return true;
        }
        let (na, nb) = (self.faces[fa as usize].normal, self.faces[fb as usize].normal);
        if na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2] < CREASE_COS {
            return true;
        }
        // A smooth surface changes depth by at most its slope per pixel;
        // anything well beyond that is one object passing behind another.
        let slope = |m: [f32; 3]| (m[axis] / m[2].max(1e-3)).abs();
        (self.depth[a] - self.depth[b]).abs() > 1.5 + 2.0 * slope(na).max(slope(nb))
    }

    /// Box-filters the supersampled buffers down to the final sRGB tile.
    fn resolve(&self, bg: [u8; 3]) -> Vec<u8> {
        let (n, m) = (self.n, self.n / SS);
        let color = |i: usize| match (self.edge[i], self.face[i]) {
            (true, _) => EDGE_RGB,
            (false, NO_FACE) => bg,
            (false, f) => self.faces[f as usize].rgb,
        };
        let mut out = vec![0u8; m * m * 3];
        for (o, px) in out.chunks_exact_mut(3).enumerate() {
            let first = (o / m) * SS * n + (o % m) * SS;
            let block = [first, first + 1, first + n, first + n + 1];
            let f = self.face[first];
            if block.iter().all(|&i| self.face[i] == f && !self.edge[i]) {
                px.copy_from_slice(&color(first));
                continue;
            }
            let mut sum = [2u32; 3];
            for rgb in block.map(color) {
                sum = [0, 1, 2].map(|k| sum[k] + rgb[k] as u32);
            }
            px.copy_from_slice(&sum.map(|s| (s / 4) as u8));
        }
        out
    }
}

/// Lambert shading with a key light, a fill light and ambient, returned as
/// sRGB bytes. `normal` is in view space and faces the camera.
fn shade(color: [f32; 3], normal: [f32; 3]) -> [u8; 3] {
    let lambert = |l: [f32; 3]| {
        let len = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        ((normal[0] * l[0] + normal[1] * l[1] + normal[2] * l[2]) / len).max(0.0)
    };
    let light = 0.22 + 0.70 * lambert(KEY_LIGHT) + 0.18 * lambert(FILL_LIGHT);
    let lut = SRGB_LUT.get_or_init(|| {
        let step = 1.0 / (SRGB_STEPS - 1) as f32;
        (0..SRGB_STEPS).map(|i| linear_to_srgb(i as f32 * step)).collect()
    });
    color.map(|c| lut[((c * light).clamp(0.0, 1.0) * (SRGB_STEPS - 1) as f32 + 0.5) as usize])
}

/// Table of the sRGB transfer curve, so shading avoids a `powf` per face.
static SRGB_LUT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
const SRGB_STEPS: usize = 4096;

/// Encodes a linear channel value as an sRGB byte.
fn linear_to_srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

/// Twice the signed area of the triangle (a, b, (px, py)) on screen.
#[inline]
fn edge_fn(a: Vec3, b: Vec3, px: f64, py: f64) -> f64 {
    (b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0])
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// 5x7 glyphs for `A`..=`Z`. Each row is one byte; bit 4 is the left column.
#[rustfmt::skip]
const FONT: [[u8; 7]; 26] = [
    [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001], // A
    [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110], // B
    [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110], // C
    [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110], // D
    [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111], // E
    [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000], // F
    [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111], // G
    [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001], // H
    [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110], // I
    [0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100], // J
    [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001], // K
    [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111], // L
    [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001], // M
    [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001], // N
    [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110], // O
    [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000], // P
    [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101], // Q
    [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001], // R
    [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110], // S
    [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100], // T
    [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110], // U
    [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100], // V
    [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001], // W
    [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001], // X
    [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100], // Y
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111], // Z
];

/// Draws uppercase `text` with its top-left corner at (x, y); each font
/// pixel becomes a `scale` x `scale` block. Other characters leave a gap.
fn draw_text(img: &mut [u8], img_w: usize, x: usize, y: usize, scale: usize, text: &str) {
    for (i, ch) in text.bytes().enumerate() {
        if !ch.is_ascii_uppercase() {
            continue;
        }
        let glyph = FONT[(ch - b'A') as usize];
        for (row, bits) in glyph.iter().enumerate() {
            for col in (0..5).filter(|col| bits >> (4 - col) & 1 == 1) {
                let gx = x + (i * 6 + col) * scale;
                let gy = y + row * scale;
                for p in (0..scale * scale).map(|s| (gy + s / scale) * img_w + gx + s % scale) {
                    img[p * 3..][..3].copy_from_slice(&LABEL_RGB);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shape_core::{Material, Mesh};

    /// Axis-aligned cube with outward (CCW) triangles.
    fn cube(center: Vec3, half: f64, color: [f32; 3]) -> Part {
        let positions = (0..8)
            .map(|i| {
                let sign = |bit: u32| if i >> bit & 1 == 1 { half } else { -half };
                [center[0] + sign(0), center[1] + sign(1), center[2] + sign(2)]
            })
            .collect();
        let triangles = vec![
            [0, 2, 3],
            [0, 3, 1],
            [4, 5, 7],
            [4, 7, 6],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [0, 4, 6],
            [0, 6, 2],
            [1, 3, 7],
            [1, 7, 5],
        ];
        Part {
            name: "cube".to_string(),
            mesh: Mesh { positions, triangles },
            material: Material { color, ..Material::default() },
        }
    }

    fn decode(png_bytes: &[u8]) -> (u32, u32, Vec<u8>) {
        let mut reader = png::Decoder::new(png_bytes).read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgb);
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf)
    }

    fn pixel(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * w + x) * 3) as usize;
        [buf[i], buf[i + 1], buf[i + 2]]
    }

    #[test]
    fn cube_renders_to_a_two_by_two_sheet() {
        let opts = RenderOptions { size: 96, ..RenderOptions::default() };
        let part = cube([0.0; 3], 1.0, [0.72, 0.74, 0.78]);
        let (w, h, buf) = decode(&render_png(std::slice::from_ref(&part), &opts));
        assert_eq!((w, h), (2 * 96 + 1, 2 * 96 + 1));
        let bg = opts.background;
        assert_ne!(pixel(&buf, w, 48, 48), bg, "front view centre is covered");
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert_eq!(pixel(&buf, w, x, y), bg);
        }
        assert_ne!(pixel(&buf, w, 96, 10), bg, "divider column");

        let (rw, rh, rgba) = render_rgba(&[part], &opts);
        assert_eq!((rw, rh), (w, h));
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        assert_eq!(rgba[..4], [bg[0], bg[1], bg[2], 255]);
    }

    #[test]
    fn empty_scene_gives_background_and_labels() {
        let opts = RenderOptions { size: 64, ..RenderOptions::default() };
        let (w, h, buf) = decode(&render_png(&[], &opts));
        assert_eq!((w, h), (129, 129));
        assert_eq!(pixel(&buf, w, 32, 32), opts.background);
        assert!(buf.chunks_exact(3).any(|p| p == LABEL_RGB));

        let none = RenderOptions { views: Vec::new(), ..opts };
        let (w, h, buf) = decode(&render_png(&[], &none));
        assert_eq!((w, h), (64, 64));
        assert!(buf.chunks_exact(3).all(|p| p == none.background));
    }

    #[test]
    fn malformed_triangles_are_skipped() {
        let mut part = cube([0.0; 3], 1.0, [0.5; 3]);
        part.mesh.triangles.push([0, 1, 99]);
        part.mesh.positions.push([f64::NAN, 0.0, 0.0]);
        part.mesh.triangles.push([0, 1, 8]);
        let opts = RenderOptions { size: 32, views: vec![View::Iso], ..RenderOptions::default() };
        let (w, h, rgba) = render_rgba(&[part], &opts);
        assert_eq!((w, h, rgba.len()), (32, 32, 32 * 32 * 4));
    }

    /// Mean position of strongly red pixels inside one view cell.
    fn red_centroid(buf: &[u8], w: u32, size: u32, cell: (u32, u32)) -> (f64, f64) {
        let (mut sx, mut sy, mut count) = (0.0, 0.0, 0.0);
        for y in 0..size {
            for x in 0..size {
                let p = pixel(buf, w, cell.0 * (size + 1) + x, cell.1 * (size + 1) + y);
                if p[0] > 120 && p[1] < 60 && p[2] < 60 {
                    sx += x as f64;
                    sy += y as f64;
                    count += 1.0;
                }
            }
        }
        assert!(count > 0.0, "marker cube is visible in cell {cell:?}");
        (sx / count, sy / count)
    }

    #[test]
    fn views_are_oriented_as_documented() {
        // A small red marker sits at +X, +Y, +Z of a larger grey cube.
        let parts = [cube([0.0; 3], 1.0, [0.6; 3]), cube([1.2, 1.2, 1.2], 0.4, [1.0, 0.0, 0.0])];
        let size = 80;
        let mid = size as f64 / 2.0;
        let sheet = |views: Vec<View>| {
            let opts = RenderOptions { size, views, ..RenderOptions::default() };
            let (w, _, rgba) = render_rgba(&parts, &opts);
            let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            (w, rgb)
        };
        let (w, buf) = sheet(vec![View::Front, View::Right, View::Top, View::Iso]);
        let front = red_centroid(&buf, w, size, (0, 0));
        assert!(front.0 > mid && front.1 < mid, "front: +X right, +Z up");
        let right = red_centroid(&buf, w, size, (1, 0));
        assert!(right.0 > mid && right.1 < mid, "right: +Y right, +Z up");
        let top = red_centroid(&buf, w, size, (0, 1));
        assert!(top.0 > mid && top.1 < mid, "top: +X right, +Y up");
        let iso = red_centroid(&buf, w, size, (1, 1));
        assert!(iso.1 < mid, "iso: +Z up");

        let (w, buf) = sheet(vec![View::Back, View::Left]);
        let back = red_centroid(&buf, w, size, (0, 0));
        assert!(back.0 < mid && back.1 < mid, "back: +X left, +Z up");
        let left = red_centroid(&buf, w, size, (1, 0));
        assert!(left.0 < mid && left.1 < mid, "left: +Y left, +Z up");
    }
}
