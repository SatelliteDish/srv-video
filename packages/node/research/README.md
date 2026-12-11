# Research for the Node addon

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

What was found out before building this, as it could have changed the design. The details and sources are in [[NodeBridgeSpike]], and `node-bridge/` is the prototype it describes.

Viable using the pull bridge in `node-bridge/`, and not napi-rs's built-in `ReadableStream` conversion, which loses cancellation during a pending read.

Measured on Linux x64 with generated data, on the final build: 10 and 100 GiB moved exactly in both directions, peak memory was about 200 MiB uploading and 350 MiB downloading whatever the volume, a stalled reader stopped the producer, and cancelling took milliseconds. arm64, macOS, Windows, browsers, and handlers doing real I/O weren't tested.

What this means for the package:

- **Hosts must call `srv.close()` at shutdown**, because a pending read keeps Node from exiting.
- **Next.js strips `Content-Length` from streamed responses**, even with `compress: false`, and with no addon involved. Range requests still work, but plain 200s have no size. Mounted in Next.js, video should redirect to object storage, which keeps its real headers.
- **Build each binary on its own libc and load-test it.** A musl target built on a glibc host gave a binary that links glibc and won't load on Alpine.
