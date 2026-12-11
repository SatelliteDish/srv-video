# Accounts

**Layer 2, optional.** Logging in, and feeds for members only.

## Keys
An account is an RSA keypair. The person it belongs to keeps the private key, and nobody else ever sees it. There's no registration: hosts MUST let an account they've never seen before log in.

- **Size:** new accounts SHOULD use 2048 bits, and hosts MUST accept that.
- **Public keys** are sent as PEM: the `SubjectPublicKeyInfo` form, starting `-----BEGIN PUBLIC KEY-----`.
- **Fingerprint:** the SHA-256 of that key's DER encoding, as 64 lowercase hex characters. This is an account's id everywhere.
- **Signatures** are RSASSA-PSS with SHA-256, MGF1 with SHA-256, and a 32-byte salt, in standard base64. What's signed is UTF-8 text, with lines separated by a single `\n` and none at the end.

Clients SHOULD let people export their private key as PKCS#8 PEM, so that they can move to another app. An account that's lost can't be recovered.

### In a feed
A feed MAY name the account behind it with `srv:owner`, which holds the key as `srv:RSAKeyValue`. Its `srv:Modulus` and `srv:Exponent` are **decimal** numbers. To get the fingerprint, put the key back together and encode it as above.

Hosts with accounts SHOULD include it. Clients use it to tell that you own a feed, and can then offer to moderate its comments.

## Where a host's routes are
The other layers have routes that clients need to find, starting with logging in. These are always the same, but a host can put all of them under any path it likes, such as `https://example.com/videos`. That's the host's **base URL**.

| What | Where |
|---|---|
| Feeds | `{base}/feeds/{name}.xml` |
| The API | `{base}/api/v1/…` |

Clients work out the base URL from an address they already have. It's everything before the last `/api/v1/` in the path, or if there's none, everything before the last `/feeds/`, or if there's neither, just the origin:

| Address | Base URL |
|---|---|
| `https://a.example/feeds/cats.xml` | `https://a.example` |
| `https://a.example/videos/feeds/cats.xml` | `https://a.example/videos` |
| `https://a.example/videos/api/v1/videos/x/comments` | `https://a.example/videos` |
| `https://a.example/cats.xml` | `https://a.example` |

It has to come from the address alone, as someone has to log in before they can read a private feed. Hosts with only layer 1 can put their feed anywhere.

Video, pictures and playlists can be anywhere in every layer, as clients get those addresses from the feed.

## Logging in

```mermaid
sequenceDiagram
  participant C as Client
  participant H as Host
  C->>H: POST /api/v1/auth/challenge { public_key }
  H-->>C: { nonce }
  Note over C: Signs the audience and nonce
  C->>H: POST /api/v1/auth/token { public_key, nonce, audience, signature }
  H-->>C: { token, expires_at, fingerprint, is_admin }
```

1. The client asks for a challenge:

   ```json
   { "public_key": "-----BEGIN PUBLIC KEY-----\n…" }
   ```

   The host answers with `{ "nonce": "…" }`. What's in the nonce is up to the host. It MUST only work once, for that key, and SHOULD stop working within a minute.

2. The client signs this, with the nonce exactly as it was given:

   ```text
   srv-auth-v1
   {audience}
   {nonce}
   ```

3. The client sends it back:

   ```json
   { "public_key": "…", "nonce": "…", "audience": "videos.example", "signature": "…" }
   ```

   The host answers:

   ```json
   {
     "token": "…",
     "expires_at": 1797014480,
     "fingerprint": "6ee79eff54cc703e86cd08c69fe98f34f9a9efd54e7287be79069fe3534abfe0",
     "is_admin": false
   }
   ```

   `expires_at` is in seconds since the Unix epoch. `is_admin` is whether this account can do everything on the host. It only matters to [Management](Management.md).

4. From then on, the client sends `Authorization: Bearer {token}`. What's in the token is up to the host. If it's refused with `401`, the client SHOULD log in again once.

If the nonce, audience or signature is wrong, the host MUST answer `401`. Either way, it MUST NOT let the nonce be used again.

### The audience
The **audience** says which host a signature is for, so that one host can't pass it on and log in to another as you. It's the host's base URL without the scheme: the host name, the port if it isn't the usual one, and the path if there is one. It's lowercase, and has no `/` at the end.

| Base URL | Audience |
|---|---|
| `https://videos.example` | `videos.example` |
| `https://Example.com/Videos/` | `example.com/videos` |
| `http://192.168.1.5:8080` | `192.168.1.5:8080` |

Clients MUST use the address they're really connecting to. Hosts MUST only accept their own, as they've been told it, and MUST NOT take it from the `Host` header, which whoever sends the request controls.

### Keeping logins safe
- Clients MUST NOT log in over plain `http://` across the internet.
- Clients MUST only send a token to addresses under the base URL it came from. The address has to be compared once it's parsed, and on a path boundary: a token for `https://a.example/videos` isn't for `https://a.example/videos2`, or `https://a.example/videos/../other`.

## Feeds for members
A feed's `srv:access` says who it's for. Hosts enforce it, and clients use it to know when to log in.

| Mode | The feed, and its pictures | Video, and reading comments, ratings and views | Commenting and rating |
|---|---|---|---|
| `public` | Anyone | Anyone | Any account that isn't blocked |
| `teaser` | Anyone | Members | Members |
| `private` | Members | Members | Members |

Who the members are is up to the host. It could be a list someone keeps, or whoever has paid.

When someone isn't let in, the host MUST answer `401` if they aren't logged in, and `403` if they are. A client that gets `401` for a feed SHOULD log in and try again.

### Access tokens
A member fetches the feed while logged in. Players can't send a login, so the host gives a member links that already have their access in them, as an `access` parameter:

```text
https://videos.example/stream/a1B2c3?access=eyJ0eXAi…
```

- A host MUST add `access` to the sources it gives to members, and MUST NOT add it to anyone else's. **This is how clients tell whether someone's a member**, so a feed for members whose links don't have it is shown as locked. It applies even if the host controls access in some other way as well.
- A host MUST also add it to any other link the mode keeps for members: comments, ratings and views, and pictures too if the feed is private.
- What's in it is up to the host. It MUST only work for that feed, and SHOULD stop working within hours.
- A login token isn't an access token. Hosts MUST NOT accept one in a URL.
- Responses made for one person MUST NOT be cached for others. Send `Cache-Control: private, no-store`.

A client gets new links by fetching the feed again. For a teaser, it fetches the feed without logging in, sees the mode, and fetches it again logged in.

Hosts SHOULD check that someone's still a member each time `access` is used, so that removing them works immediately. Where video is delivered by a service that can't check, links to it SHOULD only last hours.
