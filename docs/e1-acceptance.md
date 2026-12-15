# E1 — Packaged Ubuntu acceptance record

Date: 2026-12-15. Implementation baseline: `afb4c9a4fcffed91931d49115dd0244086e4f619` (operator repository). Evidence: operator-supplied Zup log and reported native command output, not an independent remote inspection. This is a development acceptance record, not a release certification.

## Accepted evidence

| Area | Evidence | Result |
|---|---|---|
| E1a–E1c | Earlier local checks and operator-confirmed native Nginx HTTP routing and remote administration | Passed |
| E1d and unplug extension | Operator confirmed packaged update, provider removal/reattachment, public HTTPS, live route mutation, credential isolation, Nginx/Cloudflare/Nginx/Cloudflare switching and preservation of routes | Passed |
| E1e | All nine Zup checks passed; 172 native tests; commit `5f6ab63225d1f987852d440dc3b25378779c4669` | Passed |
| E1f automated | All nine Zup checks passed; 177 native tests, including doctor drift, owned purge, bootstrap private transport and application removal guards; Windows check/build passed | Passed |
| Packaged update | All three SSH host public-key hashes matched; package inventory diff empty; application PID and selected release preserved during update | Passed |
| Desired routing state | Both saved route files matched their baseline after update and reboot | Passed |
| Doctor | Standard and privileged invocations healthy; privileged variant validated private credential match; deliberate generated ingress modification was rejected | Passed |
| Application removal | Referenced temporary application refused removal; registration survived; removal succeeded after its route was deleted | Passed |
| Bootstrap and help | Conflicting Nginx/Cloudflare and no-edge/Cloudflare inputs rejected; operator approved help | Passed for argument handling |
| Reboot | SSH host public-key hashes unchanged; connector and existing app active; root doctor healthy | Passed for native service recovery |

The local validator intentionally skipped clean/format; a pre-existing Windows `unused_mut` warning did not fail its checks. The old SSH identity-change incident is unexplained, not reproduced in this sweep. Doctor reported two quarantined uploads for review; these were warnings, not host consistency failures. No credential bytes, personal hostnames or addresses belong in this record.

## Native checks not yet evidenced

| Area | Remaining gate |
|---|---|
| Fresh Cloudflare bootstrap | Provision a disposable supported Ubuntu host from the packaged distribution with a signed package source and a dedicated local tunnel JSON, verify profile publication, deploy access, doctor and connector readiness. Existing-host install and automated bootstrap transport are already validated. |
| Distinct origins | Add two test routes to two distinct loopback listeners with distinguishable responses; confirm both through their proxied public hostnames, then remove the temporary routes and DNS. Existing two saved routes point to the same origin, so they do not prove this gate. |
| Certbot | On a disposable or explicitly approved publicly reachable Nginx host, issue a certificate for a test hostname and verify native HTTPS and renewal dry-run. Do not alter existing Cloudflare DNS or certificates without a separate plan. |
| Full purge | On a disposable host or recoverable snapshot, check ownership-guarded removal and retained external packages, DNS, account tunnel and certificate assets. Automated coverage passed; destructive native execution is not established. |
| Public HTTPS after latest reboot | Earlier public HTTPS was confirmed; the most recent report contains native recovery and configuration results, not the final external curl transcript. Recheck once from a workstation if desired. |

## Closure

E1 implementation and the in-place Ubuntu operational sweep are accepted. E1g is an evidence consolidation only; it does not mark any outstanding gate passed. Operator may explicitly defer remaining native checks to final release acceptance and continue W4.3, or elect to complete them first. Retain any deferred item in the final release checklist. No purge or fresh host reset is required for the already validated workflow. No application health gates, DNS automation, remotely managed tunnels, or zero-downtime claims have been introduced.
