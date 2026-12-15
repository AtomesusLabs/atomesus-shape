//! Tree-walking evaluator: runs parsed statements against the geometry kernel.

use crate::parser::{Arg, Expr, Node, Pos, Stmt};
use crate::{Output, ScriptError};
use shape_core::{analysis, csg, primitives, Material, Mesh, Part, Scene, Unit};
use std::collections::HashMap;
use std::rc::Rc;

const MAX_TRIANGLES: usize = 2_000_000;
const MAX_BOOLEANS: usize = 10_000;

type Res<T> = Result<T, ScriptError>;

fn err<T>(pos: Pos, message: impl Into<String>) -> Res<T> {
    Err(ScriptError { line: pos.0, col: pos.1, message: message.into() })
}

/// (name, parameters). A parameter written `name: default` is optional.
const FUNCS: &[(&str, &str)] = &[
    ("sqrt", "x"),
    ("sin", "deg"),
    ("cos", "deg"),
    ("tan", "deg"),
    ("abs", "x"),
    ("min", "a, b"),
    ("max", "a, b"),
    ("box", "x, y: x, z: x"),
    ("cylinder", "r, h, segments: 48"),
    ("cone", "r1, r2, h, segments: 48"),
    ("sphere", "r, segments: 48"),
    ("torus", "R, r, segments: 48"),
    ("prism", "points, h"),
    ("grid", "shape, nx, ny, dx, dy"),
    ("ring", "shape, count, radius"),
    ("row", "shape, count, dx"),
    ("volume", "s"),
    ("area", "s"),
    ("size", "s"),
    ("width", "s"),
    ("depth", "s"),
    ("height", "s"),
];

const METHODS: &[(&str, &str)] = &[
    ("move", "x: 0, y: 0, z: 0"),
    ("rotate", "x: 0, y: 0, z: 0"),
    ("scale", "x: 1, y: 1, z: 1"),
    ("mirror", "axis"),
    ("on", "other"),
    ("color", "hex"),
    ("material", "metallic: 0, roughness: 0.6"),
    ("name", "text"),
];

fn lookup(table: &[(&str, &'static str)], name: &str) -> Option<&'static str> {
    table.iter().find(|(n, _)| *n == name).map(|(_, sig)| *sig)
}

/// Returns ". Did you mean 'x'?" for the closest known name within two edits.
fn hint<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> String {
    let distance = |a: &str, b: &str| {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for i in 1..=a.len() {
            let mut diagonal = row[0];
            row[0] = i;
            for j in 1..=b.len() {
                let substitute = diagonal + usize::from(a[i - 1] != b[j - 1]);
                diagonal = row[j];
                row[j] = substitute.min(row[j] + 1).min(row[j - 1] + 1);
            }
        }
        row[b.len()]
    };
    let limit = name.chars().count().min(3);
    let best = known.map(|k| (distance(name, k), k)).filter(|(d, _)| *d < limit).min();
    best.map_or(String::new(), |(_, k)| format!(". Did you mean '{k}'?"))
}

#[derive(Clone)]
struct Shape {
    mesh: Rc<Mesh>,
    material: Material,
    name: String,
    /// True once `.name()` was used; assignment then keeps the name.
    named: bool,
}

#[derive(Clone)]
enum Value {
    Num(f64),
    Str(String),
    List(Vec<Value>),
    Shape(Shape),
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Num(_) => "a number",
        Value::Str(_) => "a string",
        Value::List(_) => "a list",
        Value::Shape(_) => "a shape",
    }
}

fn number(x: f64, pos: Pos) -> Res<Value> {
    if x.is_finite() {
        Ok(Value::Num(x))
    } else {
        err(pos, "result is not a finite number")
    }
}

fn format_number(x: f64) -> String {
    let text = format!("{x:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    match text {
        "0" | "-0" if x != 0.0 => format!("{x:e}"),
        "-0" => "0".to_string(),
        _ => text.to_string(),
    }
}

fn display(v: &Value) -> String {
    match v {
        Value::Num(x) => format_number(*x),
        Value::Str(s) => s.clone(),
        Value::List(items) => format!("[{}]", items.iter().map(display).collect::<Vec<_>>().join(", ")),
        Value::Shape(s) => {
            let size = display(&Value::List(extent(&s.mesh).map(Value::Num).to_vec()));
            format!("shape({} triangles, size {size})", s.mesh.triangle_count())
        }
    }
}

fn extent(mesh: &Mesh) -> [f64; 3] {
    analysis::bounds(mesh).map_or([0.0; 3], |b| b.size())
}

/// Parses "#rgb" or "#rrggbb" (sRGB) into linear RGB.
fn parse_color(text: &str) -> Option<[f32; 3]> {
    let hex = text.strip_prefix('#')?;
    if !(hex.len() == 3 || hex.len() == 6) || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let step = hex.len() / 3;
    let mut color = [0.0; 3];
    for (i, channel) in color.iter_mut().enumerate() {
        let digits = &hex[i * step..(i + 1) * step];
        let byte = u8::from_str_radix(&digits.repeat(3 - step), 16).ok()?;
        let c = f64::from(byte) / 255.0;
        let linear = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        *channel = linear as f32;
    }
    Some(color)
}

/// Evaluated arguments matched to a signature, with typed accessors.
struct Bound {
    what: String,
    params: Vec<&'static str>,
    vals: Vec<Option<(Value, Pos)>>,
    pos: Pos,
    positional: usize,
}

impl Bound {
    fn given(&self, i: usize) -> bool {
        self.vals[i].is_some()
    }

    fn count_given(&self) -> usize {
        self.vals.iter().flatten().count()
    }

    fn at(&self, i: usize) -> Pos {
        self.vals[i].as_ref().map_or(self.pos, |v| v.1)
    }

    fn fail<T>(&self, i: usize, problem: impl AsRef<str>) -> Res<T> {
        let message = format!("{}: argument '{}' {}", self.what, self.params[i], problem.as_ref());
        err(self.at(i), message)
    }

    fn wrong<T>(&self, i: usize, want: &str) -> Res<T> {
        let got = self.vals[i].as_ref().map_or("nothing", |v| kind(&v.0));
        self.fail(i, format!("must be {want}, got {got}"))
    }

    /// A number that passes `ok`; `default` when the argument was left out.
    fn checked(&self, i: usize, default: f64, ok: fn(f64) -> bool, want: &str) -> Res<f64> {
        match &self.vals[i] {
            None => Ok(default),
            Some((Value::Num(x), _)) if ok(*x) => Ok(*x),
            Some((Value::Num(x), _)) => self.fail(i, format!("must be {want}, got {}", format_number(*x))),
            Some(_) => self.wrong(i, "a number"),
        }
    }

    fn num(&self, i: usize) -> Res<f64> {
        self.checked(i, 0.0, |_| true, "")
    }

    fn positive(&self, i: usize) -> Res<f64> {
        self.checked(i, 1.0, |x| x > 0.0, "greater than 0")
    }

    fn count(&self, i: usize) -> Res<usize> {
        let ok = |x: f64| x >= 1.0 && x.fract() == 0.0;
        Ok(self.checked(i, 1.0, ok, "a whole number, 1 or more")? as usize)
    }

    fn segments(&self, i: usize) -> Res<u32> {
        Ok(self.checked(i, 48.0, |_| true, "")?.round().clamp(3.0, 512.0) as u32)
    }

    fn shape(&self, i: usize) -> Res<&Shape> {
        match &self.vals[i] {
            Some((Value::Shape(s), _)) => Ok(s),
            _ => self.wrong(i, "a shape"),
        }
    }

    fn text(&self, i: usize) -> Res<&str> {
        match &self.vals[i] {
            Some((Value::Str(s), _)) => Ok(s),
            _ => self.wrong(i, "a string"),
        }
    }

    /// A list of at least three `[x, y]` pairs.
    fn outline(&self, i: usize) -> Res<Vec<[f64; 2]>> {
        let pair = |v: &Value| match v {
            Value::List(xy) => match xy[..] {
                [Value::Num(x), Value::Num(y)] => Some([x, y]),
                _ => None,
            },
            _ => None,
        };
        let points = match &self.vals[i] {
            Some((Value::List(items), _)) => items.iter().map(pair).collect::<Option<Vec<_>>>(),
            _ => None,
        };
        match points {
            Some(points) if points.len() >= 3 => Ok(points),
            _ => self.fail(i, "must be a list of at least 3 [x, y] points"),
        }
    }
}

#[derive(Default)]
struct Interp {
    vars: HashMap<String, Value>,
    unit: Option<Unit>,
    shapes_made: bool,
    booleans: usize,
    parts: Vec<Part>,
    shown: Vec<(String, Rc<Mesh>)>,
    last: Option<(Shape, Pos)>,
    prints: Vec<String>,
}

/// Runs parsed statements and collects the scene and printed lines.
pub(crate) fn execute(stmts: &[Stmt]) -> Res<Output> {
    let mut it = Interp::default();
    it.vars.insert("pi".to_string(), Value::Num(std::f64::consts::PI));
    let mut any_show = false;
    for stmt in stmts {
        any_show |= matches!(stmt, Stmt::Show(_));
        it.statement(stmt)?;
    }
    if let (false, Some((shape, pos))) = (any_show, it.last.take()) {
        it.emit(shape, pos)?;
    }
    let total: usize = it.parts.iter().map(|p| p.mesh.triangle_count()).sum();
    if total > MAX_TRIANGLES {
        return err((1, 1), format!("output has {total} triangles (limit {MAX_TRIANGLES})"));
    }
    let scene = Scene { parts: it.parts, unit: it.unit.unwrap_or_default() };
    Ok(Output { scene, prints: it.prints })
}

impl Interp {
    fn statement(&mut self, stmt: &Stmt) -> Res<()> {
        match stmt {
            Stmt::Assign { name, value, pos } => {
                if name == "pi" {
                    return err(*pos, "cannot assign to the built-in constant 'pi'");
                }
                let mut value = self.eval(value)?;
                if let Value::Shape(shape) = &mut value {
                    if !shape.named {
                        shape.name = name.clone();
                    }
                    self.last = Some((shape.clone(), *pos));
                }
                self.vars.insert(name.clone(), value);
            }
            Stmt::Units(unit, pos) => {
                if self.unit.is_some() {
                    return err(*pos, "units can only be set once");
                }
                if self.shapes_made {
                    return err(*pos, "units must be set before any shapes are made");
                }
                self.unit = Some(match unit.as_str() {
                    "mm" => Unit::Millimetre,
                    "cm" => Unit::Centimetre,
                    "m" => Unit::Metre,
                    "in" => Unit::Inch,
                    _ => return err(*pos, format!("unknown unit '{unit}'. Use mm, cm, m or in")),
                });
            }
            Stmt::Show(items) => {
                for item in items {
                    match self.eval(item)? {
                        Value::Shape(shape) => self.emit(shape, item.pos)?,
                        other => return err(item.pos, format!("show expects shapes, got {}", kind(&other))),
                    }
                }
            }
            Stmt::Print(items) => {
                let values = items.iter().map(|n| self.eval(n)).collect::<Res<Vec<_>>>()?;
                self.prints.push(values.iter().map(display).collect::<Vec<_>>().join(" "));
            }
        }
        Ok(())
    }

    /// Adds a shape to the output, once, under a unique part name.
    fn emit(&mut self, shape: Shape, pos: Pos) -> Res<()> {
        let base = match shape.name.as_str() {
            "" => format!("part{}", self.parts.len() + 1),
            name => name.to_string(),
        };
        if shape.mesh.is_empty() {
            return err(pos, format!("shape '{base}' is empty, so there is nothing to output"));
        }
        if self.shown.iter().any(|(n, m)| *n == base && Rc::ptr_eq(m, &shape.mesh)) {
            return Ok(());
        }
        self.shown.push((base.clone(), shape.mesh.clone()));
        let taken = |name: &str| self.parts.iter().any(|p| p.name == name);
        let mut name = base.clone();
        let mut n = 2;
        while taken(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        let material = Material { name: name.clone(), ..shape.material };
        self.parts.push(Part { name, mesh: (*shape.mesh).clone(), material });
        Ok(())
    }

    fn eval(&mut self, node: &Node) -> Res<Value> {
        match &node.kind {
            Expr::Num(x) => Ok(Value::Num(*x)),
            Expr::Str(s) => Ok(Value::Str(s.clone())),
            Expr::List(items) => Ok(Value::List(items.iter().map(|n| self.eval(n)).collect::<Res<_>>()?)),
            Expr::Var(name) => match self.vars.get(name) {
                Some(value) => Ok(value.clone()),
                None if lookup(FUNCS, name).is_some() => {
                    err(node.pos, format!("'{name}' is a function; call it as {name}(...)"))
                }
                None => {
                    let known = self.vars.keys().map(String::as_str);
                    err(node.pos, format!("unknown variable '{name}'{}", hint(name, known)))
                }
            },
            Expr::Neg(inner) => match self.eval(inner)? {
                Value::Num(x) => Ok(Value::Num(-x)),
                other => err(node.pos, format!("cannot negate {}", kind(&other))),
            },
            Expr::Bin(op, left, right) => {
                let (a, b) = (self.eval(left)?, self.eval(right)?);
                match (*op, &a, &b) {
                    ("/", Value::Num(_), Value::Num(y)) if *y == 0.0 => err(node.pos, "division by zero"),
                    ("+", Value::Num(x), Value::Num(y)) => number(x + y, node.pos),
                    ("-", Value::Num(x), Value::Num(y)) => number(x - y, node.pos),
                    ("*", Value::Num(x), Value::Num(y)) => number(x * y, node.pos),
                    ("/", Value::Num(x), Value::Num(y)) => number(x / y, node.pos),
                    ("+" | "-" | "&", Value::Shape(a), Value::Shape(b)) => {
                        Ok(Value::Shape(self.boolean(op, a, b, node.pos)?))
                    }
                    _ => err(node.pos, format!("cannot use '{op}' on {} and {}", kind(&a), kind(&b))),
                }
            }
            Expr::Call(name, args) => self.call(name, args, node.pos),
            Expr::Method(target, name, args) => {
                let target = self.eval(target)?;
                self.method(target, name, args, node.pos)
            }
        }
    }

    /// Evaluates arguments and matches them to the parameters in `sig`.
    fn bind(&mut self, what: String, sig: &'static str, args: &[Arg], pos: Pos) -> Res<Bound> {
        let specs: Vec<&str> = sig.split(", ").collect();
        let params: Vec<&str> = specs.iter().map(|s| s.split(':').next().unwrap_or(s)).collect();
        let expected = format!("Expected {what}({sig})");
        let mut vals: Vec<Option<(Value, Pos)>> = vec![None; params.len()];
        let mut positional = 0;
        for (i, arg) in args.iter().enumerate() {
            let slot = match &arg.name {
                Some(name) => match params.iter().position(|p| p == name) {
                    Some(slot) => slot,
                    None => {
                        let near = hint(name, params.iter().copied());
                        return err(arg.pos, format!("{what} has no argument '{name}'{near}. {expected}"));
                    }
                },
                None if positional < i => {
                    return err(arg.pos, format!("{what}: positional arguments must come before named ones"));
                }
                None if i >= params.len() => {
                    let (most, got) = (params.len(), args.len());
                    return err(arg.pos, format!("{what} takes at most {most} argument(s), got {got}. {expected}"));
                }
                None => {
                    positional += 1;
                    i
                }
            };
            if vals[slot].is_some() {
                return err(arg.pos, format!("{what}: argument '{}' is given twice", params[slot]));
            }
            vals[slot] = Some((self.eval(&arg.value)?, arg.value.pos));
        }
        for (i, spec) in specs.iter().enumerate() {
            if vals[i].is_none() && !spec.contains(':') {
                return err(pos, format!("{what} is missing argument '{}'. {expected}", params[i]));
            }
        }
        Ok(Bound { what, params, vals, pos, positional })
    }

    /// Wraps a fresh mesh as a shape, enforcing the triangle limit.
    fn solid(&mut self, mesh: Rc<Mesh>, like: Option<&Shape>, pos: Pos) -> Res<Shape> {
        if mesh.triangle_count() > MAX_TRIANGLES {
            let count = mesh.triangle_count();
            return err(pos, format!("shape has {count} triangles (limit {MAX_TRIANGLES})"));
        }
        self.shapes_made = true;
        let material = like.map_or_else(Material::default, |s| s.material.clone());
        Ok(Shape { mesh, material, name: String::new(), named: false })
    }

    /// Union, difference or intersection; the result keeps `a`'s material.
    fn boolean(&mut self, op: &str, a: &Shape, b: &Shape, pos: Pos) -> Res<Shape> {
        self.booleans += 1;
        if self.booleans > MAX_BOOLEANS {
            return err(pos, format!("too many boolean operations (limit {MAX_BOOLEANS})"));
        }
        let mesh = match (op, a.mesh.is_empty(), b.mesh.is_empty()) {
            ("+", true, _) => b.mesh.clone(),
            ("+" | "-", _, true) => a.mesh.clone(),
            (_, true, _) | (_, _, true) => Rc::new(Mesh::new()),
            ("+", ..) => Rc::new(csg::union(&a.mesh, &b.mesh)),
            ("-", ..) => Rc::new(csg::difference(&a.mesh, &b.mesh)),
            _ => Rc::new(csg::intersection(&a.mesh, &b.mesh)),
        };
        self.solid(mesh, Some(a), pos)
    }

    /// Unions pattern copies pairwise so intermediate meshes stay small.
    fn pattern(&mut self, source: &Shape, count: f64, place: impl Fn(usize) -> Mesh, pos: Pos) -> Res<Value> {
        if count > MAX_BOOLEANS as f64 {
            return err(pos, format!("pattern has too many copies (limit {MAX_BOOLEANS})"));
        }
        if count * source.mesh.triangle_count() as f64 > MAX_TRIANGLES as f64 {
            return err(pos, format!("pattern would exceed {MAX_TRIANGLES} triangles"));
        }
        let copy = |i| Shape { mesh: Rc::new(place(i)), ..source.clone() };
        let mut level: Vec<Shape> = (0..count as usize).map(copy).collect();
        while level.len() > 1 {
            let mut next = Vec::with_capacity(level.len() / 2 + 1);
            for pair in level.chunks(2) {
                next.push(match pair {
                    [a, b] => self.boolean("+", a, b, pos)?,
                    _ => pair[0].clone(),
                });
            }
            level = next;
        }
        let mesh = level.swap_remove(0).mesh;
        Ok(Value::Shape(self.solid(mesh, Some(source), pos)?))
    }

    fn call(&mut self, name: &str, args: &[Arg], pos: Pos) -> Res<Value> {
        let Some(sig) = lookup(FUNCS, name) else {
            let near = hint(name, FUNCS.iter().map(|f| f.0));
            return err(pos, format!("unknown function '{name}'{near}"));
        };
        let a = self.bind(name.to_string(), sig, args, pos)?;
        let spacing = |i: usize, n: usize| match a.num(i)? {
            d if d == 0.0 && n > 1 => a.fail(i, "must not be 0"),
            d => Ok(d),
        };
        let mesh = match name {
            "sqrt" if a.num(0)? < 0.0 => return a.fail(0, "must not be negative"),
            "sqrt" => return number(a.num(0)?.sqrt(), pos),
            "sin" => return number(a.num(0)?.to_radians().sin(), pos),
            "cos" => return number(a.num(0)?.to_radians().cos(), pos),
            "tan" => return number(a.num(0)?.to_radians().tan(), pos),
            "abs" => return number(a.num(0)?.abs(), pos),
            "min" => return number(a.num(0)?.min(a.num(1)?), pos),
            "max" => return number(a.num(0)?.max(a.num(1)?), pos),
            "volume" => return number(analysis::volume(&a.shape(0)?.mesh), pos),
            "area" => return number(analysis::surface_area(&a.shape(0)?.mesh), pos),
            "size" => return Ok(Value::List(extent(&a.shape(0)?.mesh).map(Value::Num).to_vec())),
            "width" => return number(extent(&a.shape(0)?.mesh)[0], pos),
            "depth" => return number(extent(&a.shape(0)?.mesh)[1], pos),
            "height" => return number(extent(&a.shape(0)?.mesh)[2], pos),
            "grid" => {
                let (source, nx, ny) = (a.shape(0)?.clone(), a.count(1)?, a.count(2)?);
                let (dx, dy) = (spacing(3, nx)?, spacing(4, ny)?);
                let place = |i: usize| {
                    let x = ((i % nx) as f64 - (nx - 1) as f64 / 2.0) * dx;
                    let y = ((i / nx) as f64 - (ny - 1) as f64 / 2.0) * dy;
                    source.mesh.translated([x, y, 0.0])
                };
                return self.pattern(&source, nx as f64 * ny as f64, place, pos);
            }
            "row" => {
                let (source, n) = (a.shape(0)?.clone(), a.count(1)?);
                let dx = spacing(2, n)?;
                let place = |i: usize| source.mesh.translated([(i as f64 - (n - 1) as f64 / 2.0) * dx, 0.0, 0.0]);
                return self.pattern(&source, n as f64, place, pos);
            }
            "ring" => {
                let (source, n, radius) = (a.shape(0)?.clone(), a.count(1)?, a.num(2)?);
                let moved = source.mesh.translated([radius, 0.0, 0.0]);
                let place = |i: usize| match i {
                    0 => moved.clone(),
                    _ => moved.rotated_deg([0.0, 0.0, 1.0], i as f64 * 360.0 / n as f64),
                };
                return self.pattern(&source, n as f64, place, pos);
            }
            "box" => {
                if a.given(1) != a.given(2) {
                    return err(pos, "box expects box(x, y, z) or box(s)");
                }
                let x = a.positive(0)?;
                let (y, z) = if a.given(1) { (a.positive(1)?, a.positive(2)?) } else { (x, x) };
                primitives::cuboid(x, y, z)
            }
            "cylinder" => primitives::cylinder(a.positive(0)?, a.positive(1)?, a.segments(2)?),
            "cone" => {
                let radius = |i| a.checked(i, 0.0, |x| x >= 0.0, "0 or greater");
                let (r1, r2) = (radius(0)?, radius(1)?);
                if r1 + r2 == 0.0 {
                    return err(pos, "cone: 'r1' and 'r2' cannot both be 0");
                }
                primitives::cone(r1, r2, a.positive(2)?, a.segments(3)?)
            }
            "sphere" => {
                let segments = a.segments(1)?;
                primitives::sphere(a.positive(0)?, segments, (segments / 2).max(2))
            }
            "torus" => {
                let (major, minor, segments) = (a.positive(0)?, a.positive(1)?, a.segments(2)?);
                if minor >= major {
                    return a.fail(1, "must be smaller than 'R'");
                }
                primitives::torus(major, minor, segments, (segments / 2).max(3))
            }
            _ => {
                let (points, h) = (a.outline(0)?, a.positive(1)?);
                let cross = |i: usize| {
                    let (p, q) = (points[i], points[(i + 1) % points.len()]);
                    p[0] * q[1] - q[0] * p[1]
                };
                if (0..points.len()).map(cross).sum::<f64>().abs() < 1e-12 {
                    return a.fail(0, "must enclose an area");
                }
                primitives::prism(&points, h)
            }
        };
        Ok(Value::Shape(self.solid(Rc::new(mesh), None, pos)?))
    }

    fn method(&mut self, target: Value, name: &str, args: &[Arg], pos: Pos) -> Res<Value> {
        let Some(sig) = lookup(METHODS, name) else {
            let near = hint(name, METHODS.iter().map(|m| m.0));
            return err(pos, format!("unknown method '.{name}'{near}"));
        };
        let Value::Shape(mut shape) = target else {
            return err(pos, format!("cannot call .{name}() on {}; methods work on shapes", kind(&target)));
        };
        let a = self.bind(format!(".{name}"), sig, args, pos)?;
        let unit_range = |i: usize, current: f32| {
            let ok = |x: f64| (0.0..=1.0).contains(&x);
            a.checked(i, f64::from(current), ok, "between 0 and 1").map(|x| x as f32)
        };
        let mesh = match name {
            "move" => shape.mesh.translated([a.num(0)?, a.num(1)?, a.num(2)?]),
            "rotate" => {
                let mut mesh = (*shape.mesh).clone();
                for axis in 0..3 {
                    let degrees = a.num(axis)?;
                    if degrees != 0.0 {
                        let mut direction = [0.0; 3];
                        direction[axis] = 1.0;
                        mesh = mesh.rotated_deg(direction, degrees);
                    }
                }
                mesh
            }
            "scale" if a.positional == 1 && a.count_given() == 1 => shape.mesh.scaled([a.positive(0)?; 3]),
            "scale" => shape.mesh.scaled([a.positive(0)?, a.positive(1)?, a.positive(2)?]),
            "mirror" => match a.text(0)? {
                "x" => shape.mesh.mirrored(0),
                "y" => shape.mesh.mirrored(1),
                "z" => shape.mesh.mirrored(2),
                other => return a.fail(0, format!("must be \"x\", \"y\" or \"z\", got \"{other}\"")),
            },
            "on" => {
                let centre = |m: &Mesh| analysis::bounds(m).map_or([0.0; 3], |b| b.center());
                let (base, own) = (&a.shape(0)?.mesh, &shape.mesh);
                let (to, from) = (centre(base), centre(own));
                let lift = (extent(base)[2] + extent(own)[2]) / 2.0;
                own.translated([to[0] - from[0], to[1] - from[1], to[2] - from[2] + lift])
            }
            "color" => {
                let text = a.text(0)?;
                let Some(color) = parse_color(text) else {
                    return a.fail(0, format!("must look like \"#rrggbb\" or \"#rgb\", got \"{text}\""));
                };
                shape.material.color = color;
                return Ok(Value::Shape(shape));
            }
            "material" => {
                shape.material.metallic = unit_range(0, shape.material.metallic)?;
                shape.material.roughness = unit_range(1, shape.material.roughness)?;
                return Ok(Value::Shape(shape));
            }
            _ => {
                let text = a.text(0)?.trim();
                if text.is_empty() {
                    return a.fail(0, "must not be empty");
                }
                (shape.name, shape.named) = (text.to_string(), true);
                return Ok(Value::Shape(shape));
            }
        };
        if mesh.positions.iter().flatten().any(|c| !c.is_finite()) {
            return err(pos, "result is not a finite number");
        }
        shape.mesh = Rc::new(mesh);
        Ok(Value::Shape(shape))
    }
}
