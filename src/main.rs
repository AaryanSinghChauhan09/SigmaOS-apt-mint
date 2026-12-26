#![forbid(unsafe_code)]
#![deny(clippy::all)]
//! SigmaOS-apt-mint — mintUpdate-style apt maintenance CLI.
//!
//! Commands:
//!   updates [--security]        pending upgrades (mintUpdate core)
//!   security                    security-pocket updates only
//!   sources                     list configured apt sources
//!   policy <pkg>                apt-cache policy for a package
//!   hold <pkg> / unhold <pkg>   apt-mark hold management
//!   holds                       list held packages
//!   refresh-check               sources sanity (files parse, no net)

use std::process::ExitCode;

use apt_mint::{held, hold, list_sources, policy, security_updates, unhold, upgradable};

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("apt-mint: {msg}");
    ExitCode::from(1)
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: apt-mint <updates|security|sources|policy|hold|unhold|holds|refresh-check> ..."
    );
    ExitCode::from(2)
}

fn json_escape(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn print_upgrades(ups: &[apt_mint::Upgrade], json: bool) {
    if json {
        let items: Vec<String> = ups
            .iter()
            .map(|u| {
                format!(
                    "{{\"name\":{},\"installed\":{},\"candidate\":{},\"pocket\":{},\"security\":{}}}",
                    json_escape(&u.name),
                    json_escape(&u.installed),
                    json_escape(&u.candidate),
                    json_escape(&u.pocket),
                    u.is_security()
                )
            })
            .collect();
        println!(
            "{{\"upgrades\":[{}],\"count\":{}}}",
            items.join(","),
            ups.len()
        );
        return;
    }
    for u in ups {
        let sec = if u.is_security() { " [security]" } else { "" };
        println!(
            "{}\t{} -> {}\t{}{}",
            u.name, u.installed, u.candidate, u.pocket, sec
        );
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        return usage();
    };
    if matches!(cmd.as_str(), "-V" | "--version") {
        println!("apt-mint {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if matches!(cmd.as_str(), "-h" | "--help") {
        println!(
            "usage: apt-mint <updates|security|sources|policy|hold|unhold|holds|refresh-check> [--json] [--dry-run] [--version]"
        );
        return ExitCode::SUCCESS;
    }
    let json = args.iter().any(|a| a == "--json");
    let dry_run = args.iter().any(|a| a == "--dry-run");
    match cmd.as_str() {
        "updates" => {
            let security_only = args.iter().any(|a| a == "--security");
            match if security_only {
                security_updates()
            } else {
                upgradable()
            } {
                Ok(ups) => {
                    print_upgrades(&ups, json);
                    if !json {
                        println!("{} upgradable", ups.len());
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("apt list failed: {e}")),
            }
        }
        "security" => match security_updates() {
            Ok(ups) => {
                print_upgrades(&ups, json);
                if !json {
                    println!("{} security updates", ups.len());
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(format!("apt list failed: {e}")),
        },
        "sources" => match list_sources() {
            Ok(srcs) => {
                if json {
                    let items: Vec<String> = srcs
                        .iter()
                        .map(|s| {
                            let comps: Vec<String> =
                                s.components.iter().map(|c| json_escape(c)).collect();
                            format!(
                                "{{\"kind\":{},\"uri\":{},\"suite\":{},\"components\":[{}],\"options\":{},\"file\":{}}}",
                                json_escape(&s.kind.to_string()),
                                json_escape(&s.uri),
                                json_escape(&s.suite),
                                comps.join(","),
                                json_escape(&s.options),
                                json_escape(&s.file)
                            )
                        })
                        .collect();
                    println!(
                        "{{\"sources\":[{}],\"count\":{}}}",
                        items.join(","),
                        srcs.len()
                    );
                } else {
                    for s in &srcs {
                        let comps = s.components.join(" ");
                        let opts = if s.options.is_empty() {
                            String::new()
                        } else {
                            format!(" [{}]", s.options)
                        };
                        println!(
                            "{} {} {} {}{}\t({})",
                            s.kind, s.uri, s.suite, comps, opts, s.file
                        );
                    }
                    println!("{} sources", srcs.len());
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(format!("sources failed: {e}")),
        },
        "policy" => {
            let Some(pkg) = args.iter().skip(1).find(|a| !a.starts_with('-')) else {
                return usage();
            };
            match policy(pkg) {
                Ok(p) => {
                    if json {
                        let table: Vec<String> = p
                            .table
                            .iter()
                            .map(|(ver, pri)| {
                                format!("{{\"version\":{},\"priority\":{pri}}}", json_escape(ver))
                            })
                            .collect();
                        println!(
                            "{{\"name\":{},\"installed\":{},\"candidate\":{},\"table\":[{}]}}",
                            json_escape(&p.name),
                            json_escape(&p.installed),
                            json_escape(&p.candidate),
                            table.join(",")
                        );
                    } else {
                        println!("{}:", p.name);
                        println!("  Installed: {}", p.installed);
                        println!("  Candidate: {}", p.candidate);
                        for (ver, pri) in &p.table {
                            println!("    {ver} {pri}");
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("policy failed: {e}")),
            }
        }
        "hold" => {
            let Some(pkg) = args.iter().skip(1).find(|a| !a.starts_with('-')) else {
                return usage();
            };
            if dry_run {
                if json {
                    println!(
                        "{{\"action\":\"hold\",\"package\":{},\"dry_run\":true}}",
                        json_escape(pkg)
                    );
                } else {
                    println!("[dry-run] would hold {pkg}");
                }
                return ExitCode::SUCCESS;
            }
            match hold(pkg) {
                Ok(()) => {
                    if json {
                        println!(
                            "{{\"action\":\"hold\",\"package\":{},\"dry_run\":false}}",
                            json_escape(pkg)
                        );
                    } else {
                        println!("{pkg} held");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("hold failed: {e}")),
            }
        }
        "unhold" => {
            let Some(pkg) = args.iter().skip(1).find(|a| !a.starts_with('-')) else {
                return usage();
            };
            if dry_run {
                if json {
                    println!(
                        "{{\"action\":\"unhold\",\"package\":{},\"dry_run\":true}}",
                        json_escape(pkg)
                    );
                } else {
                    println!("[dry-run] would unhold {pkg}");
                }
                return ExitCode::SUCCESS;
            }
            match unhold(pkg) {
                Ok(()) => {
                    if json {
                        println!(
                            "{{\"action\":\"unhold\",\"package\":{},\"dry_run\":false}}",
                            json_escape(pkg)
                        );
                    } else {
                        println!("{pkg} unheld");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("unhold failed: {e}")),
            }
        }
        "holds" => match held() {
            Ok(pkgs) => {
                if json {
                    let items: Vec<String> = pkgs.iter().map(|p| json_escape(p)).collect();
                    println!(
                        "{{\"holds\":[{}],\"count\":{}}}",
                        items.join(","),
                        pkgs.len()
                    );
                } else {
                    for p in &pkgs {
                        println!("{p}");
                    }
                    println!("{} held", pkgs.len());
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(format!("holds failed: {e}")),
        },
        "refresh-check" => match list_sources() {
            Ok(srcs) => {
                if srcs.is_empty() {
                    if json {
                        println!("{{\"ok\":false,\"sources\":0}}");
                    } else {
                        println!("no apt sources configured");
                    }
                    return ExitCode::from(1);
                }
                if json {
                    println!("{{\"ok\":true,\"sources\":{}}}", srcs.len());
                } else {
                    println!("{} sources parse OK", srcs.len());
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(format!("sources failed: {e}")),
        },
        _ => usage(),
    }
}
