# Keeping the server running

`srv-host server start` runs the server until the machine restarts. To have it start by itself and come back after a crash:

```bash
srv-host server install
```

This works with systemd on Linux and launchd on macOS. It isn't available on Windows yet, where you can use [[docker|Docker]] or `srv-host server start`.

| | Linux | macOS |
|---|---|---|
| Starts | When the machine does | When you log in |
| After a crash | Restarts | Restarts |
| After `srv-host server stop` | Stays stopped until the next start | The same |

`server start`, `stop`, `restart`, `status` and `log` all carry on working as usual.

Settings need to be in `host.json`, by using [[configuration|`srv-host config set`]]. The service doesn't see environment variables from your terminal, other than `PATH`, which it copies when you install so that it can find ffmpeg. Install again if ffmpeg moves.

On Linux, starting with the machine needs "lingering", which `install` turns on. If it isn't allowed to, it prints the command to run yourself.

To stop using it, which doesn't delete anything from your host:

```bash
srv-host server uninstall
```
