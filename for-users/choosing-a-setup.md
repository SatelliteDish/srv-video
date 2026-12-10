# Choosing a setup

There are four ways to run a host, and they all look the same to viewers. Pick the one that matches what you already have.

| You have… | Use | Cost | You look after |
|---|---|---|---|
| A computer or server you can leave running | [[installing|The programs]], run [[running-as-a-service|as a service]] | What you already pay | Updates and backups |
| A server that runs Docker | [[docker|The Docker image]] | What you already pay | Updates and backups |
| An AWS account, and uneven or light viewing | [[deploy/aws/README|srv on AWS]] | Almost nothing when idle, then by use | Your AWS bill |
| A website you want video inside | [[#Inside an existing website|A package for your site]] | What you already pay | Your site |

**Not sure?** If you have a server, use Docker: it includes ffmpeg and gets its own HTTPS certificate. To try srv on your own computer first, start with the [[getting-started|quick start]].

## What's different between them

| | Programs or Docker | AWS | Inside a website |
|---|---|---|---|
| Video is stored | On that machine, or in S3-compatible storage | S3 | Either, depending on your hosting |
| Lower qualities are made | When first watched | All at upload | When first watched |
| Removing someone from a private feed | Applies immediately | Applies when their link expires, within hours | Applies immediately with local storage |
| Starting and stopping from the apps | Yes | No, it's always available | No, it runs with your site |

## Inside an existing website
srv can run inside a site you already have, under a path such as `/video`, instead of beside it. These guides are for developers:

- [[srv-node/README|Express or Next.js]]
- [[srv-server/README|Axum]]
- [[srv-actix/README|Actix]]

> [!NOTE]
> These packages aren't on npm or crates.io yet, so for now they're built from this repository.
