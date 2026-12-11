# Management

**Layer 4, optional.** Creating feeds and uploading videos from any app.

A host doesn't need this to be followed and watched. It's for hosts that want to be run from the same apps as others. One that's managed in its own way, such as from a website's control panel, can leave it out.

All of it is under the host's [base URL](AccountsAndAccess.md#where-a-hosts-routes-are), and all of it needs a [login](AccountsAndAccess.md#logging-in), except for [sending a part](#uploading-a-video).

## Who can do what
- An **owner** is the account a feed belongs to. They can do anything to that feed and its videos.
- An **admin** can do anything on the host. How an account becomes one is up to the host.

| Route | Methods | Who |
|---|---|---|
| `/api/v1/health` | `GET` | Admins |
| `/api/v1/server` | `GET` | Admins |
| `/api/v1/server/shutdown` | `POST` | Admins |
| `/api/v1/feeds` | `GET`, `POST` | Anyone logged in; admins |
| `/api/v1/feeds/{slug}` | `GET`, `PUT`, `DELETE` | Owner or admin |
| `/api/v1/feeds/{slug}/image` | `PUT`, `DELETE` | Owner or admin |
| `/api/v1/feeds/{slug}/access` | `GET`, `PUT` | Owner or admin |
| `/api/v1/feeds/{slug}/access/{kind}` | `PUT` | Owner or admin |
| `/api/v1/feeds/{slug}/videos` | `GET` | Owner or admin |
| `/api/v1/feeds/{slug}/uploads` | `POST` | Owner or admin |
| `/api/v1/uploads/{id}` | `GET`, `DELETE` | Owner or admin |
| `/api/v1/uploads/{id}/parts` | `POST` | Owner or admin |
| `/api/v1/uploads/{id}/complete` | `POST` | Owner or admin |
| `/api/v1/videos/{id}` | `PUT`, `DELETE` | Owner or admin |
| `/api/v1/videos/{id}/thumbnail` | `PUT` | Owner or admin |

Hosts MUST NOT let [other websites](Feeds.md#other-websites) use any of these.

## Errors
Errors in every layer are JSON, with something to show the person using the client:

```json
{ "error": "a feed needs a title" }
```

| Status | Meaning |
|---|---|
| `400` | Something about the request is wrong |
| `401` | Log in first, or again |
| `403` | This account isn't allowed to |
| `404` | There's no such thing |
| `409` | It clashes with something that's already there |
| `413` | It's too large |
| `503` | The host is busy. Try again later |

Success is `200` with the result as JSON, or `204` with nothing.

## Feeds
`GET /api/v1/feeds` lists the feeds you own, or every feed if you're an admin. Each looks like this:

```json
{
  "slug": "cats",
  "owner": "6ee79eff54cc703e86cd08c69fe98f34f9a9efd54e7287be79069fe3534abfe0",
  "title": "Cats",
  "link": "https://cats.example",
  "description": "Videos of my cats",
  "image": null,
  "related": ["https://dogs.example/feeds/dogs.xml"],
  "has_image_file": false,
  "created_at": 1797010880,
  "access": "public"
}
```

- **Create** one with `POST /api/v1/feeds`, giving `slug`, `owner_key`, `title`, `link`, `description`, `image` and `related`. `owner_key` is your own public key, as PEM.
- **Edit** one with `PUT /api/v1/feeds/{slug}`, giving all of `title`, `link`, `description`, `image` and `related`. This replaces them, and can't change who the feed is for.
- **Delete** one, with all its videos, with `DELETE /api/v1/feeds/{slug}`.

The `slug` is the feed's name in its address, `{base}/feeds/{slug}.xml`: 1 to 64 lowercase letters, digits and dashes, with no dash at either end. `title` can't be empty. `related` is at most 50 feeds.

**The picture** is either `image`, a URL, or a file the host keeps. Set the file by sending it as the body of `PUT /api/v1/feeds/{slug}/image`, as a PNG, JPEG or WebP of at most 4 MiB. It's used instead of `image` until it's removed with `DELETE`. Both answer with the feed.

## Who a feed is for
`GET /api/v1/feeds/{slug}/access` gives the feed's [mode](AccountsAndAccess.md#feeds-for-members) and its two lists:

```json
{
  "access": "teaser",
  "block": [],
  "allow": [{ "fingerprint": "b94dca07…", "note": "Patreon: Alice" }]
}
```

- **`block`** applies while the feed is public. Those on it can't comment or rate.
- **`allow`** applies while it's a teaser or private. Those on it are its members.

Both are kept whatever the mode, so that changing it can't turn one list into the other.

- **Change the mode** with `PUT` to the same route: `{ "access": "private" }`.
- **Replace a list** with `PUT /api/v1/feeds/{slug}/access/block` or `/allow`, giving the whole list. If any entry is wrong, nothing changes.

Both answer with the mode and lists. A `note` is for the owner's own use: one line of at most 200 characters, which can be empty or left out.

## Videos
A video's details are the same as [in a feed](Feeds.md#about-a-video):

```json
{
  "title": "A clip",
  "description": null,
  "thumbnail": null,
  "tags": ["cats"],
  "related": [],
  "references": { "Music": ["https://music.example/song"] }
}
```

`references` has the URLs under each heading. `related` is at most 50 [links](Feeds.md#links-to-a-video).

`GET /api/v1/feeds/{slug}/videos` lists a feed's videos, newest first, including any that viewers can't see yet:

```json
{
  "videos": [
    {
      "id": "81ArtSFn3vtH",
      "feed": "cats",
      "meta": { "title": "A clip", "description": null, "thumbnail": null, "tags": ["cats"], "related": [], "references": {} },
      "mime": "video/mp4",
      "size": 2854687,
      "has_thumbnail": false,
      "created_at": 1797010880,
      "views": 0,
      "status": "ready",
      "status_error": null,
      "dimensions": [1280, 720],
      "duration_ms": 8000
    }
  ],
  "next": null
}
```

- **Pages:** if `next` isn't `null`, ask again with `?after={next}` for more. What's in it is up to the host. `?limit=` asks for fewer than a full page, which is at most 200.
- **`id`** is the video's `guid` in the feed.
- **`status`** is `pending`, `processing`, `ready` or `failed`. Only `ready` videos are in the feed. If it's `failed`, `status_error` says why.
- **`dimensions`** and **`duration_ms`** are `null` until they're known.

To change one:

- **Edit** it with `PUT /api/v1/videos/{id}`, giving all of its details. Answers with the video.
- **Set its picture** by sending the file as the body of `PUT /api/v1/videos/{id}/thumbnail`, with the same rules as a feed's. Answers with the video.
- **Delete** it with `DELETE /api/v1/videos/{id}`.

## Uploading a video
A video arrives in parts, so that an upload that's interrupted can carry on where it stopped.

```mermaid
sequenceDiagram
  participant C as Client
  participant H as Host
  participant S as Wherever parts go
  C->>H: POST /api/v1/feeds/{slug}/uploads
  H-->>C: how to divide the file
  C->>H: POST /api/v1/uploads/{id}/parts
  H-->>C: a URL for each part
  C->>S: PUT each part
  S-->>C: ETag
  C->>H: POST /api/v1/uploads/{id}/complete
  H-->>C: the video
```

1. **Start** with `POST /api/v1/feeds/{slug}/uploads`, giving the video's details and its size in bytes:

   ```json
   { "meta": { "title": "A clip", "description": null, "thumbnail": null, "tags": [], "related": [], "references": {} }, "size": 2854687 }
   ```

   The host answers with how to divide the file. Every part is exactly `part_size` bytes, except the last, which is whatever's left. They're numbered from 1.

   ```json
   {
     "id": "81ArtSFn3vtH",
     "feed": "cats",
     "size": 2854687,
     "part_size": 16777216,
     "part_count": 1,
     "expires_at": 1797615680,
     "parts": []
   }
   ```

2. **Ask where to send parts** with `POST /api/v1/uploads/{id}/parts`, giving up to 1000 of their numbers: `{ "numbers": [1] }`. The host answers with a URL for each, and when those stop working. Ask again for any that weren't sent by then.

   ```json
   {
     "parts": [{ "number": 1, "url": "/api/v1/uploads/81ArtSFn3vtH/parts/1?key=4IZuPvEU…" }],
     "expires_at": 1797615680
   }
   ```

   A URL starting with `/` is relative to the base URL.

3. **Send each part** with a `PUT` of its bytes to its URL, with `Content-Length` set, in any order. The `ETag` header of the answer is that part's etag. The URL is all the permission this needs, and it can be for another service, such as object storage, so clients MUST NOT send a login with it.

4. **Finish** with `POST /api/v1/uploads/{id}/complete`, giving every part with the etag it was given, exactly as it was:

   ```json
   { "parts": [{ "number": 1, "etag": "\"9d985b77…\"" }] }
   ```

   The host answers with the video, whose `status` is usually `pending` while it's converted. Finishing twice MUST give the same video, as an answer can get lost on the way back.

`GET /api/v1/uploads/{id}` gives the upload again, with the `parts` that have arrived, so that a client can send only those that haven't. `DELETE` gives up on it. Hosts MAY remove an upload that isn't finished by `expires_at`.

Hosts MUST refuse a file that isn't a video they can use with `400`, by the time it's finished.

## The server
`GET /api/v1/health` says what's running:

```json
{
  "version": "0.1.0",
  "uptime_secs": 86400,
  "build": "53675153111f3483",
  "features": { "server_control": true, "transcoding": true }
}
```

- `server_control` is whether the host can be stopped with `POST /api/v1/server/shutdown`. A host that can't answers that with `404`.
- `transcoding` is whether uploads are converted, and can be offered in other sizes.
- `build` is for telling versions under development apart. It can be empty.

`GET /api/v1/server` gives more:

```json
{
  "version": "0.1.0",
  "uptime_secs": 86400,
  "pid": 498948,
  "public_url": "https://videos.example",
  "bind": "127.0.0.1",
  "port": 8080,
  "feeds": 2,
  "videos": 12
}
```

Both are only for admins, so that a host doesn't tell everyone which version it runs. To find out whether a host with this layer is there at all, a client can ask for `/api/v1/health` without logging in. Hosts MUST answer that with `401` and an [error](#errors).

## Limits
Hosts can have limits of their own, such as how large a video can be, and refuse what's over them with `413` or `400`. What fits on one doesn't always fit on another: a serverless host takes smaller requests than a server does, which matters most for a long access list.
