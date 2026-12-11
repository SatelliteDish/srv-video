# srv-daemon

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [user guide](../../for-users/README.md).

The standalone server: [`srv-server`](../../server/README.md) listening on a port, with its background work running. It's kept minimal so it can sit behind an existing proxy.

It answers SIGINT, SIGTERM and the API's shutdown route the same way, by giving in-flight requests 30 seconds to finish.

## Control file
Startup writes a `ControlFile` once listening, which is how local clients find the daemon, and removes it on clean exit, unless another daemon has since started and written its own. See `core/src/host/daemon.rs`.
