# Access control

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

`access.rs` decides who may see and interact with each feed. The modes are part of the spec: [[spec/AccountsAndAccess#Feeds for members|Feeds for members]]. What they mean for users is in [[access|Who can see your feed]].

## The model
Each feed has an `Access` mode (`Public`, `Private`, `Teaser`) and two lists of fingerprints with notes (`block`, `allow`). Both lists are kept whatever the mode, and only the one matching it applies, so switching modes can't turn a ban list into an allow list.

Handlers ask for one of three actions through `access::require`:

| Action | Covers | Public | Teaser | Private |
|---|---|---|---|---|
| `See` | Feed XML, thumbnails, pictures | Anyone | Anyone | Allowed |
| `Watch` | Video, comments, ratings, views | Anyone | Allowed | Allowed |
| `Interact` | Commenting, rating | Logged in, not blocked | Allowed | Allowed |

`is_allowed` holds the core rule: the owner and admins always pass, and anonymous viewers pass only on public feeds. Watching can't be blocked on a public feed, since anyone can watch without an account.

## Identifying the viewer
`Viewer` in `server/src/api/auth.rs` takes a bearer login or a `?access=` token, as described in [[Api#Access tokens]]. Lists are re-checked on every request, so tokens can't outlive a removal. Video in object storage is different: once the host has given out a signed link it isn't asked again, so someone removed from a list can keep using one until it expires. That's at least 6 hours, or twice the video's length if longer.

Members get a personalised feed: `render_for` adds access tokens to their URLs. `load_feed` in `core/src/watch/load.rs` uses that to tell whether a teaser was served to a member.

## Lists as files
`parse_entries` reads CSV (`fingerprint,note`, header optional) or JSON (an array of fingerprints or objects). Every entry is validated and the first bad one fails the import, naming its line or position, so a partly applied list can't happen.
