// Import from thermite.js. Return cloud-init fields so a stack can append
// them to the same user data that installs the apps and the phux binary.
export function phuxConsole(services) {
  if (!Array.isArray(services) || services.length < 1 || services.length > 32) {
    throw new Error("phux needs 1–32 services (two panes each)")
  }
  for (const name of services) {
    if (typeof name !== "string" || !/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,199}$/.test(name)) {
      throw new Error("expected a simple service name without .service")
    }
  }

  return {
    write_files: [
      {
        path: "/usr/local/libexec/phux-ops",
        permissions: "0755",
        content: `#!/bin/sh
set -eu
until phux ls -q >/dev/null 2>&1; do sleep 0.1; done
phux new --json -s ops --empty >/dev/null
for name in ${services.join(" ")}; do
  pane=$(phux spawn --session ops -- watch -n 3 -x systemctl --no-pager status "$name.service")
  phux rename "$pane" "$name"
  phux spawn --target "$pane" --ratio 0.4 -- journalctl --no-pager -n 50 -f -u "$name.service"
done
`,
      },
      {
        path: "/etc/systemd/system/phux-ops.service",
        content: `[Unit]
Description=Host-local phux operations console
After=local-fs.target

[Service]
User=phuxops
RuntimeDirectory=phux-ops
RuntimeDirectoryMode=0700
WorkingDirectory=/run/phux-ops
Environment=HOME=/run/phux-ops PHUX_SOCKET=/run/phux-ops/server.sock
ExecStart=/usr/local/bin/phux server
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
