# Using srv on your phone

The srv app for Android and iOS watches videos and manages hosts, like the [[in-the-app|desktop app]]. Your phone never hosts videos itself: to publish, you connect it to a host running elsewhere.

The menu button at the top left opens the menu, or swipe in from the left edge. The button at the top right switches between **Watching** and **Hosting**.

## Watching
Paste a feed address or a [[concepts#Video links|video link]] into the box at the top. You can leave off `https://`, but a host without HTTPS needs `http://` typed out.

Press **Follow** on a feed to add it to **Following** in the menu. The home page and **Explore** then make suggestions, as they do [[concepts#Recommendations|on desktop]].

### Player controls

| Control | What it does |
|---|---|
| Tap the video | Play or pause |
| Progress bar | Drag to skip |
| Speaker icon | Mute or unmute. Use your phone's buttons for volume |
| Sliders icon | Picks a quality |
| Download icon | Saves the video to this phone. Tap the percentage to cancel |
| Fullscreen icon | Fills the screen, and turns it sideways for wide videos |

**Downloads** in the menu lists what you've saved, and plays it with no connection. Closing the app stops anything still downloading.

Some video formats don't play on iPhones. If a host doesn't convert its uploads, you may see a message saying so.

## Accounts
Tap the account at the bottom of the menu to make one. If you already use srv on a computer, choose **Get from another device** to bring over your accounts and the feeds you follow. See [[other-devices|Moving to another device]] and [[accounts|Accounts]].

> [!WARNING]
> Removing an account from your phone deletes its key. Export it first if you might want it again.

## Hosting
Choose **Hosting**, open **Connection** and enter your host's address. Use the address in its [[configuration|`public_url` setting]], or signing in will fail. From there, the menu has the same pages as the desktop app: **Videos**, **New video**, **Feed**, **Access** and **Server**. A host is started, stopped and configured on the machine it runs on.

If the address starts with `http://`:
- **On your local network**, the app warns you once, since anyone else on that network could read your sign-in.
- **On the public internet**, it refuses to sign in. [[getting-started|Put the host behind HTTPS]].

### Uploading
Choose a video from your gallery or files, fill in the details and press **Publish**. Thumbnails can also be added or changed later, by editing the video.

Keep the app open until it finishes. If you lose your connection it keeps trying, and if it has to stop, **Carry on uploading** picks up from where it got to rather than starting again. Closing the app does lose your place. On iPhones, an upload also needs free space about the size of the video while it's being prepared.
