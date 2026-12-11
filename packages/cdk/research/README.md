# Research for running on AWS

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

What was found out before building this, as it could have changed the design. The details and sources are in [[AwsSpike]]. It describes what was true on 2026-12-10, with paths as they were then, so recheck AWS limits and prices before relying on it.

## Cost

Estimated monthly totals for us-east-1, assuming encoding at 60 fps (veryfast) and 20 fps (medium). Those speeds are estimates, and the Fargate share scales directly with them.

| Creator | Library | Viewer traffic | veryfast | medium |
|---|---|---|---|---|
| Small: 10 videos a month | 100 GB | 500 GB | $3.83 | $6.03 |
| Tiny: 2 videos a month | 10 GB | 20 GB | $0.52 | $0.96 |

Storage and conversion drive the cost, not bandwidth, until traffic passes CloudFront's free 1 TB. Storage keeps growing with the library. Moving to R2 would save under $1 at these sizes, and lose wildcard signed URLs and the single domain.

## Aurora DSQL

It still fits, but needs more care than SQLite:

- **A transaction is limited to 3,000 rows and 10 MiB**, cascades included. Large access lists have to load in batches and switch over by flipping one row, and deleting a big feed has to happen in batches in the background.
- **Migrations need their own runner:** one DDL statement per transaction, no DML with it, `CREATE INDEX ASYNC`, and no defaults or constraints on `ADD COLUMN`. The version goes in a table.
- **`core/src/host/access.rs:190`** uses `ON CONFLICT` without a target, which Postgres rejects.
- **The driver AWS supports from Rust is SQLx.** No verified `tokio-postgres` example turned up.

Not confirmed, and needing a real cluster: `ON CONFLICT ... DO UPDATE ... WHERE`, the job-claiming `UPDATE`'s exact form, how long an idle cluster takes to wake, and real DPU per request.
