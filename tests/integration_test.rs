use std::process::Command;

#[test]
fn cli_help_and_unknown_command_behave_deterministically() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_SigmaOS-apt-mint");

    // Act
    let help = Command::new(bin).arg("--help").output().expect("run help");
    let bad = Command::new(bin)
        .arg("nonexistent-subcommand")
        .output()
        .expect("run bad");

    // Assert
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("apt-mint"));
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn cli_version_and_dry_run_hold_json() {
    // Arrange
    let bin = env!("CARGO_BIN_EXE_SigmaOS-apt-mint");

    // Act
    let ver = Command::new(bin)
        .arg("--version")
        .output()
        .expect("run version");
    let hold_dry = Command::new(bin)
        .args(["hold", "bash", "--dry-run", "--json"])
        .output()
        .expect("run dry-run hold");
    let unhold_dry = Command::new(bin)
        .args(["unhold", "bash", "--dry-run", "--json"])
        .output()
        .expect("run dry-run unhold");

    // Assert
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).contains("apt-mint"));
    assert!(hold_dry.status.success());
    let hold_out = String::from_utf8_lossy(&hold_dry.stdout);
    assert!(hold_out.contains("\"action\":\"hold\""));
    assert!(hold_out.contains("\"dry_run\":true"));
    assert!(unhold_dry.status.success());
    assert!(String::from_utf8_lossy(&unhold_dry.stdout).contains("\"action\":\"unhold\""));
}
