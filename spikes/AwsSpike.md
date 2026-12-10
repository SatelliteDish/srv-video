# srv AWS serverless spike: DSQL, limits, cost

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].


Researched 2026-12-10 from live AWS docs and the public AWS Price List API. No AWS resources were created. The repo was read only, to tie findings to real SQL.

Evidence labels:
- **Doc**: official AWS or vendor documentation.
- **3rd party**: a non-AWS source, which may be a real test or just a blog.
- **Derived**: my arithmetic or inference from a cited fact.
- **Couldn't confirm**: no source settled it. A DSQL test is needed where noted.

## 0. What contradicts or changes the plan

Ordered by impact.

1. **DSQL caps a transaction at 3,000 rows and 10 MiB, and cascades count against that.** This is the main design change.
   - An atomic replace of a 50,000-entry access list is impossible. It needs at least 17 transactions to insert, or at least 34 if the old rows are deleted too (Derived).
   - `ON DELETE CASCADE` on a large feed fails with `54000` once the cascade passes 3,000 rows. AWS advises against cascades where child counts are unbounded ([CREATE TABLE](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/create-table-syntax-support.md), [quotas](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/CHAP_quotas.html)).
   - The repo has 7 `ON DELETE CASCADE` foreign keys: `access.rs:29`, `video.rs:31`, and `social.rs:32,44,60,70,74`. They chain feed → videos → comments → children, so deleting one feed cascades through all of them in one transaction. `feed_store.rs:254` relies on this behaviour.
   - See 1.2 for the replacement patterns.
2. **Foreign keys and cascades are now supported and enforced (announced 2026-08-27).** Any plan assuming "no FKs, enforce in the app" is out of date. Keep FKs. Avoid `CASCADE` only on unbounded relationships ([announcement](https://aws.amazon.com/about-aws/whats-new/2026/08/aurora-dsql-foreign-key-constraints/)).
3. **The migration runner has to be rewritten, not ported.** The new rules are:
   - one DDL statement per transaction, with no DML alongside it
   - `CREATE INDEX` must be `ASYNC`
   - `ADD COLUMN` cannot carry a default or constraint
   - no `SET NOT NULL`, no `ALTER COLUMN TYPE`
   - no advisory locks
   - `PRAGMA user_version` has no equivalent, so the version must live in a table

   Details are in 1.3.
4. **One repo statement is invalid Postgres.** `srv-core/src/host/access.rs:190` uses `ON CONFLICT DO UPDATE` with no conflict target. SQLite accepts this. PostgreSQL requires a target ([PG16 INSERT](https://www.postgresql.org/docs/16/sql-insert.html)). Add the target columns during the port.
5. **API Gateway HTTP APIs have no OAC, so `execute-api` stays directly reachable.** The CloudFront OAC origin list covers MediaPackage, MediaStore, Function URLs, Web Functions, S3, VPC origins and S3 MRAP. API Gateway is not on it ([restrict access to origin](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/private-content-restricting-access-to-origin.html)). Clients can bypass the CloudFront domain unless the app enforces something itself. A CloudFront-injected secret header, checked in Lambda, is the usual pattern (Derived, not an AWS requirement).
6. **HLS over wildcard signed URLs needs extra work.** The signature query string does not carry over to segment URIs that are relative to the playlist ([RFC 3986 §5.2.2](https://www.rfc-editor.org/rfc/rfc3986#section-5.2.2), Derived).
   - One option is to rewrite each playlist per viewer, appending the signing parameters. An AWS blog describes this ([AWS blog, search excerpt only](https://aws.amazon.com/blogs/networking-and-content-delivery/secure-and-cost-effective-video-streaming-using-cloudfront-signed-urls/)).
   - The other is signed cookies, which travel with every request and need no rewriting (Derived from [cookie docs](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/private-content-setting-signed-cookie-custom-policy.html)).
7. **Fargate arm64 is not available in `use1-az3`.** Keep that AZ out of the task subnets ([ECS arm64](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/ecs-arm64.html)).
8. **Presigned S3 uploads break "one domain" and can expire early.** Part URLs point at the S3 host, so the bucket needs CORS with `ExposeHeaders: ETag` ([JS SDK CORS doc](https://docs.aws.amazon.com/sdk-for-javascript/v2/developer-guide/cors.html)). URLs signed with a role die when the role session ends, whatever expiry was requested ([presigned URLs](https://docs.aws.amazon.com/AmazonS3/latest/userguide/using-presigned-url.html)). Issue part URLs on demand with short lifetimes.
9. **Rust driver: the AWS-supported path is SQLx, not tokio-postgres.** I found no official or verified tokio-postgres example. The repo is on synchronous `rusqlite`, so an async driver is new work either way. See 1.6.
10. **The local skill reference is stale in two places.** `aurora-dsql.md` says "Scale to zero: instant (no resume latency)", but the lifecycle doc says the first connection to an Idle or Inactive cluster is slower, with restore time depending on cluster size ([lifecycle](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/cluster-lifecycle.md)). It also says "no stored procedures", but SQL and PL/pgSQL functions and PL/pgSQL procedures are now supported ([SQL features](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-postgresql-compatibility-supported-sql-features.md)).

**These parts of the plan held up:**
- The Function URL rejection is correct. AWS still requires `x-amz-content-sha256` on PUT/POST through OAC.
- Lambda Web Functions drop that requirement, but they run managed Node and Python runtimes only, so they don't fit Rust.
- Fargate without NAT works.
- `ecs:runTask.sync` is supported.
- The CloudFront free tier covers 1 TB, so egress is not the cost driver at these volumes.
- Lambda's maximum timeout is now 30 minutes, not 15, which helps background work. The HTTP API's 30-second limit still bounds synchronous requests.

## 1. Aurora DSQL

### 1.1 Foreign keys and cascades

Supported and enforced. All of the following are available: `NO ACTION`, `RESTRICT`, `CASCADE`, `SET NULL`, `SET DEFAULT`, `MATCH FULL/SIMPLE`, and deferrable constraints ([FK guide](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-foreign-key-constraints.md)).

- Referential integrity is checked against the transaction snapshot, then enforced by an implicit `KEY SHARE` at commit. Concurrent violations fail with `OC000`.
- Updating a non-key column on a parent does not conflict with inserting a child.
- Each DML on either table incurs extra reads, which means extra DPU. AWS advises benchmarking first.
- Inline FKs in `CREATE TABLE` work. On an existing table you must `ADD ... NOT VALID`, then run `ALTER TABLE ASYNC ... VALIDATE CONSTRAINT` ([ALTER TABLE](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/alter-table-syntax-support.md)).
- FK violations (`23503`) must not go through the `40001` retry loop ([AWS agent-plugins DSQL skill](https://raw.githubusercontent.com/awslabs/agent-plugins/main/plugins/databases-on-aws/skills/dsql/SKILL.md)).

Couldn't confirm: whether DSQL auto-indexes referencing columns. Plan to index them yourself.

### 1.2 Transaction limits

| Limit | Value | Error |
|---|---|---|
| Rows mutated per transaction | 3,000, not adjustable, regardless of secondary index count | `54000 transaction row limit exceeded` |
| Data modified per write transaction | 10 MiB, not adjustable | `54000` |
| Transaction duration | 5 minutes, not adjustable | `54000` |
| Query memory | 128 MiB base per transaction | `53200` |
| Protocol message size | 10 MiB | `08P01` |

Sources: [quotas](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/CHAP_quotas.html), [migration guide](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-postgresql-compatibility-migration-guide.md).

Discrepancy: a third-party live-cluster test reports a single `UPDATE`/`DELETE` over 9,000 rows succeeding, while a 3,001-row insert failed ([reylo PR](https://github.com/reylosql/reylo/pull/639)). The AWS doc says the limit applies to all DML. Design to the doc.

**Replacing a ~50,000 entry access list (Derived):**
1. Add a `generation` column to the list rows, and store an `active_generation` on the feed row.
2. Insert the new rows under a new generation, in batches of at most 3,000 and at most 10 MiB, each in its own transaction with retry.
3. Flip `active_generation` in one single-row transaction. Readers switch atomically.
4. Delete the old generation in batches in the background.

Notes:
- Keep `active_generation` out of any unique index so it stays a non-key column. Then the flip won't conflict with FK child inserts ([concurrency](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-concurrency-control.html)).
- Run it from an async Lambda or Step Functions, not inside the 30-second API request.
- `db.rs`, `access.rs` and `social.rs` use transactions today, so check each one against these limits.

**Deleting a feed with many videos and comments (Derived):**
1. Mark the feed `deleting` so it disappears from reads.
2. Delete children bottom-up in batches of at most 3,000 from a background job.
3. Delete the parent last.

Keep `CASCADE` only where child count is small and bounded. Nested cascades all count toward the same transaction.

### 1.3 DDL rules and the migration runner

Rules from AWS docs ([DDL](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-ddl.md), [CREATE INDEX](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/create-index-syntax-support.md), [ALTER TABLE](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/alter-table-syntax-support.md)):
- DDL cannot mix with DML in a transaction.
- A transaction holds at most one DDL statement.
- Indexes are always `CREATE [UNIQUE] INDEX ASYNC`. It returns a job id. Wait with `sys.wait_for_job` or poll `sys.jobs`, and note that finished jobs are purged after about 30 minutes ([async indexes](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-create-index-async.md)).
- A failed unique build leaves an `INVALID` index that still enforces uniqueness until you drop it.
- `ADD COLUMN` syntax allows only name, type and storage. The existing migration at `social.rs:70` (`ALTER TABLE comments ADD COLUMN parent TEXT REFERENCES ...`) must become a plain `ADD COLUMN` plus `ADD CONSTRAINT ... NOT VALID`, or move inline into `CREATE TABLE` for a fresh schema.
- `SET NOT NULL`, `ALTER COLUMN TYPE` and `ADD PRIMARY KEY` are not in the syntax. Add `UNIQUE` only via `USING INDEX`.
- `DROP COLUMN` is supported, but a table has a lifetime cap of 1,600 columns including dropped ones.
- Other sessions can see `OC001` after a schema change. Retry it.
- Limits: 1,000 tables, 24 indexes per table, 10 schemas, 1 database per cluster.

Third-party findings:
- A multi-statement simple-protocol batch runs as an implicit transaction and is refused if it holds two DDL statements ([reylo PR](https://github.com/reylosql/reylo/pull/639)). So tokio-postgres `batch_execute` won't work for a multi-DDL migration file (Derived).
- Advisory locks and `SAVEPOINT` are refused, per [reylo](https://github.com/reylosql/reylo/pull/639), [Bref](https://bref.sh/docs/environment/database-dsql) and an [AWS blog excerpt](https://aws.amazon.com/blogs/database/building-async-python-applications-with-tortoise-orm-and-amazon-aurora-dsql/). I expect sqlx's default migration locking and wrapping transaction to need disabling, but I did not test this.
- A real migration run took about 1.5 minutes for ~32 tables and 56 indexes, about 50 seconds of it waiting on index jobs ([sorah](https://blog.sorah.jp/2026/09/03/dsql-in-action)).

Runner design (Derived):
- Keep one statement per step, recording `(migration_id, step_no)` in a table in a separate transaction.
- Make steps idempotent with `IF NOT EXISTS`, since a crash can land between the DDL and the record.
- Retry on `40001`, and wait for async jobs before moving on.
- Use a conditional insert as the lock, or a single deploy-time invocation, in place of advisory locks.
- Run with the admin role and reconnect afterwards. AWS advises refreshing the connection after creating or dropping objects ([considerations](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/considerations.md)).
- Backfills use batches of at most 3,000, resumable with `WHERE new_col IS NULL` ([AWS skill](https://raw.githubusercontent.com/awslabs/agent-plugins/main/plugins/databases-on-aws/skills/dsql/SKILL.md)).

### 1.4 SQL features, checked against the srv code

| Feature | Status | Evidence | Repo impact |
|---|---|---|---|
| `UNIQUE`, secondary indexes, partial and expression indexes, `INCLUDE`, `NULLS NOT DISTINCT` | Supported | [CREATE TABLE](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/create-table-syntax-support.md), [CREATE INDEX](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/create-index-syntax-support.md) | Keys limited to 1 KiB and 8 columns |
| `INSERT ... ON CONFLICT` | Listed as supported, with no further detail | [SQL features](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-postgresql-compatibility-supported-sql-features.md) | `feed_store.rs:122`, `follow.rs:114`, `social.rs:159,165,325` |
| `ON CONFLICT DO UPDATE ... WHERE` | **Couldn't confirm for DSQL.** Valid PG16 syntax ([PG16](https://www.postgresql.org/docs/16/sql-insert.html)), but I found no DSQL doc, AWS sample or live test showing it | | `social.rs:159`, `social.rs:325` use it. **Test on a real cluster.** |
| `ON CONFLICT DO UPDATE` with no target | Invalid in PostgreSQL | [PG16](https://www.postgresql.org/docs/16/sql-insert.html) | `access.rs:190` must be fixed |
| `UPDATE ... WHERE (SELECT)` | Supported | [SQL features](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-postgresql-compatibility-supported-sql-features.md) | `video.rs:483` job claim |
| `INSERT/UPDATE/DELETE ... RETURNING` | Not in the doc's table (which says it is not exhaustive), but used in AWS's samples | [Deno sample](https://github.com/aws-samples/aurora-dsql-samples/blob/main/deno/booking-api/postgres-js/handlers.ts), [Go sample](https://github.com/aws-samples/aurora-dsql-samples/blob/main/go/pgx/src/occ_retry/example.go) | `video.rs:485`. The exact combination of subselect plus `RETURNING` wasn't confirmed. |
| JOINs | Inner, left, right, full and cross are supported, along with CTEs, window functions and set operations | [SQL features](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-postgresql-compatibility-supported-sql-features.md) | Fine |
| Triggers, extensions, full-text search, `TRUNCATE`, `SELECT FOR SHARE`, `CREATE TYPE`, arrays as column types | Not available | [migration guide](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-postgresql-compatibility-migration-guide.md), [data types](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-postgresql-compatibility-supported-data-types.md), [Bref](https://bref.sh/docs/environment/database-dsql), [reylo](https://github.com/reylosql/reylo/pull/639) | No triggers, FTS or temp tables matched my grep of `srv-core` |

**Concurrency and the retry code:**
- Isolation is fixed at Repeatable Read, and the snapshot is taken at `BEGIN` ([concurrency](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-concurrency-control.md)).
- **Retry on SQLSTATE `40001`.** The message carries `OC000` (data conflict) or `OC001` (schema conflict). Retry the whole transaction, and keep it idempotent.
- Keep side effects such as emails, S3 calls and Step Functions starts outside the retried block ([Bref](https://bref.sh/docs/environment/database-dsql)).

**Counter increments:**
- Two concurrent `UPDATE ... SET n = n + 1` on one row conflict, and the later commit fails with `OC000`.
- AWS's guidance is to avoid contention on single keys. Its [counter sample](https://github.com/aws-samples/aurora-dsql-samples/blob/main/go/pgx/src/occ_retry/example.go) uses `40001` retry.
- For hot counters such as view counts, use sharded counter rows or an append log with periodic aggregation (Derived, in line with [this AWS blog excerpt](https://aws.amazon.com/blogs/database/building-scalable-applications-on-amazon-aurora-dsql/)).
- A simple retry works for low-traffic creator feeds.

**`video.rs:483` job claim (Derived):** two workers can pick the same `pending` row. The second commit gets `40001`, so the claim is still safe, provided a retry is in place. An index on `(status, created_at, id)` avoids a scan. Under Step Functions, this polling may disappear entirely.

**Write skew (Derived):** snapshot isolation does not detect two transactions that each read and then write different rows. For check-then-write logic, use `SELECT ... FOR UPDATE` or `FOR KEY SHARE`, which are adjudicated at commit, plus a unique index.

### 1.5 Identity, TEMP tables, types and sizes

- **Sequences and identity:** now supported. `bigint` only, and `CACHE` is mandatory: exactly 1, or at least 65,536. Values are never rolled back, so gaps occur. High cache values lose strict ordering across sessions ([CREATE SEQUENCE](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/create-sequence-syntax-support.md)). AWS recommends UUIDs as the default primary key ([sequences guidance](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/sequences-identity-columns-working-with.md)). `serial` is refused with `42704` ([reylo](https://github.com/reylosql/reylo/pull/639)).
- **TEMP tables:** not available. Use CTEs, or regular tables with cleanup ([migration guide](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-postgresql-compatibility-migration-guide.md)).
- **Collation:** `C` only. Encoding is UTF-8, and the system timezone is UTC.

| Type | Column use | Indexable | Limit |
|---|---|---|---|
| `bigint` | Yes | Yes | 8 bytes |
| `text` | Yes | Yes, but keys are capped at 1 KiB | 1 MiB |
| `varchar` | Yes | Yes | 65,535 bytes |
| `bytea` | Yes | **No** | 1 MiB |
| `json` / `jsonb` | Yes | **No** | 1 MiB, measured after compression |
| Arrays | Query runtime only | n/a | n/a |

Row maximum is 2 MiB. A non-indexed column maximum is 1 MiB. PK and index keys are capped at 1 KiB combined. Tables hold 255 active columns. Sources: [data types](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/working-with-postgresql-compatibility-supported-data-types.md), [quotas](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/CHAP_quotas.html).

Older references say `JSON` is runtime-only. The current doc treats `json` and `jsonb` as miscellaneous column types.

### 1.6 Connection, TLS, Rust

| Topic | Finding | Source |
|---|---|---|
| Token lifetime | 15 minutes by default, max 604,800 s (1 week). Only used at connect, and an open connection survives token expiry. | [auth token](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/SECTION_authentication-token.md) |
| Token generation | Local SigV4 signing, no API call. Expired credentials fail at connect, not at generation. | same |
| Connection duration | 60 minutes, not adjustable, with no error code. Set a max lifetime below this (a Rails deployment uses 45 min, [sorah](https://blog.sorah.jp/2026/09/03/dsql-in-action)). | [quotas](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/CHAP_quotas.html) |
| Connection limits | 10,000 total (adjustable), 100 new per second, burst 1,000 | [quotas](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/CHAP_quotas.html) |
| TLS | Required: "will reject your connection without it". `PGSSLMODE=require` in AWS's example. Port 5432, database `postgres`. | [psql](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/accessing-psql.md), [connector](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/SECTION_program-with-dsql-connector-for-rust-sqlx.md) |
| VPC | Not required, per the local reference. Lambda needs no VPC attachment. | [Bref](https://bref.sh/docs/environment/database-dsql) |
| IPv4 hosts | Dual-stack clients can fail with `NetworkUnreachable` when an IPv4 attempt is throttled and they fall back to IPv6. Force IPv4 on IPv4-only hosts. | [considerations](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/considerations.md) |
| Admin vs role | Separate token methods. Use a custom role for the app and `admin` for migrations. | [auth token](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/SECTION_authentication-token.md) |

**Rust:**
- **`aws-sdk-dsql` exists and generates tokens.** Version 1.86.0 has an `auth_token` module ([docs.rs](https://docs.rs/aws-sdk-dsql/latest/aws_sdk_dsql/)). AWS documents `AuthTokenGenerator` with `db_connect_admin_auth_token` and `db_connect_auth_token` ([auth token](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/SECTION_authentication-token.md)).
- **Official connector: `aurora-dsql-sqlx-connector`.** It handles token refresh in pools at 80% of token lifetime, and has opt-in OCC retry with `pool` and `occ` features ([docs](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/SECTION_program-with-dsql-connector-for-rust-sqlx.md)). It uses rustls with aws-lc-rs ([README](https://raw.githubusercontent.com/awslabs/aurora-dsql-connectors/main/rust/sqlx/README.md)). Version and MSRV disagree: the AWS guide says 0.1.2 and Rust 1.80, the GitHub README says 0.2.1 and Rust 1.94. It is pre-1.0.
- **tokio-postgres: couldn't confirm.** I found no AWS doc, sample or test using it. AWS only claims general PostgreSQL driver compatibility ([connectivity tools](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/aws-sdks.md)) and lists only SQLx for Rust. The likely recipe is [`tokio-postgres-rustls`](https://github.com/serprex/tokio-postgres-rustls) plus an `aws-sdk-dsql` token as the password. Prove it in a spike before committing.
- **Toasty on Lambda** worked for CRUD with `aws-sdk-dsql` and `sslmode=require`, but failed at plain `CREATE INDEX` ([Classmethod](https://dev.classmethod.jp/articles/toasty-amazon-aurora-dsql/)). The article doesn't name the driver underneath.

**Wire-compatibility caveats:**
- Compatible with PostgreSQL 16 ([overview](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/what-is-aurora-dsql.md)).
- SQL-level `PREPARE`, cursors, `LISTEN/NOTIFY`, `pg_backend_pid`, and many `SET` parameters including `statement_timeout`, `lock_timeout` and `client_min_messages` are refused with `0A000` ([reylo](https://github.com/reylosql/reylo/pull/639)).
- Prepared statement caching at driver level exists, and `PG_PREPARED_STATEMENTS` shows a cluster-wide view ([considerations](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/considerations.md)).
- AWS's connector example comments "you must wrap writes in a transaction". An AWS Deno sample also uses a bare `DELETE`, so this is not absolute. Use explicit transactions to be safe.
- Couldn't confirm: direct SSL negotiation requirements. The relevant [AWS blog](https://aws.amazon.com/blogs/database/amazon-aurora-dsql-connections-drivers-strings-and-best-practices/) body was unreadable through my fetch tool.

### 1.7 Regions and pricing

**Regions (20):** us-east-1, us-east-2, us-west-2, ca-central-1, ca-west-1, eu-central-1, eu-west-1, eu-west-2, eu-west-3, eu-south-2, eu-north-1, ap-east-1, ap-south-1, ap-northeast-1, ap-northeast-2, ap-northeast-3, ap-southeast-1, ap-southeast-2, ap-southeast-4, sa-east-1. ap-southeast-2, ap-southeast-4 and sa-east-1 are not in the multi-Region list ([overview](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/what-is-aurora-dsql.md)).

**Pricing** ([pricing page](https://aws.amazon.com/rds/aurora/dsql/pricing/)):
- **DPU:** $8 per million. The page states this for Ohio, and its worked example applies it to N. Virginia. It shows no rate table, so the figure comes from examples and the FAQ.
- **Storage:** $0.33 per GB-month, again from worked examples.
- **Free each month:** 100,000 DPU and 1 GB of storage.
- **Benchmark:** 100K DPU was about 700,000 TPC-C transactions on a 95/5 read/write mix, or about 0.14 DPU per transaction (Derived).

### 1.8 Cold start

- No latency figure is published. "The first connection attempt to an Idle or Inactive cluster will be slower than usual", and for Inactive, "the time to restore depends on the cluster size" ([lifecycle](https://docs.aws.amazon.com/aurora-dsql/latest/userguide/cluster-lifecycle.md)).
- Backups require an Active cluster, and fail with `FailedPrecondition` on an Idle one. A tiny creator's scheduled backup needs a wake-up connection first (same source).
- An unofficial re:Post answer says cold starts need multiple weeks of zero requests ([re:Post](https://repost.aws/questions/QUZ7c2-aTiQaOKfImfxaMFfQ/does-aurora-dsql-scale-to-0)). I saw this only as a search excerpt, because the page returned 403.
- A Lambda benchmark measured first connections of about 1.0 to 1.5 s, but this is connection setup rather than idle wake-up ([Classmethod](https://dev.classmethod.jp/en/articles/aurora-dsql-python-connector-lambda-benchmark/)).

**Couldn't confirm:** a real wake-up time. Measure it, especially for tiny creators whose clusters will often be idle.

## 2. Facts for the rest of the stack

### API Gateway and Lambda

| Item | Current value | Source |
|---|---|---|
| HTTP API payload | 10 MB, not adjustable | [HTTP API quotas](https://docs.aws.amazon.com/apigateway/latest/developerguide/http-api-quotas.html) |
| HTTP API integration timeout | 30 s, not adjustable | same |
| Lambda sync payload | 6 MB request, 6 MB response | [Lambda quotas](https://docs.aws.amazon.com/lambda/latest/dg/gettingstarted-limits.html) |
| Lambda streamed response | 200 MB | same |
| Lambda max timeout | **30 minutes** (1,800 s) for standard functions | same |

- **Effective limit:** the 6 MB Lambda limit is the binding one, not API Gateway's 10 MB.
- **Base64:** HTTP APIs infer base64 encoding from `Content-Type` and set `isBase64Encoded` ([AWS blog excerpt](https://aws.amazon.com/blogs/compute/handling-binary-data-using-amazon-api-gateway-http-apis/)). Base64 adds a third, so raw binary tops out at about 4.5 MB, less the event envelope (Derived, no AWS page states this figure).
- A JSON access list of 50,000 short entries at about 64 bytes is about 3.2 MB and fits (Derived). Base64 applies if the content type is treated as binary.

### Function URL + OAC

**Yes, still required.** "Your users must compute the SHA256 of the body and include the payload hash value of the request body in the `x-amz-content-sha256` header... Lambda doesn't support unsigned payloads" ([CloudFront doc](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/private-content-restricting-access-to-lambda.html)). Rejecting Function URLs stands.

Lambda Web Functions, with `always-amz-auth` OAC, sign with `UNSIGNED-PAYLOAD`, so no client header is needed ([Web Function OAC](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/private-content-restricting-access-to-lambda-web.html)). However, they use managed runtimes (Node 24 and 26, Python 3.15 preview) ([runtimes](https://docs.aws.amazon.com/lambda/latest/dg/web-functions-runtimes.html)). They are not an option for a Rust binary unless a custom runtime appears.

### CloudFront

**Signed URL shape** ([custom policy](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/private-content-creating-signed-url-custom-policy.html)):
```
https://cdn.example/media/feed/vid/1080p/seg_0001.m4s?Policy=<b64>&Signature=<b64>&Key-Pair-Id=K2JCJ...&Hash-Algorithm=SHA256
```
- Policy JSON: one statement, with `Resource` and `Condition.DateLessThan` (required), plus optional `DateGreaterThan` and `IpAddress`.
- URL-safe base64: `+`→`-`, `=`→`_`, `/`→`~`.
- `Hash-Algorithm` defaults to SHA1 if omitted, so send `SHA256`.
- **Wildcards:** `*` matches zero or more characters, `?` matches exactly one. Matching stays within protocol, domain, path and query sections. A trailing `*` in the path also implies a wildcard query. `https://cdn.example/media/feed/vid/*` covers a whole video.
- `IpAddress` doesn't support IPv6. Don't use it on an IPv6-enabled distribution.
- CloudFront strips `Expires`, `Key-Pair-Id`, `Policy` and `Signature` before forwarding to the origin ([query strings](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/QueryStringParameters.html)). That page doesn't list `Hash-Algorithm`, so test whether it reaches the origin. Exclude query strings from the media cache key, so per-viewer URLs share cached objects (Derived).
- URL length is capped at 8,192 bytes ([quotas](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/cloudfront-limits.html)).

**Range and size** ([range GETs](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/RangeGETs.html), [quotas](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/cloudfront-limits.html)):
- Range requests are supported, and S3 honours them. Ranges are cached individually.
- Max cacheable object is 50 GB. Larger objects with caching enabled error out unless fetched as range parts under 50 GB, per the doc's 100 GB example. With caching disabled they pass through uncached.
- Max request body is 64 GB. Origin response timeout is 1 to 120 s (raisable).

**Pay-as-you-go** ([pricing](https://aws.amazon.com/cloudfront/pricing/pay-as-you-go/)):
- Free each month: 1 TB out, 10M HTTP(S) requests, 2M Function invocations.
- Above that: $0.085/GB for the next 9 TB (US/Europe), and $0.0100 per 10k HTTPS requests in the US.
- Uploading through CloudFront to an origin costs $0.020/GB. Origin fetches from AWS origins are free.

**Flat-rate plans** ([pricing](https://aws.amazon.com/cloudfront/pricing/), [docs](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/flat-rate-pricing-plan.html)), per distribution with one apex domain and no overage charges:

| Plan | $/mo | Requests | Transfer | S3 credit | Cache behaviours |
|---|---|---|---|---|---|
| Free | 0 | 1M | 100 GB | 5 GB | 5 |
| Pro | 15 | 10M | 50 TB | 50 GB | 10 |
| Business | 200 | 125M | 50 TB | 1 TB | 50 |
| Premium | 1,000 | 500M | 50 TB | 5 TB | 100 |

Conditions:
- Signed URLs and OAC are on all tiers.
- A WAF web ACL must be attached.
- **Accounts using the AWS Free Tier are not eligible.**
- Allowances are not hard limits. A first spike up to 3x has no effect, but sustained excess can degrade delivery.
- Custom origin request rules require Business or above, and the [pricing page](https://aws.amazon.com/cloudfront/pricing/) puts custom caching rules there too. So Free and Pro must use managed policies, and I couldn't confirm that the origin custom header in 0.5 is allowed on them.
- Includes Route 53 hosted zone and queries when attached, plus CloudFront access log and WAF log ingestion.
- **Couldn't confirm** whether video delivery is restricted. The plan docs state no restriction, but I did not check the AWS Service Terms. Read them before relying on 50 TB for video.

### S3

- Multipart: up to 10,000 parts, 5 MiB to 5 GiB each (no minimum on the last part), maximum object 48.8 TiB ([limits](https://docs.aws.amazon.com/AmazonS3/latest/userguide/qfacts.html)).
- Presigned `UploadPart`: an established pattern ([AWS blog excerpt](https://aws.amazon.com/blogs/compute/uploading-large-objects-to-amazon-s3-using-multipart-upload-and-transfer-acceleration/)). In Rust, `UploadPartFluentBuilder::presigned(PresigningConfig)` exists in aws-sdk-s3 1.165.0 ([docs.rs](https://docs.rs/aws-sdk-s3/latest/aws_sdk_s3/operation/upload_part/builders/struct.UploadPartFluentBuilder.html)).
- Maximum expiry is 7 days with the SDK, and shorter if the signing role session ends first ([presigned URLs](https://docs.aws.amazon.com/AmazonS3/latest/userguide/using-presigned-url.html)).
- Add a lifecycle rule to abort incomplete uploads (Derived). Stored parts are billed.

### Fargate

| Item | Value | Source |
|---|---|---|
| Ephemeral storage | 20 GiB default, up to 200 GiB, and the image counts against it | [storage](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/fargate-task-storage.html) |
| Per-RunTask override | Yes, `TaskOverride.ephemeralStorage`, plus cpu and memory | [TaskOverride](https://docs.aws.amazon.com/AmazonECS/latest/APIReference/API_TaskOverride.html) |
| 4 vCPU / 8 GB | Valid (4 vCPU allows 8 to 30 GB) | [task params](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/task_definition_parameters.html) |
| Public image without NAT | Yes: public subnet plus public IP gives the required internet route | [networking](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/fargate-task-networking.html) |
| ECR Public | Transfers to any AWS Region are free, 50 GB storage free | [ECR pricing](https://aws.amazon.com/ecr/pricing/) |
| arm64 | Yes on platform 1.4.0+, not in `use1-az3` | [arm64](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/ecs-arm64.html) |
| Spot | Available, including ARM64. Two-minute warning via SIGTERM and EventBridge. No on-demand fallback. | [capacity providers](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/fargate-capacity-providers.html), [Graviton Spot](https://aws.amazon.com/about-aws/whats-new/2024/09/amazon-ecs-graviton-based-spot-compute-fargate/) |
| Billing | Per second, 1-minute minimum, 20 GB storage included | [pricing](https://aws.amazon.com/fargate/pricing/) |

Prices for us-east-1 per hour, from the [AWS Price List](https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/AmazonECS/current/us-east-1/index.json) (published 2026-11-25) and the [Spot price file](https://dftu77xade0tc.cloudfront.net/fargate-spot-prices.json):

| | vCPU-hour | GB-hour | 4 vCPU / 8 GB per hour |
|---|---|---|---|
| ARM on-demand | $0.03238 | $0.00356 | $0.1580 |
| x86 on-demand | $0.04048 | $0.004445 | $0.1975 |
| ARM Spot (varies) | $0.010328 | $0.0011355 | $0.0504 |
| x86 Spot (varies) | $0.012912 | $0.0014178 | $0.0630 (Derived) |

- Extra ephemeral storage is $0.000111 per GB-hour.
- **Public IPv4 is $0.005 per hour**, in use or idle ([VPC pricing](https://aws.amazon.com/vpc/pricing/)). Couldn't confirm any free allowance. I assumed none.

### Step Functions

- Standard: 4,000 state transitions free per month, no expiry. Then $0.000025 per transition ([pricing](https://aws.amazon.com/step-functions/pricing/)). The price comes from the page's worked examples.
- `arn:aws:states:::ecs:runTask.sync` is still supported ([ECS integration](https://docs.aws.amazon.com/step-functions/latest/dg/connect-ecs.html)). A `Failures` entry in the response fails the task with `AmazonECS.Unknown`.
- Spot interruptions need a `Retry` policy, ideally with fallback to on-demand (Derived).

## 3. Monthly cost, us-east-1

### Assumptions

These are mine, except where marked as given in the brief.

**Encoding:**
- I could not find a published libx264 fps figure for 1080p by preset on Graviton. **These speeds are assumptions, so benchmark them.**
- 4 vCPU arm64 at 1080p30: **veryfast 60 fps (2x realtime), medium 20 fps (0.67x realtime).**
- Work per video, in 1080p equivalents by pixel count: master 1.00 + 1080p 1.00 + 720p 0.44 + 480p 0.20 = **2.64 units.**
- Plus 3 minutes per task for pull and S3 I/O.
- Per 30-minute video: **42.6 min at veryfast, 121.9 min at medium.** Cost scales linearly if the speeds are off.
- Task cost per hour: $0.158 compute + $0.00333 (50 GiB disk, 30 GiB billable) + $0.005 IPv4 = **$0.1663** on-demand ARM.
- Tiny's videos are also assumed to be 30 minutes.

**Storage and requests:**
- Library sizes are taken as given. The brief says master+720p+480p for storage but also a 1080p HLS rendition, so I treated the stated GB as the total.
- Bitrates for growth: master 8, 1080p 5, 720p 2.8, 480p 1.4 Mbps, or about 3.9 GB per video.
- 6-second segments, about 1,100 S3 PUTs per video including multipart.
- Viewer GETs: 5 Mbps average, 3.75 MB per segment, plus 20% for playlists, with worst-case 100% cache misses.
- Uploads go directly to S3 by presigned URL, so CloudFront's $0.02/GB upload fee doesn't apply.
- Source files are deleted after conversion.

**Compute and DB:**
- Lambda: arm64, 512 MB, 150 ms average, or 15,000 GB-s per 200k requests.
- DSQL: 1.5 transactions per request at 0.14 DPU each. TPC-C is only a rough proxy.
- DSQL metadata under 1 GB.

### Totals

| Line | Rate | (a) Small | (b) Tiny | In free tier? |
|---|---|---|---|---|
| CloudFront egress | 1 TB free | 500 GB: **$0** | 20 GB: **$0** | Yes |
| CloudFront requests | 10M free | ~360k: **$0** | ~16k: **$0** | Yes |
| Lambda arm64 | [1M requests + 400k GB-s free](https://aws.amazon.com/lambda/pricing/) | **$0** | **$0** | Yes (exposure without it: $0.24 / $0.01) |
| DSQL DPU | 100k free, then $8/M | ~42k: **$0** | ~2k: **$0** | Yes |
| DSQL storage | 1 GB free, then $0.33 | **$0** | **$0** | Yes |
| Step Functions | 4,000 free | ~50: **$0** | ~10: **$0** | Yes |
| SSM standard parameters | [No additional charge](https://docs.aws.amazon.com/systems-manager/latest/userguide/parameter-store-advanced-parameters.html) | **$0** | **$0** | Yes |
| CloudWatch Logs | [5 GB free](https://aws.amazon.com/cloudwatch/pricing/) | ~0.2 GB: **$0** | **$0** | Yes |
| S3 → CloudFront transfer | [Free](https://aws.amazon.com/s3/pricing/) | **$0** | **$0** | Always free |
| **S3 Standard storage** | $0.023/GB | 100 GB: **$2.30** | 10 GB: **$0.23** | Billed |
| **S3 requests** | $0.005/1k PUT, $0.0004/1k GET | 11k + 160k: **$0.12** | 2.2k + 6.4k: **$0.01** | Billed |
| **API Gateway HTTP** | [$1/M](https://aws.amazon.com/api-gateway/pricing/) | **$0.20** | **$0.01** | Billed (free tier is first 12 months only) |
| **Private ECR** | $0.10/GB | 0.3 GB: **$0.03** | **$0.03** | Billed (ECR Public: $0) |
| **Fargate, veryfast** | $0.1663/h | 7.11 h: **$1.18** | 1.42 h: **$0.24** | Billed |
| **Fargate, medium** | $0.1663/h | 20.32 h: **$3.38** | 4.06 h: **$0.68** | Billed |

S3 rates come from the [S3 Price List](https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/AmazonS3/current/us-east-1/index.json), because the S3 pricing page's table didn't render through my fetch tool.

| **Monthly total** | (a) Small | (b) Tiny |
|---|---|---|
| Veryfast, on-demand ARM | **$3.83** | **$0.52** |
| Medium, on-demand ARM | **$6.03** | **$0.96** |
| Master medium + HLS veryfast | $4.66 | $0.68 |
| Veryfast, Spot ARM (Spot price varies) | $3.07 | $0.36 |
| Medium, Spot ARM (Spot price varies) | $3.84 | $0.52 |

Optional extra: Route 53 hosted zone, [$0.50/month](https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/AmazonRoute53/current/index.json).

Mix uses medium for master and veryfast for HLS, at 72.6 min per video.

**Biggest cost driver:**
- **(a) Small:** S3 storage at veryfast (60%), Fargate at medium (56%).
- **(b) Tiny:** S3 storage and Fargate tie at veryfast ($0.23 and $0.24). Fargate leads at medium (71%).
- **Over time:** storage. Small adds about 39 GB per month (+$0.89 each month, cumulative). Tiny adds about 8 GB (+$0.18).
- **Above about 1 TB egress:** CloudFront becomes the largest line by far, unless on a flat-rate plan.

These totals assume no other workloads in the account use up the free tiers, which are shared per account. CloudFront's free allowance and Lambda's terms are as stated on their pricing pages. Lambda's page gives no end date and I couldn't find a page explicitly calling it "always free". AWS's [free tier page](https://aws.amazon.com/free/) does not name services individually.

### Egress sensitivity

Binary GB, pay-as-you-go storage excluded. CloudFront Pro is subject to the Service Terms caveat in section 2.

| Monthly egress | CloudFront pay-as-you-go | CloudFront Pro flat | R2 |
|---|---|---|---|
| 500 GB | $0 | $15 | $0 |
| 1 TB | $0 | $15 | $0 |
| ~1.17 TB | ~$15 (break-even) | $15 | $0 |
| 2 TB | $87 | $15 | $0 |
| 5 TB | $348 | $15 | $0 |
| 10 TB | $783 | $15 | $0 |

Pro also credits 50 GB of S3 ($1.15) and includes a Route 53 hosted zone when attached.

### Cloudflare R2 comparison

[R2 pricing](https://developers.cloudflare.com/r2/pricing/): $0.0185 per GB-month (existing subscriptions keep $0.015 until 2027-03-15), Class A $4.50/M, Class B $0.36/M, **$0 egress**. Free each month: 10 GB, 1M Class A, 10M Class B.

| | (a) Small | (b) Tiny |
|---|---|---|
| R2 storage | 90 GB billable: $1.67 | $0 |
| R2 operations | $0, within free | $0, within free |
| AWS egress for Fargate → R2 uploads | ~39 GB, inside [100 GB free](https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/AWSDataTransfer/current/us-east-1/index.json): $0 | $0 |
| **Replaces S3 lines of** | $2.42 | $0.24 |
| **Saves** | **$0.75/mo** | **$0.24/mo** |
| Total (veryfast / medium) | $3.08 / $5.28 | $0.28 / $0.72 |

**At these volumes R2 saves under $1 per month, because CloudFront's 1 TB free tier already covers the egress.** R2's zero egress matters above about 1.2 TB. Even then, CloudFront Pro at $15 caps the saving, if the plan's terms allow video.

**What the architecture would lose with R2:**
- **OAC and CloudFront signed URLs on media.** Putting CloudFront in front of R2 would pay CloudFront egress and defeat the purpose (Derived). Serving directly from R2 means building auth on Cloudflare.
- **Wildcard signed access.** R2 presigned URLs grant one operation on one object, with no wildcard or prefix option, and cannot be used with custom domains ([presigned URLs](https://developers.cloudflare.com/r2/api/s3/presigned-urls/)). HLS would need a Cloudflare Worker, or [WAF HMAC validation](https://developers.cloudflare.com/r2/api/s3/presigned-urls/) on a Pro plan or above.
- **The single domain.** Media would live on a Cloudflare-proxied hostname and the API on CloudFront, unless Cloudflare fronted everything (Derived).
- **Default caching of segments.** `.ts` and `.m4s` are not default-cached extensions, so a Cache Rule is required, and Free, Pro and Business plans cap cached files at 512 MB ([Cloudflare cache](https://developers.cloudflare.com/cache/concepts/default-cache-behavior/)).
- **S3 API coverage.** Multipart and `UploadPart` are implemented, but versioning, object lock, bucket policies and ACLs are not ([R2 S3 API](https://developers.cloudflare.com/r2/api/s3/api/)). The presigned doc doesn't mention `UploadPart`, so couldn't confirm that part-level presigning works.
- **Same-account simplicity.** IAM roles, in-region transfer, and native S3 events to Lambda or Step Functions would all need replacing. Fargate → R2 also leaves AWS at $0.09/GB once the shared 100 GB allowance is used up.

Video on R2 itself is allowed. Cloudflare says customers can serve video through the CDN when it is hosted on a Cloudflare service such as R2 ([Cloudflare blog](https://blog.cloudflare.com/updated-tos/)). I did not read the current Service-Specific Terms directly.

## 4. Open items to test on a real cluster

A single-Region cluster fits inside the free tier, but creating one was out of scope here.

1. `ON CONFLICT (...) DO UPDATE ... WHERE` as used in `social.rs:159` and `social.rs:325`, including what happens under concurrency.
2. `UPDATE ... WHERE id = (SELECT ... LIMIT 1) RETURNING` as in `video.rs:483`.
3. tokio-postgres + rustls + `aws-sdk-dsql` token: connect, extended-protocol queries, reconnect at 60 minutes.
4. Wake-up latency from Idle and from Inactive.
5. Real DPU per API request, compared with the 0.14 assumption.
6. libx264 speed on 4 vCPU Fargate arm64, by preset. This is the largest uncertainty in the cost numbers.
7. Read the AWS Service Terms on flat-rate plans and video before relying on them.
