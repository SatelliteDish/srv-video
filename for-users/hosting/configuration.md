# Host settings

Change settings on the **Settings** page in the app's Hosting mode, or with `srv-host`:

```bash
srv-host config show
srv-host config set server.port 9000
srv-host server restart
```

Restart the server after changing anything. The app's Settings page doesn't have the `transcode` settings, so use `srv-host` for those.

Settings are saved in a file called `host.json`, which you can also edit by hand. On Linux that's:

```text
~/.config/srv-host/host.json
```

## Settings

| Setting | Default | Meaning |
|---|---|---|
| `public_url` | `http://127.0.0.1:8080` | The address viewers reach this host at. Every link in your feeds is built from it |
| `server.bind` | `127.0.0.1` | Where to listen. Use `0.0.0.0` to accept connections from other machines |
| `server.port` | `8080` | The port to listen on |
| `server.tls.domains` | empty | The domains to get an [[https|HTTPS]] certificate for, separated by commas |
| `server.tls.email` | empty | Where Let's Encrypt can reach you about your certificates |
| `server.tls.cert_file`, `server.tls.key_file` | empty | Your own HTTPS certificate and its key, instead of getting one |
| `server.local_port` | `8081` | With HTTPS on, the port `srv-host` and the app use, only from this machine |
| `admins` | empty | Fingerprints of admin accounts |
| `max_upload_bytes` | 10 GiB | The largest video file accepted |
| `data_dir` | see below | Where videos and the database are kept |
| `daemon_bin` | automatic | Path to `srv-daemon`, if it isn't beside `srv-host` or on your `PATH` |
| `transcode.enabled` | `true` | Whether to [[video-conversion|convert uploads and offer lower qualities]] |
| `transcode.ffmpeg_bin` | automatic | Path to `ffmpeg`, if it isn't on your `PATH` |
| `transcode.ffprobe_bin` | automatic | Path to `ffprobe`, if it isn't on your `PATH` |
| `transcode.max_concurrent_segments` | `2` | How many pieces of lower-quality video can be made at once |
| `transcode.cache_max_bytes` | 20 GiB | How much disk the lower-quality cache may use |

Sizes are in bytes, so 20 GiB is `21474836480`. For a path, setting empty text with `srv-host config set` goes back to the default. Admins are changed with [[srv-host-commands#Accounts and admins|`srv-host admin`]].

## Example

```json
{
  "public_url": "https://videos.example.com",
  "server": { "bind": "0.0.0.0", "port": 8080 },
  "transcode": { "cache_max_bytes": 5368709120 }
}
```

## Environment variables
Any setting can be overridden with a variable starting `SRV_`, using a double underscore for nested settings. These take priority over the file:

```bash
SRV_SERVER__PORT=9000 srv-host server start
```

## Where your data lives
On Linux, a host keeps its videos, database and log in `~/.local/share/srv-host/`. Back this folder up to keep your feeds. The cache inside it can safely be left out, as it remakes itself.

The server's log is also available with `srv-host server log`.
