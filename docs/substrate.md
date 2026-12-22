---
publish: false
---

# Substrate

Authority and work-store constraints extending the
[architecture](./architecture.md) and [decisions](./decisions.md). They
describe trust boundaries, not a required deployment layout (adopted in
[#1689](https://github.com/no-phux/phux/pull/1689)).

## phux is the only layer

Hosts are phux servers. Clients and adapters use existing grants; displaying
another host's sessions creates neither authority nor a coordinator. Mail and
path claims live in the phux work store. Blackbird is retired from phux
coordination, not a second store to bridge or restore.

## One home keeper

One keeper process is the only writer to a work store; shared work has one
authoritative home store, not independently writable replicas. Mission control
is a client composition over that store, not another work authority (accepted
keeper constraint from [historical ADR-0173][keeper-design]).

The shipping [keeper exchange](../crates/phux-work/src/wire.rs) is a private
local-socket interface between equal builds, **not** a public cross-host
coordinator protocol. Joined satellites use their hub's mail and claims via
the [hub work-store route](./remote.md#mail-across-a-hub), not a multi-host
task coordinator. The internal event-authority core ships as `phux-coordinator`
(library only); the paired-only `phux-coordinator/1` endpoint and external
fencing witness in [historical ADR-0097][coordinator-design] do not ship.
Ordinary QUIC terminal attach is not a substitute.

## Sharded federation

Partition work by commit authority, compute by isolation/locality/capacity,
and observation by audience. Boundaries may coincide on one laptop or span
networks.

| Plane | Authority | What crosses a boundary |
| --- | --- | --- |
| Execution | Origin server and sandbox provider | Scoped request for one execution, its result, or explicit unknown outcome |
| Communication | Home keeper for shared mail/claims | Addressed messages and receipts; claims are advisory |
| Observation | Each reporting principal | [Signed counts](./remote-reference.md#signed-fleet-reports) over bounded children |
| Coordination | One writer per work shard | Future paired commands with operation IDs and fenced activation |
| Presentation | Client | Visible resources, drill-down requests, explicit decisions |

The reporting tree may exceed one hop; keep the terminal relay at one hop. A
parent verifies a child without its terminal socket. No report routes input,
admits work, or grants access. Each level costs work proportional to immediate
children; raw events and replay cursors stay at the origin.

During a partition, independent authorities continue local work; report
missing branches as partial. Never turn silence into completion, free
capacity, or permission to replace work. Retries keep the same operation
identity and destination; after receipts expire, reconcile before reissuing.
Moving a writer fences the old one; the internal coordinator's local witness
cannot establish this across hosts. Conversation state stays with its
provider; clients share observations, not layout, scheduler, or conversation
format.

The [signed assignment path](./fleet-assignments.md) is a single-origin launch
workflow: an issuer selects a versioned profile, the origin supplies the
recipe and selects a terminal or headless process, and a local reservation
records a consumed attempt before dispatch. It owns neither task state nor a
transferable lease; the reporting tree cannot issue work without operator
trust in a signing key for that action.

## Runtime and harness responsibilities

phux identifies resources/executions, checks access, records creation and exit
evidence, and provides communication/observation. Callers own task meaning,
planning, delegation, retry policy, and where work runs. No task,
conversation, or fleet membership is required to create a process. A session
groups resources; membership grants neither launch initiative nor control. A
launch requester and a producer's supervising resource have different roles.

## Three principal kinds

[`PrincipalKind`](../crates/phux-core/src/actor.rs) distinguishes human,
agent, and automation for input-lease precedence; kind grants no verb. The
owner is the serving user; other principals act through credentials. The
organization store is not a cross-host human roster; a paired `human`
credential is another person, not an extension of the owner's authority.

### Audience binding

A credential names one server; a local delegated agent credential also names
one session. A hop grants no authority elsewhere. Relay route admission is not
consumer authorization: relayed consumers use end-to-end TLS with the origin,
which authenticates workload certificates and enforces scopes.

### Narrow delegation that keeps the human

Committed changes record an [`Actor`](../crates/phux-core/src/actor.rs),
including `on_behalf_of` when a delegated principal exercises another
principal's grant. Delegation only narrows. The current local agent grant
carries Inventory, Observe, Input, and Bind on its own session (12 hours
default, 24 max) in an [in-memory ledger](../crates/phux-server/src/delegation.rs),
not the workload registry ([agent safety](./agent-reference.md#safety)).

Minting or withdrawing a delegated credential requires Terminate on the owner
socket; scoped grants cannot mint and there is no Mint capability. A scoped
Lead grant with Create and Organize but neither Terminate nor Signal is not
implemented. Running a Lead with owner authority requires a person attending,
never as an unattended credential-minting workaround. A future worker-launch
grant must mint with the owner keeper (or a human pre-mint), restricted to the
task's owner-created sessions and on-behalf-of human, no broader than the
current local agent grant, with the Lead recorded as delegator and credentials
ending with the task.

A cold restart drops the ledger and ends every delegated credential: **no
unattended re-mint** without a durable grant ledger and explicit authority
design. In-place upgrade preserves the live ledger. Cloud agents and bots have
no implicit path to local credentials merely because an adapter can call phux.

### Origin checks

Each server [checks scope on its own dispatch](./remote-reference.md#who-can-do-what); a
hub's admission is not authority elsewhere. **Reverse join is different:** its
streams splice into the satellite's owner socket, giving the hub that server's
owner authority ([uplink](../crates/phux-server/src/uplink.rs)); use only
between one person's machines, never as scoped sharing. Revocation closes live
connections; pairing expiry caps at 30 days. An overlay address supplies
transport, not authority.

## Adapters, one way

External systems keep their own truth (GitHub owns PR/CI state; the keeper
owns work records). Adapters write one way; never bidirectionally sync two
stores or let adapter run state become a competing task authority. Keep
secrets out of band and credentials in files the issuing host wrote. Give
each caller its own key id so revoking one revokes only it. Host receipts are
bounded to 24 hours and 10,000 entries, not a durable cross-host audit trail.

## Grants across hosts

Host-scoped grants exist via `phux workload add-key` (issuing owner chooses
scope, expiry, principal; that server checks and revokes). A delegated
per-agent grant preserving the human principal across hosts does not ship;
reverse join's owner authority and relay admission do not supply it. The
multi-host task coordinator, durable grant ledger, autonomous Lead, cross-host
per-agent delegation, and organization-to-organization trust remain unshipped
designs, not launch-date promises.

[coordinator-design]: https://github.com/no-phux/phux/blob/d21db2e345aeaff43a681b3a04dfd43f2cc082ca/docs/adr/0097-durable-coordinator-is-a-separate-bounded-endpoint.md
[keeper-design]: https://github.com/no-phux/phux/blob/d21db2e345aeaff43a681b3a04dfd43f2cc082ca/docs/adr/0173-mission-control-is-a-client-composition.md
