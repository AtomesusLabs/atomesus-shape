# Shape language reference

Shape scripts are plain text files, usually ending in `.shape`. A script builds solids, combines them and says which parts to output. Lengths are in the script's unit (millimetres unless you say otherwise), angles are in degrees, and Z points up.

```
# A mounting plate with four holes
units mm

plate = box(60, 40, 5)
hole = cylinder(3, 20)

plate -= grid(hole, 2, 2, 50, 30)
plate = plate.color("#7a8ca3").name("plate")

show plate
```

## Statements

| Statement | Meaning |
|---|---|
| `name = expr` | Assign a value to a variable. |
| `name += expr` | Same as `name = name + expr`. `-=`, `*=`, `/=` and `&=` work the same way. |
| `units mm` | Set the unit: `mm`, `cm`, `m` or `in`. Use it at most once, before any shapes. Default `mm`. |
| `show a, b` | Output these shapes as parts. Without `show`, the last shape assigned is output. |
| `print a, b` | Add a line to the run report, for example `print volume(plate)`. Several values are joined with spaces. |
| `# text` | Comment until the end of the line. |

One statement per line. A line can continue after an open `(` or `[`, or after a trailing operator.

## Values

- **Numbers:** `12`, `-3.5`, `1e-3`. Arithmetic: `+ - * /`, unary `-`, parentheses.
- **Reserved words:** `units`, `show` and `print` cannot be variable names, and `pi` cannot be reassigned.
- **Strings:** `"#ff8800"`, `"x"`.
- **Lists:** `[1, 2, 3]`, `[[0,0], [10,0], [5,8]]`.
- **Shapes:** made by the functions below.

Built-in numbers and functions: `pi`, `sqrt(x)`, `sin(deg)`, `cos(deg)`, `tan(deg)`, `abs(x)`, `min(a, b)`, `max(a, b)`.

## Making shapes

All shapes are centred on the origin, except `prism`, which keeps the X and Y of its outline and is centred in Z.

| Function | Shape |
|---|---|
| `box(x, y, z)` | Box with these side lengths. `box(s)` makes a cube. |
| `cylinder(r, h)` | Cylinder along Z. |
| `cone(r1, r2, h)` | Cone or frustum along Z; `r1` at the bottom, `r2` at the top. `r2` can be 0. |
| `sphere(r)` | Sphere. |
| `torus(R, r)` | Ring around Z; `R` to the tube centre, `r` the tube radius. |
| `prism(points, h)` | Extrudes a closed 2D outline `[[x,y], ...]` along Z by `h`. |

Round shapes take an optional `segments:` argument (default 48), for example `cylinder(5, 10, segments: 96)`.

Arguments can be positional or named: `cylinder(r: 3, h: 20)`.

## Combining shapes

| Operator | Result |
|---|---|
| `a + b` | Union: everything in `a` or `b`. |
| `a - b` | Difference: `a` with `b` cut away. |
| `a & b` | Intersection: only where `a` and `b` overlap. |

`*` and `/` bind tightest, then `+` and `-`, then `&`. Use parentheses when in doubt.

Results are cleaned and checked. The run report says whether each output part is watertight.

A boolean result keeps the material of its left operand.

## Shape methods

Methods return a new shape and can be chained: `hole.move(10, 0, 0).rotate(z: 45)`.

| Method | Effect |
|---|---|
| `.move(x, y, z)` | Translate. Missing values are 0, so `.move(z: 5)` works. |
| `.rotate(x:, y:, z:)` | Rotate in degrees about the origin, applied in the order x, y, z. |
| `.scale(s)` / `.scale(x, y, z)` | Scale uniformly or per axis. Factors must be positive; `.scale(z: 2)` leaves X and Y unchanged. Use `.mirror` to flip. |
| `.mirror("x")` | Mirror across a plane through the origin (`"x"`, `"y"` or `"z"`). |
| `.on(other)` | Move so the shape sits centred on top of `other`. |
| `.color("#rrggbb")` | Set the colour. |
| `.material(metallic: 0.8, roughness: 0.3)` | Set surface properties for GLB export. Values 0 to 1. |
| `.name("part")` | Name the part in exports. Default: the variable name. Shapes shown without a variable are named `part1`, `part2`, and repeated names get `_2`, `_3`. |

## Patterns

| Function | Result |
|---|---|
| `grid(shape, nx, ny, dx, dy)` | `nx` by `ny` copies, `dx` and `dy` apart, centred on the origin, joined into one shape. |
| `ring(shape, count, radius)` | `count` copies spaced evenly on a circle around Z, each turned to face outward. |
| `row(shape, count, dx)` | `count` copies along X, centred. |

## Measuring

These return numbers, so they can be printed or used in arithmetic.

| Function | Returns |
|---|---|
| `volume(s)` | Enclosed volume. |
| `area(s)` | Surface area. |
| `size(s)` | `[x, y, z]` bounding-box size. |
| `width(s)`, `depth(s)`, `height(s)` | Bounding-box size along X, Y, Z. |

## Errors

Errors give the line and column, a short message and, when possible, a hint:

```
line 3, col 8: unknown function 'cylnder'. Did you mean 'cylinder'?
```

Nothing is written when a script has an error.
