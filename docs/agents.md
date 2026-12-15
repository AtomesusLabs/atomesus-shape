# Using Atomesus Shape from an agent

Atomesus Shape works with any agent that can run a command or talk to an MCP server.

## Option 1: MCP server

Start the server with `shape mcp`. It speaks JSON-RPC 2.0 over standard input and output, one message per line, and supports MCP protocol versions `2025-11-25`, `2025-06-18`, `2025-03-26` and `2024-11-05`.

Client configuration (Atomesus CODE: `.atomesus/mcp.json`):

```json
{
  "mcpServers": {
    "shape": { "command": "shape", "args": ["mcp"] }
  }
}
```

If `shape` is not on the `PATH`, use the full path to the binary as `command`.

### Tools

**`shape_run`** runs a script.

| Argument | Type | Meaning |
|---|---|---|
| `code` | string, required | The Shape script. |
| `outputs` | array of strings | Files to write: `.glb`, `.stl` or `.obj`. |
| `preview` | boolean | Return a 4-view PNG preview as an image. |
| `preview_path` | string | Also save the preview to this `.png` file. |
| `strict` | boolean | Write nothing if a part is not watertight. |

It returns a JSON report as text, and an image when `preview` is true:

```json
{
  "ok": true,
  "unit": "mm",
  "watertight": true,
  "prints": ["11436.12685"],
  "parts": [
    { "name": "plate", "triangles": 2492, "size": [60, 40, 5], "volume": 11436.1268, "watertight": true }
  ],
  "written": ["plate.glb"]
}
```

A script error comes back with `isError: true` and a message such as `line 3, col 8: unknown function 'cylnder'. Did you mean 'cylinder'?`.

**`shape_inspect`** takes `path` (an `.stl` or `.obj` file) and reports triangles, vertices, size, volume, area, watertightness, open and non-manifold edges, and the number of separate pieces.

**`shape_reference`** takes no arguments and returns the compact language reference. Read it once per session before writing scripts.

## Option 2: the command line

Agents that can run shell commands can use the CLI directly:

```bash
shape ref                                          # language reference
shape run part.shape --json                        # report only
shape run part.shape -o part.glb -r part.png       # write files and a preview
shape check part.shape                             # fail with exit code 3 if not watertight
echo 'a = box(10) - sphere(6)' | shape run - --json
```

## Tips for good results

1. **Read the reference first.** `shape_reference` or `shape ref` costs a few hundred tokens and prevents most errors.
2. **Check the report, then look.** Confirm sizes and `watertight` in the report, then request a preview to check the shape visually.
3. **Build in small steps.** Run the script after each feature. Errors point to the exact line and column.
4. **Name the parts.** Variable names become part names in GLB and OBJ files; use `.name()` to override.
5. **Set units.** Start scripts with `units mm` (or `cm`, `m`, `in`) so exported files have the right scale.
6. **Make cutting tools longer than the part.** A hole tool that is exactly as tall as the plate leaves coplanar faces; make it a little taller.
