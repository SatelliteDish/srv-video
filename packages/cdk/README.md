# @srv-video/cdk

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [user guide](../../for-users/README.md).

Runs a srv host in your own AWS account, with the [AWS CDK](https://docs.aws.amazon.com/cdk/v2/guide/home.html).

```ts
import { App, Stack } from 'aws-cdk-lib';
import { SrvHostServerless } from '@srv-video/cdk';

const stack = new Stack(new App(), 'Videos');
new SrvHostServerless(stack, 'Srv', { admins: ['<your account fingerprint>'] });
```

> [!WARNING]
> **This hasn't been deployed to a real AWS account yet.** The programs have been through the whole [conformance suite](../../conformance/README.md) on stand-ins for AWS, and the templates are checked, but some things only show up on the real thing. See [What's only been tested locally](#whats-only-been-tested-locally) before relying on it.

## Which one

| | `SrvHostServerless` | `SrvHost` |
|---|---|---|
| Runs in | Lambda | Containers on ECS Fargate |
| Costs, with nobody watching | Cents a month | About $29 a month in us-east-1 |
| After being quiet for a while | The first visitor waits a moment | Always ready |
| Everything else | The same | The same |

Start with `SrvHostServerless`. To change to the other, change its name and deploy again: your videos, feeds and address stay as they are, and so do people's links.

## Starting from nothing

You need an AWS account with [credentials set up on your computer](https://docs.aws.amazon.com/cli/latest/userguide/cli-configure-quickstart.html), and Node.

1. Find your srv account's fingerprint, with `srv-host account` or on the account page in the apps.
2. Copy `examples/starter`, and put the fingerprint in `app.ts`.
3. Install everything, and set up the CDK in your account. Setting it up is once for each region:
   ```bash
   npm install @srv-video/cdk@latest
   npx cdk bootstrap
   ```
4. Deploy it. The first time takes a while, mostly waiting for CloudFront:
   ```bash
   npx cdk deploy
   ```
5. It prints an `Address`. Connect to that from the desktop or phone app as a remote host, or use it from a terminal:
   ```bash
   srv-host remote --host https://ADDRESS create-feed cats "Cats"
   srv-host remote --host https://ADDRESS upload cats video.mp4 "My video"
   ```

The region has to have Aurora DSQL, unless you bring another `database`. AWS has [a list](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/what-is-aurora-dsql.html).

**Until srv's first release,** this isn't on npm, so use the starter where it is, with Docker running. In srv's repository, run `pnpm install` and `pnpm --filter @srv-video/cdk build`, then carry on from `packages/cdk/examples/starter` with `pnpm exec cdk` for `npx cdk`. srv's programs are built on your computer, which takes a while and several gigabytes of disk the first time.

## Settings

| Prop | Default | What it does |
|---|---|---|
| `admins` | | **Needed.** Fingerprints of the accounts that can create feeds |
| `domain` | CloudFront's | `{ name, hostedZone?, certificate? }`, for an address of your own. Choose it before anyone follows a feed, as it's in every link |
| `budget` | none | `{ email, monthlyUsd }`, for a warning when the account's bill gets to 80% of that. It doesn't stop anything |
| `bucket` | a new one | Any `IBucket`. One from outside your app needs settings this can't change, and you're told what they are |
| `database` | a new Aurora DSQL cluster | `SrvDatabase.dsql(id)`, or `SrvDatabase.postgres(parameter)` for any Postgres on the internet, with its URL in an encrypted parameter |
| `vpc` | a new one | Where containers run. With a NAT gateway, they go behind it, and you pay for each video that goes through |
| `conversion` | 4 vCPU, 8 GB, 100 GB disk | `{ cpu, memoryLimitMiB, diskGiB }`, for converting each video. The disk has to fit a video several times over |
| `removalPolicy` | `RETAIN` | `DESTROY` deletes every video and the database along with the stack |
| `logRetention` | 2 weeks | |
| `code` | already built | `SrvCode.fromSource(folder)` builds it, and `SrvCode.custom(zip, image)` takes your own |

`SrvHostServerless` also has `memorySize` (512) and `throttle` (50 requests a second, and 100 at once). `SrvHost` also has `cpu` (256), `memoryLimitMiB` (512), `minTasks` (1), `maxTasks` (the same) and `cluster`.

**A domain** managed in Route 53 needs only its zone, if the stack's in us-east-1. Anywhere else, CloudFront still needs a certificate from us-east-1, so make one there and pass it as `certificate`.

Everything it makes is there to build on: `url`, `feedUrl(slug)`, `bucket`, `distribution`, `database`, `vpc`, `stateMachine`, and `handler` or `service`. For a website in the same app, give [`@srv-video/react`](../react/README.md) the `feedUrl`.

## Looking after it

- **Updating:** update the package and deploy again. `npx cdk diff` shows what would change first.
- **Don't change the names** you gave the stack and the host, `Videos` and `Srv` above. The CDK knows things by them, so it would make a new host, and leave the old one's videos behind.
- **Removing:** `npx cdk destroy`. Your videos and database are kept, and go on costing a little, until you delete them too. Their names are in the stack's outputs, so note them down first. A new host doesn't pick them up by itself: pass them as `bucket` and `database`. Everyone has to sign in again, as the secrets go with the stack.

## What it costs

Prices are from AWS's price list for us-east-1 in December 2026, before tax and free allowances.

- **`SrvHost`** is $29.09 a month however much it's used: $16.43 for the load balancer, $9.01 for one container and $3.65 for its address. Each extra container is $12.66.
- **Converting** is about 21 cents for each hour it takes, only while it does.
- **Storing and watching** are the same for both. See [the estimate](research/README.md#cost). Watching is free up to CloudFront's free 1 TB a month, and beyond that it's the biggest cost. Downloads made in a browser come straight from S3 instead, which has a smaller free allowance.

## What it makes

| Part | Why |
|---|---|
| CloudFront | One address for the API and video, as the protocol needs the two on one origin. It also passes a secret header to the host, so nothing can go around it |
| API Gateway and Lambda | `SrvHostServerless` only. Costs nothing when idle, and limited, to stop a flood becoming a bill |
| A load balancer and Fargate service | `SrvHost` only. The load balancer is inside the network, and CloudFront reaches it through a VPC origin |
| S3 | Videos, pictures and every resolution. Uploads go straight here, and viewers get it through CloudFront with signed links, so the bytes never pass through the host |
| Aurora DSQL | Costs nothing when idle, and needs no network of its own |
| Step Functions and Fargate | A container for each video to convert. It has no access to the database or secrets, as ffmpeg is reading what anyone with an upload made |
| A function that hears how conversions went | It also tidies up every hour |
| A function that makes secrets | CloudFormation can't make an RSA key or an encrypted parameter. It makes three, once, and never replaces them |

## How it's written

| File | What it does |
|---|---|
| `src/base.ts` | `SrvHostBase`, with everything the two have in common |
| `src/serverless.ts`, `src/host.ts` | What answers requests |
| `src/conversion.ts` | Converting videos |
| `src/secrets/` | Runs in Lambda, when the stack is deployed |
| `src/code.ts`, `src/database.ts` | Choices for `code` and `database` |

- **The programs are `srv-aws` and `srv-convert`.** `srv-aws` has three roles: `api` in Lambda, `server` in a container, and `results`, which hears about conversions. A published package has it inside, and the image comes from GitHub's registry, so nobody needs Docker or Rust.
- **Anything holding data has the same id in both,** which is what makes changing between them safe. Changing an id replaces what it names, so a test compares them.
- **Circles are avoided with names in Parameter Store.** CloudFront needs the host and the host needs CloudFront's address, so the host looks that up when it starts. `SrvHost`'s service waits until it's there, or ECS would give up on containers that can't start.

```bash
pnpm install
pnpm test
```

`packages/cdk/programs/local-stack.py` runs the real programs with stand-ins for Lambda, API Gateway, the load balancer, Parameter Store and Step Functions, around a real Postgres and S3-compatible storage. CI runs the conformance suite through it, both ways.

### Publishing
A version tag builds the image and packs the package, and attaches it to the draft release. Then:

1. Make the `srv-aws` package public on GitHub. A new one starts out private, and AWS can't fetch it until then.
2. Publish the package. See [RELEASING](../../RELEASING.md).

## What's only been tested locally
In the order they'd show up:

1. **The stack creating at all.** `cfn-lint` and the tests only check a template's shape. Failures show in the CloudFormation console's events, and the first one is the one that matters. Permissions are the likeliest cause, then Aurora DSQL not being in the region.
2. **The secrets being made.** If `Secrets` fails, its reason is in the event, and the log it names has more.
3. **`SrvHost` only: CloudFront reaching the load balancer** through the VPC origin, and the container starting. Its log group has `ServerLogs` in its name. Some zones don't support VPC origins.
4. **`/api/v1/health` answering at the address.** It should say to log in, with a 401, as only admins can see more. If not, look in the log group with `ApiLogs` or `ServerLogs` in its name. This is where a problem with connecting to DSQL would show: the Rust driver with IAM tokens is untested against the real thing.
5. **The database being set up.** This is the first time the schema runs on DSQL. Foreign keys and `CREATE INDEX ASYNC` are the ones to watch.
6. **Creating a feed, then logging in again.** These run `ON CONFLICT`, and the `used_nonces` insert.
7. **Rating and commenting.** `ON CONFLICT ... DO UPDATE ... WHERE` has no DSQL documentation showing it working. If it's refused, that's the one query likely to need rewriting.
8. **Uploading a video.** That's the first use of signed part links against real S3, and starting Step Functions. Follow it in the Step Functions console, and the conversion's log.
9. **Playing it.** The first use of real CloudFront signed links. A 403 here means a signing problem, or the key group. Seek in it too.
10. **Deleting a feed.** Row-value `IN`, as used for batches of deletes, isn't shown in DSQL's documentation either.
11. **How long the first request takes after being idle.** AWS doesn't publish how long DSQL takes to wake.
12. **The bill, after a week of light use.**

If something fails, the error, and which of these it was, is what's needed to fix it.
