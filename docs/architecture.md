# Architecture

Atomesus Shape is a Cargo workspace with four crates. Each crate depends only on the ones above it in this list.

```
shape-core    geometry kernel
shape-render  preview renderer        (uses shape-core)
shape-lang    language                (uses shape-core)
shape-cli     `shape` binary, MCP     (uses all three)
```

External dependencies are limited to `serde_json` (GLB and MCP) and `png` (preview images).

## shape-core

- **Data model.** A `Mesh` is an indexed triangle list in double precision with counter-clockwise, outward-facing triangles. A `Part` is a named mesh with a `Material`, and a `Scene` is a list of parts plus the script's unit. Z is up.
- **Primitives.** Box, cylinder, cone, sphere, torus and prism. Every primitive is closed and watertight by construction. Prism outlines are triangulated by ear clipping.
- **Transforms.** Translate, rotate, scale and mirror. Mirroring flips triangle winding so normals stay outward.
- **Booleans.** Union, difference and intersection use binary space partitioning: each operand is split into a tree of planes, and each mesh's polygons are clipped against the other tree. The tolerance scales with the size of the model.
- **Cleanup.** After a boolean, coincident vertices are welded, T-junctions are split so neighbouring triangles share edges, and degenerate or folded slivers are removed. This is what makes typical results watertight.
- **Analysis.** Volume (signed tetrahedra), surface area, bounding box and topology: open edges, non-manifold edges, connected components and the watertight flag.
- **File formats.** Binary STL out; ASCII and binary STL in. OBJ in and out. GLB out (glTF 2.0) with one node and PBR material per part, converted to metres and Y up.

## shape-lang

A hand-written lexer and recursive-descent parser build a small syntax tree. The evaluator walks it once, top to bottom, keeping variables in a map. Shape values carry a mesh, a material and a name. Booleans and patterns call into `shape-core`. Limits on triangle count and the number of boolean operations stop runaway scripts. Errors carry the line and column of the token that caused them, and unknown names get a "Did you mean" suggestion based on edit distance.

## shape-render

An orthographic software rasterizer. All views share one scale, fitted to the scene's bounding sphere, so parts keep their true relative size. Each view is rendered at twice the target resolution with a depth buffer, shaded with a key light, a fill light and ambient light, outlined where depth or normals change sharply, then downsampled for anti-aliasing. View labels use a built-in 5x7 pixel font. Views render on separate threads.

## shape-cli

Argument parsing, the run report (text or JSON), output writing and the MCP server. The MCP server is a loop that reads one JSON-RPC message per line from standard input and answers on standard output; notifications get no reply.
