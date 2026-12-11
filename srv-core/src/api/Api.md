# HTTP API

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

What the GUI, or any client, uses to run a host, local or remote. Each file here is one domain, holding its route paths, request and response types, and (with the `client` feature) the `ApiClient` calls. `srv-server/src/api/` mirrors these files with the handlers.

Errors are JSON: `{ "error": "<message>" }`.

## Logging in
Every route except health, login and the public parts of `social` needs a bearer token.

```mermaid
sequenceDiagram
  participant C as Client
  participant S as Server
  C->>S: POST /api/v1/auth/challenge { public_key }
  S-->>C: { nonce } (single use, 60 seconds)
  Note over C: Signs srv-auth-v1, audience, nonce
  C->>S: POST /api/v1/auth/token { public_key, nonce, audience, signature }
  S-->>C: { token, expires_at } (1 hour)
```

`audience` is the `host[:port]` the client connected to, plus the path the host is under if it has one (`videos.example/video`), lowercased. The server only accepts an audience naming itself, which is its public URL. Tools on the same machine connect over loopback, but still sign for the public URL, as every host accepting loopback would let anything listening there relay a signature to any of them. Including the path means two hosts on one origin can't replay each other's signatures. So a host you log in to can't relay your signature to log in elsewhere as you. `Host` headers are never trusted for this, since the sender controls them.

### Access tokens
Separate from bearer tokens, these are HS256 JWTs scoped to one feed, lasting 6 hours and added to members' URLs as `?access=`, because players can't send headers. They use a key derived from the JWT secret. The allow list is still re-checked on every use, so removing someone takes effect immediately. The secret lives in `jwt_secret` in the data dir.

## Finding a host's API
Everything a host serves sits under its base URL, which is usually just its origin but can have a path (`https://example.com/video`), so it can be mounted inside another site. Management routes are `{base}/api/v1/...` and feeds are `{base}/feeds/{slug}.xml`.

Clients only have a feed link or a URL from a feed, so they find the base from what comes before `/api/v1/` or `/feeds/` in its path (`mount_path`). That can't come from the feed itself: signing in to a private feed has to happen before it can be read. Bearer tokens only go to URLs under that base.

## Delivering files
Clients take links to video from the feed, and a host can answer them directly or redirect, so video can come from a CDN rather than the host itself. Clients and players have to follow redirects, including for byte ranges, and clients mustn't send a login along to wherever they're redirected. Direct video (`/stream/{id}`) supports `Range`, `HEAD` and `ETag`, wherever it ends up being served from. `If-Range` is only honoured by hosts serving files themselves, as S3 doesn't do it, so a client resuming something should compare `ETag`s. Links a host redirects to last a while, so removing someone from a list stops them getting new ones, but not using what they have: at least six hours, or twice the video's length.

### Saving a video
`/stream/{id}?download=1` is the same file with `Content-Disposition: attachment`, named after the video's title, so a browser saves it instead of playing it. Only the host can decide that for a link on another site. It's optional: a host that doesn't know it just sends the video. With a CDN, these go straight to object storage, as a CDN's cache ignores what a link asks for in the response.

## Other websites
Browsers stop a page from reading anything on another site unless that site allows it. Hosts allow it for what a logged-out viewer can see, so a video or feed can be shown on any website: feeds, video, pictures, and reading comments, ratings and views, plus counting a view. Errors are included, so a page can tell a private feed from a host that's down.

Nothing else is allowed, and neither is sending a login, so other sites can't use the rest of the API. See `srv-server/src/cors.rs`. An app with srv mounted inside it shouldn't add its own CORS headers to srv's routes, as browsers refuse two.

## Routes

| Route | Methods | Who |
|---|---|---|
| `/api/v1/health` | GET | Anyone |
| `/api/v1/server` | GET | Admins |
| `/api/v1/server/shutdown` | POST | Admins |
| `/api/v1/feeds` | GET; POST | Logged in; admins create |
| `/api/v1/feeds/{slug}` | GET, PUT, DELETE | Owner or admin |
| `/api/v1/feeds/{slug}/image` | PUT, DELETE | Owner or admin |
| `/api/v1/feeds/{slug}/access` | GET, PUT | Owner or admin |
| `/api/v1/feeds/{slug}/access/{kind}` | PUT | Owner or admin |
| `/api/v1/feeds/{slug}/videos` | GET | Owner or admin |
| `/api/v1/feeds/{slug}/uploads` | POST | Owner or admin |
| `/api/v1/uploads/{id}` | GET, DELETE | Owner or admin |
| `/api/v1/uploads/{id}/parts` | POST | Owner or admin |
| `/api/v1/uploads/{id}/parts/{number}` | PUT | Whoever has the part's URL |
| `/api/v1/uploads/{id}/complete` | POST | Owner or admin |
| `/api/v1/videos/{id}` | PUT, DELETE | Owner or admin |
| `/api/v1/videos/{id}/thumbnail` | PUT (the image as the body) | Owner or admin |
| `/api/v1/videos/{id}/comments` | GET; POST | Viewers; signed |
| `/api/v1/comments/{cid}` | DELETE | Author, owner or admin |
| `/api/v1/comments/{cid}/rating` | PUT | Signed |
| `/api/v1/videos/{id}/rating` | GET; PUT | Viewers; signed |
| `/api/v1/videos/{id}/views` | GET, POST | Viewers |

The authoritative list is `routes` in `srv-server/src/api/mod.rs`. Public file routes are in `srv-core/src/protocol.rs` and described in [[srv-server/README]].

## Uploads
A video arrives in parts, so an interrupted upload can carry on where it stopped:

1. `POST /feeds/{slug}/uploads { meta, size }` starts one, and says how to divide the file (`part_size`, `part_count`).
2. `POST /uploads/{id}/parts { numbers }` gives a URL for each part.
3. `PUT` each part's bytes to its URL, in any order, with `Content-Length` set. The response's `ETag` header is that part's etag.
4. `POST /uploads/{id}/complete { parts: [{ number, etag }] }` gives the video, usually still `pending` conversion.

`GET /uploads/{id}` says which parts arrived, and `DELETE` gives up. An upload that's never finished is removed after a week. Finishing one twice gives the same video, as an answer can get lost on the way back.

Part URLs are the permission to send a part, so clients must not send a bearer token to them: a host can point them at another service, such as an object store. One starting with `/` is relative to the host's base URL. Every part except the last must be exactly `part_size` bytes.

A file that isn't a recognisable video is refused when finishing, and the upload stays so it can be sent again. A thumbnail goes separately, once the video exists.

## Limits
Hosts can have limits of their own, as what fits on one doesn't always fit on another: a serverless host takes smaller requests than a server of your own. Anything too big is refused with 413. In particular, a list set with `/feeds/{slug}/access/{kind}` can be as much as 16 MiB on `srv-daemon`, and around 5 MiB where requests pass through a serverless function.

`/feeds/{slug}/videos` comes in pages: `{ videos, next }`. Ask for the next with `?after=<next>`, until `next` is null. `?limit=` asks for fewer than the most a page can have. `next` is only meaningful to the host that gave it.

## Signed comments and ratings
Comments and ratings are signed by the author's key over messages that include their content, built by `comment_message` and `rating_message`:

```text
srv-comment-v1 \n audience \n video \n parent \n created_at \n name \n body
srv-rating-v1 \n audience \n id \n rated_at_ms \n vote
```

(Ratings on comments use `srv-comment-rating-v1`.)

The host verifies and keeps each signature, so anyone can later check a comment wasn't altered or misattributed. A host can still delete or hide things, and nothing can prevent that. Including the audience stops a signature being replayed on another host, and including `parent` stops a reply being moved to another thread. Timestamps must fall within 5 minutes of the server's clock.

Replies go one level deep. Each account has one rating per target, replaced when it changes. Hosts show each key's most recently used name on all of its comments.

Clients take these URLs from the feed rather than building them, so other hosts can lay theirs out differently.
