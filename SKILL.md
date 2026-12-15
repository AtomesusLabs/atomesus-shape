---
name: shape-modeling
description: Builds 3D parts with Atomesus Shape - writes .shape scripts, checks they are watertight, renders previews and exports GLB, STL or OBJ files. Use when the user asks to model, design or 3D print a part, make a 3D asset or mesh, create a bracket, enclosure, mount, gear blank or similar object, or export .glb, .stl or .obj. Not for editing existing meshes in other tools.
license: Apache-2.0
metadata:
  author: Atomesus Research Labs
  version: "0.1.0"
---

# Shape modeling

Turn a description of a physical part into a checked, exported 3D model with Atomesus Shape.

## Setup

- If the `shape_run` MCP tool is available, use it. Otherwise use the `shape` command; check with `shape --version`.
- If neither exists, ask before installing: `cargo install --git https://github.com/AtomesusLabs/atomesus-shape atomesus-shape`.
- Read the language reference once per session: `shape_reference` (MCP) or `shape ref`.

## Workflow

1. **Pin down the part.** Write a short list: overall size, units, features (holes, slots, ribs, bosses) with sizes and positions, and which files the user wants. Ask only about things that change the geometry.
2. **Sketch the build order.** Start from the main body, add material with `+`, then cut with `-`. Keep each feature on its own line with a clear variable name.
3. **Write the script** in `<name>.shape`. Start with `units mm` (or the user's unit). Make cutting tools longer than the part they cut through.
4. **Run and read the report:** `shape run part.shape --json` or `shape_run`. Check every part's `size` against the requested dimensions and that `watertight` is true.
5. **Look at it.** Render a preview (`-r part.png`, or `preview: true` in MCP) and check that holes, ribs and openings are where they should be. Fix and repeat from step 4.
6. **Export** with `-o part.glb` (and `.stl` for 3D printing). Use `shape check part.shape` for a final strict pass.
7. **Report** in the output format below.

## Rules

- Never claim a dimension you did not read from the report.
- Do not hand over a part that is not watertight. If a boolean leaves open edges, make the cutting tool slightly longer or offset it so faces are not exactly coplanar, then rerun.
- Use `print` to show key measurements (`print volume(part)`, `print size(part)`) instead of computing them yourself.
- Keep scripts readable: one feature per line, named variables, comments for intent.
- Use `.name()` and `show` so multi-part files have clear part names.

## Useful patterns

```
plate -= grid(cylinder(3, 20), 2, 2, 50, 30)     # 4 corner holes
flange -= ring(cylinder(4, 20), 6, 30)            # bolt circle
shell = outer - outer.scale(0.9).move(z: 2)       # rough hollowing
lid = lid.on(base)                                # stack on top
rib = prism([[0, 0], [30, 0], [0, 30]], 6).rotate(x: 90)
```

## Output format

```
Files: part.shape, part.glb, part.stl, part.png
Parts: <name>: <x> x <y> x <z> <unit>, volume <v>, watertight
Matches request: <yes, or list any differences>
Assumptions: <anything you chose that the user did not specify>
```

## Pitfalls

- Every primitive is centred on the origin; a box of height 6 spans z = -3 to 3. Use `.move(z: h / 2)` to sit it on the ground.
- `rotate` turns around the origin, so rotate before you move.
- `row` lays copies along X; rotate the result for other directions.
- `&` binds more loosely than `+` and `-`; use parentheses when combining them.
