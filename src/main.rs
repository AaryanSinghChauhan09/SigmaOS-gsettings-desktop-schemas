//! SigmaOS-gsettings-desktop-schemas — gschema.xml + INI tool.
//!
//! Commands:
//!   schemas <dir-or-file>   List schema ids (and key counts)
//!   keys <file> <schema-id> List keys of one schema
//!   get <file> <schema-id> <key>   Show a key's type/default/summary
//!   check <file>            Parse and report schema/key counts
//!   ini check|render|get|set <file> [section key value]   INI mode

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sigmaos_gsettings_desktop_schemas::gschema;

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("gschemas: {msg}");
    ExitCode::FAILURE
}

macro_rules! pout {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stdout().lock(), $($arg)*);
    }};
}

fn usage() -> ! {
    eprintln!(
        "usage: sigmaos-gschemas <command> [args]\n\
         commands:\n\
         \x20 schemas <dir-or-file>\n\
         \x20 keys <file> <schema-id>\n\
         \x20 get <file> <schema-id> <key>\n\
         \x20 check <file>\n\
         \x20 ini check|render|get|set <file> [section key value]"
    );
    std::process::exit(2);
}

fn load_schemas(path: &str) -> Result<Vec<gschema::Schema>, ExitCode> {
    let p = Path::new(path);
    let mut out = Vec::new();
    if p.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(p)
            .map_err(|e| fail(format!("{path}: {e}")))?
            .flatten()
            .map(|e| e.path())
            .filter(|f| f.extension().map(|x| x == "xml").unwrap_or(false))
            .collect();
        files.sort();
        for f in files {
            let text =
                std::fs::read_to_string(&f).map_err(|e| fail(format!("{}: {e}", f.display())))?;
            match gschema::parse(&text) {
                Ok(s) => out.extend(s),
                Err(e) => eprintln!("warning: {}: {e}", f.display()),
            }
        }
    } else {
        let text = std::fs::read_to_string(p).map_err(|e| fail(format!("{path}: {e}")))?;
        out = gschema::parse(&text).map_err(|e| fail(format!("{path}: {e}")))?;
    }
    Ok(out)
}

fn find_schema<'a>(schemas: &'a [gschema::Schema], id: &str) -> Option<&'a gschema::Schema> {
    schemas.iter().find(|s| s.id == id)
}

fn load_ini(file: &str) -> Result<sigmaos_gsettings_desktop_schemas::IniConfig, ExitCode> {
    let text = std::fs::read_to_string(file).map_err(|e| fail(format!("{file}: {e}")))?;
    let mut cfg = sigmaos_gsettings_desktop_schemas::IniConfig::new();
    let mut section = String::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = sec.trim().to_string();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(fail(format!("{file}:{}: malformed line", n + 1)));
        };
        if let Err(e) = cfg.set(&section, k.trim(), v.trim()) {
            return Err(fail(format!("{file}:{}: {e}", n + 1)));
        }
    }
    Ok(cfg)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    match args[0].as_str() {
        "schemas" => {
            let Some(path) = args.get(1) else { usage() };
            let schemas = match load_schemas(path) {
                Ok(s) => s,
                Err(c) => return c,
            };
            for s in &schemas {
                pout!("{:<55} {} key(s)", s.id, s.keys.len());
            }
            pout!("{} schema(s)", schemas.len());
            ExitCode::SUCCESS
        }
        "keys" | "get" => {
            let (Some(file), Some(sid)) = (args.get(1), args.get(2)) else {
                usage()
            };
            let schemas = match load_schemas(file) {
                Ok(s) => s,
                Err(c) => return c,
            };
            let Some(schema) = find_schema(&schemas, sid) else {
                return fail(format!("schema not found: {sid}"));
            };
            if args[0] == "keys" {
                for k in &schema.keys {
                    pout!("{:<30} {:<10} {}", k.name, k.type_, k.summary);
                }
                pout!("{} key(s)", schema.keys.len());
                return ExitCode::SUCCESS;
            }
            let Some(kname) = args.get(3) else { usage() };
            match schema.keys.iter().find(|k| &k.name == kname) {
                Some(k) => {
                    pout!("name:        {}", k.name);
                    pout!("type:        {}", k.type_);
                    pout!("default:     {}", k.default);
                    pout!("summary:     {}", k.summary);
                    pout!("description: {}", k.description);
                    if !k.values.is_empty() {
                        pout!("values:");
                        for v in &k.values {
                            pout!("  {} — {}", v.nick, v.summary);
                        }
                    }
                    ExitCode::SUCCESS
                }
                None => fail(format!("key not found: {kname}")),
            }
        }
        "check" => {
            let Some(file) = args.get(1) else { usage() };
            let schemas = match load_schemas(file) {
                Ok(s) => s,
                Err(c) => return c,
            };
            let keys: usize = schemas.iter().map(|s| s.keys.len()).sum();
            pout!("{file}: {} schema(s), {keys} key(s) OK", schemas.len());
            ExitCode::SUCCESS
        }
        "ini" => {
            let sub = args.get(1).map(String::as_str).unwrap_or("");
            let rest = &args[2..];
            match sub {
                "check" | "render" => {
                    let Some(file) = rest.first() else { usage() };
                    match load_ini(file) {
                        Ok(cfg) => {
                            if sub == "check" {
                                pout!("{file}: {} section(s) OK", cfg.section_count());
                            } else {
                                print!("{}", cfg.render());
                            }
                            ExitCode::SUCCESS
                        }
                        Err(c) => c,
                    }
                }
                "get" => {
                    let (Some(file), Some(sec), Some(key)) =
                        (rest.first(), rest.get(1), rest.get(2))
                    else {
                        usage()
                    };
                    match load_ini(file) {
                        Ok(cfg) => match cfg.get(sec, key) {
                            Some(v) => {
                                pout!("{v}");
                                ExitCode::SUCCESS
                            }
                            None => fail(format!("{sec}/{key} not found")),
                        },
                        Err(c) => c,
                    }
                }
                "set" => {
                    let (Some(file), Some(sec), Some(key), Some(val)) =
                        (rest.first(), rest.get(1), rest.get(2), rest.get(3))
                    else {
                        usage()
                    };
                    match load_ini(file) {
                        Ok(mut cfg) => {
                            if let Err(e) = cfg.set(sec, key, val) {
                                return fail(e);
                            }
                            if let Err(e) = std::fs::write(file, cfg.render()) {
                                return fail(format!("{file}: {e}"));
                            }
                            pout!("set {sec}/{key} = {val}");
                            ExitCode::SUCCESS
                        }
                        Err(c) => c,
                    }
                }
                _ => usage(),
            }
        }
        _ => usage(),
    }
}
