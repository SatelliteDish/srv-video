# srv-actix

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [user guide](../../for-users/README.md).

Mounts [`srv-server`](../../server/README.md) inside an Actix Web app, under a path of your choosing.

```rust
let engine = Engine::new(HostConfig::new("https://example.com/video", "/var/lib/srv"))?;
engine.spawn_worker();
HttpServer::new(move || App::new().service(srv_actix::scope("/video", &engine)))
    .bind(("127.0.0.1", 8080))?
    .run()
    .await?;
```

The path has to match the one in `public_url`, as that's what feeds link to and what logins are checked against.

`examples/actix_mounted.rs` is a whole site, with a page for each video and no JavaScript:

```bash
cargo build -p srv-host && examples/seed.sh           # something to watch
cargo run -p srv-actix --example actix_mounted        # http://127.0.0.1:3000
```

## How it works
`srv-server` is a Tower service, and this hands requests to it from a scope's default service. The two use different versions of the `http` crate, so headers and methods are converted.

Actix keeps a request's body to one thread, and a Tower service's has to be able to go anywhere, so it passes through a small bounded channel. That means a slow server slows the upload down rather than the upload piling up in memory. Responses are passed on as they arrive.

The example is also what the [conformance suite](../../conformance/README.md) tests in CI.
