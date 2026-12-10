# Hosting in the app

Switch to **Hosting** with the button at the top left. You need an [[accounts|account]]. Hosting keeps running while you switch back to watch something, including uploads.

The sidebar's **Posting to** shows which feed the pages below apply to.

## Server
Start, stop and restart the server, and read its log. After changing settings, a message reminds you to restart.

## New video
Choose a file (MP4, MOV, WebM or MKV), then add a title and optionally:

- a description and comma-separated tags
- a thumbnail (PNG, JPEG or WebP, up to 4 MiB)
- **References**, for links such as sponsors, sources and credits
- **Related videos**, which viewers are shown first in Up next. Paste their video links here.

Press **Publish**. You can move to other pages while it uploads.

## Videos
Lists the selected feed's videos and shows any that are still converting or failed. From here you can edit or delete a video, or copy its link with **Copy srv link**.

## Feed
Change the title, description, website and image, and list **Related feeds** you recommend. This page also shows the address viewers follow, with a **Copy** button. A feed's slug, the name in its address, can't be changed after creating it.

**Delete feed** removes the feed and all of its videos.

## Access
Choose who can see the feed and manage its lists. See [[access|Who can see your feed]].

## Settings
Choose **This computer** or **A remote host**. For this computer's host you can edit the [[configuration|settings]], including the public address, port, upload limit and data folder, and add admins.

### Managing a remote host
Everything except starting and stopping the server works the same on a remote host. This is the one thing only the app can do: `srv-host` has to run on the host's own machine. Enter its address under **A remote host**. Your account must own a feed there, or be one of its admins. To become an admin, run this on the remote machine with your fingerprint:

```bash
srv-host admin add <fingerprint>
```
