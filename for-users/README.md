# User guide

> [!NOTE]
> This guide is for people **using** srv: watching videos or publishing your own. You don't need to know any programming. If you want to build something that works with srv, see [[spec/README|the format]]. To work on the code here, see the [[ARCHITECTURE|developer docs]].

srv is an open format for video, like the one podcasts use. Creators publish from wherever they like, and viewers follow them from any app that understands it, with no central platform, ads or tracking.

This guide is about the apps and tools that come from the same people as the format. Others can work with them too: you can follow a creator who uses something else, and people with other apps can follow you.

> [!WARNING]
> This is a first release, and it hasn't had an outside security audit. Read [[SECURITY|Security]] before exposing a host to the internet.

## Where to start

**New here?** Read [[concepts|How srv works]] first. It's short, and it explains the few words used everywhere else. Then [[installing|install the tools you need]].

| I want to… | Read |
|---|---|
| Watch videos in the desktop app | [[in-the-app|Watching in the app]] |
| Watch videos from a terminal | [[on-the-command-line|Watching from the command line]] |
| Watch or upload from my phone | [[on-your-phone|Using srv on your phone]] |
| Set up srv on my phone or another computer | [[other-devices|Moving to another device]] |
| Comment, rate or watch members-only videos | [[accounts|Accounts]] |
| Publish my own videos | [[getting-started|Start hosting]] |
| Decide where to run a host | [[choosing-a-setup|Choosing a setup]] |
| Run a host with Docker | [[docker|Running with Docker]] |
| Show my videos on my website | [[choosing-a-setup#Showing videos on a website\|Showing videos on a website]] |
| Put a host on the internet safely | [[https|HTTPS]] |
| Keep a host running after a restart | [[running-as-a-service|Keeping the server running]] |
| Move to a new version | [[upgrading|Upgrading]] |
| Run a host from the desktop app | [[hosting-in-the-app|Hosting in the app]] |
| Run a host from a terminal | [[srv-host-commands|srv-host commands]] |
| Choose who can see a feed | [[access|Who can see your feed]] |
| Understand what happens to my uploads | [[video-conversion|Video conversion and quality]] |
| Change a host's settings | [[configuration|Host settings]] |
| Fix something that isn't working | [[troubleshooting|Troubleshooting]] |

## The tools
You only need one of these to watch, and they all work with any srv feed.

| Tool | What it's for | Who needs it |
|---|---|---|
| `srv-gui` | The desktop app, for watching and hosting | Most people |
| The srv phone app | Watching, and managing a host running elsewhere | People on Android or iOS |
| `srv-watch` | Everything the app's Watching mode does, from a terminal | Viewers who prefer one |
| `srv-host` | Running a host from a terminal on the same machine, such as over SSH | Hosts |
| `srv-daemon` | The server that delivers your videos. The app and `srv-host` start it for you | Hosts |
