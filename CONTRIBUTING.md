# Contributing

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

## Setup

You need Rust (edition 2024), plus ffmpeg and GStreamer with its plugins to exercise everything. The npm packages in `packages/`, and their examples, need Node and [pnpm](https://pnpm.io):

```bash
cargo build --workspace
cargo test --workspace

pnpm install
pnpm build    # the Node addon too, which needs Rust
pnpm test
```

The phone app is a workspace of its own, so run these in `apps/mobile` for that. pnpm only lets a package run scripts when it's installed if `pnpm-workspace.yaml` says so, so a new one that needs to has to be added there.

Tests that need ffmpeg skip themselves with a notice if it's missing, so check they really ran when working on conversion.

> [!WARNING]
> Build the whole workspace before running anything. `cargo build -p srv-gui` doesn't rebuild `srv-daemon`, so you can end up testing a stale server. The daemon reports a hash of its source (`SRV_BUILD_ID`, from `core/build.rs`) for the GUI to compare, for exactly this reason.

## Testing

Tests are inline `#[cfg(test)]` modules, with no `tests/` directories.

- **Core:** `Host::for_test()` gives a temp dir and in-memory database, and `watch::test_db()` the viewer equivalent.
- **API:** `server/src/api/tests.rs` drives a real app, with real logins, against a temp data dir. Transcoding is off in its default fixture, since most tests upload fake videos. Use `converting_fixture` for real clips.
- **Any host:** [[conformance/README|`srv-conformance`]] checks a running host from outside, over HTTP. It's the definition of the API that every backend has to pass, so changes to the API go here too.

### Testing the GUI
Automated tests don't cover the widgets, so drive the app itself. To avoid touching your session, use a virtual display and point `HOME` at a temp directory so your real accounts and data aren't involved:

```bash
Xvfb :77 -screen 0 1400x900x24 &
DISPLAY=:77 openbox &     # only needed to test real fullscreen
HOME=/tmp/srv-test DISPLAY=:77 target/debug/srv-gui &
DISPLAY=:77 xdotool search --pid $! windowfocus   # keys need the window focused
```

Then use `xdotool` for input and ImageMagick's `import` for screenshots. Things that went wrong before:

- XWayland under a headless Weston doesn't deliver `xdotool` input, so use Xvfb.
- Set `PULSE_SERVER` and `PIPEWIRE_REMOTE` to invalid values to keep test tones off your speakers.
- `srv-watch play` opens your real default player unless you pass `--print-url`.

### Checking individual commits
`git archive` gives files old timestamps, so with a shared `CARGO_TARGET_DIR` cargo reuses the previous commit's build and quietly tests the wrong code. Run `find . -type f -exec touch {} +` after extracting, and check that the test counts change between commits.

## Conventions

- **One domain, one file.** A file holds its schema, queries and public API together. To add a domain, add a file and append its schema to `MIGRATIONS`.
- **API files mirror each other.** `core/src/api/<name>.rs` has the routes, types and client calls, and `server/src/api/<name>.rs` has the handlers.
- **Migrations are append-only once shipped.** `every_earlier_schema_upgrades` checks that each past version upgrades cleanly. srv hasn't launched, so `video::SCHEMA_V1` has been edited in place. Databases from before that edit need recreating, and this should stop at the first release.
- **Feeds are untrusted.** Only fetch and open `http(s)` URLs from them, cap what you download, and never build a file name from their contents. See `ui::open_link`, `fetch_limited` and `extension()` in `core/src/watch/downloads.rs`.
- **ffmpeg only reads local files.** Every invocation passes `-protocol_whitelist file`, and a test enforces that.
- **The UI thread doesn't block.** Run slow work through `ui::blocking` or a `Task`. Opening the first `Video` of a page is a known exception, marked with a TODO.

## Keeping the tools in step
Anything a person can do in the GUI should also be possible from a CLI. `srv-host remote` manages a host somewhere else, and covers the basics rather than everything. When adding a feature, put the logic in `srv-core` and add both front ends, then update [[for-users/README|the user guide]]. Player gestures such as fullscreen are the exception, as a user's own player handles those on the CLI.

[[apps/mobile/README|`srv-mobile`]] can't share `srv-core`, so its client logic is a port. Changes to the feed format, the API or signed messages need making there too. [[packages/react/README|`@srv-video/react`]] has its own copy of the feed format, for the same reason.

The examples are for people to start from, and `examples/seed.sh` gives each of them something to show. They're also what the conformance suite tests in CI, so they have to keep taking the `SRV_*` settings it gives them, with srv under `/video`.

## Writing docs

Docs are built with [dokt](https://github.com/SatelliteDish/dokt) and use Obsidian-flavored Markdown. There are two kinds, and they don't mix:

| | User docs | Developer docs |
|---|---|---|
| Where | `for-users/` | Next to the code they describe, or the repo root if they span crates |
| Audience | People watching and hosting | People changing srv |
| Talks about | Tools, what to click and type | Modules, types, schemas, reasons |
| Must not | Mention crates, modules or source files | Repeat usage instructions |

Every developer page opens with the same banner pointing users to the guide, so nobody gets lost following a search result.

```bash
cargox dokt serve            # preview at http://127.0.0.1:3000
cargox dokt build --strict   # fails on broken links; run this before committing docs
```

- The sidebar mirrors the folders, so a colocated page appears under its crate automatically.
- Name colocated pages after their topic, in `PascalCase` (`Transcoding.md`), so bare links like `[[Transcoding]]` are unambiguous. Many folders have a `README.md`, so always link those with their folder: `[[core/README]]`.
- A `|` inside a table must be escaped: `[[Downloads\|downloads]]`.
- Note embeds (`![[page]]`) aren't supported, and just become links.
- A doc that restates a value from the code goes stale. Point at the constant where you can.
