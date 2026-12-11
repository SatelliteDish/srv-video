# Interaction

**Layer 3, optional.** Comments, ratings and view counts.

Each video in a feed links to what its host offers. A host can offer any of these without the others:

| Element | Its `url` is for |
|---|---|
| `srv:comments` | Reading and posting comments |
| `srv:ratings` | Reading and setting likes and dislikes |
| `srv:views` | Reading and counting views |

Clients MUST use these addresses instead of building them. They're under the host's [base URL](AccountsAndAccess.md#where-a-hosts-routes-are), so that a login can be sent to them.

Reading needs no login on a public feed. On others, the links have [access](AccountsAndAccess.md#access-tokens) in them. Posting and rating always need a [login](AccountsAndAccess.md#logging-in), so a host that offers those needs layer 2. It MUST also [let other websites](Feeds.md#other-websites) read all three, and count views.

Requests and responses are JSON. Errors are too: see [Errors](Management.md#errors).

## Signatures
A login proves who's asking right now. A comment or rating has to be provable later, so each one is signed as well, in the way [Accounts](AccountsAndAccess.md#keys) describes.

- `audience` is the same as [for logging in](AccountsAndAccess.md#the-audience). It stops a signature being used on another host.
- `public_key` MUST be the account that's logged in. Otherwise the host MUST answer `403`.
- Hosts MUST check the signature, and refuse it with `400` if it's wrong or for another audience.
- Hosts MUST refuse a time more than 5 minutes from their own clock.

## Comments

### Posting
`POST` to the comments URL:

```json
{
  "public_key": "-----BEGIN PUBLIC KEY-----\n…",
  "audience": "videos.example",
  "parent": null,
  "name": "Alice",
  "body": "Great video",
  "created_at": 1797010880,
  "signature": "…"
}
```

What's signed is:

```text
srv-comment-v1
{audience}
{the video's guid}
{parent, or nothing}
{created_at}
{name}
{body}
```

For a comment that isn't a reply, `parent` is `null` in the JSON, and an empty line in what's signed. `body` comes last, so it can have line breaks in it.

| Field | Rules |
|---|---|
| `parent` | The id of the comment this replies to. Replies go one level deep, so it can't be a reply itself |
| `name` | 1 to 64 characters on one line, with no spaces at either end. It doesn't have to be unique |
| `body` | 1 to 2000 characters. No control characters except line breaks and tabs |
| `created_at` | Seconds since the Unix epoch |

The host answers with the comment as it's listed. If the same comment was already posted, it answers `409`.

### Reading
`GET` the comments URL for a list:

```json
[
  {
    "id": "nTJogiC9QCX5",
    "video": "a1B2c3",
    "parent": null,
    "author": "b94dca07b51343dad7e861854fde06cd037abb5699a0f6e655135a4b256e7aa8",
    "name": "Alice",
    "signed_name": "Alice",
    "body": "Great video",
    "created_at": 1797010352,
    "audience": "videos.example",
    "public_key": "-----BEGIN PUBLIC KEY-----\n…",
    "signature": "…",
    "rating": { "likes": 3, "dislikes": 0, "mine": null }
  }
]
```

- The newest comes first, and each is followed straight away by its replies, oldest first.
- A host MAY limit how many it lists. `srv-daemon` lists the newest 500, with their replies.
- `author` is the account's fingerprint.
- `name` is the name the author has used most recently on this host. `signed_name` is the one this comment was signed with.
- `rating` is the comment's own likes and dislikes, as [below](#ratings).

**To check a comment,** see that `author` is the fingerprint of `public_key`, put together the signed text using `signed_name`, and check `signature` against it. Hosts MUST keep and return everything that takes.

### Deleting
`DELETE {base}/api/v1/comments/{id}`, logged in as its author, the feed's owner or an admin. The host answers `204`, and deletes any replies as well.

## Ratings
An account can like or dislike a video, or a comment. It has one rating of each thing, and a new one replaces it.

`PUT` to the ratings URL for a video, or to `{base}/api/v1/comments/{id}/rating` for a comment:

```json
{
  "public_key": "-----BEGIN PUBLIC KEY-----\n…",
  "audience": "videos.example",
  "vote": "like",
  "rated_at_ms": 1797010880583,
  "signature": "…"
}
```

`vote` is `like`, `dislike`, or `null` to take a rating back. `rated_at_ms` is in **milliseconds**.

What's signed for a video is:

```text
srv-rating-v1
{audience}
{the video's guid}
{rated_at_ms}
{like, dislike or none}
```

For a comment, the first line is `srv-comment-rating-v1` and the third is the comment's id, so that a rating of one can't be used as a rating of the other.

Hosts MUST only accept a rating that's newer than the one they have from that account, even if that was taken back, and answer `409` otherwise. This stops an old one being sent again.

The answer, which is also what `GET` gives, is:

```json
{ "likes": 12, "dislikes": 1, "mine": "like" }
```

`mine` is the rating of whoever's logged in, and `null` without a login.

## Views
`GET` the views URL to read the count, and `POST` to it, with no body, to add one. Both answer with the count:

```json
{ "views": 42 }
```

Neither needs a login, so counts are a rough idea and can't be proven. Clients SHOULD count a view once each time someone starts watching a video.

## Blocking
Hosts SHOULD let a feed's owner stop an account from commenting and rating. They SHOULD also leave out what a blocked account already posted, along with any replies to it, and not count its ratings.
