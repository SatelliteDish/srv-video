# srv-conformance

Checks that a host follows [[spec/README|the srv format]], from outside, over HTTP. It doesn't care what the host is built on, so you can use it on one of your own.

## Checking your host
The spec has [[spec/README#Layers|layers]], and only the first is required. Build the suite with `cargo build -p srv-conformance`, then give it what each layer needs:

```bash
# Layer 1: the address of a public feed with a video in it.
srv-conformance --feed https://videos.example/cats.xml

# Layer 2 as well: a feed for members, and the key of an account that's one of them.
srv-conformance --feed https://videos.example/feeds/cats.xml \
  --members-feed https://videos.example/feeds/extras.xml --member-key member.pem

# Layer 3: leaves a comment and a rating on the newest video, then removes them, and counts a view.
srv-conformance --feed https://videos.example/feeds/cats.xml --layer interaction

# Everything: the key of an admin. It makes the feeds and videos it needs, so the rest isn't needed.
srv-conformance --host https://videos.example --admin-key admin.pem
```

It ends by saying how each layer did:

```text
feed        passed (4 checks), 1 not offered
```

**Not offered** means the host left out something optional, such as other sizes of its videos. That isn't a failure. `--layer` picks which layers to check, and `--filter` picks checks by name.

Clients put up with [[spec/Feeds#Reading feeds that aren't perfect|mistakes in feeds]], and this doesn't. A feed can work in every app and still fail here.

With `--host`, it's safe for the host's viewers but not invisible. It creates feeds named `conformance-*` and removes them afterwards, so a run that's killed partway leaves some behind.

### What it can't check
- It uses one public feed and its newest video, so others can still have something wrong with them. Every video in the feed is read, but only that one is played.
- It only checks hosts, not clients.
- Most of what it checks about accounts and comments, such as blocking, has to be set up first. That means those checks only run with `--host`.

## Checking the hosts here

> [!NOTE]
> **Developer docs.** The rest of this page is about how srv is built.

```bash
cargo build -p srv-daemon -p srv-conformance
target/debug/srv-conformance --daemon                   # a new daemon, with temporary data
target/debug/srv-conformance --daemon --no-transcoding  # the same, with transcoding off

# A program with the host inside it, under a path. These are built with --all-targets.
target/debug/srv-conformance --daemon --daemon-bin target/debug/examples/axum_mounted --under /video
```

Add `--signed-media` for a host sending clients to object storage, as that can't do everything a host serving files itself can.

Add `--no-transcoding --large-upload-mib 2048` to also send a video too large to hold in memory, and watch how much memory the host uses while it does. Put `TMPDIR` on a real disk first.

`--daemon` needs ffmpeg to make its test clips, unless you pass `--no-transcoding` or `--clip`. Use `--jobs` to change how many scenarios run at once.

## How it's written

- **Two kinds of scenario.** The ones in `viewing.rs` only get a `Subject`, which is what a viewer would have, and belong to the first three layers. The others set things up over the management API, so they're all that layer's, whatever they go on to check.
- **Routes and signed messages are spelled out**, not taken from `srv-core`. If the protocol changes by accident, the suite fails instead of quietly changing along with it.
- **Links come from feeds and playlists** wherever clients get them from there, so hosts can lay out their media however they like. Redirects are followed, as clients do.
- **Scenarios don't share anything** that they change. Those that manage the host each make their own accounts and feeds, so they can run at once, and against a host already in use.
- **A refused upload may not get an answer.** A host can reject a request before reading its body and close the connection, so the client sees an error writing instead of the status. `Req::refused` allows for that, but still fails if it can't connect at all.

## What belongs here

Anything a client could see, as long as the spec asks for it. If it only needs a feed's address, put it in `viewing.rs`, so that it can be used on any host. Things that can only be seen from inside stay in the tests next to the code, such as which files are left on disk, the state of the worker, and restarting with different settings. See `server/src/api/tests.rs`.
