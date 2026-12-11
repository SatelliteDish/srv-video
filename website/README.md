# The srv website

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [user guide](../for-users/README.md).

[srv-video.org](https://srv-video.org): the docs, the format, some examples, and a server that passes settings between your own devices.

`https://srv-video.org/ns/1.0` is the XML namespace in every srv feed, and **the page that defines the format. That address can't ever move.**

## Working on it

You need Node 22.18 or later and [pnpm](https://pnpm.io). It's a workspace of its own, and uses two of the packages from this repository, so build those first:

```bash
pnpm install && pnpm --filter @srv-video/react --filter @srv-video/cdk build    # from the top of the repository

cd website
pnpm install
pnpm dev        # http://localhost:3000
pnpm build      # makes out/, and fails if any link is broken
pnpm preview    # shows what was built, at http://127.0.0.1:3001
pnpm test
pnpm typecheck
```

`pnpm test` skips what needs DynamoDB, unless it's given one:

```bash
docker run --rm -p 8000:8000 amazon/dynamodb-local
DYNAMODB=http://127.0.0.1:8000 pnpm test
```

### What comes from elsewhere
The docs, the format and the examples are copied from the rest of the repository before each build, by `scripts/sync.ts`. Change them where they are, not in `content/`. A new page in `for-users/` has to be added to `lib/nav.ts`, or the build stops.

pnpm copies `@srv-video/react` and `@srv-video/cdk` too. After changing one, build it and run `pnpm install --force` here.

### Seeing the videos
The examples play from `https://videos.srv-video.org`, unless `/site.json` says otherwise. To use a host on this computer, fill it with the example videos and start it:

```bash
export SRV_DATA_DIR=$PWD/srv-data SRV_PUBLIC_URL=http://127.0.0.1:18950 SRV_SERVER__PORT=18950
../examples/seed.sh
../target/debug/srv-daemon
```

Then put `{ "videos": "http://127.0.0.1:18950" }` in `public/site.json`, which isn't committed or deployed.

## What's where

| Folder | What's in it |
|---|---|
| `app/`, `components/` | The pages. Next.js makes them into plain files, and they can be read without JavaScript |
| `lib/markdown.ts` | Turns the docs into HTML. A link that leads nowhere stops the build |
| `lib/nav.ts` | The order of the docs. A new page has to be added here |
| `demo/` | Makes the embedded examples, from the examples' own files and a few stand-ins for what a server would do |
| `relay/` | The transfer server, and `client.ts`, a reference client |
| `infra/` | The CDK app |

### The transfer server
How it works is on [its page](app/transfer/protocol.md), for anyone who wants to use it. `rules.ts` is what it does, `dynamo.ts` and `lambda.ts` are how it does that on AWS, and `pnpm relay` runs it on this computer at `ws://127.0.0.1:3002`.

The other ends of it are in [`core/src/transfer`](../core/src/transfer/Transfer.md) and the phone app. All of them are tested against the same values, in `core/src/transfer/examples.json`. If those change, apps people already have stop working, so that needs a new version.

## Putting it on AWS

You need an AWS account with credentials set up, Docker, and the domain's hosted zone in Route 53.

**Do this before releasing the apps.** They have `transfer.srv-video.org` built in, so moving to another device doesn't work until it's there. See [Releasing](../RELEASING.md).

1. Copy `infra/config.example.json` to `infra/config.local.json`, and put your details in it. That file isn't committed. To try it without the domain first, take `domain` out.
2. Build the site, and set up the CDK if you haven't in this account:
   ```bash
   pnpm build
   pnpm cdk bootstrap aws://YOUR-ACCOUNT/us-east-1
   ```
3. See what it would make, then make it. The first time builds srv's programs, which takes a while:
   ```bash
   pnpm cdk diff
   pnpm cdk deploy
   ```
4. Copy the example videos there, from a host on this computer that's running as in [Seeing the videos](#seeing-the-videos). The key is for an account in `admins`:
   ```bash
   srv-host account export admin.pem
   pnpm publish-videos http://127.0.0.1:18950/feeds/patterns.xml https://videos.srv-video.org admin.pem
   rm admin.pem
   ```
5. Check all of it from outside, including a real transfer between two devices. Without the domain, give it the `Website` address that deploying printed:
   ```bash
   pnpm check-live
   ```

After changing something, `pnpm build && pnpm cdk deploy`, then `pnpm check-live`. The site isn't part of srv's releases, so it can be deployed whenever you like. It shows the docs as they are here, so deploy it after each release too.

**Keep the transfer server working for apps people already have.** They can't be updated from here. A change to what it says or takes needs a new address or version, with the old one left running.

**Choose the domain before anyone follows the example feed.** Its address is in the feed's links.

### What it costs
Nothing here has a fee for just being there, apart from the hosted zone in Route 53, at about $0.50 a month. Tests check for the things that would. The rest is by use:

- **CloudFront** is pay as you go. The first 1 TB and 10 million requests each month are free, for everything in the account together, then it's $0.085 a GB in the US and Europe. Its flat-rate plans are a separate thing that has to be chosen.
- **Keeping the videos, and converting them once,** is cents.
- **The transfer server** costs a little for each message. It's limited to 50 a second.

`budget` emails you about the whole account's bill. It's a warning, and doesn't stop anything.

### What hasn't been tested
None of this has been deployed yet. The templates are checked, the transfer server's code has been run against a copy of DynamoDB, and the site has been served locally with CloudFront's own routing code. These only show on the real thing, in the order they'd come up:

1. **The stack creating at all,** including everything [`@srv-video/cdk` says about itself](https://github.com/SatelliteDish/srv-video/blob/main/packages/cdk/README.md#whats-only-been-tested-locally).
2. **The namespace answering without a redirect, and the transfer server.** API Gateway is played by a stand-in in the tests. `pnpm check-live` checks both.
