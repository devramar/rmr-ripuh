# RIPUH roadmap

## 1.0 — complete implementation boundary

RIPUH 1.0 is the Ubuntu small-host deployment platform targeted by the original roadmap.

- **Milestones 0–6** — core CLI/platform seams, application management, immutable releases, health/rollback, hooks, restricted ingress, Ubuntu bootstrap, and `ripuhdev` workstation trust/upload flow.
- **Milestone 7** — optional first-class Nginx edge routes with transactional generated configuration.
- **Milestone 8** — optional Certbot/ACME HTTP-01 issuance and renewal integration.
- **Milestone 9** — production hardening: systemd sandbox review, ingress/privilege readability review, repeatable release gate, packaging verification, and disposable-host acceptance scenario.
- **Milestone 10** — 1.0 release cut: version/docs/license/changelog alignment, distribution polish, code-first documentation cleanup, and explicit release evidence requirements.

Nginx and automatic TLS remain optional modules:

```text
ripuh install edge
ripuh install auto-tls --email <address>
```

`ripuhdev util bootstrap` can request the same modules through flags or interactive prompts.

Windows is an active beta-development platform workstream; 1.0 has not been released. W0 and W1 establish explicit platform selection, trusted Windows paths, Windows installer/doctor foundations, OpenSSH capability bootstrap, remote platform probing and `windows-x64` host packaging. W2 adds native SCM lifecycle, W3 adds the `Ripuh.Host` broker and W4 adds manual immutable NTFS releases with root ACL verification (native acceptance pending); W4.1 unifies the application runtime. W4.2 (workstation experience and remote administration) precedes W5; its CLI restructuring passed the developer verification pipeline; W4.2b administrator references and key generation passed developer verification; W4.2c password-first Ubuntu bootstrap passed native acceptance; W4.2d remote administration and W4.2e service management/health-check retirement passed developer verification. W4.2f transparent artifact preparation and the EXDEV fix have been validated by the developer with a live dummy API. W4.2g explicit version selection and retention protection passed developer verification. W4.2h Linux native execution history passed developer verification; the follow-up separating live state and completed outcome passed developer verification; the CLI alignment and interactive administrator SSH extension await verification; Windows trusted history remains outstanding. W5–W10 add automatic ingress, SFTP deployment parity, hooks/logs, Caddy edge/TLS, distribution parity and LTSC acceptance. See `docs/windows-support.md`.

## 1.1 — signed deployments

Artifact signing is intentionally separate from SSH transport authentication.

1. SSH deployment identities answer **who may place bytes in ingress**.
2. Artifact signing answers **who authorised these exact release bytes for deployment**.

The design should bind the artifact digest and release identity (`application`, `version`, `runtime`) to a cryptographic signature and verify it on the VM before extraction or activation. Signing public keys should be managed independently of SSH deploy keys so transport compromise does not automatically imply release-authorisation compromise.

The concrete signing format/provider is deliberately not fixed yet. Evaluate a small Ed25519/minisign-style format or another well-supported offline signing mechanism before implementation.
