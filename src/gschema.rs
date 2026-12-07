//! `.gschema.xml` parser — the GLib settings schema format.
//!
//! Parses `<schemalist>` documents containing `<schema>` elements with
//! `<key>` children (type, default, summary, description) and optional
//! `<enum>`/`<flags>` value lists. Hand-rolled tag scanner; no XML dep.

use std::fmt;

/// Errors parsing a `.gschema.xml` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GschemaError {
    /// Input is not a `<schemalist>` document.
    NotSchemalist,
    /// A `<schema>` lacks `id` or `path`.
    BadSchema,
    /// A `<key>` lacks `name` or `type`.
    BadKey,
    /// Malformed XML (unclosed tag).
    MalformedXml(String),
}

impl fmt::Display for GschemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSchemalist => write!(f, "not a <schemalist> document"),
            Self::BadSchema => write!(f, "<schema> missing id or path"),
            Self::BadKey => write!(f, "<key> missing name or type"),
            Self::MalformedXml(t) => write!(f, "malformed xml near '{t}'"),
        }
    }
}

impl std::error::Error for GschemaError {}

/// A named value inside `<enum>` or `<flags>`.
#[derive(Debug, Clone)]
pub struct EnumValue {
    /// Value nickname (e.g. `"small"`).
    pub nick: String,
    /// Human summary.
    pub summary: String,
    /// Longer description.
    pub description: String,
}

/// A `<key>` element.
#[derive(Debug, Clone)]
pub struct GKey {
    /// Key name (dconf path leaf).
    pub name: String,
    /// GLib type: `s`, `i`, `u`, `b`, `d`, `t`, `as`, etc.
    pub type_: String,
    /// `<default>` contents (may be empty).
    pub default: String,
    /// `<summary>` contents.
    pub summary: String,
    /// `<description>` contents.
    pub description: String,
    /// `<enum>` or `<flags>` values, if any.
    pub values: Vec<EnumValue>,
}

/// A `<schema>` element.
#[derive(Debug, Clone)]
pub struct Schema {
    /// D-Bus-style schema id, e.g. `org.gnome.desktop.interface`.
    pub id: String,
    /// Dconf path, e.g. `/org/gnome/desktop/interface/`.
    pub path: String,
    /// Keys defined by this schema.
    pub keys: Vec<GKey>,
}

/// Extract `attr="value"` pairs from a tag's attribute string.
fn attrs(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = tag.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // skip to next identifier start
        while i < b.len() && !(b[i].is_ascii_alphabetic() || b[i] == b'_') {
            i += 1;
        }
        let start = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'-') {
            i += 1;
        }
        if start == i {
            break;
        }
        let name = &tag[start..i];
        // skip ws, expect '='
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] != b'=' {
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || (b[i] != b'"' && b[i] != b'\'') {
            continue;
        }
        let quote = b[i];
        i += 1;
        let vstart = i;
        while i < b.len() && b[i] != quote {
            i += 1;
        }
        out.push((name.to_string(), tag[vstart..i].to_string()));
        i += 1;
    }
    out
}

fn attr<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// Strip tags from a fragment, returning inner text (entities decoded
/// for the common cases).
fn inner_text(fragment: &str) -> String {
    let mut out = String::new();
    let mut rest = fragment;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after = &rest[lt..];
        if let Some(gt) = after.find('>') {
            rest = &after[gt + 1..];
        } else {
            break;
        }
    }
    out.push_str(rest);
    out.trim()
        .to_string()
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Find the matching close tag for `<name ...>` starting at `start`,
/// returning (inner, end_index_after_close). Handles nesting of same tag.
fn element<'a>(xml: &'a str, start: usize, name: &str) -> Result<(&'a str, usize), GschemaError> {
    let open = format!("<{name}");
    // find the '>' ending the open tag
    let tag_end = xml[start..]
        .find('>')
        .map(|i| start + i + 1)
        .ok_or_else(|| GschemaError::MalformedXml(name.to_string()))?;
    // self-closing?
    if xml[..tag_end].trim_end().ends_with('/') {
        return Ok(("", tag_end));
    }
    let close = format!("</{name}>");
    let mut depth = 1usize;
    let mut pos = tag_end;
    loop {
        let next_open = xml[pos..].find(&open).map(|i| pos + i);
        let next_close = xml[pos..].find(&close).map(|i| pos + i);
        match (next_open, next_close) {
            (_, Some(c)) if next_open.is_none() || c < next_open.unwrap() => {
                depth -= 1;
                if depth == 0 {
                    return Ok((&xml[tag_end..c], c + close.len()));
                }
                pos = c + close.len();
            }
            (Some(o), _) => {
                depth += 1;
                pos = o + open.len();
            }
            (None, _) => {
                return Err(GschemaError::MalformedXml(name.to_string()));
            }
        }
    }
}

/// Parse all `<schema>` elements in a `.gschema.xml` document.
pub fn parse(text: &str) -> Result<Vec<Schema>, GschemaError> {
    let trimmed = text.trim_start();
    if !trimmed.starts_with("<?xml") && !trimmed.starts_with("<schemalist") {
        // tolerate leading whitespace/comments already trimmed
    }
    if !text.contains("<schemalist") {
        return Err(GschemaError::NotSchemalist);
    }
    let mut schemas = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = text[pos..].find("<schema") {
        let start = pos + rel;
        // skip <schemalist itself
        if text[start..].starts_with("<schemalist") {
            pos = start + 11;
            continue;
        }
        let (inner, end) = element(text, start, "schema")?;
        pos = end;

        // schema attrs are on the open tag
        let tag_end = text[start..].find('>').map(|i| start + i).unwrap_or(start);
        let open_tag = &text[start..=tag_end];
        let pairs = attrs(open_tag);
        let id = attr(&pairs, "id").unwrap_or("").to_string();
        let path = attr(&pairs, "path").unwrap_or("").to_string();
        if id.is_empty() {
            return Err(GschemaError::BadSchema);
        }

        let mut keys = Vec::new();
        let mut kpos = 0usize;
        while let Some(krel) = inner[kpos..].find("<key") {
            let kstart = kpos + krel;
            if inner[kstart..].starts_with("<key") && !inner[kstart..].starts_with("<keys") {
                let (kinner, kend) = element(inner, kstart, "key")?;
                kpos = kend;
                let ktag_end = inner[kstart..]
                    .find('>')
                    .map(|i| kstart + i)
                    .unwrap_or(kstart);
                let kpairs = attrs(&inner[kstart..=ktag_end]);
                let name = attr(&kpairs, "name").unwrap_or("").to_string();
                // `type` may be absent when `enum=`/`flags=` names a
                // value list defined elsewhere in the file.
                let type_ = attr(&kpairs, "type")
                    .or_else(|| attr(&kpairs, "enum"))
                    .or_else(|| attr(&kpairs, "flags"))
                    .unwrap_or("")
                    .to_string();
                if name.is_empty() || type_.is_empty() {
                    return Err(GschemaError::BadKey);
                }
                // child elements: default/summary/description/enum/flags
                let mut key = GKey {
                    name,
                    type_,
                    default: String::new(),
                    summary: String::new(),
                    description: String::new(),
                    values: Vec::new(),
                };
                for child in ["default", "summary", "description"] {
                    if let Some(cstart) = find_tag(kinner, child) {
                        if let Ok((cinner, _)) = element(kinner, cstart, child) {
                            let field = match child {
                                "default" => &mut key.default,
                                "summary" => &mut key.summary,
                                _ => &mut key.description,
                            };
                            *field = inner_text(cinner);
                        }
                    }
                }
                for vtag in ["enum", "flags"] {
                    let mut vpos = 0usize;
                    while let Some(vrel) = kinner[vpos..].find(&format!("<{vtag}")) {
                        let vstart = vpos + vrel;
                        if let Ok((vinner, vend)) = element(kinner, vstart, vtag) {
                            vpos = vend;
                            key.values.extend(parse_values(vinner));
                        } else {
                            break;
                        }
                    }
                }
                keys.push(key);
            } else {
                kpos = kstart + 4;
            }
        }
        schemas.push(Schema { id, path, keys });
    }
    Ok(schemas)
}

/// Find `<name` occurrence that is not `<names...`.
fn find_tag(xml: &str, name: &str) -> Option<usize> {
    let pat = format!("<{name}");
    let mut pos = 0;
    while let Some(rel) = xml[pos..].find(&pat) {
        let i = pos + rel;
        let after = &xml[i + pat.len()..];
        if after.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/') {
            return Some(i);
        }
        pos = i + 1;
    }
    None
}

/// Parse `<value nick="...">` entries inside enum/flags.
fn parse_values(fragment: &str) -> Vec<EnumValue> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = fragment[pos..].find("<value") {
        let start = pos + rel;
        let Ok((inner, end)) = element(fragment, start, "value") else {
            break;
        };
        pos = end;
        let tag_end = fragment[start..]
            .find('>')
            .map(|i| start + i)
            .unwrap_or(start);
        let pairs = attrs(&fragment[start..=tag_end]);
        out.push(EnumValue {
            nick: attr(&pairs, "nick").unwrap_or("").to_string(),
            summary: inner_text(&extract_child(inner, "summary")),
            description: inner_text(&extract_child(inner, "description")),
        });
    }
    out
}

fn extract_child(fragment: &str, name: &str) -> String {
    find_tag(fragment, name)
        .and_then(|s| element(fragment, s, name).ok())
        .map(|(inner, _)| inner.to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0"?>
<schemalist>
  <schema id="org.example.app" path="/org/example/app/">
    <key type="s" name="mode">
      <default>"dark"</default>
      <summary>Color mode</summary>
      <description>Light or dark theme</description>
      <enum>
        <value nick="light"><summary>Light</summary></value>
        <value nick="dark"><summary>Dark</summary></value>
      </enum>
    </key>
    <key type="i" name="timeout">
      <default>30</default>
      <summary>Timeout</summary>
    </key>
  </schema>
</schemalist>"#;

    #[test]
    fn parses_schema_and_keys() {
        let s = parse(SAMPLE).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].id, "org.example.app");
        assert_eq!(s[0].keys.len(), 2);
        assert_eq!(s[0].keys[0].name, "mode");
        assert_eq!(s[0].keys[0].default, "\"dark\"");
        assert_eq!(s[0].keys[0].values.len(), 2);
        assert_eq!(s[0].keys[0].values[1].nick, "dark");
    }

    #[test]
    fn rejects_non_schemalist() {
        assert!(parse("<other/>").is_err());
    }
}
