<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/banner-dark.webp">
  <img src="assets/banner-light.webp" alt="Atomesus Shape - 3D parts from a few lines of code" width="100%">
</picture>

# Atomesus Shape

Atomesus Shape is a headless 3D modeling engine. You describe a part in a short script, and it builds a watertight solid, renders a preview and exports GLB, STL or OBJ files. It ships as one small Rust binary, `shape`, with a command-line interface and an MCP server, so scripts, CI jobs and coding agents can all use it.

```
# flange.shape
units mm

disc = cylinder(40, 8, segments: 96)
hub = cylinder(18, 20, segments: 96).move(z: 6)
bore = cylinder(10, 40, segments: 64)
bolt = cylinder(4, 20)

flange = disc + hub - bore - ring(bolt, 6, 30)
flange = flange.color("#9aa3ad").material(metallic: 0.9, roughness: 0.3)
```

```
$ shape run flange.shape -o flange.glb -r flange.png
part flange: 15544 triangles, size 80 x 80 x 20 mm, volume 43710.5204 mm3, watertight
wrote flange.glb
wrote flange.png
```

## Why

- **Short, readable scripts.** Shapes, `+ - &` booleans, chained moves and rotations, patterns and measurements. No vertex indices and no scene graph to manage.
- **Checked results.** Every output part is reported with its size, volume and whether it is watertight. `--strict` refuses to write anything that is not.
- **See what you built.** A built-in renderer draws front, right, top and isometric views to a PNG on the CPU. No GPU or display needed.
- **Made for agents.** The MCP server gives an agent three tools: run a script (with an optional inline preview image), inspect a mesh file and read the language reference.
- **Small and self-contained.** One binary of about 670 KB with no runtime dependencies.

## Install

Atomesus Shape needs Rust 1.80 or newer.

```bash
cargo install --git https://github.com/AtomesusLabs/atomesus-shape atomesus-shape
```

This installs the `shape` command. To build from a clone instead:

```bash
git clone https://github.com/AtomesusLabs/atomesus-shape.git
cd atomesus-shape
cargo build --release
./target/release/shape --version
```

## Use it from the command line

```
shape run <script|-> [options]   Run a script; write outputs and a report
shape check <script|->           Run a script and fail if any part is not watertight
shape info <mesh>                Report on an .stl or .obj file
shape ref                        Print the language reference
shape mcp                        Start the MCP server on stdin/stdout
```

| Option for `run` | Effect |
|---|---|
| `-o, --out <file>` | Write `.glb`, `.stl` or `.obj`. Repeat for several files. |
| `-r, --render <file>` | Write a 4-view `.png` preview. |
| `--size <px>` | Size of each preview view, 64 to 4096 (default 512). |
| `--strict` | Exit with code 3 and write nothing if a part is not watertight. |
| `--json` | Print the report as JSON. |

Exit codes: `0` ok, `1` script error, `2` file or usage error, `3` strict check failed. Use `-` to read the script from standard input.

GLB files are written in metres with Y up, as glTF expects; the script's `units` line sets the scale. STL and OBJ keep the script's units.

## Use it from an agent (MCP)

Add the server to your MCP client. In Atomesus CODE, put this in `.atomesus/mcp.json` at the root of your project:

```json
{
  "mcpServers": {
    "shape": { "command": "shape", "args": ["mcp"] }
  }
}
```

Other MCP clients use the same `command` and `args`. The server provides:

| Tool | What it does |
|---|---|
| `shape_run` | Runs a script. Returns the part report, writes any requested files and can return a preview image. |
| `shape_inspect` | Reports triangles, size, volume, area and watertightness of an `.stl` or `.obj` file. |
| `shape_reference` | Returns the compact language reference. |

See [docs/agents.md](docs/agents.md) for the full tool schemas and tips. If you use Atomesus CODE, [SKILL.md](SKILL.md) is a ready-made skill: copy it to `.atomesus/skills/shape-modeling/SKILL.md`.

## The language in one screen

```
units mm                                  # mm (default), cm, m or in

plate = box(60, 40, 5)                    # box, cylinder, cone, sphere, torus, prism
hole = cylinder(r: 3, h: 20)

plate -= grid(hole, 2, 2, 50, 30)         # + union, - difference, & intersection
plate = plate.color("#7a8ca3")            # move, rotate, scale, mirror, on, color, material, name

print volume(plate), size(plate)          # volume, area, size, width, depth, height
show plate                                # choose the output parts
```

The full reference is in [docs/language.md](docs/language.md), and `shape ref` prints a compact version.

## Examples

| Script | What it shows |
|---|---|
| [mounting-plate.shape](examples/mounting-plate.shape) | Grid of holes with `grid` and `-=` |
| [flange.shape](examples/flange.shape) | Bolt circle with `ring`, materials, `print` |
| [mug.shape](examples/mug.shape) | Hollowing, a torus handle and trimming |
| [bracket.shape](examples/bracket.shape) | `prism` rib, holes in two directions |
| [enclosure.shape](examples/enclosure.shape) | Two parts in one file with `show` |

Every example is built and checked for watertightness in CI.

## Performance

Measured on a 2-core 2.1 GHz Intel Xeon virtual machine, release build, median of 5 runs. "Build" is `shape check`; the second column adds a 4-view PNG at 512 px per view.

| Example | Triangles | Build | Build + preview |
|---|---:|---:|---:|
| enclosure | 48 + 84 | 5 ms | 51 ms |
| mounting-plate | 2,492 | 34 ms | 86 ms |
| bracket | 2,730 | 40 ms | 112 ms |
| mug | 5,178 | 103 ms | 148 ms |
| flange | 15,544 | 228 ms | 309 ms |

Release binary: 685,464 bytes on Linux x86_64. Peak memory with a preview: 43 to 48 MB.

## How it works

The workspace has four crates:

| Crate | Role |
|---|---|
| `shape-core` | Mesh types, primitives, transforms, BSP-based booleans, mesh cleanup, measurements, and STL, OBJ and GLB file formats. |
| `shape-lang` | Lexer, parser and evaluator for the Shape language. |
| `shape-render` | CPU rasterizer that draws the shaded, outlined 4-view preview. |
| `shape-cli` | The `shape` binary: CLI and MCP server. |

More detail is in [docs/architecture.md](docs/architecture.md).

## Limitations

This is version 0.1. Be aware of these limits:

- Booleans work on closed, outward-facing meshes. Results are almost always watertight, but solids that touch only along an edge or at a single point produce non-manifold edges, which the report flags.
- Long chains of booleans grow the triangle count, and very dense meshes slow the boolean step down. A plate with a 6 by 6 grid of holes takes about 0.8 s on the machine above.
- Imported `.stl` and `.obj` files can be inspected but not yet used inside scripts.
- No fillets, chamfers or curved-surface (STEP) export yet.

## Roadmap

- Load meshes into scripts and use them in booleans
- Fillets and chamfers on edges
- Faster booleans for large meshes
- Prebuilt binaries for Windows, macOS and Linux
- 3MF export for 3D printing

Ideas and bug reports are welcome in [Issues](https://github.com/AtomesusLabs/atomesus-shape/issues).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request, and please follow our [Code of Conduct](https://github.com/AtomesusLabs/.github/blob/main/CODE_OF_CONDUCT.md).

## License

[Apache-2.0](LICENSE). Copyright 2026 Atomesus Research Labs.
