//! End-to-end tests: scripts in, scenes, printed lines and errors out.

use shape_core::{bounds, topology, volume, Part, Unit};
use shape_lang::{run, REFERENCE};
use std::f64::consts::PI;

fn parts(src: &str) -> Vec<Part> {
    run(src).unwrap_or_else(|e| panic!("{e}\n{src}")).scene.parts
}

fn prints(src: &str) -> Vec<String> {
    run(src).unwrap_or_else(|e| panic!("{e}\n{src}")).prints
}

/// Evaluates one numeric expression after an optional setup line.
fn num(setup: &str, expr: &str) -> f64 {
    prints(&format!("{setup}\nprint {expr}"))[0].parse().unwrap()
}

fn fails(src: &str) -> String {
    run(src).err().unwrap_or_else(|| panic!("expected an error:\n{src}")).to_string()
}

fn close(actual: f64, expected: f64, relative: f64) {
    assert!((actual - expected).abs() <= relative * expected.abs().max(1e-9), "{actual} vs {expected}");
}

fn names(src: &str) -> Vec<String> {
    parts(src).into_iter().map(|p| p.name).collect()
}

/// Bounding box as (min, max) of the only part.
fn extent(src: &str) -> ([f64; 3], [f64; 3]) {
    let b = bounds(&parts(src)[0].mesh).unwrap();
    (b.min.map(|v| (v * 1e6).round() / 1e6), b.max.map(|v| (v * 1e6).round() / 1e6))
}

const PLATE: &str = "# A mounting plate with four holes
units mm

plate = box(60, 40, 5)
hole = cylinder(3, 20)

plate -= grid(hole, 2, 2, 50, 30)
plate = plate.color(\"#7a8ca3\").name(\"plate\")

show plate
";

#[test]
fn documented_example_builds_a_watertight_plate() {
    let out = run(PLATE).unwrap();
    assert_eq!(out.scene.unit, Unit::Millimetre);
    assert_eq!(out.scene.parts.len(), 1);
    let plate = &out.scene.parts[0];
    assert_eq!(plate.name, "plate");
    assert!(topology(&plate.mesh).watertight);
    close(volume(&plate.mesh), 60.0 * 40.0 * 5.0 - 4.0 * PI * 9.0 * 5.0, 0.03);
    let srgb = |byte: f64| ((byte / 255.0 + 0.055) / 1.055_f64).powf(2.4) as f32;
    assert_eq!(plate.material.color, [srgb(122.0), srgb(140.0), srgb(163.0)]);
}

#[test]
fn reference_example_runs_and_is_compact() {
    let example: String = REFERENCE.split("Example\n").nth(1).unwrap().to_string();
    assert_eq!(names(&example), ["plate", "knob"]);
    let words = REFERENCE.split_whitespace().count();
    assert!((200..=420).contains(&words), "{words} words");
}

#[test]
fn arithmetic_and_builtins() {
    assert_eq!(prints("print 1 + 2 * 3 - 8 / 4, -(2 + 3), 1e-3, 2.5")[0], "5 -5 0.001 2.5");
    assert_eq!(prints("print sqrt(16), abs(-3), min(2, 5), max(2, 5)")[0], "4 3 2 5");
    close(num("", "sin(30) + cos(60) + tan(45)"), 2.0, 1e-9);
    close(num("", "pi"), PI, 1e-6);
    assert_eq!(prints("a = 10\na += 5\na -= 3\na *= 4\na /= 6\nprint a")[0], "8");
    assert_eq!(prints("print \"size\", [1, [2.5, 3]], 1e-9")[0], "size [1, [2.5, 3]] 1e-9");
}

#[test]
fn primitives_have_expected_volumes() {
    close(num("", "volume(box(2, 3, 4))"), 24.0, 1e-9);
    close(num("", "volume(box(3))"), 27.0, 1e-9);
    close(num("", "volume(cylinder(r: 3, h: 20, segments: 256))"), PI * 9.0 * 20.0, 1e-3);
    close(num("", "volume(cone(4, 0, 6, segments: 256))"), PI * 16.0 * 6.0 / 3.0, 1e-3);
    close(num("", "volume(cone(0, 4, 6, segments: 256))"), PI * 16.0 * 6.0 / 3.0, 1e-3);
    close(num("", "volume(sphere(5, segments: 256))"), 4.0 / 3.0 * PI * 125.0, 1e-3);
    close(num("", "volume(torus(10, 2, segments: 256))"), 2.0 * PI * PI * 10.0 * 4.0, 1e-3);
    close(num("", "volume(prism([[0,0], [10,0], [5,8]], 2))"), 80.0, 1e-9);
    close(num("", "volume(prism([[5,8], [10,0], [0,0]], 2))"), 80.0, 1e-9);
    for shape in
        ["cylinder(2, 3)", "cone(2, 1, 3)", "sphere(2)", "torus(5, 1)", "prism([[0,0],[4,0],[4,4],[2,1],[0,4]], 2)"]
    {
        assert!(topology(&parts(&format!("s = {shape}"))[0].mesh).watertight, "{shape}");
    }
}

#[test]
fn segments_default_and_clamp() {
    let tris = |src: &str| parts(src)[0].mesh.triangle_count();
    assert_eq!(tris("c = cylinder(1, 1)"), 4 * 48);
    assert_eq!(tris("c = cylinder(1, 1, segments: 1)"), 4 * 3);
    assert_eq!(tris("c = cylinder(1, 1, 9999)"), 4 * 512);
}

#[test]
fn boolean_operators() {
    let setup = "a = box(10)\nb = box(10).move(5, 0, 0)";
    close(num(setup, "volume(a + b)"), 1500.0, 1e-6);
    close(num(setup, "volume(a - b)"), 500.0, 1e-6);
    close(num(setup, "volume(a & b)"), 500.0, 1e-6);
    close(num(&format!("{setup}\na &= b\na += box(2).move(20, 0, 0)"), "volume(a)"), 508.0, 1e-6);
    let cut = &parts("a = box(10) - sphere(6)")[0];
    assert!(topology(&cut.mesh).watertight);
    // The left operand's material survives; an empty result cannot be shown.
    assert_eq!(parts("a = box(4).material(metallic: 1) - box(2)")[0].material.metallic, 1.0);
    assert_eq!(fails("a = box(1) - box(2)"), "line 1, col 1: shape 'a' is empty, so there is nothing to output");
    assert_eq!(
        prints("e = box(1) - box(2)\nprint volume(e + box(2)), size(e), e\nshow box(1)")[0],
        "8 [0, 0, 0] shape(0 triangles, size [0, 0, 0])"
    );
}

#[test]
fn transform_methods() {
    assert_eq!(extent("a = box(2, 4, 6).move(1, 2, 3)"), ([0.0, 0.0, 0.0], [2.0, 4.0, 6.0]));
    assert_eq!(extent("a = box(2).move(z: 5)"), ([-1.0, -1.0, 4.0], [1.0, 1.0, 6.0]));
    assert_eq!(extent("a = box(2, 4, 6).rotate(z: 90)"), ([-2.0, -1.0, -3.0], [2.0, 1.0, 3.0]));
    // x is applied before z: the long Z side ends up along X.
    assert_eq!(extent("a = box(2, 4, 6).rotate(x: 90, z: 90)"), ([-3.0, -1.0, -2.0], [3.0, 1.0, 2.0]));
    assert_eq!(extent("a = box(2).scale(3)"), ([-3.0; 3], [3.0; 3]));
    assert_eq!(extent("a = box(2).scale(1, 2, 3)"), ([-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]));
    assert_eq!(extent("a = box(2).scale(z: 4)"), ([-1.0, -1.0, -4.0], [1.0, 1.0, 4.0]));
    assert_eq!(extent("a = box(2).move(5, 6, 7).mirror(\"x\")"), ([-6.0, 5.0, 6.0], [-4.0, 7.0, 8.0]));
    close(num("a = cone(2, 0, 3).move(1, 0, 0)", "volume(a.mirror(\"z\"))"), PI * 4.0, 0.01);
    let on = "base = box(10, 10, 2).move(3, 4, 5)\nknob = box(2, 2, 4).move(-9, 0, 0).on(base)\nshow knob";
    assert_eq!(extent(on), ([2.0, 3.0, 6.0], [4.0, 5.0, 10.0]));
}

#[test]
fn appearance_methods() {
    let part = &parts("a = box(1).color(\"#fff\").material(metallic: 0.8, roughness: 0.3)")[0];
    assert_eq!(part.material.color, [1.0, 1.0, 1.0]);
    assert_eq!((part.material.metallic, part.material.roughness), (0.8, 0.3));
    let part = &parts("a = box(1).color(\"#000080\").material(roughness: 1)")[0];
    assert_eq!(part.material.color[..2], [0.0, 0.0]);
    assert!((part.material.color[2] - 0.2158).abs() < 1e-3);
    assert_eq!((part.material.metallic, part.material.roughness), (0.0, 1.0));
    // Appearance and names survive transforms.
    let part = &parts("a = box(1).color(\"#f00\").name(\"red\")\nb = a.move(z: 2)")[0];
    assert_eq!((part.name.as_str(), part.material.color), ("red", [1.0, 0.0, 0.0]));
}

#[test]
fn patterns() {
    let hole = "h = cylinder(1, 2, segments: 64)\n";
    let one = PI * 2.0;
    close(num(hole, "volume(grid(h, 3, 2, 10, 20))"), 6.0 * one, 2e-3);
    assert_eq!(extent("g = grid(box(2), 3, 2, 10, 20)"), ([-11.0, -11.0, -1.0], [11.0, 11.0, 1.0]));
    close(num(hole, "volume(row(h, 4, 5))"), 4.0 * one, 2e-3);
    assert_eq!(extent("r = row(box(2), 4, 5)"), ([-8.5, -1.0, -1.0], [8.5, 1.0, 1.0]));
    close(num(hole, "volume(ring(h, 5, 10))"), 5.0 * one, 2e-3);
    assert_eq!(extent("r = ring(box(4, 2, 2), 4, 10)"), ([-12.0, -12.0, -1.0], [12.0, 12.0, 1.0]));
    assert_eq!(extent("r = ring(box(4, 2, 2), 1, 10)"), ([8.0, -1.0, -1.0], [12.0, 1.0, 1.0]));
    // Overlapping copies fuse instead of double counting.
    close(num("", "volume(row(box(4), 3, 2))"), 8.0 * 16.0, 1e-6);
    assert!(topology(&parts("g = grid(sphere(2, segments: 12), 2, 2, 3, 3)")[0].mesh).watertight);
}

#[test]
fn measuring_functions() {
    let setup = "b = box(2, 3, 4).move(9, 9, 9)";
    assert_eq!(prints(&format!("{setup}\nprint size(b)\nprint width(b), depth(b), height(b)")), ["[2, 3, 4]", "2 3 4"]);
    close(num(setup, "area(b)"), 52.0, 1e-9);
    close(num(setup, "volume(b) / width(b)"), 12.0, 1e-9);
}

#[test]
fn units_directive() {
    assert_eq!(run("a = box(1)").unwrap().scene.unit, Unit::Millimetre);
    for (name, unit) in [("mm", Unit::Millimetre), ("cm", Unit::Centimetre), ("m", Unit::Metre), ("in", Unit::Inch)] {
        assert_eq!(run(&format!("x = 2\nunits {name}\na = box(x)")).unwrap().scene.unit, unit);
    }
    assert_eq!(fails("units km"), "line 1, col 7: unknown unit 'km'. Use mm, cm, m or in");
    assert_eq!(fails("units mm\nunits cm"), "line 2, col 7: units can only be set once");
    assert_eq!(fails("a = box(1)\nunits cm"), "line 2, col 7: units must be set before any shapes are made");
}

#[test]
fn show_rules() {
    assert_eq!(names("a = box(1)\nb = sphere(1)\nn = 3"), ["b"]);
    assert_eq!(names("a = box(1)\nb = sphere(1)\nshow a"), ["a"]);
    assert_eq!(names("a = box(1)\nb = sphere(1)\nshow b, a\nshow a, b, a"), ["b", "a"]);
    assert_eq!(names("a = box(1)\nb = a\nc = a.name(\"lid\")\nshow a, b, c, c.move(z: 1)"), ["a", "b", "lid", "lid_2"]);
    assert_eq!(names("a = box(1)\nshow a + sphere(1), box(2), a.move(z: 3)"), ["part1", "part2", "a"]);
    assert_eq!(names("a = box(1).name(\"base\")\na -= box(0.5)"), ["a"]);
    assert!(parts("print 1 + 1").is_empty());
    assert_eq!(parts("a = box(1)")[0].material.name, "a");
    assert_eq!(fails("a = 1\nshow a"), "line 2, col 6: show expects shapes, got a number");
}

#[test]
fn unknown_names_get_hints() {
    assert_eq!(
        fails("a = 1\n\nhole = cylnder(3, 20)"),
        "line 3, col 8: unknown function 'cylnder'. Did you mean 'cylinder'?"
    );
    assert_eq!(fails("a = frobnicate(3)"), "line 1, col 5: unknown function 'frobnicate'");
    assert_eq!(fails("plate = box(1)\nshow plat"), "line 2, col 6: unknown variable 'plat'. Did you mean 'plate'?");
    assert_eq!(fails("a = q"), "line 1, col 5: unknown variable 'q'");
    assert_eq!(fails("a = box(1).rotat(z: 5)"), "line 1, col 12: unknown method '.rotat'. Did you mean 'rotate'?");
    assert_eq!(fails("a = box(1).explode()"), "line 1, col 12: unknown method '.explode'");
    assert_eq!(
        fails("a = cylinder(3, 20, segmets: 8)"),
        "line 1, col 21: cylinder has no argument 'segmets'. Did you mean 'segments'?. Expected cylinder(r, h, segments: 48)"
    );
    assert_eq!(fails("a = box"), "line 1, col 5: 'box' is a function; call it as box(...)");
}

#[test]
fn argument_errors() {
    assert_eq!(
        fails("a = cylinder(3)"),
        "line 1, col 5: cylinder is missing argument 'h'. Expected cylinder(r, h, segments: 48)"
    );
    assert_eq!(
        fails("a = sphere(1, 2, 3)"),
        "line 1, col 18: sphere takes at most 2 argument(s), got 3. Expected sphere(r, segments: 48)"
    );
    assert_eq!(fails("a = cylinder(3, r: 4)"), "line 1, col 17: cylinder: argument 'r' is given twice");
    assert_eq!(
        fails("a = cylinder(r: 3, 4)"),
        "line 1, col 20: cylinder: positional arguments must come before named ones"
    );
    assert_eq!(
        fails("a = cylinder(\"3\", 4)"),
        "line 1, col 14: cylinder: argument 'r' must be a number, got a string"
    );
    assert_eq!(fails("a = volume(3)"), "line 1, col 12: volume: argument 's' must be a shape, got a number");
    assert_eq!(fails("a = box(1).move(\"up\")"), "line 1, col 17: .move: argument 'x' must be a number, got a string");
    assert_eq!(
        fails("a = box(1).move(1, 2, 3, 4)"),
        "line 1, col 26: .move takes at most 3 argument(s), got 4. Expected .move(x: 0, y: 0, z: 0)"
    );
    assert_eq!(fails("a = box(1).on()"), "line 1, col 12: .on is missing argument 'other'. Expected .on(other)");
    assert_eq!(fails("a = box(1).color(5)"), "line 1, col 18: .color: argument 'hex' must be a string, got a number");
    assert_eq!(fails("a = box(1, 2)"), "line 1, col 5: box expects box(x, y, z) or box(s)");
    assert_eq!(
        fails("a = prism([[0, 0], [1, 0]], 2)"),
        "line 1, col 11: prism: argument 'points' must be a list of at least 3 [x, y] points"
    );
    assert_eq!(
        fails("a = prism([1, 2, 3], 2)"),
        "line 1, col 11: prism: argument 'points' must be a list of at least 3 [x, y] points"
    );
}

#[test]
fn value_errors() {
    assert_eq!(fails("a = box(0)"), "line 1, col 9: box: argument 'x' must be greater than 0, got 0");
    assert_eq!(fails("a = cylinder(3, -2)"), "line 1, col 17: cylinder: argument 'h' must be greater than 0, got -2");
    assert_eq!(fails("a = cone(-1, 0, 2)"), "line 1, col 10: cone: argument 'r1' must be 0 or greater, got -1");
    assert_eq!(fails("a = cone(0, 0, 2)"), "line 1, col 5: cone: 'r1' and 'r2' cannot both be 0");
    assert_eq!(fails("a = torus(2, 3)"), "line 1, col 14: torus: argument 'r' must be smaller than 'R'");
    assert_eq!(
        fails("a = prism([[0,0], [1,1], [2,2]], 2)"),
        "line 1, col 11: prism: argument 'points' must enclose an area"
    );
    assert_eq!(fails("a = box(1).scale(0)"), "line 1, col 18: .scale: argument 'x' must be greater than 0, got 0");
    assert_eq!(
        fails("a = box(1).mirror(\"w\")"),
        "line 1, col 19: .mirror: argument 'axis' must be \"x\", \"y\" or \"z\", got \"w\""
    );
    assert_eq!(
        fails("a = box(1).color(\"red\")"),
        "line 1, col 18: .color: argument 'hex' must look like \"#rrggbb\" or \"#rgb\", got \"red\""
    );
    assert_eq!(
        fails("a = box(1).material(metallic: 2)"),
        "line 1, col 31: .material: argument 'metallic' must be between 0 and 1, got 2"
    );
    assert_eq!(fails("a = box(1).name(\" \")"), "line 1, col 17: .name: argument 'text' must not be empty");
    assert_eq!(
        fails("a = grid(box(1), 2.5, 2, 3, 3)"),
        "line 1, col 18: grid: argument 'nx' must be a whole number, 1 or more, got 2.5"
    );
    assert_eq!(
        fails("a = row(box(1), 0, 3)"),
        "line 1, col 17: row: argument 'count' must be a whole number, 1 or more, got 0"
    );
    assert_eq!(fails("a = row(box(1), 3, 0)"), "line 1, col 20: row: argument 'dx' must not be 0");
    assert_eq!(fails("a = sqrt(-4)"), "line 1, col 10: sqrt: argument 'x' must not be negative");
}

#[test]
fn operator_errors() {
    assert_eq!(fails("a = 1 / (2 - 2)"), "line 1, col 7: division by zero");
    assert_eq!(fails("a = 1e308 * 10"), "line 1, col 11: result is not a finite number");
    assert_eq!(
        fails("a = box(1).move(1e308, 0, 0).move(1e308, 0, 0)"),
        "line 1, col 30: result is not a finite number"
    );
    assert_eq!(fails("a = box(1) * 2"), "line 1, col 12: cannot use '*' on a shape and a number");
    assert_eq!(fails("a = 1 & 2"), "line 1, col 7: cannot use '&' on a number and a number");
    assert_eq!(fails("a = \"x\" + 1"), "line 1, col 9: cannot use '+' on a string and a number");
    assert_eq!(fails("a = 2\na -= box(1)"), "line 2, col 3: cannot use '-' on a number and a shape");
    assert_eq!(fails("a = -box(1)"), "line 1, col 5: cannot negate a shape");
    assert_eq!(fails("a = 3\nb = a.move(1)"), "line 2, col 7: cannot call .move() on a number; methods work on shapes");
    assert_eq!(fails("pi = 3"), "line 1, col 1: cannot assign to the built-in constant 'pi'");
    assert_eq!(fails("a += 1"), "line 1, col 1: unknown variable 'a'");
}

#[test]
fn runaway_scripts_are_stopped() {
    assert_eq!(fails("a = row(box(1), 20000, 2)"), "line 1, col 5: pattern has too many copies (limit 10000)");
    assert_eq!(
        fails("a = grid(sphere(1, segments: 512), 5, 4, 3, 3)"),
        "line 1, col 5: pattern would exceed 2000000 triangles"
    );
    let mut script = "a = box(1)\nb = box(1).move(5, 0, 0)\n".to_string();
    script.push_str(&"a = a & b\n".repeat(10_001));
    assert_eq!(fails(&script), "line 10003, col 7: too many boolean operations (limit 10000)");
    let spheres: Vec<String> = (0..9).map(|i| format!("sphere(1, segments: 512).move({i}, 0, 0)")).collect();
    assert_eq!(
        fails(&format!("show {}", spheres.join(",\n"))),
        "line 1, col 1: output has 2350080 triangles (limit 2000000)"
    );
}

#[test]
fn errors_produce_no_output() {
    let err = run("a = box(1)\nshow a\nprint 1\nb = blorp(2)").unwrap_err();
    assert_eq!((err.line, err.col), (4, 5));
    assert_eq!(err.to_string(), "line 4, col 5: unknown function 'blorp'");
    let boxed: Box<dyn std::error::Error> = Box::new(err);
    assert!(boxed.to_string().starts_with("line 4"));
}
