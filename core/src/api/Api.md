# HTTP API

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

How this implementation does the API. **What the routes are and what goes through them is in the spec:** [[spec/AccountsAndAccess|Accounts]], [[spec/Interaction|Interaction]] and [[spec/Management|Management]]. Change those first, then this.

Each file here is one domain, with its route paths, request and response types, and (with the `client` feature) the `ApiClient` calls. `server/src/api/` has the handlers, in files of the same names. The list of routes is `routes` in `server/src/api/mod.rs`, and the public file routes are in `core/src/protocol.rs`, described in [[server/README]].

## Logging in
- **The audience** comes from `public_url`, through `audience_of`. Tools on the same machine connect over loopback but still sign for the public URL (`ApiClient::local`). If hosts accepted loopback addresses, anything listening on one could pass a signature on to any host.
- **Nonces** are signed, not stored, so another process can answer. `host::nonce` records each one once it's used.
- **Login tokens** are HS256 JWTs lasting an hour.
- **The secret** behind all of them is `jwt_secret` in the data dir, unless the config gives one. Deleting it logs everyone out. Nonces and access tokens use keys derived from it, so none can stand in for another.

## Access tokens
These are HS256 JWTs too, for one account and one feed, lasting 6 hours. The list is checked again each time one is used, so removing someone works immediately. See [[AccessControl]].

## Health
Both health and server status are for admins. Tools on the same machine still have to find out whether a server is running, sometimes with no account at all, as in Docker's health check. For that, being refused in the API's own way is enough (`api::server::is_answering`). What they then say about it comes from `daemon.json`, see `core/src/host/daemon.rs`.

## Delivering files
Hosts keeping video in S3 redirect to it with signed links, which last at least 6 hours, or twice the video's length. Someone removed from a list can't get new ones, but can keep using what they have. What's been tried with players is in [[Redirects]].

- S3 doesn't do `If-Range`, so only hosts serving files themselves honour it.
- Links for saving a video go straight to object storage instead of a CDN, as a CDN's cache ignores what a link asks for in the response.

## Other websites
`server/src/cors.rs` is what lets other sites read what a logged-out viewer can, and nothing else. An app with srv mounted inside it shouldn't add its own CORS headers to srv's routes, as browsers refuse two.

## Uploads
Part URLs lead to `srv-daemon` itself with local storage, and to object storage with S3. An upload that's never finished is removed after a week. See [[Storage#Upload pipeline]].

## Limits
An access list can be up to 16 MiB on `srv-daemon`, and around 5 MiB where requests pass through a serverless function. Other requests can be 1 MiB, and pictures 4 MiB.

## Comments
The signed messages are built by `comment_message` and `rating_message` in `social.rs`. A cleared rating keeps its row, so that its time still stops an older one being sent again.
