# HTTPS

Anyone who can see traffic to a plain HTTP host can read sign-ins and video, so a host on the internet needs HTTPS. srv can get its own certificate, use one you give it, or sit behind a web server you already run.

## Getting a certificate automatically
srv gets a free certificate from [Let's Encrypt](https://letsencrypt.org) and renews it by itself. You need a domain pointing at this machine, with port 443 reachable from the internet.

```bash
srv-host config set server.tls.domains videos.example.com
srv-host config set server.tls.email you@example.com
srv-host config set public_url https://videos.example.com
srv-host config set server.bind 0.0.0.0
srv-host config set server.port 443
srv-host server restart
```

Using a port under 1024 needs permission on Linux. If the server can't start, run this once, and again after each update:

```bash
sudo setcap cap_net_bind_service=+ep "$(command -v srv-daemon)"
```

The first certificate takes a few seconds. If it doesn't work, `srv-host server log` says why.

> [!NOTE]
> Let's Encrypt checks you control the domain by connecting on port 443, so forwarding another port to it is fine, but blocking it isn't.

## Using your own certificate

```bash
srv-host config set server.tls.cert_file /etc/srv/fullchain.pem
srv-host config set server.tls.key_file /etc/srv/privkey.pem
srv-host config set public_url https://videos.example.com
srv-host server restart
```

Restart the server when you replace the certificate, as it's read when the server starts.

## Behind another web server
If you already run Caddy or nginx, have it pass traffic to srv, and leave srv on plain HTTP on `127.0.0.1`. Set `public_url` to the address people use.

## Turning it off
Clear whichever settings you set, then restart:

```bash
srv-host config set server.tls.domains ""
srv-host config set server.tls.email ""
```

## The local port
With HTTPS on, `srv-host` and the app reach the server on a second port, `8081` unless you change `server.local_port`. It uses plain HTTP, and only accepts connections from the same machine.
