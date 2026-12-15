//! The Atomesus Shape modeling language: lexer, parser and evaluator.
//!
//! [`run`] turns script text into a [`shape_core::Scene`] plus any printed
//! lines. See `docs/language.md` or [`REFERENCE`] for the language itself.

mod eval;
mod lexer;
mod parser;

/// What a successful script run produces.
#[derive(Clone, Debug)]
pub struct Output {
    /// The parts chosen by `show`, and the script's unit.
    pub scene: shape_core::Scene,
    /// One entry per `print` statement, in order.
    pub prints: Vec<String>,
}

/// A script failure with the position of the offending token.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}, col {}: {}", self.line, self.col, self.message)
    }
}

impl std::error::Error for ScriptError {}

/// Runs a script. On failure nothing is produced and the error carries the
/// line and column of the offending token.
pub fn run(source: &str) -> Result<Output, ScriptError> {
    let stmts = parser::parse(lexer::lex(source)?)?;
    eval::execute(&stmts)
}

/// Compact plain-text language reference, sized for an agent's context.
pub const REFERENCE: &str = "\
Shape language. One statement per line; # starts a comment. A line continues
inside ( ) or [ ] and after a trailing operator. Lengths use the script unit,
angles are degrees, Z is up. Primitives are centred on the origin (prism keeps
its outline's X and Y and is centred in Z).

Statements
  name = expr            assign; also += -= *= /= &=
  units mm               mm (default), cm, m or in; once, before any shape
  show a, b              output these shapes as parts; with no show statement
                         the last shape assigned is output
  print expr             add a line to the run report

Values: numbers (12, -3.5, 1e-3), strings (\"x\"), lists ([1, 2]), shapes.
Numbers: + - * / unary - ( ), pi, sqrt(x) abs(x) min(a, b) max(a, b),
sin(deg) cos(deg) tan(deg).

Shapes (arguments positional or named, e.g. cylinder(r: 3, h: 20))
  box(x, y, z) or box(s)   cylinder(r, h)   cone(r1, r2, h)   sphere(r)
  torus(R, r)              prism([[x, y], ...], h)
  Round shapes accept segments: n (default 48, range 3 to 512).

Combine shapes: a + b union, a - b difference, a & b intersection.

Methods return a new shape and chain
  .move(x, y, z)  missing values are 0, so .move(z: 5) works
  .rotate(x:, y:, z:)  degrees about the origin, applied x then y then z
  .scale(s) or .scale(x, y, z)     .mirror(\"x\")  also \"y\", \"z\"
  .on(other)  sit centred on top of other
  .color(\"#rrggbb\")   .material(metallic: 0.8, roughness: 0.3)
  .name(\"part\")  part name; the default is the variable name

Patterns (copies are joined into one shape)
  grid(shape, nx, ny, dx, dy)   row(shape, count, dx)   both centred
  ring(shape, count, radius)    around Z, copies turned to face outward

Measure (numbers): volume(s) area(s) width(s) depth(s) height(s);
size(s) gives [x, y, z].

Errors report line and column, and nothing is written.

Example
  plate = box(60, 40, 5)
  plate -= grid(cylinder(3, 20), 2, 2, 50, 30)
  knob = sphere(6).on(plate).color(\"#cc3300\")
  print volume(plate)
  show plate, knob
";
