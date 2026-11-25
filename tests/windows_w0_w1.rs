use ripuh::config::RipuhPaths;
use ripuh::deploy_keys::DeployIdentityName;
use ripuh::dev::{AdminAccess, DevPaths, HostProfileName, RipuhDev};
use ripuh::doctor::{CheckLevel, run_doctor};
use ripuh::install::{InstallOptions, Installer};
use ripuh::platform::HostPlatform;
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::path::Path;

#[test]
fn platform_probe_parser_distinguishes_linux_and_windows() {
    assert_eq!(
        HostPlatform::parse_probe("Linux\n").unwrap(),
        HostPlatform::Linux
    );
    assert_eq!(
        HostPlatform::parse_probe("Microsoft Windows [Version 10.0.19044.0]\r\n").unwrap(),
        HostPlatform::Windows
    );
    assert!(HostPlatform::parse_probe("Darwin").is_err());
}

#[test]
fn windows_production_paths_use_program_files_and_program_data() {
    let paths = RipuhPaths::windows_production();

    assert_eq!(paths.platform, HostPlatform::Windows);
    assert_eq!(
        windows_style(&paths.operator_binary),
        r"C:\Program Files\Ripuh\ripuh.exe"
    );
    assert_eq!(
        windows_style(&paths.config_root),
        r"C:\ProgramData\Ripuh\config"
    );
    assert_eq!(
        windows_style(&paths.apps_root),
        r"C:\ProgramData\Ripuh\apps"
    );
    assert_eq!(
        windows_style(&paths.windows_sshd_config_file),
        r"C:\ProgramData\ssh\sshd_config"
    );
}

fn windows_style(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\")
}

#[test]
fn isolated_windows_paths_do_not_change_linux_test_defaults() {
    let temp = tempfile::tempdir().unwrap();
    let linux = RipuhPaths::isolated(temp.path());
    let windows = RipuhPaths::isolated_for(temp.path(), HostPlatform::Windows);

    assert_eq!(linux.platform, HostPlatform::Linux);
    assert!(linux.systemd_unit_dir.ends_with("etc/systemd/system"));
    assert_eq!(windows.platform, HostPlatform::Windows);
    assert!(windows.program_root.ends_with("Program Files/Ripuh"));
    assert!(windows.config_root.ends_with("ProgramData/Ripuh/config"));
}

#[test]
fn ripuhdev_remote_probe_is_explicit_and_cached() {
    let temp = tempfile::tempdir().unwrap();
    let paths = DevPaths::isolated(temp.path());
    let runner = RecordingCommandRunner::with_outputs([
        CommandOutput::failure(1, b"uname unavailable".to_vec()),
        CommandOutput::success(b"Microsoft Windows [Version 10.0.19044.0]\r\n".to_vec()),
    ]);
    let dev = RipuhDev::new(&runner, paths);
    let host = HostProfileName::parse("home-server").unwrap();
    let identity = DeployIdentityName::parse("devramar").unwrap();
    dev.add_host(&host, "192.168.1.50".to_owned(), 22, &identity)
        .unwrap();

    let platform = dev
        .probe_platform(
            &host,
            &AdminAccess {
                user: Some("administrator".to_owned()),
                ..Default::default()
            },
        )
        .unwrap();

    assert_eq!(platform, HostPlatform::Windows);
    assert_eq!(
        dev.host(&host).unwrap().platform,
        Some(HostPlatform::Windows)
    );
    let calls = runner.calls();
    assert_eq!(
        calls[0].args_ref().last().unwrap().to_string_lossy(),
        "uname -s"
    );
    assert_eq!(
        calls[1].args_ref().last().unwrap().to_string_lossy(),
        "cmd.exe /d /c ver"
    );
}

#[test]
fn windows_w1_installer_is_fakeable_and_doctor_reports_foundation_healthy() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated_for(temp.path(), HostPlatform::Windows);

    // A fake-backed installer uses an already staged service-host binary.
    std::fs::create_dir_all(&paths.program_root).unwrap();
    std::fs::write(paths.program_root.join("ripuh-host.exe"), b"test fixture").unwrap();

    let mut outputs = vec![
        CommandOutput::success(Vec::new()),          // admin check
        CommandOutput::success(b"19044\n".to_vec()), // Windows floor
        CommandOutput::success(Vec::new()),          // OpenSSH install/start
    ];
    outputs.extend((0..9).map(|_| CommandOutput::success(Vec::new()))); // protected roots
    outputs.push(CommandOutput::success(b"19044\n".to_vec())); // doctor platform
    outputs.extend((0..5).map(|_| CommandOutput::success(Vec::new()))); // where.exe
    outputs.push(CommandOutput::success(
        b"SERVICE_NAME: sshd\r\n        STATE              : 4  RUNNING\r\n".to_vec(),
    ));

    let runner = RecordingCommandRunner::with_outputs(outputs);
    Installer::new(&runner, paths.clone())
        .install(&InstallOptions::default())
        .unwrap();

    assert!(paths.operator_binary.is_file());
    assert!(paths.config_root.is_dir());
    assert!(paths.apps_root.is_dir());
    assert!(paths.ingress_root.is_dir());

    let calls = runner.calls();
    assert!(
        calls
            .iter()
            .any(|call| call.display().contains("Get-WindowsCapability"))
    );
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.display().contains("SetSecurityDescriptorSddlForm"))
            .count(),
        9
    );
}

#[test]
fn windows_doctor_rejects_hosts_below_ltsc_2021_floor() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated_for(temp.path(), HostPlatform::Windows);
    let mut outputs = vec![CommandOutput::success(b"17763\n".to_vec())];
    outputs.extend((0..5).map(|_| CommandOutput::success(Vec::new())));
    outputs.push(CommandOutput::success(b"STATE : 4 RUNNING".to_vec()));
    let runner = RecordingCommandRunner::with_outputs(outputs);

    let report = run_doctor(&runner, &paths).unwrap();
    assert!(report.checks.iter().any(|check| {
        check.level == CheckLevel::Error && check.message.contains("below the required 19044")
    }));
    assert!(!report.healthy());
}
