# Troubleshooting

## Watching

**A video won't play, or says it can't be played here.** The app uses GStreamer to play video, so check you've [[installing#For watching in the desktop app|installed its plugins]].

**There's no quality menu.** The host only offers one version: the video may be under 480p, or the host may not have ffmpeg. The menu may also take a moment to appear.

**Switching quality failed.** The host may be busy making that version. The current quality keeps playing, so try again shortly.

**"This feed is private" or "Members only".** You need an account on the feed's list. See [[accounts|Accounts]].

**"…has no video…".** The video has probably been removed from that feed.

**A download failed with "its link has expired".** Open the feed again and retry, as members-only links last for a few hours.

## Hosting

**A video stays "waiting to be converted".** The server does the converting, so check it's running with `srv-host server status`. It also waits if ffmpeg can't be found, which the [[srv-host-commands#Server|server's log]] mentions.

**A video says "conversion failed".** See [[video-conversion#If conversion fails|If conversion fails]].

**Videos publish straight away, with no lower qualities.** ffmpeg isn't installed where the host can find it, or conversion is turned off. See [[configuration|Host settings]].

**Nobody else can reach my host.** Check that `server.bind` isn't `127.0.0.1` and that `public_url` is an address viewers can reach, then restart the server. Your firewall or router may also need to allow the port. See [[getting-started#Letting other people watch|Letting other people watch]].

**The HTTPS certificate isn't working.** `srv-host server log` says why. Usually the domain doesn't point at this machine yet, or port 443 isn't reachable from the internet. See [[https|HTTPS]].

**"Permission denied" using port 443.** See [[https|HTTPS]] for how to allow it, which is needed again after each update.

**"This login was meant for a different host".** Sign in using the host's `public_url`, not another address that reaches it, such as `127.0.0.1` when `public_url` is your domain.

**Links point to the wrong address.** They're built from `public_url`. Fix it and restart, and links update straight away.

**The server stopped unexpectedly.** Read `srv-host server log`, or the log on the app's **Server** page.

**Settings don't seem to apply.** Restart the server. If they still don't, a `SRV_` [[configuration#Environment variables|environment variable]] may be overriding them.

**"The server isn't running" or "Can't reach the host" in the app.** Open **Server** to start it, or for a remote host, check its address under **Settings**.
