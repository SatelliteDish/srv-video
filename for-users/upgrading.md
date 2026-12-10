# Upgrading

The first time a new version starts, it updates your database by itself. Going back to an older version afterwards isn't supported, so back up first.

## Back up
Stop the server and copy these:

- The data folder, which holds your videos and database. It's `data_dir` in `srv-host config show`, or the default if that's not set.
- `host.json`, your [[configuration|host's settings]].
- Your [[accounts|accounts]], if this machine has the only copy of one.

If you use Postgres or S3-compatible storage, back those up with their own tools as well.

## Upgrade

**Programs you downloaded:** replace `srv-host` and `srv-daemon` together, then run `srv-host server restart`. The app warns you if the two versions don't match. If you gave the server permission to use port 443, give it again, as a new file loses it.

**Docker:**

```bash
docker compose pull
docker compose up -d
```

**AWS:** run `deploy/aws/deploy.sh` again from the new version, with the same options.

**Inside a website:** update the package and redeploy your site. With several copies running, they can all be updated at once, as an update to the database is only applied by one of them.

## Before you upgrade
Check the [changelog](https://github.com/SatelliteDish/srv-video/blob/main/CHANGELOG.md) for anything you need to do.
