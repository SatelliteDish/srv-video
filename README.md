# srv

**srv is an open format for publishing video and following the people who make it.** It does for video what RSS already does for podcasts: creators publish from wherever they like, viewers follow them with whatever app they like, and no company sits in the middle.

Anything that follows the format works with everything else that does. A host can be a server, a plugin for a site you already have, or a folder of files. A client can be an app, a website or a script. They don't need to share any code, or know about each other.

This repository has two things in it:
- **[The format](spec/README.md)**, written so that anyone can implement it in any language.
- **The first software that uses it**: apps for watching, servers for publishing, and packages for adding either to a site. It's a complete set, so you can use srv today, but it's only one implementation.

***Warning***: The format is in early stages, and this is the first release of the software. Nothing has had an outside security audit. See [Security](SECURITY.md) before exposing a host to the internet.

## Where to go

| I want to… | Start with |
|---|---|
| Watch videos, or publish my own | [The user guide](for-users/README.md). It needs no programming knowledge |
| Build something that works with srv | [The format](spec/README.md) |
| Add video to my site or app | [The packages](#packages) |
| Check that my host follows the format | [The conformance suite](conformance/README.md) |
| Work on the code here | [Architecture](ARCHITECTURE.md), then [Contributing](CONTRIBUTING.md) |

To browse all of the docs as a site, run `cargox dokt serve` in this repo.

## How it works
- **A creator publishes a feed.** It's an ordinary RSS feed, with a few extra elements that say where to play each video. Any RSS reader can follow it and tell you about new videos.
- **Viewers follow feeds.** Each can be on a different host, and the client brings them all together. Who you follow stays on your device, and creators aren't told.
- **Every video has one link:** its feed's address, then its id, such as `https://videos.example/feeds/cats.xml#a1B2c3`. It opens in any client.
- **An account is a keypair** that you keep. There's nobody to sign up with, and no email, phone number or name to give. You don't need one to watch. No blockchain is involved.
- **Comments and ratings go to the creator's host,** signed with your key, so anyone can check who wrote them.
- **Creators decide who can watch.** A feed can be public, or only for accounts on its list. How people get on that list is up to the creator: Patreon, a one-time payment, or just asking. That makes it simple to charge for videos, in any way you want.
- **Recommendations come from people.** Creators link to feeds and videos they think you'd like, and your client follows those links outward from what you already watch.

Only the feed and its videos are required. Accounts, comments and managing a host from an app are [separate layers](spec/README.md#layers), which a host can leave out. This is [a complete host](spec/Feeds.md#the-smallest-host): one XML file and one video, on any web server.

## Philosophy
The goal of this project is not just to create a simple server and client framework to allow for creators to host their own videos. My goal is to define a spec for online web content streaming that can be implemented by any server and client. Unless you are a massive organization, you can't just design a spec and have people use it, and even if I tried I lack the skill to do so. Instead this will be done by giving the tools to actually use it, and hope it gains enough popularity that somebody else decides to create their own projects using it. We already have this for podcasts over RSS, and there's no reason it can't work over video too. The format is defined in [`spec/`](spec/README.md), in a way that doesn't depend on any language. Rust projects can use the `srv-core` crate to get a head-start on interacting with it.

YouTube has a monopoly on online, independent, long-form video content. Other solutions exist, but most suffer from the same issue as YouTube, they're entirely centralized.
- For creators this means little security, they are completely subject to the whims of YouTube and its algorithm because there is nowhere else to go.
- Viewers are stuck using a Google service that tracks your every click and has gone so far to prevent adblock that they are willing to risk ruining the experience of those who don't use it. All this while ads get more and more intrusive, the ads get longer, become unskippable, and then multiply and you have no choice except to just not watch the thing you wanted to see.
- Centralization is even a problem for the host themselves, it's no secret that Twitch is not profitable and YouTube is not making as much as one might expect with its monopoly and business practices. Their scale is their problem, handling that much video data at real-time speeds is incredibly expensive. This is why another centralized solution will only fail, it can never out-compete Google there.

There have been other solutions to this problem using technology like P2P, but I think these fail because the peer relationship between all users doesn't match with the actual way these platforms are used. The model srv uses directly mirrors the way it's used, as an observer pattern. Creators create their content and keep full control of it, and users can subscribe to the feed of many independent creators and view it all in one aggregated place. As long as all the creators are serving their video using one consistent API, the client does not care which server it subscribes to, and any client that can interact with the API can work as a client and subscribe to any creator. This completely solves all the aforementioned problems.
- For creators this will provide an additional place to host video and monetize that content that is fully self-controlled. You won't be affected by algorithms, censors forcing you to be "ad-friendly", or YouTube never defending your legal right to host content that is fair use (that defense will fall on you). If this gained popularity as a spec it would even benefit those creators not using it, as simply having an alternative would give creators significantly more power over YouTube.
- For users it gives unparalleled privacy. There are no ads that aren't in the video from the creator, there is no personal data collection, you never even give personal data to collect. Your account is only a keypair, so it's free for anyone - no email, phone number, or name required.
- Hosting becomes feasibly profitable without serious exploitation if you just reduce the scale. By taking away the monolith, not only does hosting become more affordable but you can even provide features that would not be available at the scale of YouTube

This does fundamentally change the cost structure, and shifts the burden onto the creator who is now the host. This is why monetization features need to be built in from the start, but there should also be strategies to reduce that burden as much as possible. This is where some form of centralized hosting could come in. This spec fully allows for a wordpress plugin to manage this, or for some hosting provider to offer this as a subscription to the creator. As long as it communicates over the same API the client won't care. This is also where the stateless backend comes in. It allows srv to run [through a stateless function](packages/cdk/README.md), using a cloud database and cloud storage. This means that the cost to the creator would scale directly with the usage, if they didn't have much traffic or store much video the bill could be as low as a couple dollars a month. If you got popular you'd only be paying for the functions that actually stream the video to your viewers.

The trade-off for that cost is that the creator also gets unparalleled control over their content and their monetization. This will allow the creator to recoup the costs by finding the right monetization scheme that works for them. Maybe they have a hard subscription based paywall using something like Patreon, Paypal, Stripe, or even a blockchain integration. You could implement your own advertisements, naturally in the video or injected before the content if you wanted. You could even forgo any strategy beyond merch sales. It's entirely the creator's choice, but if the viewer does not like it they can go to another channel with a different strategy, unlike with YouTube. This also gives the content creator more control over which advertisements show, so you could prevent companies you don't endorse from non-consensually using you to try and sell to your fans.

This is the main goal of this project, simply to provide an alternative, or to show that one can exist. Without any real choice both the creator and consumer lose all power to the only host available, and right now the alternative is to abstain. Instead of a different monolith who promises they won't do the same, we need to give people the option to do it themselves and take full ownership. As the data harvesting and advertising get more ever-present and insidious in every aspect of our lives, there needs to be an option for those who do not consent to being used that way, especially when the terms can change without your knowledge. By creating a completely free and open-source alternative I hope to ensure there is always another option.

## The software here
This is a full set of tools for both sides. The clients follow hosts through nothing but the format, so they work with anyone's, not only the ones here. There are no ads or tracking in any of it.

### For watching and publishing
Downloads for Linux, macOS and Windows are on the [releases page](https://github.com/SatelliteDish/srv-video/releases), and there's a Docker image. See [Installing](for-users/installing.md).

- `srv-gui` is the desktop app, for watching and hosting. It's not a web app, so it doesn't come with another copy of Chrome, and runs well on modest machines. It requires [GStreamer](https://gstreamer.freedesktop.org/download/) to be installed. Most Linux users will likely have it already.
- `srv-mobile` is the phone app, for watching and for managing a host somewhere else.
- `srv-watch` is a command line client for following feeds and watching videos in your own player.
- `srv-host` is a command line tool for creating and managing feeds, and running the server.
- `srv-daemon` is the server itself, which `srv-gui` and `srv-host` start for you.

The command line tools are also on npm, as `@srv-video/cli`, and crates.io.

To run a host, [choose a setup](for-users/choosing-a-setup.md): on your own machine, in Docker, on AWS, or inside a site you already have. Hosts should also install [ffmpeg](https://ffmpeg.org), unless they use Docker or AWS. With it, videos are [converted](for-users/hosting/video-conversion.md) to play nearly everywhere, and offered in lower qualities. Without it they're published exactly as uploaded.

### Packages

| I have… | Use |
|---|---|
| A website that should show srv videos, from any host | [`@srv-video/react`](packages/react/README.md), or a plain `<video>` |
| An Express or Next.js app to put a host in | [`@srv-video/node`](packages/node/README.md) |
| An Axum app | [`srv-server`](server/README.md) |
| An Actix Web app | [`srv-actix`](packages/actix/README.md) |
| An AWS account | [`@srv-video/cdk`](packages/cdk/README.md) |
| A Rust program that should read feeds or use the API | [`srv-core`](core/README.md) |

### What's in each folder

| Folder | What's in it |
|---|---|
| [`spec/`](spec/README.md) | The format |
| [`conformance/`](conformance/README.md) | Checks that a host follows it |
| [`apps/`](apps) | Programs people run: the desktop app, phone app, command line tools and server |
| [`packages/`](packages) | What goes in other people's projects, from npm or crates.io |
| [`core/`](core), [`server/`](server) | What all of those are built on |
| [`examples/`](examples) | Sites to start from |
| [`for-users/`](for-users) | The user guide |
| [`website/`](website/README.md) | [srv-video.org](https://srv-video.org), which shows the format and the user guide |

### Planned
- **A longer buffer.** A paused video could download all the way to the end, so that it plays without interruptions even from a slow host. Until then, videos can be downloaded to watch offline.
- **More feed formats.** RSS is the only one for now.
