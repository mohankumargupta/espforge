//! Pure helpers for reading example manifests and banners. Shared by the
//! build script that scans the example tree and the runtime accessors.

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub chips: Vec<String>,
    pub runtimes: Vec<String>,
}

/// Parse the small `example.toml` subset: `chips = [...]` and
/// `runtimes = [...]`, with comments and either single- or multi-line arrays.
pub fn parse_manifest(text: &str) -> Manifest {
    let mut manifest = Manifest::default();
    let mut lines = text.lines().peekable();
    while let Some(raw) = lines.next() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let target = match key {
            "chips" => &mut manifest.chips,
            "runtimes" => &mut manifest.runtimes,
            _ => continue,
        };
        let mut body = value.trim().to_string();
        while !body.contains(']') {
            match lines.next() {
                Some(next) => {
                    body.push(' ');
                    body.push_str(next.trim());
                }
                None => break,
            }
        }
        let inner = body.split_once('[').map(|(_, rest)| rest).unwrap_or("");
        let inner = inner.split_once(']').map(|(left, _)| left).unwrap_or(inner);
        for item in inner.split(',') {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            let item = item
                .split('#')
                .next()
                .unwrap_or(item)
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if !item.is_empty() {
                target.push(item.to_string());
            }
        }
    }
    manifest
}

/// Pull the human title out of the example ADF.
pub fn extract_title(content: &str) -> Option<String> {
    let mut lines = content.lines().skip_while(|l| l.trim().is_empty());
    match lines.next()? {
        first if is_banner(first) => lines
            .find(|l| !is_banner(l) && !l.trim().is_empty())
            .map(|l| l.trim().to_string()),
        first => Some(first.trim().to_string()),
    }
}

pub fn is_banner(line: &str) -> bool {
    !line.is_empty() && line.chars().all(|c| c == '=')
}

/// Header of the format reference appendix some examples carry at the end.
pub const FORMAT_REFERENCE: &str = "ESPF FILE FORMAT";

/// The example source with a trailing `ESPF FILE FORMAT` block removed.
pub fn project_spec_from(content: &str) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let cut = lines.iter().enumerate().find_map(|(i, line)| {
        (is_banner(line)
            && lines
                .get(i + 1)
                .is_some_and(|next| next.trim() == FORMAT_REFERENCE))
        .then_some(i)
    });
    let kept = cut.map_or(lines.as_slice(), |i| &lines[..i]);
    format!("{}\n", kept.join("\n").trim_end())
}
