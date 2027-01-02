#!/bin/sh
# held.sh: a computer `vault`, whose owner this is, and a program there that may only ask to close a pane.
# `$HOME/closes PANE` has it ask. The ssh here is not one: it runs what it is given on this computer.
set -eu
umask 022
bin="$(dirname "$(command -v phux)")"
phux="$bin/phux"
box="$HOME/vault"
mkdir -p "$box/config/phux" "$box/state" "$box/asks/phux"

# What belongs to the vault, and not to this computer.
cat > "$box/on" <<END
#!/bin/sh
unset PHUX_TERMINAL_ID
export PHUX_SOCKET="$box/$SOCK" XDG_CONFIG_HOME="$box/config" XDG_STATE_HOME="$box/state" PHUX_NO_AUTO_LISTEN=1
exec "\$@"
END
cat > "$bin/ssh" <<END
#!/bin/sh
case "\$*" in *"-O check"*) exit 1;; *" -N "*) exit 0;; esac
for last; do :; done
exec "$box/on" sh -c "\$last"
END
chmod 755 "$box/on" "$bin/ssh"

printf '[policy]\nmode = "paired"\n' > "$box/config/phux/config.toml"
"$box/on" "$phux" workload authority --init > /dev/null
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -pkeyopt ec_param_enc:named_curve -nodes -subj /CN=asks \
  -addext subjectAltName=DNS:asks -keyout "$box/key" -out "$box/csr" 2> /dev/null
chmod 600 "$box/key"
"$box/on" "$phux" workload add-key --json --cert-out "$box/cert" \
  --scope 'inventory,observe,?signal,?terminate@global' < "$box/csr" > /dev/null

port="$("$BUN" -e 'const s = require("node:dgram").createSocket("udp4"); s.bind(0, "127.0.0.1", () => { console.log(s.address().port); s.close(); })')"
"$box/on" "$phux" server --session vaulted --quic "127.0.0.1:$port" > "/tmp/proof-vault-$$.log" 2>&1 &
until "$box/on" "$phux" status --json > /dev/null 2>&1; do sleep 0.1; done

printf '[[remote]]\nname = "vault"\nendpoint = "quic://127.0.0.1:%s"\n' "$port" > "$box/asks/phux/config.toml"
cat > "$HOME/closes" <<END
#!/bin/sh
export XDG_CONFIG_HOME="$box/asks" PHUX_WORKLOAD_CERT="$box/cert" PHUX_WORKLOAD_KEY="$box/key"
exec "$phux" kill --yes --remote vault "\$1"
END
chmod 755 "$HOME/closes"
"$phux" host add vault ssh://vault
