# Running with Docker

The image has everything a host needs, including ffmpeg, and keeps your data in one volume.

## With a domain
Point your domain at this machine, make sure port 443 is reachable from the internet, then download [`compose.yaml`](https://github.com/SatelliteDish/srv-video/blob/main/packaging/docker/compose.yaml) and run:

```bash
SRV_DOMAIN=videos.example.com SRV_EMAIL=you@example.com docker compose up -d
```

This gets an [[https|HTTPS certificate]] by itself. Keep those two values in a file called `.env` beside `compose.yaml`, so you don't need to type them again.

Then make your account an admin. Find your fingerprint in the account panel at the bottom of the app's sidebar, or with `srv-host account` on your own computer, and run:

```bash
docker compose exec srv srv-host admin add YOUR_FINGERPRINT
docker compose restart srv
```

You can now connect from the app or your phone at `https://videos.example.com`.

## To try it on your own computer

```bash
docker run -d --name srv -p 127.0.0.1:8080:8080 -v srv-data:/data \
  -e SRV_PUBLIC_URL=http://127.0.0.1:8080 ghcr.io/satellitedish/srv:latest
```

## Changing settings
Run `srv-host` inside the container, then restart it. Settings given in the environment, as in `compose.yaml`, win over these:

```bash
docker compose exec srv srv-host config set max_upload_bytes 53687091200
docker compose restart srv
```

## Updating and backing up
See [[upgrading|Upgrading]]. Everything worth keeping is in the `srv-data` volume.
