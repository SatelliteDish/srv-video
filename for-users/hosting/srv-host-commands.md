# srv-host commands

`srv-host` runs on the same machine as the host, and works whether or not the server is running. To manage a host on another computer, use [[#Another computer's host|`srv-host remote`]], run `srv-host` there over SSH, or use the [[hosting-in-the-app|desktop app]].

Add `--help` to any command for its options.

## Server

| Command | What it does |
|---|---|
| `srv-host server start` | Starts the server in the background, and makes your account an admin |
| `srv-host server stop` | Stops it |
| `srv-host server restart` | Stops it if it's running, then starts it. Do this after changing settings |
| `srv-host server status` | Shows whether it's running. With `--quiet` it shows nothing, and exits with 3 if it isn't |
| `srv-host server install` | [[running-as-a-service|Has this system keep it running]], including after restarts |
| `srv-host server uninstall` | Stops having this system run it |
| `srv-host server log` | Shows the end of its log |

## Feeds

```bash
srv-host feed create --slug cats --title "Cat videos" --description "Mostly cats"
srv-host feed list
srv-host feed image cats ./picture.png
srv-host feed image cats --remove
srv-host feed remove cats
```

A slug is the name in the feed's address, made of lowercase letters, digits and dashes, and it can't be changed later. `feed create` also takes `--link` for your website and `--related` for a feed you recommend, which you can repeat. `feed remove` deletes all of the feed's videos too.

To change a feed, give only what should change:

```bash
srv-host feed edit cats --title "Cat videos" --description "All cats, all the time"
srv-host feed edit cats --link https://example.com --image-url https://example.com/cat.png
srv-host feed edit cats --related https://other.example/feeds/dogs.xml
srv-host feed edit cats --no-related
```

Empty text removes a description, website or image. Giving `--related` replaces the whole list, so repeat it for each feed you want to keep.

## Videos

```bash
srv-host video add --feed cats --path ./clip.mp4 --title "A clip"
srv-host video list cats
srv-host video remove <id>
```

`video add` also takes:

| Option | Meaning |
|---|---|
| `--description TEXT` | The video's description |
| `--tag TAG` | A tag. Repeatable |
| `--thumbnail FILE` | A PNG, JPEG or WebP image |
| `--reference TITLE=URL` | A link mentioned in the video. Repeatable |
| `--related LINK` | A video link to recommend. Repeatable |

`video list` shows each video's id, size, title, progress and link.

To change a published video, give only what should change. Its thumbnail and file can't be changed afterwards.

```bash
srv-host video edit <id> --title "A better title"
srv-host video edit <id> --description ""
srv-host video edit <id> --tag cats --tag funny
srv-host video edit <id> --no-tags
```

It also takes `--reference TITLE=URL`, `--no-references`, `--related LINK` and `--no-related`. Giving a repeatable option replaces that whole list.

> [!NOTE]
> The server does the converting. If it isn't running, added videos wait until it next starts.

## Access

```bash
srv-host feed access show cats
srv-host feed access mode cats private
srv-host feed access add cats allow <fingerprint> --note "Patreon"
srv-host feed access remove cats allow <fingerprint>
srv-host feed access import cats allow ./members.csv
srv-host feed access import cats allow ./members.csv --replace
srv-host feed access export cats allow ./members.json
```

See [[access|Who can see your feed]] for what these mean.

## Settings

```bash
srv-host config show
srv-host config set public_url https://videos.example.com
srv-host config set server.bind 0.0.0.0
srv-host server restart
```

See [[configuration|Host settings]] for every setting.

## Accounts and admins

```bash
srv-host account
srv-host account list
srv-host account new --name Alice
srv-host account use Alice
srv-host account rename "Alice B"
srv-host account export ./my-key.pem
srv-host account import ./my-key.pem
srv-host admin list
srv-host admin add
srv-host admin add <fingerprint>
srv-host admin remove <fingerprint>
```

See [[accounts|Accounts]] for more on these. `admin add` with no fingerprint adds your own account. Admins can see the host's status, stop it and create feeds. Feed owners can manage their own feeds without being admins.

## Another computer's host
`srv-host remote --host ADDRESS` manages a host over the internet, or one inside a website. It covers the basics, and your account has to be one of the host's admins. The address has to be exactly the host's public URL, including any path such as `/video`.

| Command | What it does |
|---|---|
| `srv-host remote --host ADDRESS status` | Shows whether the host is answering, and what your account can do there |
| `srv-host remote --host ADDRESS feeds` | Lists the feeds you can manage |
| `srv-host remote --host ADDRESS create-feed cats "Cats"` | Creates a feed |
| `srv-host remote --host ADDRESS upload cats clip.mp4 "My video"` | Uploads a video |
| `srv-host remote --host ADDRESS videos cats` | Lists a feed's videos |
