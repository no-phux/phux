---
group: connect
order: 3.6
---

# Network plugins

On Unix, an administrator can give WebSocket dials and authenticated
WebSocket listeners separate TCP providers. Leave either key unset for
the native path. This is independent of command plugins. A stream cannot
carry QUIC datagrams. The anonymous loopback browser listener stays local.

## Try a route

Install [direct.py](../examples/network/direct.py) and
[connect.py](../examples/network/connect.py) together under `/opt/phux/net`.
Keep the interpreter, scripts, libraries and every parent directory under
administrator control. In the [machine policy](./machine-policy.md):

```toml
[ws-dial-plugin]
path = "/usr/bin/python3"
args = ["-I", "-S", "-B", "/opt/phux/net/connect.py", "proxy.corp.example", "8080"]

[ws-listen-plugin]
path = "/usr/bin/python3"
args = ["-I", "-S", "-B", "/opt/phux/net/direct.py"]
```

For direct dials use the listener's arguments in both tables. The proxy
example uses HTTP CONNECT without proxy credentials. Use WSS: the proxy
sees the hostname and port. TLS verification, client certificates and the
WebSocket upgrade still run in phux. For production give each provider a
dedicated absolute executable path; EDR can deny it by path or hash.
Optional `sha256` (64 hexadecimal digits) checks the executable before
spawn. It covers neither interpreter inputs nor replacement between check
and exec. Keep the deployment immutable to users. Never put secrets in
arguments. A plugin runs with the invoking user's permissions and a
cleared environment; it is trusted code with network access.

## Protocol v1

File descriptor 0 is a private connected Unix datagram socket. Set it to
blocking mode for synchronous code. stdout and stderr are discarded.
Each datagram is UTF-8 JSON (maximum reply 4096 bytes). phux sends one request:

```json
{"version":1,"direction":"dial","transport":"ws","host":"Build.corp.example","port":443,"ips":[]}
```

`host` is the original hostname before resolution, or a numeric address
without IPv6 brackets. `ips` contains the literal when available. phux
does no speculative resolver lookup for these names. Use corporate split
DNS in the plugin or let the proxy resolve the name. No URL path, token,
key or terminal content is in the request.

For `dial`, resolve and connect, then send a connected TCP socket using
`SCM_RIGHTS` in the same datagram as `{"status":"connected","peer":"192.0.2.8:443","ack":true}`.
Use `getpeername()` (the proxy address for CONNECT). With `ack: true`,
wait for `{"status":"received"}` before closing each socket copy, including
on listeners. This avoids intermittent EOF on macOS. Older v1 plugins
that omit `ack` receive no acknowledgement. Use the examples with a host
that supports `ack`. A dial provider exits after handoff:

```python
import array, json, socket

control = socket.socket(fileno=0)
control.setblocking(True)
request = json.loads(control.recv(4096))
assert request["version"] == 1 and request["direction"] == "dial"
with socket.create_connection((request["host"], request["port"])) as stream:
    ip, port = stream.getpeername()[:2]
    peer = f"[{ip}]:{port}" if ":" in ip else f"{ip}:{port}"
    reply = json.dumps({"status": "connected", "peer": peer, "ack": True}).encode()
    control.sendmsg([reply], [(socket.SOL_SOCKET, socket.SCM_RIGHTS,
                               array.array("i", [stream.fileno()]))])
    if json.loads(control.recv(4096)) != {"status": "received"}:
        raise ValueError("missing handoff acknowledgement")
```

For `listen`, the request carries a numeric bind address. For example:

```json
{"version":1,"direction":"listen","transport":"ws","host":"::1","port":0,"ips":["::1"]}
```

Bind before replying. Stay alive and send a `connected` datagram for
each accepted stream. Use these exact reply fields; extra keys fail decoding.

```json
{"status":"bound","local":"[::1]:8443"}
```

To decline a request, send a diagnostic without credentials:

```json
{"status":"refused","reason":"outside corporate network"}
```

| `status` | Other JSON fields | Descriptors | When accepted |
| --- | --- | --- | --- |
| `bound` | `local` string, e.g. `[::1]:8443` | None | First listener reply. IP must match. Port must be nonzero and match the request unless it requested zero. |
| `connected` | `peer` IP:port string, optional Boolean `ack` (default `false`) | One | Dial or listener after `bound`. Kernel peer must match. phux sets the stream nonblocking before acknowledging. |
| `refused` | `reason` string | Send none | Ends the operation with `PermissionDenied`. Omit secrets from the diagnostic. |

## Failure handling

Setup has a ten-second deadline, including provider startup and the
first handoff or bind. Waiting for an incoming connection has no deadline;
sending its requested acknowledgement has a ten-second deadline. A digest
mismatch prevents launch. Truncated datagrams, extra descriptors, a wrong
reply for the current step and exit without a handoff fail the operation.
There is no fallback to a direct connection. Check
[the policy decision](./machine-policy.md#inspect-a-decision) first;
`received` confirms descriptor installation only. TLS and WebSocket setup
can still fail.
