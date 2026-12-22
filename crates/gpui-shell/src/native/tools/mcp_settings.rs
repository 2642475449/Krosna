use super::*;
use std::ops::Range;
fn bare(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
// 仅改动明确的服务器表，拒绝可能跨表的语法。
fn tables(raw: &str) -> Result<Vec<(String, Range<usize>)>, String> {
    if raw.contains("\"\"\"") || raw.contains("'''") {
        return Err("complex".into());
    }
    let mut result: Vec<(String, Range<usize>)> = vec![];
    let mut offset = 0;
    let mut active = false;
    for line in raw.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let line = line.trim();
        if line.starts_with('[') {
            if active {
                if let Some((_, r)) = result.last_mut() {
                    r.end = start;
                }
            }
            active = false;
            let head = line.split('#').next().unwrap_or_default().trim();
            if head.contains("mcp_servers") {
                let name = head
                    .strip_prefix("[mcp_servers.")
                    .and_then(|h| h.strip_suffix(']'))
                    .filter(|n| bare(n))
                    .ok_or("complex")?;
                if result.iter().any(|(n, _)| n == name) {
                    return Err("complex".into());
                }
                result.push((name.into(), start..raw.len()));
                active = true;
            }
        } else if line.starts_with("mcp_servers") {
            return Err("complex".into());
        }
    }
    Ok(result)
}
pub(super) fn parse_toml(raw: &str) -> Result<Vec<Entry>, String> {
    let mut out = vec![];
    for (name, r) in tables(raw)? {
        let mut v = json!({});
        for line in raw[r].lines().skip(1) {
            if let Some((k, raw)) = line.split_once('=') {
                let k = k.trim();
                if matches!(k, "command" | "url" | "args") {
                    let value = raw.trim();
                    v[k] = if let Some(s) =
                        value.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
                    {
                        json!(s)
                    } else {
                        serde_json::from_str(value).map_err(|_| "complex")?
                    };
                }
            }
        }
        out.push(Entry {
            name,
            value: v,
            pointer: String::new(),
            managed: false,
        });
    }
    Ok(out)
}
pub(super) fn update_toml(
    raw: &str,
    entry: Option<&Entry>,
    next: Option<(&str, &Value)>,
) -> Result<String, String> {
    let tables = tables(raw)?;
    let mut output = raw.to_owned();
    let mut extra = String::new();
    if let Some(e) = entry {
        let (_, r) = tables.iter().find(|(k, _)| k == &e.name).ok_or("changed")?;
        for line in raw[r.clone()].lines().skip(1) {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                extra.push_str(line);
                extra.push('\n');
                continue;
            }
            let (k, _) = line.split_once('=').ok_or("complex")?;
            if !bare(k.trim()) {
                return Err("complex".into());
            }
            if !matches!(k.trim(), "command" | "url" | "args") {
                extra.push_str(line);
                extra.push('\n');
            }
        }
        output.replace_range(r.clone(), "");
    }
    if let Some((name, v)) = next {
        if !bare(name) {
            return Err("invalid".into());
        }
        if tables
            .iter()
            .any(|(k, _)| k == name && entry.is_none_or(|e| e.name != name))
        {
            return Err("nameExists".into());
        }
        output.push_str(&format!("\n[mcp_servers.{name}]\n"));
        for (k, value) in v.as_object().ok_or("invalid")? {
            if !matches!(k.as_str(), "command" | "url" | "args") {
                return Err("invalid".into());
            }
            output.push_str(&format!("{k} = {value}\n"));
        }
        output.push_str(&extra);
    }
    Ok(output)
}
pub(super) fn target(v: &Value) -> (&str, &str) {
    let url = v["url"].as_str().or(v["serverUrl"].as_str());
    if let Some(url) = url {
        return (if v["type"] == "sse" { "sse" } else { "http" }, url);
    }
    (
        "stdio",
        v["command"]
            .as_str()
            .or(v["command"][0].as_str())
            .unwrap_or_default(),
    )
}
pub(super) fn validate(kind: Kind, value: &Value) -> Result<(), String> {
    let (transport, dest) = target(value);
    if dest.trim().is_empty()
        || value
            .get("args")
            .is_some_and(|v| !v.as_array().is_some_and(|a| a.iter().all(Value::is_string)))
    {
        return Err("invalid".into());
    }
    if transport != "stdio" {
        if value.get("command").is_some()
            || !url::Url::parse(dest)
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
        {
            return Err("invalid".into());
        }
    }
    if kind == Kind::Mcp("mcp") {
        if transport == "stdio" {
            if value["type"] != "local"
                || !value["command"]
                    .as_array()
                    .is_some_and(|a| a.iter().all(Value::is_string))
            {
                return Err("invalid".into());
            }
        } else if value["type"] != "remote" {
            return Err("invalid".into());
        }
    } else if transport == "stdio" && !value["command"].is_string() {
        return Err("invalid".into());
    }
    Ok(())
}
pub(super) fn probe(root: &Path, v: &Value) -> bool {
    let (kind, target) = target(v);
    if target.is_empty() {
        return false;
    }
    if kind == "stdio" {
        let path = Path::new(target);
        let check = |p: PathBuf| {
            p.is_file()
                || ["exe", "cmd", "bat", "com"]
                    .iter()
                    .any(|ext| p.with_extension(ext).is_file())
        };
        if path.components().count() > 1 {
            return check(root.join(path));
        }
        return std::env::var_os("PATH")
            .is_some_and(|dirs| std::env::split_paths(&dirs).any(|p| check(p.join(path))));
    }
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .is_ok_and(|c| c.head(target).send().is_ok())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codex_round_trip() {
        let raw="model = \"small\"\n[mcp_servers.a]\ncommand = \"npx\"\nenabled = true\n[other]\nx = 2\n";
        let entries = parse_toml(raw).expect("parse");
        let next = update_toml(
            raw,
            entries.first(),
            Some(("b", &json!({"url":"https://localhost"}))),
        )
        .expect("save");
        assert!(
            next.contains("enabled = true")
                && next.contains("[other]\nx = 2")
                && next.contains("model = \"small\"")
        );
        assert_eq!(parse_toml(&next).expect("parse")[0].name, "b");
    }
}
