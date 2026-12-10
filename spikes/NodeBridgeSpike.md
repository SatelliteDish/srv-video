# napi-rs + axum in-process streaming spike: results

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].


**Verdict: viable, using a hand-rolled pull bridge rather than napi-rs' built-in `ReadableStream`
conversions.** 10 GiB and 100 GiB moved in both directions with exact byte counts, memory that did
not grow with volume, backpressure that stopped the Rust producer, and cancellation in about 1 ms.
The built-in conversions stream well, but they have two defects: late cancellation and a BYOB hang.

Environment: Linux 7.3 x86-64, 12 cores, 46 GiB RAM, Node 25.6.0, Rust 1.99.1.
Versions: napi 3.17.0, napi-derive 3.8.0, napi-build 2.7.0, @napi-rs/cli 3.12.0, axum 0.8.9,
tokio 1.54.1, Express 5.3.0, Next.js 16.5.1. Handlers generate data; no disk I/O is involved.

## Which build each number came from

Read this before quoting anything.

- **Pass B** (2026-12-10 01:15-01:25 local) is the last complete run of the suite. Most tables below
  come from it.
- After pass B, the Rust and wrapper code changed in two ways. `closeAll` moved from a JS WeakRef
  registry to a Rust parent `CancellationToken`, and each exchange task now stays parked for the
  life of its body. **This touches the cancellation code.**
- On the **final binary** only these were measured when this file was written: `t5_closeall`, the
  3M-request soak, the worker runtime-identity check, and one iteration of 10 GiB up/down.
- A full rerun (`scripts/final_pass.sh`) was started at 01:34:49 and **had not finished when this
  file was written**. See "Rerun status" at the end. So the cancel, HTTP, Next, worker and exit
  numbers are not yet confirmed on the final binary.
- Panic and consumer-shape results (`t6_misc`, `t8_panic`) came from the build just before the final
  one.

## Design tested

- `src/lib.rs`, `NativeExchange` ("pull" bridge):
  - `startExchange` spawns `router.oneshot(req)` on the tokio runtime.
  - Request body: bounded mpsc of 4 chunks, with JS splitting at 1 MiB. `tryWrite` copies on the JS
    thread and returns 1, 0 or -1. `writable()` waits for room.
  - Response body: `read()` polls exactly one frame, and only when JS asks.
  - `cancel()` fires a token that interrupts an in-flight read.
- `fetchBuiltin` ("builtin" bridge): napi-rs `ReadableStream::read()` and
  `create_with_stream_bytes`.
- `lib.js` builds the WHATWG shape (`handle`, `fetch(Request) -> Response`, `closeAll`).
- `adapters.js` has the Express middleware and a Next-shaped route adapter.
- `next-app/` is a real Next.js production app.

## 1 and 2. In-process transfers (pass B)

Peak is the kernel's VmHWM, so sampling can't miss a spike. Process baseline is 83 MiB (upload
script) and 74 MiB (download script). "Control" is the same generator with no addon.

| Run | Exact | Throughput MiB/s | Peak RSS MiB | Max Rust lead/backlog |
|---|---|---|---|---|
| Upload 10 GiB, pull (x3) | yes | 3776-4674 | 188-202 | 1 MiB |
| Upload 10 GiB, builtin (x3) | yes | 4225-4348 | 166-174 | 2 MiB |
| Upload 10 GiB, control (x3) | yes | 6409-6888 | 178-181 | n/a |
| Upload 100 GiB, pull | yes | 4624 | 203 | 1 MiB |
| Upload 10 GiB, pull, reused source buffer | yes | 8981 | 88.6 | 1 MiB |
| Upload 10 GiB, pull, slow sink (10 ms/chunk) | yes | 90 (113 s) | 158.7 | 6 MiB |
| Download 10 GiB, pull (x3) | yes, 0 bad chunks | 5351-5629 | 301-347 | 1 MiB |
| Download 10 GiB, builtin (x3) | yes, 0 bad chunks | 5086-5301 | 252-274 | 1 MiB |
| Download 10 GiB, control (x3) | yes | 6303-7598 | 177-183 | n/a |
| Download 100 GiB, pull | yes, 0 bad chunks | 5980 | 352 | 1 MiB |
| Download 10 GiB, pull, slow consumer (10 ms/chunk) | yes, 0 bad chunks | 97 (105 s) | 276.6 | <1 MiB |

Final binary, one iteration: upload pull 199 MiB, download pull 346 MiB, upload builtin 165 MiB,
download builtin 269 MiB.

- **Memory:** 10x the volume did not raise the peak (202 to 203 MiB up, 347 to 352 MiB down).
- **Backpressure, stalled consumer (`t6_misc`):** read 10 chunks, wait 10 s. Rust had generated
  10 MiB after 200 ms and still 10 MiB after 10 s, on both bridges.
- **Throughput noise:** identical runs varied a lot. Download pull ranged 2145-5629 MiB/s across all
  runs, mostly when other tests were running. Treat these as orders of magnitude.
- **Upload peaks are JS garbage, not a Rust queue:** the reused-buffer run peaks at 88.6 MiB and the
  fresh-buffer run at about 200 MiB.
- **Download peaks are largely glibc malloc retention:** chunks allocated on tokio threads are freed
  on the JS thread. `MALLOC_ARENA_MAX=1` gave 156-157 MiB against 285-347 MiB without it, with no
  throughput loss. `MALLOC_MMAP_THRESHOLD_=131072` gave 151 MiB but dropped throughput to about
  1600 MiB/s. The cross-thread cause is inferred. The numbers are measured, in runs made alongside
  other tests. Trying mimalloc is an obvious next step; it was not tested.

## 3. Cancellation

Latency runs from the JS call to the Rust `Drop` of the body, on the same clock. In-process data is
from pass B.

| Case | Pull | Builtin |
|---|---|---|
| `reader.cancel()`, no read pending | p50 0.4 ms, max 1.0 ms | p50 0.8 ms, max 1.0 ms |
| `reader.cancel()` with read pending, 2 s upstream | **1 ms** | **1953 ms: next chunk, and GC needed** |
| Cancel `/source` at 1 GiB of 10 GiB | 0.5 ms, generated stays 1024 MiB | 0.3 ms, generated stays 1024 MiB |
| `Response.body` cancel, read pending, 10 s upstream | p50 0.6, max 1.0 ms | n/a |
| `AbortSignal` with read pending | p50 0.6, max 1.2 ms, reader sees AbortError | n/a |
| Abort before the response exists | 0.16 ms, rejects AbortError | n/a |
| Handler returns 413 at 64 MiB of an endless upload | source cancelled, 66 MiB produced | same, 65 MiB |
| JS source errors midway | handler sees a body error, not EOF, returns 400 | same |
| Response never consumed (10 abandoned) | **10 live after 5 s; 0 only after forced GC** | not tested |

### Defect: napi-rs built-in, cancel during a pending read is lost

`cancel_callback` uses `try_lock` (`napi-3.17.0/src/bindgen_runtime/js_values/stream/read.rs:1758`).
The pending pull holds that lock across `next().await`, so the attempt fails and nothing retries it.

Measured: with the stream still referenced and a 3 s upstream, the body was still live at 24.5 s and
was freed only by a forced GC. With the reference released and GC forced immediately, it still lived
until the next chunk (4955 ms on a 5 s upstream). So it needs the next chunk to arrive *and* a GC. An
upstream that never produces again would hold its resources indefinitely (inferred from the two
measurements and the code).

### Defect: napi-rs built-in, BYOB reader hangs on its last read

All bytes arrive, then the final `read()` never settles, because `close()` is not followed by
`byobRequest.respond(0)`. This hit the pull bridge too until `lib.js` was fixed; that fix is verified.
The built-in can't be fixed from outside the crate. Both defects are worth reporting upstream.

### Through real HTTP with real curl (pass B)

| | Express `/video` | Next-shaped function | **Real `next start`** |
|---|---|---|---|
| Upload 10 GiB | exact, 1612 MiB/s, peak 160 | exact, 1002 MiB/s, peak 201 | exact, 872 MiB/s, peak 235 |
| Download 10 GiB | exact, 2065 MiB/s, peak 360 | exact, 1969 MiB/s, peak 462 | exact, 1659 MiB/s, peak 436 |
| Server base RSS | 92 MiB | 92 MiB | 131 MiB |
| Range (4 forms + 416) | 206, bytes verified, 416 ok | same | 206 ok (one form tried, bytes unchecked) |
| `kill -9` curl during download | dropped in 5.4 ms, no more generated | 4.4 ms | 23 ms |
| `kill -9` curl on `/slow`, 10 s upstream | 1.4 ms | 1.5 ms | 3.7 ms |
| `SIGSTOP` curl for 10 s (8 s on Next) | 0 MiB generated, RSS flat | 0 MiB, RSS fell | 0 MiB, RSS fell |
| `kill -9` curl during upload | dropped in 2 ms, **no clean EOF** | 6.5 ms, no clean EOF | 12.9 ms |
| Early 413 during curl upload | curl receives 413 | curl receives 413 | not tested |

Peak RSS values are MiB for the whole server process. Express and Next-shaped runs share one process
per mount across tests, so the download peak carries into later rows. Upload data is `/dev/zero`
through a pipe, download goes to `/dev/null`; nothing was written to disk by the harness.

A killed upload ends with the handler future being **dropped**, not with a body error, because the
adapter's abort cancels the exchange. A handler that commits on success is safe, but cleanup has to
live in `Drop`.

## 4. Concurrency

Event-loop delay with `monitorEventLoopDelay` plus a 5 ms watchdog timer, from the pass with the
yield fix. Idle baseline is mean 1.06 ms, max 3.9 ms.

| Phase | Mean ms | p99 ms | Max ms | Longest tick gap ms |
|---|---|---|---|---|
| Pull download 10 GiB, unthrottled | 1.03 | 2.4 | 8.1 | 12.2 |
| Builtin download 10 GiB, unthrottled | 1.02 | 2.2 | 3.5 | 6.9 |
| Pull upload 10 GiB, in-memory source | 3.83 | 9.0 | 19.6 | 19.5 |
| Pull download paced at ~100 MiB/s | 1.06 | 1.3 | 3.6 | 7.8 |
| 200 concurrent `/slow` streams | 1.10 | 2.4 | 5.7 | 8.4 |
| All 4 tokio workers blocked for 3 s | 1.06 | 1.1 | 3.4 | 6.1 |
| 8 downloads + 8 uploads of 1 GiB, all exact | 2.95 | 26 | 43 | 104 |
| Express server during 10 GiB curl upload / download | 1.17 / 1.03 | 2.1 / 2.2 | 5.2 / 8.0 | n/a |

- Rust work does not block Node. With all workers blocked the loop was unaffected, but a new Rust
  request waited 2900 ms. So srv must keep blocking work off the workers (`spawn_blocking`).
- **Starvation, found and fixed:** `tryWrite`'s synchronous fast path with an in-memory source ran on
  microtasks alone: a **1117 ms tick gap** and only 6 of 467 expected ticks. Yielding with
  `setImmediate` every 16 MiB gave a 28 ms gap. It also cut upload peak RSS from 402-495 MiB to
  185-203 MiB, with no throughput loss. A pure-JS stream with no addon starves the same way (0 ticks
  in 1.4 s), so this is a Node property the bridge has to guard against.

**Multiple `require()` and worker_threads (pass B):**
- Double `require` returns the same object. A cache-busted re-`require` works.
- 4 workers plus main each transferred 2 GiB exactly, concurrently.
- `terminate()` mid-stream took 2 ms, both bodies were dropped through finalizers, and generation
  stopped.
- 50 workers churned and terminated at random points while main streamed: 0 errors, 0 live bodies
  left, thread count stable.
- All envs share one tokio runtime and all statics. A real addon needs per-env state on purpose.
- **Sharp edge:** if the env count reaches 0 (main never loaded the addon, workers come and go),
  napi shuts the runtime down and a later worker silently gets a default one. Measured on the final
  binary: 4 `srv-rt` threads the first time, 12 `tokio-rt-worker` threads the second. Requests still
  work, but the configuration is lost.

**cluster (pass B):** 3 distinct PIDs served traffic. Concurrent curl uploads, downloads and a range
were all exact. After SIGKILL of one worker the survivors kept serving. Graceful disconnect exited 0
in about 20 ms.

**Panics** (build before final): a handler or body panic rejects the JS promise and the process keeps
serving. On the pull bridge a handler panic surfaces only as "exchange cancelled", so the message is
lost to JS (it goes to stderr).

**Per-request cost (final binary):** about 25,000 requests/s at concurrency 16, 1 KiB bodies.
- Over 3M requests with no forced GC, RSS was 117, 146, 147, 147, 205, 205 MiB (pull) and 93, 102,
  103, 103, 121, 121 MiB (raw native). That is stepwise with no steady climb, but 3M requests does
  not prove it is bounded.
- Two earlier growth signals were my own: the instrumentation event log (raw went 123 to 289 MiB
  when it wasn't drained), and the JS WeakRef registry (915 MiB at 3M requests). The registry is why
  shutdown tracking now lives in Rust.

## 5. Process exit

Exit codes were clean in **720 of 720** repeated runs (6 scenarios x 60 x 2 runtime configs, pass B),
with no segfaults, covering exit during download, upload, a blocked worker and worker teardown.

| Scenario | Result |
|---|---|
| Addon loaded, idle / after a request / response unconsumed | exits at once, 0 (24-30 ms, same as control) |
| `process.exit()` during transfer | exit 0, 58-142 ms |
| `process.exit()` with a tokio worker blocked for 8 s | exit 0, 124 ms: not held by the blocked thread |
| Uncaught exception mid-download | exit 1 |
| SIGTERM / SIGINT with no handler | dies by that signal |
| **Pending `read()` or `writable()` with no other work (both bridges)** | **Node does not exit (killed at 12 s)** |
| Same, after `closeAll()` (final binary) | exits in 126-130 ms; an idle body is also dropped |

A live runtime does not hold Node open, but a pending native promise does. That is reasonable
behaviour for a server, and a surprise for CLIs and test runners. Hosts need `closeAll()` in their
shutdown path; the cost is a small parent token and no per-request JS state.

## 6. Binary size and prebuilds

- **Size:** 1,343,528 bytes (1.28 MiB) for `srv_spike.linux-x64-gnu.node`: release, thin LTO, stripped,
  axum without hyper, spike instrumentation included. An Alpine musl build (slightly earlier code) was
  1,405,872 bytes. The real srv will be larger.
- **Portability, measured:** one gnu binary ran on Node 20.19, 22.14, 24.5 and 25.6 (glibc 2.36 and
  2.44). The musl binary ran on Node 20.19 and 24.10 in Alpine. Each moved 1 GiB both ways.

| Target | Approach | Status |
|---|---|---|
| linux x64 gnu | `napi build --release --platform` | Built and run |
| linux x64 musl | Build inside Alpine with `-C target-feature=-crt-static` (38 s) | Built and run |
| linux arm64 gnu | `--use-napi-cross` (CLI help: prebuilt toolchain, glibc 2.17) | Not attempted |
| linux arm64 musl | `-x` (cargo-zigbuild, needs zig), or an Alpine arm64 build | Not attempted |
| macOS x64/arm64 | macOS CI runners, or `-x` | Not attempted |
| windows x64 msvc | Windows runner, or `-x` (cargo-xwin) | Not attempted |

Findings:
- **`--target x86_64-unknown-linux-musl` on this glibc host looks like it worked and doesn't.** It
  produced a file named `.linux-x64-musl.node` that links `libc.so.6`, and it fails to load in Alpine
  with "Cannot find native binding". CI must load-test each artifact on its real libc.
- A plain Arch build requires GLIBC_2.34, so it would not be expected to load on older distros
  (inferred from the symbol versions). Build release binaries with `--use-napi-cross`.
- `napi create-npm-dirs` generated all 7 per-platform package dirs (`npm-layout-demo/`). Publishing is
  one package per target as optional dependencies, with `napi artifacts` and `napi pre-publish`.
- arm64 targets weren't tried because `rustup target add` changes the user's global toolchain.
- `napi new --enable-github-actions` needs a TTY, so its CI template wasn't inspected.
- The CLI help labels `--cross-compile`, `--use-napi-cross` and `--use-cross` experimental.

## Next.js findings

Real `next start` (16.5.1) handled 10 GiB both ways with `serverExternalPackages`.
- **Next removes `Content-Length` from streamed route-handler responses and uses chunked encoding.**
  A control route with no addon does the same, so it isn't the addon. 206 responses keep
  `Content-Range`. Plain 200s and HEAD give no total size. I'd expect this to hurt video players,
  Safari especially, but no browser was tested.
- `compress: false` doesn't restore the header (see "Rerun status"). The workarounds are redirecting
  video to object storage, or a custom server or Express in front of video routes.
- Turbopack could not resolve a symlink pointing outside the app root; a real package copy worked.
- Next doesn't spool uploads to disk: 0 bytes written during a 10 GiB upload.

## Sharp edges and what they cost

| Edge | Workaround | Cost |
|---|---|---|
| Built-in cancel is late or lost | Hand-rolled bridge (or fix upstream) | `NativeExchange` plus `lib.js` to own and maintain (`src/lib.rs` is 390 lines and `lib.js` 140, both including other code); no measured throughput or RSS penalty beyond download peak (301-347 vs 252-274 MiB) |
| Built-in BYOB hang | Same | Included |
| Microtask starvation on upload | Yield every 16 MiB | One line, no measured cost |
| Pending read blocks exit | `closeAll()` in shutdown | Small API; hosts must call it |
| Abandoned `Response` holds its body until GC | Adapters always cancel; document it for direct users | **No fix for direct users.** A file handle stays open until GC |
| Download RSS from malloc retention | Allocator tuning or a buffer pool | Untested beyond env vars, which an addon can't set for its host |
| One copy per upload chunk on the JS thread | Keep chunks at or below 1 MiB | About 1.4-1.6 GiB/s through Express, more than enough |
| `tee()` buffers for the slower branch | Spec behaviour; document it | 512 MiB tee reached 726 MiB RSS |
| Blocking a tokio worker stalls all Rust requests | `spawn_blocking` for disk work | Normal Rust discipline |
| Custom runtime config lost at env count 0 | Own the runtime rather than handing it to napi, or keep the main thread loaded | Small; not tested |
| Next strips `Content-Length` | See Next findings | Possibly a custom server for video |
| musl link trap and glibc floor | Build in Alpine or zig, `--use-napi-cross`, load-test in CI | One CI matrix |

Not checked in code or tests: non-UTF-8 header values are converted lossily (`from_utf8_lossy`),
which would need fixing for production.

## Recommended API shape

```ts
// Thin JS over a native pull API. Do not expose the native class.
const srv = createSrv(config);
srv.fetch(request: Request): Promise<Response>;   // Next.js and anything WHATWG
srv.express(): RequestHandler;                    // direct path, no Request/Response allocation
srv.close(): Promise<void>;                       // cancels all open exchanges; required at shutdown
```

Native layer: `startExchange`, `tryWrite`/`writable`/`finishBody`/`abortBody`, `response`, `read`,
`cancel`, `cancelAll`. Keep these rules:
- Build the WHATWG stream in JS with `type: 'bytes'`, `highWaterMark: 0`, and `respond(0)` on close.
- Bound the request queue and split chunks at 1 MiB.
- Yield to the event loop during upload pumps.
- Stop the pump with `destroyOnReturn: false` so an early response can still be written.
- Keep `Drop` as a safety net for abandoned bodies.
- Set `Content-Length` and `Content-Range` in axum, and don't rely on Next to preserve the former.

## Not measured

Real disk or network I/O in handlers, browser video elements, arm64, macOS, Windows, `next dev`,
Next's Edge runtime, multi-hour soaks, and mimalloc.

## Reproducing

`npm run build`, then `scripts/final_pass.sh`. `scripts/summarize.py` prints rows since the last pass
started. `results/*.jsonl` is append-only and also holds earlier rows, including 1 GiB smoke runs
whose source pages were untouched, so filter by the `at` timestamp. Rows before 08:15 UTC predate the
fixes described above.

## Rerun status

The rerun finished at 01:47:02, on the final binary. Its cancel, HTTP, Next, worker and exit results agree with the earlier pass. `compress: false` doesn't restore `Content-Length` under Next, and Next doesn't spool uploads to disk (0 bytes written during a 10 GiB upload).
