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

fn print_upgrades(ups: &[apt_mint::Upgrade]) {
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
    if matches!(cmd.as_str(), "-h" | "--help") {
        println!(
            "usage: apt-mint <updates|security|sources|policy|hold|unhold|holds|refresh-check> ..."
        );
        return ExitCode::SUCCESS;
    }
    match cmd.as_str() {
        "updates" => {
            let security_only = args.iter().any(|a| a == "--security");
            match if security_only {
                security_updates()
            } else {
                upgradable()
            } {
                Ok(ups) => {
                    print_upgrades(&ups);
                    println!("{} upgradable", ups.len());
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("apt list failed: {e}")),
            }
        }
        "security" => match security_updates() {
            Ok(ups) => {
                print_upgrades(&ups);
                println!("{} security updates", ups.len());
                ExitCode::SUCCESS
            }
            Err(e) => fail(format!("apt list failed: {e}")),
        },
        "sources" => match list_sources() {
            Ok(srcs) => {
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
                ExitCode::SUCCESS
            }
            Err(e) => fail(format!("sources failed: {e}")),
        },
        "policy" => {
            let Some(pkg) = args.get(1) else {
                return usage();
            };
            match policy(pkg) {
                Ok(p) => {
                    println!("{}:", p.name);
                    println!("  Installed: {}", p.installed);
                    println!("  Candidate: {}", p.candidate);
                    for (ver, pri) in &p.table {
                        println!("    {ver} {pri}");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("policy failed: {e}")),
            }
        }
        "hold" => {
            let Some(pkg) = args.get(1) else {
                return usage();
            };
            match hold(pkg) {
                Ok(()) => {
                    println!("{pkg} held");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("hold failed: {e}")),
            }
        }
        "unhold" => {
            let Some(pkg) = args.get(1) else {
                return usage();
            };
            match unhold(pkg) {
                Ok(()) => {
                    println!("{pkg} unheld");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(format!("unhold failed: {e}")),
            }
        }
        "holds" => match held() {
            Ok(pkgs) => {
                for p in &pkgs {
                    println!("{p}");
                }
                println!("{} held", pkgs.len());
                ExitCode::SUCCESS
            }
            Err(e) => fail(format!("holds failed: {e}")),
        },
        "refresh-check" => match list_sources() {
            Ok(srcs) => {
                if srcs.is_empty() {
                    println!("no apt sources configured");
                    return ExitCode::from(1);
                }
                println!("{} sources parse OK", srcs.len());
                ExitCode::SUCCESS
            }
            Err(e) => fail(format!("sources failed: {e}")),
        },
        _ => usage(),
    }
}
