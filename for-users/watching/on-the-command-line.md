# Watching from the command line

`srv-watch` does what the desktop app's Watching mode does, from a terminal. It shares its followed feeds, downloads and accounts with the app, and never stops to ask a question, so it works in scripts. Videos open in your default video player.

Most commands take a [[concepts#Video links|video link]]. Keep it in quotes, as some shells treat `#` specially.

## Following feeds

```bash
srv-watch follow https://videos.example.com/feeds/cats.xml
srv-watch following                  # each feed gets a number, starting from 0
srv-watch following videos 0         # the feed's videos, with their links
srv-watch following remove 0
```

`follow` also accepts a video link, and follows that video's feed.

## Playing videos

```bash
srv-watch play 'https://videos.example.com/feeds/cats.xml#a1B2c3'
srv-watch following videos 0 play 2  # video 2 from that list
```

Playing counts as a view.

### Quality

```bash
srv-watch qualities 'https://videos.example.com/feeds/cats.xml#a1B2c3'
srv-watch play --quality 720p 'https://videos.example.com/feeds/cats.xml#a1B2c3'
```

The original is played unless you ask otherwise. Your default player needs to understand HLS for lower qualities, so if it doesn't, try the next section with a player like `mpv`.

### Using a particular player
`--print-url` prints the address to stream from instead of playing it. This doesn't count as a view.

```bash
mpv "$(srv-watch play --print-url 'https://videos.example.com/feeds/cats.xml#a1B2c3')"
```

## Details, ratings and comments

```bash
srv-watch info 'https://videos.example.com/feeds/cats.xml#a1B2c3'
```

This shows the description, tags, links, views and likes. Rating and commenting need an [[accounts|account]]:

```bash
LINK='https://videos.example.com/feeds/cats.xml#a1B2c3'

srv-watch rate "$LINK" like                     # or dislike, or clear
srv-watch comments list "$LINK"                 # each comment shows its id in [brackets]
srv-watch comments add "$LINK" "Great video"
srv-watch comments add "$LINK" "Agreed" --reply-to <id>
srv-watch comments rate "$LINK" <id> like
srv-watch comments delete "$LINK" <id>
```

You can delete your own comments, and feed owners can delete any on their videos.

## Downloads

```bash
srv-watch downloads add "$LINK"      # always the original quality; Ctrl-C cancels
srv-watch downloads list
srv-watch downloads play 0           # works with no internet connection
srv-watch downloads remove 0
srv-watch downloads folder           # where the files are
```

Downloads also appear in the app's **Downloads** page, and the other way around.

## Finding something to watch
Suggestions come from what the feeds you follow recommend. See [[concepts#Recommendations|how recommendations work]]. Each one shows a link you can use with the commands above.

```bash
srv-watch home                       # suggested videos
srv-watch next "$LINK"               # what to watch after this video
srv-watch explore                    # suggested feeds
srv-watch home --limit 30            # 12 is the default
```

## Members-only feeds
Private and teaser feeds work once your active account is on the feed's list. Send your fingerprint to the owner:

```bash
srv-watch account new --name Alice
srv-watch account                    # shows your fingerprint
```

See [[accounts|Accounts]] for managing them.

## Moving to another device
`srv-watch transfer send` shows a code that gives your phone or another computer the feeds you follow, and your accounts if you add `--accounts`. See [[other-devices|Moving to another device]].

## Scripting
Lists are plain text, with the link in the last column:

```bash
srv-watch following videos 0 | awk '{print $NF}'
```
