# Choosing a setup

There are four ways to run the host that comes with srv, and they all look the same to viewers. Pick the one that matches what you already have.

You don't have to use this one. Anything that follows [[spec/README|the format]] works with the same apps, even [[spec/Feeds#The smallest host|a folder of files on a web server]].

| You have… | Use | Cost | You look after |
|---|---|---|---|
| A computer or server you can leave running | [[installing|The programs]], run [[running-as-a-service|as a service]] | What you already pay | Updates and backups |
| A server that runs Docker | [[docker|The Docker image]] | What you already pay | Updates and backups |
| An AWS account, and uneven or light viewing | [[packages/cdk/README|srv on AWS]] | Almost nothing when idle, then by use. Or from about $29 a month, always running | Your AWS bill |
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

- [[packages/node/README|Express or Next.js]]
- [[server/README|Axum]]
- [[packages/actix/README|Actix]]

## Showing videos on a website
However you run your host, any website can show its public videos, even one somewhere else. Visitors watch right on the page, without a srv app. With React, [[packages/react/README|the srv components]] give you a player and a list of your videos.

Feeds that are for members can't be watched this way, as that needs the viewer's own account.

> [!NOTE]
> These packages aren't on npm or crates.io yet, so for now they're built from this repository.
