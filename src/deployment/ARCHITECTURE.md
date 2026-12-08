# Deployment Engine

ARCH_NODE:Deployment Engine

Validates hostile archives, publishes immutable releases, selects versions and coordinates activation, recovery and retention. Extraction stages on the destination mount before atomic publication. Selected, running and recovery releases are protected from pruning. Failed native activation can recover a prior version; a later process crash is not a release rollback. Persistent app data is untouched.

ARCH_REFERENCE:Application Management

Resolves trusted configuration before choosing any filesystem destination.

ARCH_REFERENCE:Application Runtime

Publishes a release marker and delegates native start/restart; protects potentially live releases.

ARCH_REFERENCE:Trusted Hooks

Emits bounded gate/observer events during the transaction.
