# RIPUH roadmap

## 1.0 path

RIPUH 1.0 remains focused on making a small Ubuntu VM a robust application distributor while keeping standard Linux components authoritative.

- **0.6.x / Milestone 6 — complete** — Ubuntu bootstrap plus `ripuhdev` workstation bootstrap, per-workstation deployment identities, and push uploads.
- **0.7 / Milestone 7 — complete in 0.8.0** — optional first-class Nginx edge routes and transactional generated configuration.
- **0.8 / Milestone 8 — complete in 0.8.0** — optional Certbot/ACME HTTP-01 certificate issuance and renewal integration.
- **0.9 / Milestone 9 — next** — operational hardening, disposable-host acceptance testing, upgrade/interruption recovery, permissions/systemd sandbox review, packaging validation, and 1.0 release gates.
- **1.0** — supported Ubuntu small-host deployment platform.

The 0.8 distribution work also formalises `ripuh` and `ripuhdev` as separately consumable products. `ripuhdev` receives user-local source/package install-update-uninstall tooling; the VM-side `ripuh uninstall` supports preserved-state replacement and explicit destructive purge.

Nginx and automatic TLS are optional first-class modules rather than mandatory host dependencies:

```text
ripuh install nginx
ripuh install auto-tls --email <address>
```

`ripuhdev init` can request the same modules through flags or interactive prompts.

Windows remains an architectural future target rather than a 1.0 deliverable. Platform-varying work should continue to sit behind natural seams such as command execution, package management, users, services, and workstation path/key behavior without pretending Linux and Windows are already interchangeable.

## 1.1 — signed deployments

Artifact signing is intentionally scheduled after 1.0 rather than being mixed into SSH transport authentication.

The intended security distinction is:

1. SSH deployment identities answer **who may place bytes in ingress**.
2. Artifact signing answers **who authorised these exact release bytes for deployment**.

A 1.1 design should bind the artifact digest and release identity (`application`, `version`, `runtime`) to a cryptographic signature and verify it on the VM before extraction or activation. Signing public keys should be managed independently of SSH deploy keys so transport compromise does not automatically imply release-authorisation compromise.

The concrete signing format/provider is deliberately not fixed yet. The design should evaluate a small Ed25519/minisign-style format or another well-supported offline signing mechanism before implementation.
