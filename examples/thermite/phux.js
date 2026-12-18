// Import from thermite.js. Return cloud-init fields so a stack can append
// them to the same user data that installs the apps and the phux binary.
export function phuxConsole(services) {
  if (!Array.isArray(services) || services.length < 1 || services.length > 32) {
    throw new Error("phux needs 1–32 services (two panes each)")
  }
  for (let i = 0; i < services.length; i++) {
    const name = services[i]
    if (typeof name !== "string" || !/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,199}$/.test(name)) {
      throw new Error("expected a simple service name without .service")
    }
    if (services.indexOf(name) !== i) {
      throw new Error("duplicate service name")
    }
  }

  return {
    write_files: [
      {
        path: "/usr/local/libexec/phux-ops",
        permissions: "0755",
        content: `#!/bin/sh
set -eu
for cmd in phux watch systemctl journalctl; do
  command -v "$cmd" >/dev/null || { echo "missing $cmd" >&2; exit 1; }
done
attempts=100
until phux ls -q >/dev/null 2>&1; do
  attempts=$((attempts - 1))
  [ "$attempts" -gt 0 ] || { phux ls -q >&2; exit 1; }
  sleep 0.1
done
phux new --json -s ops --empty >/dev/null
for name in ${services.join(" ")}; do
  pane=$(phux spawn --session ops -- watch -n 3 -x systemctl --no-pager status "$name.service")
  phux rename "$pane" "status-$name"
  logs=$(phux spawn --target "$pane" --ratio 0.4 -- journalctl --no-pager -n 50 -f -u "$name.service")
  phux rename "$logs" "logs-$name"
done
`,
      },
      {
        path: "/etc/systemd/system/phux-ops.service",
        content: `[Unit]
Description=Host-local phux operations console
After=local-fs.target systemd-journald.service

[Service]
User=phuxops
RuntimeDirectory=phux-ops
RuntimeDirectoryMode=0700
WorkingDirectory=/run/phux-ops
Environment=HOME=/run/phux-ops PHUX_SOCKET=/run/phux-ops/server.sock
Environment=XDG_STATE_HOME=/run/phux-ops/state XDG_CONFIG_HOME=/run/phux-ops/config
Environment=PATH=/usr/local/bin:/usr/bin:/bin
UMask=0077
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=yes
ExecStart=/usr/local/bin/phux server --no-seed
ExecStartPost=/usr/local/libexec/phux-ops
TimeoutStartSec=30
Restart=always
RestartSec=3
NoNewPrivileges=yes
RestrictAddressFamilies=AF_UNIX

[Install]
WantedBy=multi-user.target
`,
      },
    ],
    runcmd: [
      ["systemctl", "daemon-reload"],
      ["systemctl", "enable", "--now", "phux-ops.service"],
    ],
  }
}
