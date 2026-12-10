# Start hosting

This takes you from nothing to a published video. First [[installing|install srv and ffmpeg]].

## In the desktop app
1. Start `srv-gui` and create an account from the panel at the bottom of the sidebar.
2. Press the button at the top left to switch to **Hosting**.
3. Open **Server** and press **Start**. This also makes your account an admin of this host.
4. Choose **New feed**, fill it in and press **Create feed**.
5. Open **New video**, choose a file, give it a title and press **Publish**.

The video appears in your feed once it has been [[video-conversion|converted]], which can take a while for long videos. **Videos** shows its progress.

The [[hosting-in-the-app|app guide]] explains every page.

## From the command line

```bash
srv-host server start
srv-host feed create --slug cats --title "Cat videos"
srv-host video add --feed cats --path ./my-video.mp4 --title "My first video"
```

`srv-host video add` prints the video's link. Use `srv-host video list cats` to see its progress. The full list is in [[srv-host-commands|srv-host commands]].

## Check it works
Paste your feed's address into the app's Watching mode. By default it's:

```text
http://127.0.0.1:8080/feeds/cats.xml
```

## Letting other people watch
By default a host can only be reached from its own computer, so you need to change two settings: where the server listens, and the address it gives viewers.

```json
{
  "public_url": "http://192.168.1.20:8080",
  "server": { "bind": "0.0.0.0", "port": 8080 }
}
```

See [[configuration|Host settings]] for where this goes, then restart the server.

> [!WARNING]
> Plain HTTP lets others on the network read sign-ins, so set up [[https|HTTPS]] for any host people reach over the internet.

To keep it running after a restart, see [[running-as-a-service|Keeping the server running]].
