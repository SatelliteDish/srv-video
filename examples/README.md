# Examples

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

Sites to start from, each beside what it's an example of. They all start without any settings, at `http://127.0.0.1:3000`.

| Example | What it is | Shows |
|---|---|---|
| [[packages/node/README#Examples|`packages/node/examples/next`]] | A creator's site, with React | `@srv-video/react`, pages rendered on the server, a page for each video |
| [[packages/node/README#Examples|`packages/node/examples/express`]] | An ordinary site, with video added | Going beside an API, body parsers and error handling, and showing a feed with no framework |
| [[server/README|`server/examples/axum_mounted.rs`]] | A site that sells access to its videos | Letting people into a members-only feed from your own code |
| [[packages/actix/README|`packages/actix/examples/actix_mounted.rs`]] | A site with no JavaScript | Listing videos from your own code, and previews when a page is shared |
| [[packages/cdk/README#Starting from nothing|`packages/cdk/examples/starter`]] | A host on AWS | `@srv-video/cdk` |

`seed.sh` gives the first four something to show: a feed of six short videos that ffmpeg draws from scratch. Run it from the folder you're going to start the example in. Everything it makes goes in that example's data folder, so it doesn't touch your own srv account, and deleting the folder starts again.
