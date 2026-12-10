# Running srv on AWS

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

A host that costs almost nothing while nobody's using it, in your own AWS account.

```bash
srv-host account   # shows your fingerprint
deploy/aws/deploy.sh --profile NAME --region REGION --admin FINGERPRINT --budget-email YOU@EXAMPLE.COM
```

It needs the AWS CLI, Docker and OpenSSL, and takes a while the first time. Run it again to update. `deploy.sh destroy` removes it, but keeps your videos and database until you delete those too.

There's deliberately no default account: `--profile` is required, the script ignores `AWS_PROFILE` and any credentials in the environment, and you have to type the account number before it changes anything. The region has to have Aurora DSQL.

Then connect from the apps with the address it prints, or:

```bash
srv-host remote --host https://ADDRESS status
srv-host remote --host https://ADDRESS create-feed cats "Cats"
srv-host remote --host https://ADDRESS upload cats video.mp4 "My video"
srv-host remote --host https://ADDRESS videos cats
```

## What it makes

| Part | What it is | Why |
|---|---|---|
| CloudFront | One address for the API and video | The protocol needs the two on one origin. It also passes a secret header to the API, so nothing can go around it |
| API Gateway and Lambda | `srv-lambda`, as `api` | Costs nothing when idle. Throttled, to stop a flood becoming a bill |
| S3 | Videos, pictures, every resolution | Parts of uploads go straight here, and viewers get it through CloudFront with signed links, so the bytes never pass through Lambda |
| Aurora DSQL | The database | Costs nothing when idle, and needs no VPC |
| Step Functions and Fargate | `srv-convert`, one task per video | Conversions can take hours, longer than Lambda allows. It has no access to the database or secrets, as ffmpeg is reading what anyone with an upload made |
| Lambda | `srv-lambda`, as `results` | Hears how conversions went, and tidies up hourly |

Secrets are in Parameter Store under `/STACK/`, made by the script since CloudFormation can't make encrypted ones. Don't replace them: that signs everyone out and breaks links.

## Testing without AWS

`local-stack.py` stands in for API Gateway, the Lambda runtime, Parameter Store and Step Functions, with their event formats and size limits, around the real programs, a real Postgres and real S3-compatible storage. CI runs the conformance suite through it.

## What's only been tested locally
Nothing has run on real AWS yet. The programs have been through everything above, and the template passes `cfn-lint`, but these can only be found out by deploying. In the order they'd show up:

1. **The stack creating at all.** `cfn-lint` only checks a template's shape. Failures show in the CloudFormation console's events, and the first one is the one that matters. Permissions are the likeliest cause, and Aurora DSQL not being in the region.
2. **`/api/v1/health` answering at the address.** If not, look in the logs for `/aws/lambda/STACK-api`. This is where a problem with connecting to DSQL would show, as the function connects when it starts: the Rust driver with IAM tokens is untested against the real thing.
3. **The database being set up.** This is the first time the schema runs on DSQL. Foreign keys and `CREATE INDEX ASYNC` are the ones to watch.
4. **Creating a feed, then logging in again.** These run `ON CONFLICT`, and the `used_nonces` insert.
5. **Rating and commenting.** `ON CONFLICT ... DO UPDATE ... WHERE` has no DSQL documentation showing it working. If it's refused, that's the one query likely to need rewriting.
6. **Uploading a video.** That's the first use of presigned part URLs against real S3 and starting Step Functions. Follow it in the Step Functions console, and the conversion's logs in the group named by the stack's `ConvertLogs`.
7. **Playing it.** The first use of real CloudFront signed links. A 403 here means a signing problem, or the key group. Seek in it too.
8. **Deleting a feed.** Row-value `IN`, as used for batches of deletes, is also not shown in DSQL's documentation.
9. **How long the first request takes after being idle.** AWS doesn't publish how long DSQL takes to wake.
10. **The bill, after a week of light use**, against [[spikes/README#Cost|the estimate]].

If something fails, the error, and which of these it was, is what's needed to fix it.

## What it costs to leave it running
Storage, and a little for each request. There's no charge for being idle except what's stored, including 14 days of logs. See [[spikes/README#Cost|the estimate]]. `MonthlyBudget` is a warning by email, not a limit.

Watching video is free up to CloudFront's free 1 TB a month. Beyond that, it's the biggest cost.
