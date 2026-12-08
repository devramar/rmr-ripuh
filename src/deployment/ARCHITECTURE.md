# Deployment Engine

ARCH_NODE:Deployment Engine

The deployment engine converts an untrusted application archive into an immutable validated release, atomically activates it through the shared `active-release` ID file, and coordinates native service restart, rollback, and history. Production does not probe application endpoints.

## Invariants

A release directory is only created by moving a fully extracted and validated staging directory. Activation pointers are managed atomically. Both platforms extract beneath the protected release parent, ensuring atomic publication never crosses the updater sandbox mount boundaries or separate filesystems. On Windows this also preserves inherited NTFS ACLs. On Linux the temporary parent is created with mode 0700. The global staging directory remains for stabilising uploaded archives, not extracted releases. The service resolves the marker to a concrete immutable directory at launch. Uploaded archives never control destination paths, systemd unit names, hooks, users, or host configuration.

## Trust boundary

Archive paths and tar entry types are inspected before extraction. RIPUH currently rejects all archive links and special files rather than attempting to preserve them safely.

ARCH_REFERENCE:Application Management

The deployment engine consumes validated application configuration and derives the release root and configured entrypoint from it.

ARCH_REFERENCE:Trusted Hooks

Deployment phases expose injected gate/observer events so trusted host hooks can extend deployment without making artifacts executable policy.

ARCH_REFERENCE:Automatic Ingress

Automatic ingress supplies the same deployment engine with a no-follow, root-controlled copy of the uploaded artifact after the ready-marker protocol completes.

W4.2g adds explicit version selection. `selection-pins.json` lives beside `active-release`, in the trusted installation root. Record every possible live release before changing the marker; only clear pins after a successful managed restart or stop. Pruning preserves the selected, recovery and pinned versions. See `docs/version-management.md` for native identity inference and limitations.
