# mini2-micro-redis-6681399
Mini Project 2 for course ICCS472 Topics In Software Technology II

---
 
## Contents
 
1. [Quick start](#quick-start)
2. [Talking to the server](#talking-to-the-server)
3. [Supported commands](#supported-commands)
4. [Running the tests](#running-the-tests)
5. [Benchmark](#benchmark)
6. [Architecture](#architecture)
7. [How Micro-Redis stays linearizable](#how-micro-redis-stays-linearizable)
8. [Design decisions](#design-decisions)
9. [Limitations](#limitations)

---


## Quick start
 
```bash
# 1. Clone and enter the project
git clone https://github.com/PluemNattapas/mini2-micro-redis-6681399.git
cd mini2-micro-redis-6681399/micro-redis
 
# 2. Build and start the server (default port 6379)
cargo run --release
 
# ...or choose a port
cargo run --release -- --port 6380
```
 
The server prints:
 
```
micro-redis listening on port 6380
```
 
Leave this terminal running and open a second one for the client.
 
---
 
## Talking to the server
 
All examples below assume the server runs on port 6380.
 
### Basic commands
 
```text
$ redis-cli -p 6380
127.0.0.1:6380> ping
PONG
127.0.0.1:6380> set name alice
OK
127.0.0.1:6380> get name
"alice"
127.0.0.1:6380> exists name nobody
(integer) 1
127.0.0.1:6380> rpush jobs a b c
(integer) 3
127.0.0.1:6380> lpush jobs z
(integer) 4
127.0.0.1:6380> blpop jobs 0
1) "jobs"
2) "z"
127.0.0.1:6380> get jobs
(error) WRONGTYPE Operation against a key holding the wrong kind of value
```

### Choosing a database
 
There are 16 independent databases, numbered 0–15; the default is 0.
`-n` makes `redis-cli` send `SELECT` right after connecting:
 
```text
$ redis-cli -p 6380 -n 3
127.0.0.1:6380[3]> get name
(nil)                      <- database 3 does not see database 0's keys
```
 
`SELECT` is only allowed at the start of a session (see [Design decisions](#design-decisions)):
 
```text
127.0.0.1:6380[3]> set k v
OK
127.0.0.1:6380[3]> select 5
(error) ERR SELECT is only allowed at the start of a session
```

### Blocking commands (two terminals)
 
```text
# terminal A                         # terminal B
$ redis-cli -p 6380                  $ redis-cli -p 6380
> blpop tasks 0
  (waits...)
                                     > rpush tasks hello
                                     (integer) 1
1) "tasks"
2) "hello"     <- woken up instantly
```
 
With **two** waiters, a single push wakes only the one that started waiting
first; a second push wakes the other.
 
Timeouts are in seconds and may be fractional; `0` waits forever:
 
```text
> blpop tasks 0.5
(nil)
(0.50s)
```

### Sending raw RESP
 
The protocol is plain text, so `nc` (netcat) can talk to the server directly:
 
```bash
printf '*1\r\n$4\r\nPING\r\n' | nc localhost 6380      # +PONG
printf 'garbage\r\n' | nc localhost 6380              # -ERR Protocol error: ...
```
 
---

## Supported commands
 
Note: Command names are case-insensitive
 
| Command | Reply | Notes |
|---|---|---|
| `PING [message]` | `PONG`, or the message | Exempt from linearizability. |
| `SELECT index` | `OK` | `index` is 0–15. **Only allowed before the client's first data command** (differs from Redis). |
| `GET key` | value, or nil | `WRONGTYPE` if the key holds a list. |
| `SET key value` | `OK` | Overwrites any existing value of any type. **No options** (`EX`, `NX`, ...); extra arguments give `ERR syntax error`. |
| `EXISTS key [key ...]` | integer | Counts every argument, so `EXISTS a a` can return 2. |
| `LPUSH key element [element ...]` | new length | Elements are pushed to the head one by one, so `LPUSH q a b c` gives `c b a`. `WRONGTYPE` if the key holds a string. |
| `RPUSH key element [element ...]` | new length | Pushes to the tail, keeping order. |
| `BLPOP key [key ...] timeout` | `[key, element]`, or nil on timeout | **At most 5 keys** (differs from Redis). Pops from the head of the first non-empty list, checking keys in the given order. `timeout` is a double in seconds; `0` blocks forever. |
| `BRPOP key [key ...] timeout` | `[key, element]`, or nil on timeout | Like `BLPOP`, but pops from the tail. |
 

## Running the tests
 
```bash
cargo test                       # everything
cargo test --lib                 # unit tests only (parser, commands, store)
cargo test --test blocking       # one integration test file
cargo test --release             # with optimizations (different timings)
```
 
Run the whole suite several times to shake out timing-dependent bugs:
 
```bash
for i in $(seq 1 10); do cargo test -q || break; done
```
 
### What is tested
 
- **Unit tests** (inside `src/`):
  - RESP2 encoder and parser, including a frame cut at *every* byte position,
    invalid input, invalid UTF-8 and size limits.
  - Command validation: arity, numbers, timeouts, the 5-key limit, error wording.
  - The store: database independence, push order, popping, and the waiter
    queues (FIFO order, multi-key waiters served once, items put back when a
    waiter is gone).
- **Integration tests** (`tests/`): each test starts its own server on a random
  free port and talks to it with the `redis` client crate or raw TCP. All of them
  run on tokio's **multi-threaded** runtime, so concurrency is real.
  - `ping.rs`, `select.rs`, `strings.rs`, `lists.rs`: commands and session rules.
  - `blocking.rs`: wake-up on push, FIFO between clients, multi-key waits,
    timeouts (including fractional ones), timeouts racing pushes, clients
    disconnecting while blocked, isolation between databases.
  - `errors.rs`: protocol errors over a real socket, one bad client not
    affecting others, connections staying usable after command errors.
  - `stress.rs`: many clients at once, checking properties that
    linearizability implies (see [Evidence](#evidence)).
**Note for client authors:** the `redis` crate gives up waiting for a reply after
about 0.5 seconds by default, which breaks blocking commands with longer
timeouts. The test helper (`tests/common/mod.rs`) raises it to 60 seconds. Any
client using `BLPOP`/`BRPOP` needs a response timeout longer than its blocking
timeout.
 
---

## Benchmark
 
With the server running in release mode (`cargo run --release -- --port 6380`):
 
```bash
redis-benchmark -p 6380 -t set,get,lpush -n 100000 -c 50 -q
```
 
| Command | Micro-Redis (req/s) |
|---|---|
| SET | 217,391.30 |
| GET | 229,357.80 |
| LPUSH | 202,020.20 |
 
`redis-benchmark` first asks for the server's `CONFIG` and prints a warning when
that fails; this is expected. Its `PING_INLINE` test is skipped with `-t`,
because inline commands are not supported.
 
---

## Architecture
 
### Request pipeline
 
```text
 TCP bytes ──► ① PARSE ──► ② VALIDATE ──► ③ EXECUTE ──► ④ ENCODE ──► TCP bytes
               frame.rs     command.rs     lib.rs +       frame.rs
               bytes→Frame  Frame→Command  store.rs       Frame→bytes
                                           (under the
                                            db lock)
```
 
1. **Parse** (`frame.rs`): bytes from the socket become a `Frame` (one complete
   RESP2 value). The parser reports *complete*, *incomplete* (wait for more
   bytes) or *invalid*. It never consumes bytes from a half-received frame.
2. **Validate** (`command.rs`): the frame becomes a typed `Command`. All
   argument checking happens here, so execution never re-checks arguments.
3. **Execute** (`lib.rs`, `store.rs`): the command runs against its database
   while holding that database's lock.
4. **Encode** (`frame.rs`): the reply `Frame` becomes bytes and is written back
   after the lock has been released.


### Concurrency model
 
- **One tokio task per client connection** (`tokio::spawn` in `run`). Tasks are
  cheap, so thousands of clients are fine.
- **Multi-threaded runtime** (`#[tokio::main]`): tokio runs an event loop on
  each CPU core and spreads the tasks across them.
- **No thread is ever blocked.** Waiting for bytes, for a timer, or for a
  `BLPOP` item is always an `.await`, so the thread serves other clients
  meanwhile.
- **Shared state** is one `Arc<Store>` holding 16 databases, each behind its
  own `std::sync::Mutex`. Clients using different databases run fully in parallel.
### Storage
 
```text
Store
 └─ dbs: [Mutex<Db>; 16]
     └─ Db
         ├─ data:    HashMap<String, Value>           Value = Str(String) | List(VecDeque<String>)
         ├─ queues:  HashMap<key, VecDeque<WaiterId>>  clients blocked on each key, oldest first
         ├─ blocked: HashMap<WaiterId, Blocked>        each waiter's side, keys, and one-shot sender
         └─ next_id: WaiterId
```
 
Lists use a `VecDeque` because both ends need fast pushes and pops. Blocked
clients live **inside** `Db`, so a single lock protects both the lists and the
clients waiting on them.
 
---

## How Micro-Redis stays linearizable
 
**Goal.** Every command must appear to take effect at a single instant (its
*linearization point*) somewhere between when the server receives the request
and when it sends the reply. Following the spec, we assume hardware and OS never
fail; the only thing that can go wrong is our own code. `PING` is exempt.
 
### The mechanism: one lock per database
 
Every data command:
 
1. locks its client's database,
2. does **all** of its reading and writing,
3. builds its reply and releases the lock,
4. only then writes the reply to the socket.
The lock is never held across an `.await` (the compiler enforces this for
`std::sync::Mutex` inside spawned tasks), so a slow client can never stall
others. The critical section is the command's linearization point: other
commands on the same database happen entirely before or after it, never in
between.
 
Because `SELECT` is only allowed before a client first touches data, each
session stays in one database. Every command, including multi-key ones such as
`EXISTS a b` and `BLPOP a b c`, therefore needs exactly one lock and sees all of
its keys at the same instant. (With per-key locks, `EXISTS a b` could combine two
different moments and return a count that was never true at any single instant.)
 
`SELECT` itself only changes the connection's own session state, which no other
client can observe, so it needs no lock.

### Invariants
 
These hold whenever no one holds a database's lock:
 
1. **No empty lists.** A stored list always has at least one item. Popping the
   last item deletes the key, so `EXISTS` then returns 0.
2. **No waiter next to an item.** While a client is blocked on some keys, none
   of those keys holds a list: any push to one of them serves a waiter before
   the lock is released.

### Blocking commands (`BLPOP` / `BRPOP`)
 
- **Item available:** pop it inside the critical section, like any other command.
- **Nothing available:** in the **same** critical section that found every key
  empty, the client registers as a waiter. It is appended to a FIFO queue on
  each of its keys and keeps the receiving end of a tokio `oneshot` channel,
  whose sending end is stored in the database. It then releases the lock and
  sleeps on the channel. Checking and registering atomically prevents *lost
  wakeups*: no push can slip in between the check and the registration.
- **Handoff:** after a push, still holding the lock, the pusher serves waiters
  oldest-first. Each waiter pops from its own end (`BLPOP` from the head,
  `BRPOP` from the tail) and receives `(key, item)` through its channel. A
  waiter on several keys is removed from all its queues, so it is served exactly
  once. No other client can steal the item in between, because the lock is held
  the whole time.
  A blocked client's linearization point is therefore **inside the pusher's
  critical section, immediately after the push**. The push replies with the
  list length *before* the handoff, as real Redis does; for example, with one
  waiter blocked on `q`, `RPUSH q a b c` replies 3, the waiter receives `a`,
  and `q` is left as `[b, c]`.

### Timeouts
 
While blocked, a client waits for whichever happens first: an item arrives, its
timer fires, or its connection closes (`tokio::select!`). When the timer fires,
it locks the database and tries to unregister:
 
- **Still registered:** no push reached it. By invariant 2, all of its keys are
  empty at this instant, so replying nil is correct, and this instant is its
  linearization point.
- **Already removed:** a pusher served it earlier, under the same lock, and the
  item is already in its channel. It replies with that item instead of nil.
Both outcomes are decided under the lock, so a timeout racing a push can never
lose an item or deliver it twice.
 
### Disconnects
 
While blocked, the server also watches the client's socket. If the client hangs
up, it is unregistered immediately, so later pushes skip it and go to the next
live waiter, or stay in the list.
 
If a client vanishes at the exact moment a pusher serves it, that item leaves
with the client. This matches real Redis and is still linearizable: the pop took
effect, and only its reply was lost. We deliberately do **not** put the item
back, because an item reappearing that nobody pushed would be visible to other
clients and would break linearizability.

### Crashes
 
The server is built with `panic = "abort"`. Client input is always validated and
produces an error reply, never a panic. If a bug ever does panic, the whole
service stops, as the spec allows, instead of continuing with half-updated data.

### Evidence
 
- Unit tests for the waiter queue: FIFO order, multi-key waiters served once,
  items put back when a waiter is gone.
- Integration tests on a multi-threaded runtime: a finished write is seen by
  every later read from any client; timeouts racing pushes; clients
  disconnecting while blocked.
- Stress tests (`tests/stress.rs`) checking properties that linearizability implies:
  - **Conservation:** with 8 producers and 8 consumers, every pushed item is
    popped exactly once.
  - **Per-producer order:** each consumer sees a given producer's items in
    push order.
  - **Monotonic reads:** with one writer counting up, no reader ever sees the
    value go down.
  - **Read-your-writes** and **database isolation** under load.

---

## Design decisions
 
| Area | Decision | Why |
|---|---|---|
| Values | **String-based**: keys and values are UTF-8 `String`s; invalid UTF-8 is rejected with a protocol error | Much simpler command code than raw bytes, with similar performance. |
| Parser | Returns *complete* / *incomplete* / *invalid*, and how many bytes a frame used; restarts from the start of the buffer when more bytes arrive | Simple and correct for partial TCP reads. Re-scanning is cheap because commands are small and there is no pipelining. |
| Size limits | Bulk strings up to 512 MB and arrays up to 1,048,576 elements (as in Redis); a connection's buffer is capped just above that | A misbehaving client cannot exhaust memory and crash the server for everyone. |
| Inline commands | Not supported | `redis-cli` and client libraries always send RESP arrays. |
| Bad input | Command errors reply and keep the connection; protocol errors reply and close it | Same as real Redis. |
| Error wording | Copied from real Redis | Clients and users recognise them. |
| `SELECT` rule | Allowed until the client's first data command (`GET`, `SET`, `EXISTS`, pushes, pops). `PING` and commands that fail argument checks do not count | Client libraries may send housekeeping commands on connect before `SELECT`; each session still ends up fixed to one database. |
| Concurrency | Shared state behind locks, one task per connection | The standard tokio design; real parallelism across databases. |
| Lock granularity | One lock per database | Simple to reason about, and enough for multi-key commands because a session never changes database after touching data. |
| Mutex type | `std::sync::Mutex`, never held across `.await` | Faster than `tokio::sync::Mutex`; holding a lock while waiting on the network would be a bug anyway. |
| Blocking | Direct handoff through per-key FIFO queues and `oneshot` channels | Fair, no stolen items, and a clear linearization point. |
| Waiting | `tokio::select!` on delivery, timer and socket close | Handles timeouts and disconnects in one place without blocking a thread. |
| Panics | `panic = "abort"` | Matches the spec's crash model; no client ever sees half-updated data. |
| Bind address | `0.0.0.0` | Lets other machines connect during the demo. Real Redis defaults to localhost for safety. |
 
---

## Limitations
 
- **No persistence:** all data lives in memory and is lost when the server stops.
- **No pipelining guarantee:** each client is expected to send one command and
  wait for its reply. Commands that arrive back-to-back on one connection are
  still answered in order, because the server parses from its buffer before
  reading more.
- Only the commands listed above, `SET` without options, RESP2 only (no `HELLO`
  / RESP3), no inline commands, UTF-8 keys and values only.
- No authentication or connection limit.

---

