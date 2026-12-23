---
group: connect
order: 3.6
---

# Network plugins

On Unix, administrators can route incoming and outgoing WebSocket connections through separate TCP providers.

Leave either key unset to use the native path. Providers handle authenticated
listeners only. QUIC and the anonymous loopback browser listener bypass them.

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

`direct.py` handles dials and listeners; for direct dials, copy the listener's
arguments into `[ws-dial-plugin]`. `connect.py` only dials: it sends the
hostname and port to the proxy in a plain HTTP CONNECT request without
credentials, so use WSS. It accepts HTTP/1.0 or HTTP/1.1 status 200 within
16,384 bytes through the final blank line. Both scripts pass an eight-second
timeout to `socket.create_connection`.

phux verifies TLS and handles client certificates and the WebSocket upgrade.
Both provider tables accept only these fields:

| Field | Type | If omitted |
| --- | --- | --- |
| `path` | Absolute executable path (string) | Required |
| `args` | Array of literal strings, in order, without shell expansion | `[]` |
| `sha256` | 64 hexadecimal digits (string) | No launcher digest check |

Give each provider a dedicated path so EDR can deny it by path or hash. The
digest covers the executable at check time, excludes interpreter inputs, and
cannot prevent replacement before exec. Keep the deployment immutable to
users and never put secrets in arguments. The provider runs with the invoking
user's permissions, a cleared environment and network access.

## Protocol v1

```text
phux ── fd 0: JSON datagrams + SCM_RIGHTS ──▶ provider ── TCP ──▶ target
```

File descriptor 0 is a private connected Unix datagram socket. Set it to
blocking mode for synchronous code; stdout and stderr are discarded. Each
datagram is UTF-8 JSON (maximum reply 4096 bytes). phux sends one request:

```json
{"version":1,"direction":"dial","transport":"ws","host":"Build.corp.example","port":443,"ips":[]}
```

`host` is the original hostname before resolution, or a numeric address
without IPv6 brackets. `ips` contains the literal when available. phux does
no speculative resolver lookup for these names: use corporate split DNS in
the plugin or let the proxy resolve the name. No URL path, token, key or
terminal content is in the request.

For `dial`, resolve and connect, then send a connected TCP socket using
`SCM_RIGHTS` in the same datagram as
`{"status":"connected","peer":"192.0.2.8:443","ack":true}`. Use
`getpeername()` (the proxy address for CONNECT). With `ack: true`, wait for
`{"status":"received"}` before closing each socket copy, including on
listeners; this avoids intermittent EOF on macOS. Older v1 plugins that omit
`ack` receive no acknowledgement. Use the examples with a host that supports
`ack`. A dial provider exits after handoff:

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

For `listen`, the request carries a numeric bind address:

```json
{"version":1,"direction":"listen","transport":"ws","host":"::1","port":0,"ips":["::1"]}
```

Bind before replying. Stay alive and send a `connected` datagram for each
accepted stream. Reply fields are exact; extra keys fail decoding.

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
| `refused` | `reason` string | None | Ends the operation with `PermissionDenied`. Omit secrets from the diagnostic. |

## Failure handling

The ten-second setup deadline covers digest verification, startup and bind or
dial, including any dial acknowledgement. A listener waits indefinitely for
each handoff, then has ten seconds to send a requested acknowledgement. A
digest mismatch prevents launch. Truncation, extra descriptors, an unexpected
reply or exit without a handoff fails the operation; there is no fallback to
a direct connection. Check [the policy decision](./machine-policy.md#inspect-a-decision)
first: `received` confirms descriptor installation only, and TLS and WebSocket
setup can still fail.

| Failure | Rust I/O error |
| --- | --- |
| Setup or acknowledgement deadline expires | `TimedOut` |
| Provider replies `refused` | `PermissionDenied` with the quoted reason |
| Digest, bound address or peer mismatch | `Other` |
| Oversized or truncated datagram, extra descriptor, missing socket on `connected` | `Other` |

After `bound`, a refusal fails one accept; the provider can send another
handoff. A malformed JSON packet stops the listener: the current accept returns
the error and later accepts remain pending. Restart the listener to recover.
If the provider exits, phux checks for queued datagrams before reporting the
exit; once it reports the exit, later accepts also remain pending.
