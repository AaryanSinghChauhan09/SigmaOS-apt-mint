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
