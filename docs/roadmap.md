# RIPUH roadmap

## 1.0 — complete implementation boundary

RIPUH 1.0 is the Ubuntu small-host deployment platform targeted by the original roadmap.

- **Milestones 0–6** — core CLI/platform seams, application management, immutable releases, activation/recovery, hooks, restricted ingress, Ubuntu bootstrap, and `ripuhdev` workstation trust/upload flow.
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

## Active platform workstream

- W0–W4.1: native Windows foundation, SCM lifecycle, local broker, immutable releases and unified runtime are implemented; native acceptance remains outstanding.
- W4.2a–h: Linux workstation workflow and native CLI validated by the developer, including fresh VM bootstrap, live API deployment, release selection, execution history and SSH sessions. W4.2i reconciles documentation and acceptance requirements; final candidate gates remain open.
- E1: provider-independent edge routing. E1a–E1b passed local automated validation and the operator confirmed native Ubuntu Nginx routing, provider selection and command behavior. E1c typed remote edge administration passed local automated validation. E1d adds cloudflared installation and credential isolation; its extension adds explicit provider unplug/reattach with retained routes, generated Cloudflare ingress and a workstation server update shortcut. The operator confirmed native Ubuntu update, Nginx/Cloudflare switching, route integrity, public HTTPS, connector isolation and routing lifecycle for E1d-r02. E1e cumulatively passed all nine Zup checks (172 tests), consolidating activation failure reporting, dependency-preserving updates and CLI help. E1f passed all nine local Zup checks (177 tests) and the operator confirmed native packaged update, unchanged SSH identity, package and route integrity, doctor drift detection, guarded application removal and reboot recovery. E1g records the accepted in-place Ubuntu workflow and remaining native release gates; fresh Cloudflare bootstrap, native Certbot issuance, distinct public origins and destructive purge are not yet evidenced. Explicit operator sign-off or deferral is required before closing E1. See [E1 acceptance evidence](e1-acceptance.md) and [provider selection](edge-provider-selection.md).
- W4.3: trusted Windows execution recording and native runtime completion after E1.
- W5–W10: Windows automatic ingress, restricted SFTP/typed administration, hooks/logs, Cloudflare Tunnel and Caddy providers, distribution parity and cross-platform acceptance.

See [milestone evidence](../MILESTONE_STATUS.md), [Windows support](windows-support.md) and [review findings](w42i-review.md). 1.0 remains unreleased.

## 1.1 — signed deployments

Artifact signing is intentionally separate from SSH transport authentication.

1. SSH deployment identities answer **who may place bytes in ingress**.
2. Artifact signing answers **who authorised these exact release bytes for deployment**.

The design should bind the artifact digest and release identity (`application`, `version`, `runtime`) to a cryptographic signature and verify it on the VM before extraction or activation. Signing public keys should be managed independently of SSH deploy keys so transport compromise does not automatically imply release-authorisation compromise.

The concrete signing format/provider is deliberately not fixed yet. Evaluate a small Ed25519/minisign-style format or another well-supported offline signing mechanism before implementation.
