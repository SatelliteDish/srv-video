# Who can see your feed

Every feed has a mode and two lists of accounts. Change them on the **Access** page in the app, or with `srv-host feed access`.

## Modes

| | Public | Teaser | Private |
|---|---|---|---|
| See titles, descriptions and thumbnails | Anyone | Anyone | Allowed accounts |
| Watch videos and read comments | Anyone | Allowed accounts | Allowed accounts |
| Comment and rate | Accounts not blocked | Allowed accounts | Allowed accounts |

The feed's owner and the host's admins can always do everything.

## The two lists
- **Block list:** used while a feed is public. Blocked accounts can't comment or rate, and what they've already posted is hidden. You can't block watching, because anyone can watch without an account.
- **Allow list:** used while a feed is private or a teaser.

Both lists are kept when you change modes, and only the one that matches is used. Switching modes never turns your blocked accounts into members.

Changes apply right away, so removing someone stops their access immediately.

## Adding people
Ask them for their [[accounts#Your fingerprint|fingerprint]]. You can attach a note for your own reference.

## Importing and exporting
Lists can be moved in and out as files, which is handy for connecting to a membership platform: export your paying members, then import them here.

CSV has the fingerprint, then an optional note. A header line is fine:

```csv
fingerprint,note
3f2a9c…,Patreon
81bd07…,
```

JSON is a list of fingerprints, or of objects with notes:

```json
[
  "3f2a9c…",
  { "fingerprint": "81bd07…", "note": "Patreon" }
]
```

Importing adds to the list unless you ask to replace it. If any entry is invalid, nothing is imported, and the error names the problem line.

> [!NOTE]
> Access controls who your host will serve videos to. Once someone can watch a video, they can also download it and share that copy.
