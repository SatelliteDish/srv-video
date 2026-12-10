# HTTP API

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

What the GUI, or any client, uses to run a host, local or remote. Each file here is one domain, holding its route paths, request and response types, and (with the `client` feature) the `ApiClient` calls. `srv-daemon/src/api/` mirrors these files with the handlers.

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

`audience` is the `host[:port]` the client connected to, plus the path the host is under if it has one (`videos.example/video`), lowercased. The server only accepts an audience naming itself: its public URL, or loopback on its own port. Including the path means two hosts on one origin can't replay each other's signatures. So a host you log in to can't relay your signature to log in elsewhere as you. `Host` headers are never trusted for this, since the sender controls them.

### Access tokens
Separate from bearer tokens, these are HS256 JWTs scoped to one feed, lasting 6 hours and added to members' URLs as `?access=`, because players can't send headers. They use a key derived from the JWT secret. The allow list is still re-checked on every use, so removing someone takes effect immediately. The secret lives in `jwt_secret` in the data dir.

## Finding a host's API
Everything a host serves sits under its base URL, which is usually just its origin but can have a path (`https://example.com/video`), so it can be mounted inside another site. Management routes are `{base}/api/v1/...` and feeds are `{base}/feeds/{slug}.xml`.

Clients only have a feed link or a URL from a feed, so they find the base from what comes before `/api/v1/` or `/feeds/` in its path (`mount_path`). That can't come from the feed itself: signing in to a private feed has to happen before it can be read. Bearer tokens only go to URLs under that base.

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
| `/api/v1/feeds/{slug}/videos` | GET, POST | Owner or admin |
| `/api/v1/videos/{id}` | PUT, DELETE | Owner or admin |
| `/api/v1/videos/{id}/thumbnail` | PUT (the image as the body) | Owner or admin |
| `/api/v1/videos/{id}/comments` | GET; POST | Viewers; signed |
| `/api/v1/comments/{cid}` | DELETE | Author, owner or admin |
| `/api/v1/comments/{cid}/rating` | PUT | Signed |
| `/api/v1/videos/{id}/rating` | GET; PUT | Viewers; signed |
| `/api/v1/videos/{id}/views` | GET, POST | Viewers |

The authoritative list is `routes` in `srv-daemon/src/api/mod.rs`. Public file routes are in `srv-core/src/protocol.rs` and described in [[srv-daemon/README]].

## Uploads
One multipart request, with parts in this order: `meta` (`VideoMetadata` as JSON), optional `thumbnail`, then `video`. The order lets the server validate before streaming the video to disk. Nothing is published until all of it has arrived, so an interrupted upload leaves nothing behind. See [[Storage#Upload pipeline]].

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
