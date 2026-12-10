# srv-actix

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

Mounts [[srv-server/README|`srv-server`]] inside an Actix Web app, under a path of your choosing.

```rust
let engine = Engine::new(HostConfig::new("https://example.com/video", "/var/lib/srv"))?;
engine.spawn_worker();
HttpServer::new(move || App::new().service(srv_actix::scope("/video", &engine)))
    .bind(("127.0.0.1", 8080))?
    .run()
    .await?;
```

The path has to match the one in `public_url`, as that's what feeds link to and what logins are checked against.

## How it works
`srv-server` is a Tower service, and this hands requests to it from a scope's default service. The two use different versions of the `http` crate, so headers and methods are converted.

Actix keeps a request's body to one thread, and a Tower service's has to be able to go anywhere, so it passes through a small bounded channel. That means a slow server slows the upload down rather than the upload piling up in memory. Responses are passed on as they arrive.

`examples/actix_mounted.rs` is what the [[srv-conformance/README|conformance suite]] tests in CI.
