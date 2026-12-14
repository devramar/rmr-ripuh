# Application Management

ARCH_NODE:Application Management

Owns registered application identity, trusted configuration, service registration and lifecycle. Interactive creation/editing validates drafts before confirmation; server revalidates before mutation. Validated definitions derive identities and constrain install/environment roots. Configuration edits cannot silently relocate storage or change service identity. Startup policy is independent of running state. Removal retains releases, environment and home.

ARCH_REFERENCE:Application Runtime

Derives the service identity, home and entrypoint from registered configuration.

ARCH_REFERENCE:Privileged Boundary

Delegates host mutation to semantic privileged operations.

ARCH_REFERENCE:Deployment Engine

Uses registered paths and release state for status and activation.
