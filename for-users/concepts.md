# How srv works

There's no srv website that everything lives on. Each creator publishes from a place of their own, and your app collects what you follow in one place. It's how podcasts work, for video.

srv is the format that makes this possible, not one particular app. Any app that reads it can follow any creator who uses it. These few ideas are all you need.

## Feeds
A **feed** is a creator's channel. It has an address like this:

```text
https://videos.example.com/feeds/cats.xml
```

Following a feed is private: it's only saved on your computer, and the creator isn't told. Feeds are standard RSS, so ordinary RSS readers can follow them too.

## Video links
A **video link** is the feed's address, then `#`, then the video's id:

```text
https://videos.example.com/feeds/cats.xml#a1B2c3
```

This is the one kind of link to a video. It's what Share copies and what the tools print, and you can paste it anywhere a feed address is accepted.

## Hosts
A **host** is whatever publishes feeds. If you only watch, you never need to run one. If you publish, you can run your own with the tools here, on your own computer or a server you rent.

Hosts don't all offer the same things. Some have no comments, for example, and your app only shows what's there.

## Accounts
An **account** is a pair of cryptographic keys stored on your computer, with no email or password. Each one has a long **fingerprint**, which is how hosts recognise you. You can watch public feeds with no account at all. See [[accounts|Accounts]].

## Modes of a feed
Each feed is one of three things:

- **Public:** anyone can watch.
- **Private:** only accounts on its list can see it at all.
- **Teaser:** anyone can see titles and thumbnails, but only accounts on the list can watch.

## Recommendations
There's no central algorithm. Suggestions come from what creators recommend: the feeds and videos they link to, and what those link to in turn. They're worked out on your computer, from the feeds you follow.
