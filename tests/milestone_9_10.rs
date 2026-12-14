use ripuh::app::{AppName, RawAppConfig, SystemdUnitRenderer, ValidationPolicy};
use ripuh::config::RipuhPaths;
use ripuh::updater::systemd::render_service_unit;
use std::path::PathBuf;

fn app_config(paths: &RipuhPaths) -> ripuh::app::AppConfig {
    let name = AppName::parse("release-app").unwrap();
    ValidationPolicy::production(paths)
        .validate(RawAppConfig {
            schema: 1,
            name: name.to_string(),
            description: "RIPUH 1.0 release test".to_owned(),
            install_root: paths.apps_root.join("release-app"),
            entrypoint: PathBuf::from("release-app"),
            service_user: name.service_user_name(),
            environment_file: paths.env_dir.join("release-app.env"),
            keep_releases: 5,
            health: None,
        })
        .unwrap()
}

#[test]
fn release_version_is_1_0() {
    assert_eq!(ripuh::VERSION, "1.0.0");
}

#[test]
fn application_unit_has_conservative_runtime_sandbox() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let unit = SystemdUnitRenderer::render(&app_config(&paths));

    for setting in [
        "NoNewPrivileges=true",
        "PrivateTmp=true",
        "PrivateDevices=true",
        "ProtectSystem=full",
        "ProtectHome=true",
        "ProtectKernelTunables=true",
        "ProtectKernelModules=true",
        "ProtectKernelLogs=true",
        "ProtectControlGroups=true",
        "ProtectClock=true",
        "LockPersonality=true",
        "RestrictSUIDSGID=true",
        "RestrictRealtime=true",
        "RemoveIPC=true",
        "UMask=0077",
    ] {
        assert!(
            unit.contains(setting),
            "generated app unit is missing {setting}"
        );
    }

    // RIPUH deliberately does not enable MemoryDenyWriteExecute: JIT runtimes such as
    // .NET legitimately need executable mappings.
    assert!(!unit.contains("MemoryDenyWriteExecute=true"));
}

#[test]
fn updater_unit_is_sandboxed_but_can_still_cross_the_privileged_helper_boundary() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let unit = render_service_unit(&paths);

    assert!(unit.contains("ProtectSystem=strict"));
    assert!(unit.contains("ProtectHome=true"));
    assert!(unit.contains("PrivateDevices=true"));
    assert!(unit.contains("UMask=0077"));
    assert!(unit.contains(&format!("ReadWritePaths={}", paths.ingress_root.display())));

    // The updater invokes a narrow sudo rule for ripuh-priv. NoNewPrivileges would
    // make that escalation impossible and therefore is intentionally absent here.
    assert!(!unit.contains("NoNewPrivileges=true"));
}
