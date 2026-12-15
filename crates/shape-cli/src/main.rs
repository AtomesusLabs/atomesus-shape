//! `shape`: command-line interface and MCP server for Atomesus Shape.

mod mcp;
mod report;

use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
Atomesus Shape: headless 3D modeling for scripts and agents

Usage:
  shape run <script|-> [options]   Run a script; write outputs and a report
  shape check <script|->           Run a script and fail if any part is not watertight
  shape info <mesh>                Report on an .stl or .obj file
  shape ref                        Print the language reference
  shape mcp                        Start the MCP server on stdin/stdout
  shape --version                  Print the version

Options for run:
  -o, --out <file>      Write .glb, .stl or .obj (repeatable)
  -r, --render <file>   Write a 4-view .png preview
      --size <px>       Size of each preview view (default 512)
      --strict          Exit with code 3 if any part is not watertight
      --json            Print the report as JSON

Exit codes: 0 ok, 1 script error, 2 file or usage error, 3 strict check failed";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("help" | "-h" | "--help") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("--version" | "-V" | "version") => {
            println!("shape {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("ref") => {
            print!("{}", shape_lang::REFERENCE);
            ExitCode::SUCCESS
        }
        Some("mcp") => {
            mcp::serve();
            ExitCode::SUCCESS
        }
        Some("run") => cmd_run(&args[1..], false),
        Some("check") => cmd_run(&args[1..], true),
        Some("info") => cmd_info(&args[1..]),
        Some(other) => fail(2, &format!("unknown command '{other}'. Run 'shape help'.")),
    }
}

fn fail(code: u8, msg: &str) -> ExitCode {
    eprintln!("error: {msg}");
    ExitCode::from(code)
}

struct RunArgs {
    script: String,
    outs: Vec<String>,
    render: Option<String>,
    size: u32,
    strict: bool,
    json: bool,
}

fn parse_run_args(args: &[String], check: bool) -> Result<RunArgs, String> {
    let mut parsed =
        RunArgs { script: String::new(), outs: Vec::new(), render: None, size: 512, strict: check, json: false };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |flag: &str| it.next().cloned().ok_or_else(|| format!("{flag} needs a value"));
        match a.as_str() {
            "-o" | "--out" => parsed.outs.push(value(a)?),
            "-r" | "--render" => parsed.render = Some(value(a)?),
            "--size" => {
                let v = value(a)?;
                parsed.size = v
                    .parse()
                    .ok()
                    .filter(|n| (64..=4096).contains(n))
                    .ok_or("--size must be a number from 64 to 4096")?;
            }
            "--strict" => parsed.strict = true,
            "--json" => parsed.json = true,
            s if s.starts_with('-') && s != "-" => return Err(format!("unknown option '{s}'")),
            s if parsed.script.is_empty() => parsed.script = s.to_string(),
            s => return Err(format!("unexpected argument '{s}'")),
        }
    }
    if parsed.script.is_empty() {
        return Err("missing script file (use - to read from stdin)".into());
    }
    Ok(parsed)
}

fn read_script(path: &str) -> Result<String, String> {
    if path == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).map_err(|e| format!("cannot read stdin: {e}"))?;
        Ok(s)
    } else {
        std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))
    }
}

fn cmd_run(args: &[String], check: bool) -> ExitCode {
    let a = match parse_run_args(args, check) {
        Ok(a) => a,
        Err(e) => return fail(2, &e),
    };
    let source = match read_script(&a.script) {
        Ok(s) => s,
        Err(e) => return fail(2, &e),
    };
    let output = match shape_lang::run(&source) {
        Ok(o) => o,
        Err(e) => return fail(1, &e.to_string()),
    };
    let rep = report::Report::new(&output);
    if a.strict && !rep.all_watertight() {
        if a.json {
            println!("{}", rep.to_json());
        } else {
            print!("{}", rep.to_text());
        }
        return fail(3, "strict check failed: a part is not watertight; nothing was written");
    }
    for out in &a.outs {
        if let Err(e) = report::write_output(&output.scene, out) {
            return fail(2, &e);
        }
    }
    if let Some(png) = &a.render {
        if let Err(e) = report::write_render(&output.scene, png, a.size) {
            return fail(2, &e);
        }
    }
    if a.json {
        println!("{}", rep.to_json());
    } else {
        print!("{}", rep.to_text());
        for f in a.outs.iter().chain(a.render.iter()) {
            println!("wrote {f}");
        }
    }
    ExitCode::SUCCESS
}

fn cmd_info(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        return fail(2, "missing mesh file");
    };
    match report::inspect_file(Path::new(path)) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => fail(2, &e),
    }
}
