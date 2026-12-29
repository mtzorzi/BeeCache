# BeeCache 🐝

**Fast. Efficient. Open.**

> I dedicate BeeCache to my son Bernardo, with love.

BeeCache is an independent open-source engineering project to build a high-performance, self-tuning, binary-safe key-value cache in Rust.

## Vision

- Cache-first: a focused key-value server, not a general-purpose database.
- Shared-nothing: dedicated workers own independent storage shards.
- Standards-oriented: support a documented subset of RESP2 and validate compatibility with existing clients.
- Resource-aware: adapt CPU, memory and connections to the execution environment.
- Efficient: benchmark throughput, latency, memory and cache effectiveness.
- Fully open source: GPL-3.0-only, with no proprietary runtime dependency or paid feature tier.
- Simple operations: built-in Prometheus metrics, structured logs, and sensible defaults.

## Current implementation

The loopback server supports RESP2 PING, SET, GET, DEL, EXISTS, EXPIRE, TTL,
PTTL, PERSIST, MGET and MSET. Use synthetic data for
local development. Persistence remains pending.

### Password authentication and optional native TLS

The RESP2 listener stays on loopback. Without security settings it accepts
plain connections and has no password. Set exactly one password source to
require AUTH on every connection, including before PING.

| Variable | Behavior |
| --- | --- |
| BEECACHE_PASSWORD_FILE | Preferred. Read a mounted secret once and strip one final LF or CRLF. All other bytes are significant. |
| BEECACHE_PASSWORD | UTF-8 environment value, used literally. No CLI or TOML password option. |
| BEECACHE_TLS_CERT_FILE | PEM leaf certificate followed by any intermediate certificates. |
| BEECACHE_TLS_KEY_FILE | Matching unencrypted PEM private key, readable only by the service identity. |

Use a randomly generated secret of 1–1024 bytes. Empty or conflicting
sources fail startup. Use a strong secret even on loopback. Send
`AUTH password` or `AUTH default password` over RESP2. Successful AUTH returns
OK. Other commands return NOAUTH until authenticated. Incorrect credentials
return WRONGPASS. A failed or malformed AUTH locks the connection again.
AUTH on an unconfigured server returns an error. No ACLs or mutual TLS.

Set both TLS paths for TLS 1.2 or 1.3 on the same RESP2 port. No plaintext
fallback. The startup checks require a usable identity and matching key.
Clients must validate the trust chain, validity period and server name.

**Private production networks.** Under the [transport policy](docs/adr/010-security.md#resp2-client-traffic),
the administrator can choose plaintext RESP2, including password authentication
without TLS or another encryption layer. The administrator accepts the risk and
is responsible for restricting access. Anyone who can inspect the traffic can
read and reuse the password and see keys and values. Prefer encryption even
on private networks. Use TLS or a trusted encrypted transport on public or
untrusted networks.

Choose AUTH and native TLS independently. Omit unused variables entirely.
An empty TLS path or a missing half of the pair fails startup.

| RESP2 mode | Password sources | TLS certificate and key |
| --- | --- | --- |
| Plain TCP (default) | Neither | Neither |
| Plain TCP with AUTH | Exactly one | Neither |
| TLS without AUTH | Neither | Both |
| TLS with AUTH | Exactly one | Both |

For AUTH over plain TCP on loopback, start from an environment with no
BeeCache security variables set and provide only the mounted password file.

```sh
BEECACHE_PASSWORD_FILE=/run/secrets/beecache/password cargo run --release
```

The [Helm contract](docs/adr/015-kubernetes.md) describes a future deployment.

For both AUTH and native TLS, use mounted files and a certificate valid for
localhost.

```sh
BEECACHE_PASSWORD_FILE=/run/secrets/beecache/password \
BEECACHE_TLS_CERT_FILE=/run/secrets/beecache/tls.crt \
BEECACHE_TLS_KEY_FILE=/run/secrets/beecache/tls.key \
cargo run --locked --release
```

The TLS handshake has five seconds. Initial AUTH has ten seconds after
transport setup. Both occupy a connection permit. Restart to rotate files.
Restarting loses volatile data. The separate management HTTP listener
remains unauthenticated and unencrypted. Keep it on a restricted interface.

### Pipelines and multi-key commands

Send consecutive RESP2 requests without waiting between writes. Each connection
executes one command at a time. Replies stay in order and can share a write.
The server sends pending replies before reading more input, even if the next
frame is incomplete. An isolated request needs no extra round trip or timer.
Each connection reuses a [bounded reply buffer](docs/architecture/MEMORY.md#startup-resources)
independently of the read window. Other clients can run between commands.
A pipeline is not a transaction.

| Command | Same-shard behavior |
| --- | --- |
| MGET key [key ...] | Return an array in request order, including duplicates. Missing or expired keys return null. Empty values stay empty. |
| MSET key value [key value ...] | Write all pairs together and clear their TTLs. Last value wins for repeated keys. Return OK or reject the whole write. |
| EXISTS key [key ...] | Count each occurrence of a live key. |
| DEL key [key ...] | Count each live key removed once. |

**All keys in one command must map to the same worker.** Mixed owners return
`-CROSSSLOT keys belong to different shards` before any access. The connection
remains usable. Routing is randomized at startup, with no Redis Cluster slot
or hash-tag support. With multiple workers, even two ordinary keys may fail
this check. Use individual commands if independent execution is acceptable.
A single-worker Engine accepts arbitrary key combinations.

The 1 MiB frame and 16 argument limits include the command. This allows
15 keys or seven MSET pairs. MGET also caps combined value bytes at 1 MiB,
counting duplicates. Larger replies return a command error. Oversized or
malformed frames close the connection. See the [batch plan](docs/plans/014-multi-key.md).

### Resource-aware startup

The binary selects workers, storage, connections, queues and buffer sizes
at startup. It targets 75% of available effective memory for the process.
This replaces the binary's fixed 64 MiB storage default. Check the effective
settings in the JSON events on stdout. Budget estimates cannot guarantee RSS or prevent OOM.
See the [resource model](docs/architecture/MEMORY.md#startup-resources).

For a small instance with arbitrary multi-key combinations, run

```sh
cargo run --locked --release -- --workers=1 --storage-bytes=32M --max-connections=4
```

For the following resource options, CLI takes precedence over environment,
then TOML, then defaults. Pass `--config=path.toml` or set `BEECACHE_CONFIG`.
Use flat TOML keys, for example `storage_bytes = "32M"`. Use hyphens for
CLI (`--queue-capacity=16`) and uppercase with a BEECACHE_ prefix for
environment variables (`BEECACHE_QUEUE_CAPACITY=16`). Files are limited
to 64 KiB. Unknown file keys, duplicate flags and unsafe limits fail startup.

| TOML key | Value |
| --- | --- |
| workers | auto or positive count up to the effective CPU and resource ceiling |
| storage_bytes | Storage size as below. Omit for automatic sizing. |
| max_connections | auto or positive active session count, at most 1024 |
| queue_capacity | auto or 1–256 slots per worker |
| reply_buffer_limit_bytes | auto or a positive size that caps retained encoder capacity per connection |
| memory_target_percent | 70–80, default 75 |
| cpu_request_millis | Optional positive millicore hint, e.g. 500 |
| memory_request_bytes | Optional positive integer byte hint |

Request hints guide sizing when the corresponding native cgroup limit is
absent. Do not pass Kubernetes quantity strings. No cluster API is needed.
Port, tick and eviction settings remain environment variables.

### Reply buffer retention

The encoder grows on demand. The automatic retention limit follows the
startup memory target (2, 4 or 8 KiB). A configured size can only lower
it. Use the [storage size syntax](#storage-budget) with a positive value,
or set `auto` to restore automatic sizing. For example, select one of
the following equivalent settings.

- TOML `reply_buffer_limit_bytes = "2KiB"`
- Environment `BEECACHE_REPLY_BUFFER_LIMIT_BYTES=2KiB`
- CLI `--reply-buffer-limit-bytes=2KiB`

Check `reply_buffer_limit_bytes` in the startup resources event or
`beecache_reply_buffer_limit_bytes` in Prometheus for the effective limit.
A larger reply still goes through. After copying or sending, the server
releases encoder allocations over the limit. Very low caps can increase
allocation frequency. This option leaves read sizing, pipeline batching,
frame limits and storage admission unchanged.

### Storage budget

Set `BEECACHE_STORAGE_BYTES` to the total storage budget across workers.
Without a suffix the number counts bytes. For example, `32M`, `32Mb`,
`32MiB` and `33554432` all give 16 MiB per worker when using two workers.

```sh
BEECACHE_STORAGE_BYTES=1G cargo run --locked --release
```

| Suffix (case-insensitive) | Bytes per unit |
| --- | ---: |
| None or B | 1 |
| K, KB, KiB | 1,024 |
| M, MB, MiB | 1,048,576 |
| G, GB, GiB | 1,073,741,824 |
| T, TB, TiB | 1,099,511,627,776 |

All suffixes use powers of 1024. Lowercase b also means bytes here.
Use whole numbers without spaces. For example, use `1536M` for 1.5 GiB.
Omitting the storage setting enables automatic sizing. Malformed,
overflowing or insufficient budgets fail startup. The budget includes
empty shard overhead.

### Eviction policy

BEECACHE_EVICTION accepts `noeviction` (default), `sieve` or `lru`. Any other
value fails startup. The default rejects over-budget writes without
evicting live keys. To allow live eviction, run

```sh
BEECACHE_EVICTION=sieve BEECACHE_STORAGE_BYTES=32M cargo run --locked --release
```

Each worker reclaims expired entries first. Under SIEVE a moving cursor
visits entries in insertion order. GET, EXISTS and live SET updates give
the entry a second chance. SET or EXPIRE can evict several other keys.
An oversized write or exhausted scan can return RESP2 OOM. The connection
stays usable. Failed NX/XX conditions return null. Neither outcome removes
live values or changes their deadlines.

For exact LRU, run

```sh
BEECACHE_EVICTION=lru BEECACHE_STORAGE_BYTES=32M cargo run --locked --release
```

Each shard evicts its least recently used eligible key first. Successful
GET, EXISTS and SET move a key to the newest position. TTL operations,
misses and rejected writes leave recency unchanged. LRU uses the same
bounded pressure checks as SIEVE and fixes its slot reserve at 12.5%
above the small-table floor. The reserve applies to slots, not bytes.

Set `BEECACHE_SIEVE_RESERVE_PERCENT` at startup to adjust the share of
usable table slots kept for churn. The SIEVE default is 12.5%. For example,
to use 6.25%:

```sh
BEECACHE_EVICTION=sieve BEECACHE_SIEVE_RESERVE_PERCENT=6.25 cargo run --locked --release
```

Use 0 through 99.999 without a percent sign, with up to three decimal
places and a dot or comma. Zero disables the extra reserve and may increase
rebuilds. High values can force earlier growth or eviction. Small tables
retain up to 127 slots without a reserve. SIEVE rejects malformed settings
at startup. LRU and noeviction ignore this variable. The byte budget is unchanged.

Rust callers can select `EvictionPolicy::Lru`, `EvictionPolicy::Sieve(Default::default())` or
`EvictionPolicy::Sieve("6.25".parse()?)` with
`Engine::start_with_policy` or `Shard::with_policy`. Existing constructors
retain noeviction. All policies account for shared key headers and a
larger row layout. Previous byte limits can hold fewer entries. SIEVE and LRU
also reserve slots for churn. Read the [storage model](docs/architecture/MEMORY.md)
before sizing a deployment. Process memory can exceed this budget.

### Conditional SET

`SET key value [NX | XX] [EX seconds | PX milliseconds]` accepts either
option group first. Option names are case-insensitive. Repeated, conflicting
and unsupported options are rejected before writing.

- NX writes only when the key is absent. XX requires a live key.
- An expired key counts as absent even before physical cleanup.
- Success returns `+OK` and replaces the previous deadline, clearing it
  when no expiration is supplied. A failed condition returns a RESP2 null
  bulk string (`$-1`) and preserves both value and deadline.
- The owner tests and writes in one operation. Rust callers can use
  `Client::set_with_options` with `SetCondition::IfAbsent` or
  `SetCondition::IfPresent`. A condition miss returns `Ok(false)`.

For example, on a fresh key, `SET job pending NX EX 60` succeeds once.
A second NX fails while the key is live. `SET job done XX` replaces a
live value and removes its deadline. See [Task 009](docs/plans/009-conditional-set.md).

### Expiration

- SET key value EX seconds or PX milliseconds requires a positive integer.
  A plain SET clears any previous deadline. Invalid options leave the entry intact.
- EXPIRE key seconds returns 1 on success or 0 for an absent key. Zero or a
  negative duration deletes a live entry immediately.
- TTL and PTTL return remaining seconds and milliseconds respectively, -1 for
  a persistent entry and -2 for an absent or expired key.
- PERSIST removes an existing deadline and returns 1 if it changed the entry.
  Conditional EXPIRE options are outside this subset.

Deadlines use monotonic time. BEECACHE_TICK_MS controls physical cleanup
(1 to 60000 milliseconds, default 10). Expired keys are invisible even while
waiting for cleanup. See [Task 008](docs/plans/008-expiration.md).

Run `cargo run --locked --release` and try `redis-cli -2 PING` in another
terminal. Stop with Ctrl+C. The default port is 6379. Set `BEECACHE_PORT=0`
to let the OS choose a free port and read it from the `listening` event.

## Observability

The binary binds a separate HTTP listener on `127.0.0.1:9090` by default.
Both listeners must bind successfully. Choose a different numeric socket
address with `BEECACHE_MANAGEMENT_ADDR`. Port zero requests a free port.
This endpoint has no authentication or TLS. Keep loopback unless probes
or scraping require another interface on a restricted network. Changing
this address does not expose the RESP2 listener.

```sh
curl -i http://127.0.0.1:9090/healthz
curl -i http://127.0.0.1:9090/readyz
curl -fsS http://127.0.0.1:9090/metrics
```

| GET path | Behavior |
| --- | --- |
| /healthz | 200 while the HTTP loop responds, independent of queue pressure |
| /readyz | 200 when ready. 503 during initialization, pressure, sustained saturation, stale worker reports or draining |
| /metrics | Prometheus text 0.0.4 from the latest report. 503 if no fresh report exists |

Use readiness for routing and health for liveness. Activity is sampled
approximately once per second. A single busy instant need not change readiness.
For Prometheus running on the same host, add a scrape job like this

```yaml
scrape_configs:
  - job_name: beecache
    static_configs:
      - targets: ["127.0.0.1:9090"]
```

The binary writes one JSON object per event to stdout, replacing the old
plain startup line. Read `fields.resp` and `fields.management` from the
`listening` event. Startup, resource sources, readiness changes, pressure
transitions, shutdown and failures carry a Unix timestamp in milliseconds.
No per-request logging. SIGINT and Unix SIGTERM withdraw readiness and drain
accepted engine commands. See [metric semantics](docs/architecture/MAP.md#observability).

## Development commands

TLS builds use the local AWS-LC C toolchain. The transport gate needs
Python 3 with TLS 1.3 and the OpenSSL CLI for temporary test identities.
Run `python3 -B scripts/check_transport.py` for the focused check.

For container changes run `./scripts/dev.sh scan` on the host. See the [image gate and digest updates](docs/development/SECURITY.md#development-image-gate).

Use the [development container](docs/development/LOCAL_ENVIRONMENT.md) with Podman or Docker Engine. Install Grype with `./scripts/install-grype.sh`, run `./scripts/dev.sh build`, then `./scripts/dev.sh check` for the complete local gate. Native development remains supported.

- `./scripts/context.sh` summarizes local changes and open milestones.
- `./scripts/check-local.sh` is required before review and publication. See [security setup](docs/development/SECURITY.md).
- Run `python3 -B scripts/check_fuzz.py` separately before review and publication. See [parser gate setup](docs/development/HARNESS.md#resp2-parser-gate).
- `./scripts/security.sh` runs just the local secret and dependency checks.
- `python3 scripts/harness.py bench` checks the local measurement workflow.

See the [engineering harness](docs/development/HARNESS.md) for prerequisites,
task handoff, isolation, report fields and measurement limits.

## Documentation

- [Execution plan example](docs/plans/007.3-agent-harness.md)
- [Architecture map](docs/architecture/MAP.md)
- [Golden principles](docs/architecture/PRINCIPLES.md)
- [Agent evaluations](docs/evaluations/README.md)
- [Roadmap](ROADMAP.md)
- [Architecture decisions](docs/adr/README.md)
- [Prior art and references](docs/research/PRIOR_ART.md)
- [First development task](docs/development/BOOTSTRAP.md)

## License

BeeCache is licensed under the GNU General Public License, version 3 only (SPDX: `GPL-3.0-only`). See [LICENSE](LICENSE).
