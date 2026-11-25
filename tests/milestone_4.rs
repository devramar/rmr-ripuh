use ripuh::app::AppName;
use ripuh::config::RipuhPaths;
use ripuh::hooks::{HookContext, HookDispatcher, HookRegistry};
use ripuh::util::command::{CommandOutput, RecordingCommandRunner};
use std::fs;

#[test]
fn hook_install_copies_script_into_trusted_storage() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let source = temp.path().join("source.sh");
    fs::write(&source, b"#!/bin/sh\necho first\n").unwrap();

    let bytes = fs::read(&source).unwrap();
    let registry = HookRegistry::new(paths.clone());
    let hook = registry
        .install(
            "deploy.succeeded".into(),
            Some(AppName::parse("test-app").unwrap()),
            5,
            10,
            &bytes,
        )
        .unwrap();

    fs::write(&source, b"#!/bin/sh\necho changed\n").unwrap();
    assert_eq!(
        fs::read(registry.script_path(&hook.id)).unwrap(),
        b"#!/bin/sh\necho first\n"
    );
}

#[test]
fn gate_hook_failure_is_returned() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    let registry = HookRegistry::new(paths.clone());
    registry
        .install(
            "deploy.pre_activate".into(),
            Some(AppName::parse("test-app").unwrap()),
            0,
            10,
            b"#!/bin/sh\nexit 2\n",
        )
        .unwrap();

    let runner =
        RecordingCommandRunner::with_outputs([CommandOutput::failure(2, b"nope".to_vec())]);
    let dispatcher = HookDispatcher::new(&runner, paths, 0);
    let context = HookContext {
        app: Some(AppName::parse("test-app").unwrap()),
        ..Default::default()
    };

    assert!(
        dispatcher
            .dispatch("deploy.pre_activate", &context, true)
            .is_err()
    );
    assert!(
        runner.calls()[0]
            .display()
            .contains("runuser --user updater")
    );
}

#[test]
fn nested_hook_context_suppresses_dispatch() {
    let temp = tempfile::tempdir().unwrap();
    let paths = RipuhPaths::isolated(temp.path());
    HookRegistry::new(paths.clone())
        .install(
            "service.restarted".into(),
            None,
            0,
            10,
            b"#!/bin/sh\nexit 0\n",
        )
        .unwrap();

    let runner = RecordingCommandRunner::default();
    let dispatcher = HookDispatcher::new(&runner, paths, 1);
    dispatcher
        .dispatch("service.restarted", &HookContext::default(), false)
        .unwrap();

    assert!(runner.calls().is_empty());
}
