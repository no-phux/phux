---
group: automate
order: 6.25
nav: Host results
---

# Host results

Read `--json` output from commands that check the server, manage services,
connect hosts and grant access.

See the [CLI reference](./reference/cli.md) for arguments,
[JSON results](./json-results.md) for the command report format and
[CLI results](./cli-results.md) for sessions and panes.
Read [errors on stderr](./scripting.md#json-output-and-errors) separately.

## Diagnostics and services

| Command | Fields |
| --- | --- |
| `audit tail`, `audit verify` | [Audit records and verification failures](./compatibility.md#audit-results). |
| `report`, `report new`, `report show` | List: `reports_dir`, `latest`, `reports[]`. New/show: `id`, `path`, `report`. |
| `doctor` | [Local checks and host checklist](./compatibility.md#diagnostic-results). |
| `service install`, `service prune-logs`, `service reconcile`, `service start`, `service uninstall` | Command report. |
| `server restart` | Command report by default. With `restore.on-start = false`, a successful restart runs `restore` and returns its result. |
| `service status` | `supported`, `installed`, `unit` (null if unsupported), `state` (`not_installed`, `armed`, `running`, `stopped`), `running`, `armed`. All four states exit 0. |
| `server permissions` | [Privacy report and settings result](./compatibility.md#server-permissions). |
| `upgrade` | [Result](./compatibility.md#upgrade-result). |
| `update`, `channel` | [Update result v2](./compatibility.md#update-result). |
| `policy` | `path`, `store`, `reason`, `fix`, `profile`, `managed_by`, `min_version`, `websocket_origins`, `audit_reads`, `version`, `features`, `warnings`. Optional `explain`: `sources`, `direction`, `host`, `peer`, `decisions`. |

## Hosts and access

| Command | Fields |
| --- | --- |
| `forward ls`, `forward close` | List: `operation`, `listeners[]` (`id`, `direction`, `client_id`, `client_name`, `listen_host`, `listen_port`, `host`, `port`, `since_ms`, `active`, `to_target`, `from_target`). Close: `closed`. |
| `host ls`, `host show` | List: `hosts[]` (each adds nullable `theme`), `local` (`name`, `color`, `theme`, `cert_fingerprint`). Show: `host`. Rows include `name`, `role`, `endpoint`, `enabled`, `token_file`, `cert_fingerprint`, `tls_server_name`, `session`, `ssh`, `direct`, `client_cert`, `client_key`, `client_key_kind`, `color`. |
| `host add`, `host renew` | `host`, `enrollment` (`status`, `error`, `credential_id`, `expires_at`, `previous_credential_id`, `previous_revoked`, `warnings`); add may include `hub_service` and `hub_reload`. |
| `host disable`, `host enable`, `host rename`, `host rm` | Disable/enable: `host`, `requires_restart`, optional `hub_reload`. Rename: `renamed` (`from`, `to`, `role`), `requires_restart`, optional `hub_reload`. Remove: `removed` (`name`, `role`), optional `revoked_credentials`, `hub_reload`, and `unfinished_renewal` (`credential_id`, `revoke`: the command that ends that key there). |
| `host color`, `host discover`, `host upgrade` | Color: `host` (`name`, `local`, `color`). Discover: `tailscale` (`state`, `cli`, `auth_url`, `tailnet`, `self`), `peers[]`. Upgrade: `hosts[]` (`name`, `status`, `previous_endpoint`, `endpoint`, `candidate`, `error`). |
| `host ticket`, `host join` | Ticket: `satellite`, `ticket_id`, `expires_at`, `hub`, `ca_fingerprint`, `join_code`, `enabled`, `link`, `hub_reload`. Join: `satellite`, `hub`, `credential_id`, `client_cert`, `client_key`, `link`, `server_reload`. |
| `relay pair`, `relay connect` | Pair: `route`, `token`, `cert_fingerprint`, `tokens_path`. Connect: `relay`, `token_file`, `cert_fingerprint`, `config_path`, `policy_set`, `tunnel` (`state`, `error`). |
| `pair` | `token`, `cert_fingerprint`, `overlay_addresses`, `ws_addr`, `quic_addr`, `connect_link`, `tokens_path`, `credential_id`, `generation`, `expires_at`. Additional fields can include `ca_fingerprint`, `single_use`, `link_expires_at`, `enrollment_ticket`, `enrollment_ticket_id`, `enrollment_expires_at`, `relay`. |
| `pair ls`, `pair prune`, `pair revoke`, `pair rotate` | `operation`, `tokens_path`. List adds `tailnet_owner`, `credentials`. Prune: `unused_for`, `revoked`. Revoke: `credential_id`. Rotate: `credential_id`, `generation`, `token`, `overlap_seconds`. |
| `workload authority`, `workload list` | Authority: `ca_fingerprint`, `created`; rotation: `rotated`, `ca_fingerprint`, `previous_ca_fingerprint`, `server_cert_fingerprint`, `retired_suffix`. List: `registry_instance`, `registry_generation`, `credentials`. |
| `workload add-key` | `operation`, `credential_id`, `material`, `scopes`, `principal`, `expires_at`, `registry_generation`, `certificate_written`, `replaced`, conditional `certificate_chain`. |
| `workload renew` | `operation`, `credential_id`, `previous_credential_id`, `expires_at`, `renewed`; for a signing request `certificate_chain`, for a certificate `registry_generation`. Both come with the certificate that is replaced after them on stdin. |
| `workload grant`, `workload ungrant`, `workload repair-paired` | `credential_id`, `registry_generation`, `updated`, `scopes`. Grant/ungrant add `operation`, `scope`, `meaning`. |
| `workload revoke`, `workload sync-managed` | Revoke: `operation`, `credential_id`, `revoked_at`, `newly_revoked`, `registry_generation`; ticket variant uses `ticket_id`, `newly_revoked`, `operation`. Sync: `operation`, `org`, `added`, `updated`, `removed`, `unchanged`, `registry_generation`, `restart_required`. |
