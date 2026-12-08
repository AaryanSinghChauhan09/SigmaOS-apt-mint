#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-apt-mint: mintUpdate-inspired apt backend for Debian/
//! Ubuntu/Mint-family systems.
//!
//! Wraps `apt(8)`/`apt-cache(8)`/`apt-mark(8)` (env-overridable
//! `SIGMAOS_APT`, `SIGMAOS_APT_CACHE`, `SIGMAOS_APT_MARK`) to provide:
//! - pending upgrade listing (`apt list --upgradable`) parsed into
//!   package/candidate/pocket/installed
//! - security-update classification (pocket contains `-security` or
//!   `security`)
//! - sources inventory: `deb` lines in sources.list + .list, and
//!   deb822 `*.sources` files (Types/URIs/Suites/Components)
//! - per-package policy (`apt-cache policy`)
//! - hold management (`apt-mark hold/unhold/showhold`)
//!
//! Parsers are pure; tests use canned output — same pattern as the
//! fleet's other apt backends.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;

fn apt_bin() -> String {
    std::env::var("SIGMAOS_APT").unwrap_or_else(|_| "apt".to_string())
}

fn apt_cache_bin() -> String {
    std::env::var("SIGMAOS_APT_CACHE").unwrap_or_else(|_| "apt-cache".to_string())
}

fn apt_mark_bin() -> String {
    std::env::var("SIGMAOS_APT_MARK").unwrap_or_else(|_| "apt-mark".to_string())
}

/// Run apt subcommand, return stdout (stderr merged for diagnostics).
fn run_apt(args: &[&str]) -> io::Result<String> {
    let out = Command::new(apt_bin()).args(args).output()?;
    if !out.status.success() {
        return Err(io::Error::other(format!(
            "apt {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn run_mark(args: &[&str]) -> io::Result<String> {
    let out = Command::new(apt_mark_bin()).args(args).output()?;
    if !out.status.success() {
        return Err(io::Error::other(format!(
            "apt-mark {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn run_cache(args: &[&str]) -> io::Result<String> {
    let out = Command::new(apt_cache_bin()).args(args).output()?;
    if !out.status.success() {
        return Err(io::Error::other(format!(
            "apt-cache {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

// ================= upgradable parsing =================

/// One upgradable package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    /// Package name.
    pub name: String,
    /// Candidate version.
    pub candidate: String,
    /// Repo pocket(s) candidate comes from (comma-joined if several).
    pub pocket: String,
    /// Architecture.
    pub arch: String,
    /// Installed version.
    pub installed: String,
}

impl Upgrade {
    /// True if this update comes from a security pocket.
    pub fn is_security(&self) -> bool {
        self.pocket
            .split(',')
            .any(|p| p.contains("security") || p.contains("-sec"))
    }
}

/// Parse `apt list --upgradable` output.
///
/// Line shape:
/// `pkg/pocket1,pocket2 ver arch [upgradable from: old]`
/// Header lines (`Listing...`) skipped.
pub fn parse_upgradable(text: &str) -> Vec<Upgrade> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("Listing") {
            continue;
        }
        // name/pockets  version  arch  [upgradable from: ver]
        let mut it = line.split_whitespace();
        let Some(np) = it.next() else { continue };
        let Some((name, pockets)) = np.split_once('/') else {
            continue;
        };
        let candidate = it.next().unwrap_or("").to_string();
        let arch = it.next().unwrap_or("").to_string();
        // find "[upgradable" ... "]" tail for installed version
        let mut installed = String::new();
        if let Some(pos) = line.find("[upgradable from:") {
            let tail = &line[pos + "[upgradable from:".len()..];
            installed = tail.trim_end_matches(']').trim().to_string();
        }
        out.push(Upgrade {
            name: name.to_string(),
            candidate,
            pocket: pockets.to_string(),
            arch,
            installed,
        });
    }
    out
}

/// Fetch pending upgrades (empty vec when apt lists are absent).
pub fn upgradable() -> io::Result<Vec<Upgrade>> {
    // apt list --upgradable exits 0 normally; "0 upgraded" prints nothing
    match run_apt(&["list", "--upgradable"]) {
        Ok(text) => Ok(parse_upgradable(&text)),
        Err(e) => Err(e),
    }
}

/// Security-only subset.
pub fn security_updates() -> io::Result<Vec<Upgrade>> {
    Ok(upgradable()?
        .into_iter()
        .filter(|u| u.is_security())
        .collect())
}

// ================= sources =================

/// One apt source entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// kind: deb | deb-src
    pub kind: String,
    /// URI.
    pub uri: String,
    /// Suite/codename.
    pub suite: String,
    /// Components (main, contrib, ...).
    pub components: Vec<String>,
    /// Origin file path.
    pub file: String,
    /// Options like [arch=amd64 signed-by=...]
    pub options: String,
}

/// Parse one-line `deb`/`deb-src` source (sources.list format).
/// `deb [opts] uri suite [components...]`
pub fn parse_deb_line(line: &str, file: &str) -> Option<Source> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut it = line.splitn(2, char::is_whitespace);
    let kind = it.next()?;
    if kind != "deb" && kind != "deb-src" {
        return None;
    }
    // Optional "[opt=val opt=val]" block may contain spaces — extract it
    // before whitespace splitting.
    let mut options = String::new();
    let mut rest_str = it.next().unwrap_or("").trim_start();
    if rest_str.starts_with('[') {
        if let Some(end) = rest_str.find(']') {
            options = rest_str[1..end].to_string();
            rest_str = rest_str[end + 1..].trim_start();
        }
    }
    let rest: Vec<&str> = rest_str.split_whitespace().collect();
    if rest.len() < 2 {
        return None;
    }
    let uri = rest[0].to_string();
    let suite = rest[1].to_string();
    let components: Vec<String> = rest[2..].iter().map(|s| s.to_string()).collect();
    Some(Source {
        kind: kind.to_string(),
        uri,
        suite,
        components,
        file: file.to_string(),
        options,
    })
}

/// Parse deb822 `.sources` file → Vec<Source> (one per Types×URIs×
/// Suites combination; continuation lines join with space).
pub fn parse_sources_file(text: &str, file: &str) -> Vec<Source> {
    // stanza = paragraph of `Key: value` lines; blank line ends it
    let mut stanzas: Vec<Vec<(String, String)>> = Vec::new();
    let mut stanza: Vec<(String, String)> = Vec::new();
    let mut key: Option<String> = None;
    for line in text.lines() {
        if line.trim().is_empty() {
            if !stanza.is_empty() {
                stanzas.push(std::mem::take(&mut stanza));
            }
            key = None;
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if let (Some(k), Some(last)) = (&key, stanza.last_mut()) {
                if last.0 == *k {
                    last.1.push(' ');
                    last.1.push_str(line.trim());
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            stanza.push((k.trim().to_string(), v.trim().to_string()));
            key = Some(k.trim().to_string());
        }
    }
    if !stanza.is_empty() {
        stanzas.push(stanza);
    }

    let mut out = Vec::new();
    for st in stanzas {
        let get = |k: &str| -> String {
            st.iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(k))
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        let types = get("Types");
        let uris = get("URIs");
        let suites = get("Suites");
        let comps = get("Components");
        let archs = get("Architectures");
        let mut options = String::new();
        if !archs.is_empty() {
            options.push_str(&format!("arch={archs} "));
        }
        if !get("Signed-By").is_empty() {
            options.push_str(&format!("signed-by={}", get("Signed-By")));
        }
        for t in types.split_whitespace() {
            for u in uris.split_whitespace() {
                for s in suites.split_whitespace() {
                    let components: Vec<String> =
                        comps.split_whitespace().map(|c| c.to_string()).collect();
                    out.push(Source {
                        kind: t.to_string(),
                        uri: u.to_string(),
                        suite: s.to_string(),
                        components,
                        file: file.to_string(),
                        options: options.trim().to_string(),
                    });
                }
            }
        }
    }
    out
}

/// Sources dir: /etc/apt or $SIGMAOS_APT_SOURCES_DIR.
pub fn sources_dir() -> PathBuf {
    if let Ok(d) = std::env::var("SIGMAOS_APT_SOURCES_DIR") {
        return PathBuf::from(d);
    }
    PathBuf::from("/etc/apt")
}

/// Inventory all configured sources.
pub fn list_sources() -> io::Result<Vec<Source>> {
    let dir = sources_dir();
    let mut out = Vec::new();
    // sources.list + sources.list.d/*.list → one-line deb format
    let mut one_line_files = vec![dir.join("sources.list")];
    let d = dir.join("sources.list.d");
    if let Ok(entries) = fs::read_dir(&d) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "list") {
                one_line_files.push(p);
            }
        }
    }
    one_line_files.sort();
    for f in one_line_files {
        let Ok(text) = fs::read_to_string(&f) else {
            continue;
        };
        let fname = f.display().to_string();
        for line in text.lines() {
            if let Some(src) = parse_deb_line(line, &fname) {
                out.push(src);
            }
        }
    }
    // *.sources deb822 files
    if let Ok(entries) = fs::read_dir(&d) {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "sources"))
            .collect();
        files.sort();
        for f in files {
            let Ok(text) = fs::read_to_string(&f) else {
                continue;
            };
            out.extend(parse_sources_file(&text, &f.display().to_string()));
        }
    }
    Ok(out)
}

// ================= policy =================

/// Per-package policy record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    /// Package name.
    pub name: String,
    /// Installed version ("" if not installed).
    pub installed: String,
    /// Candidate version.
    pub candidate: String,
    /// Version table rows: (version, priorities).
    pub table: Vec<(String, String)>,
}

/// Parse `apt-cache policy <pkg>` output:
/// ```text
/// pkg:
///   Installed: 1.0
///   Candidate: 1.1
///   Version table:
///    *** 1.1 500
///        1.0 100
/// ```
pub fn parse_policy(text: &str) -> Policy {
    let mut name = String::new();
    let mut installed = String::new();
    let mut candidate = String::new();
    let mut table = Vec::new();
    let mut in_table = false;
    for line in text.lines() {
        let t = line.trim_end();
        if let Some(rest) = t.strip_suffix(':') {
            if !rest.contains(' ') && name.is_empty() {
                name = rest.to_string();
                continue;
            }
        }
        let tr = t.trim_start();
        if let Some(v) = tr.strip_prefix("Installed:") {
            installed = v.trim().to_string();
            continue;
        }
        if let Some(v) = tr.strip_prefix("Candidate:") {
            candidate = v.trim().to_string();
            continue;
        }
        if tr == "Version table:" {
            in_table = true;
            continue;
        }
        if in_table {
            // " *** 1.1 500" or "     1.0 100  repo"
            let tr2 = tr.trim_start_matches('*').trim_start();
            let mut it = tr2.split_whitespace();
            if let Some(ver) = it.next() {
                // next token is priority number
                let pri = it.next().unwrap_or("").to_string();
                if !ver.is_empty() && ver.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    table.push((ver.to_string(), pri));
                }
            }
        }
    }
    Policy {
        name,
        installed,
        candidate,
        table,
    }
}

/// Fetch policy for a package.
pub fn policy(pkg: &str) -> io::Result<Policy> {
    Ok(parse_policy(&run_cache(&["policy", pkg])?))
}

// ================= holds =================

/// List held packages (`apt-mark showhold`).
pub fn held() -> io::Result<Vec<String>> {
    Ok(run_mark(&["showhold"])?
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

/// Hold a package.
pub fn hold(pkg: &str) -> io::Result<()> {
    validate_pkg(pkg)?;
    run_mark(&["hold", pkg]).map(|_| ())
}

/// Unhold a package.
pub fn unhold(pkg: &str) -> io::Result<()> {
    validate_pkg(pkg)?;
    run_mark(&["unhold", pkg]).map(|_| ())
}

/// Package name sanity (apt pkg names: [a-z0-9][a-z0-9+._:-]*).
fn validate_pkg(pkg: &str) -> io::Result<()> {
    if pkg.is_empty()
        || !pkg.chars().all(|c| {
            c.is_ascii_alphanumeric() || c == '+' || c == '.' || c == '-' || c == '_' || c == ':'
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("bad package name: {pkg:?}"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_upgradable_real_shape() {
        let text = "Listing...\nDone\nfirefox-locale-en/zena 161.0.1+linuxmint1 amd64 [upgradable from: 161.0+linuxmint1]\nlibnftables1/noble-updates,noble-security 1.0.9-1ubuntu0.2 amd64 [upgradable from: 1.0.9-1ubuntu0.1]\n";
        let ups = parse_upgradable(text);
        assert_eq!(ups.len(), 2);
        assert_eq!(ups[0].name, "firefox-locale-en");
        assert_eq!(ups[0].pocket, "zena");
        assert_eq!(ups[0].candidate, "161.0.1+linuxmint1");
        assert_eq!(ups[0].installed, "161.0+linuxmint1");
        assert!(!ups[0].is_security());
        assert!(ups[1].is_security());
        assert_eq!(ups[1].arch, "amd64");
    }

    #[test]
    fn test_parse_deb_line() {
        let s = parse_deb_line(
            "deb [arch=amd64 signed-by=/k.gpg] https://x.com/debian stable main contrib",
            "/etc/apt/sources.list.d/x.list",
        )
        .unwrap();
        assert_eq!(s.kind, "deb");
        assert_eq!(s.uri, "https://x.com/debian");
        assert_eq!(s.suite, "stable");
        assert_eq!(s.components, vec!["main", "contrib"]);
        assert!(s.options.contains("arch=amd64"));
        assert!(parse_deb_line("# deb http://x y z", "f").is_none());
        assert!(parse_deb_line("not a deb line", "f").is_none());
    }

    #[test]
    fn test_parse_sources_deb822() {
        let text = "Types: deb\nURIs: https://brave.com/apt\nSuites: stable\nComponents: main\nArchitectures: amd64 arm64\nSigned-By: /k.gpg\n\nTypes: deb-src\nURIs: https://e.com/deb\nSuites: noble-updates\nComponents: main universe\n";
        let srcs = parse_sources_file(text, "x.sources");
        assert_eq!(srcs.len(), 2);
        assert_eq!(srcs[0].kind, "deb");
        assert_eq!(srcs[0].uri, "https://brave.com/apt");
        assert_eq!(srcs[0].suite, "stable");
        assert_eq!(srcs[0].components, vec!["main"]);
        assert!(srcs[0].options.contains("arch=amd64 arm64"));
        assert_eq!(srcs[1].kind, "deb-src");
        assert_eq!(srcs[1].suite, "noble-updates");
    }

    #[test]
    fn test_parse_policy_real_shape() {
        let text = "firefox:\n  Installed: 161.0+linuxmint1\n  Candidate: 161.0.1+linuxmint1\n  Version table:\n     161.0.1+linuxmint1 500\n        500 https://x.com/apt stable/main amd64 Packages\n *** 161.0+linuxmint1 100\n        100 /var/lib/dpkg/status\n";
        let p = parse_policy(text);
        assert_eq!(p.name, "firefox");
        assert_eq!(p.installed, "161.0+linuxmint1");
        assert_eq!(p.candidate, "161.0.1+linuxmint1");
        assert!(p.table.iter().any(|(v, _)| v == "161.0.1+linuxmint1"));
    }

    #[test]
    fn validate_pkg_names() {
        assert!(validate_pkg("firefox").is_ok());
        assert!(validate_pkg("libnftables1:amd64").is_ok());
        assert!(validate_pkg("..").is_ok()); // dots allowed; apt rejects later
        assert!(validate_pkg("bad name").is_err());
        assert!(validate_pkg("semi;colon").is_err());
    }
}
