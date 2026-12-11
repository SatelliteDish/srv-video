# Releasing

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

How to get srv live, and how to release each version after that.

## What goes where

| Where | What | How it gets there |
|---|---|---|
| [GitHub releases](https://github.com/SatelliteDish/srv-video/releases) | Downloads for each kind of computer | Pushing a tag makes a draft, and you publish it |
| GitHub's container registry | `ghcr.io/satellitedish/srv`, the Docker image, and `srv-aws`, which `@srv-video/cdk` uses | Pushing a tag, straight away |
| [npm](https://www.npmjs.com) | `@srv-video/cli`, `node`, `react` and `cdk`, and 12 more with the programs for each kind of computer | `packaging/publish.sh` |
| [crates.io](https://crates.io) | `srv-core`, `srv-server`, `srv-actix`, `srv-cli`, `srv-host`, `srv-daemon` and `srv-watch` | `packaging/publish.sh` |
| [srv-video.org](https://srv-video.org) | The website, the example videos, and the server for [moving to another device](for-users/other-devices.md) | `pnpm cdk deploy` in [`website/`](website/README.md#putting-it-on-aws) |

Everything except the website has the same version. `packaging/version.py` says what it is, and `packaging/version.py 0.2.0` sets it everywhere.

**What can't be undone:** a version on crates.io or npm is there for good, and its number can't be used again. Everything else can be deleted and done over.

# The first release

## 1. Set up accounts
Once, and in any order.

- **npm:** [make an account](https://www.npmjs.com/signup) if you need one, and turn on two-factor authentication. Then [create an organization](https://www.npmjs.com/org/create) called `srv-video`, on the free plan for public packages. The packages all start with that name, so nothing works without it.
- **crates.io:** log in [with GitHub](https://crates.io/login), and confirm your email address in your account settings, as you can't publish before that.
- **GitHub:** in the repository's Settings, under Advanced Security, enable **Private vulnerability reporting**. [SECURITY.md](SECURITY.md) tells people to use it.

All the names were free on 2026-12-11. Check with `npm view @srv-video/cli` and `cargo search srv-core`.

## 2. Settle what can't change
Once people are using srv, these are hard to change or impossible:

- **The database.** Migrations can no longer be edited. Change the part of [CONTRIBUTING.md](CONTRIBUTING.md#conventions) that says it's still fine to.
- **The feed format and the API.** Other people's hosts and clients have to agree with yours. New optional parts are fine.
- **Names** of packages, programs and settings.
- **`https://srv-video.org/ns/1.0`.** It's in every feed, and it's what makes one a srv feed. Keep the domain renewed: whoever has it decides what that page says.
- **`wss://transfer.srv-video.org`, and what it says.** It's built into the desktop app, the phone app and `srv-watch`, and people don't all update. A change needs the old one left running.
- **`srv://` links,** which the phone app opens, and the phone app's id, `org.srvvideo.mobile`.

## 3. Rehearse
Everything from here is run from the top of this repository. This does everything a release does, except for publishing packages. GitHub's workflows can't be tried any other way, and this one has never been run in full, so expect to find something.

```bash
git switch -c rehearsal main
packaging/version.py 0.1.0-rc.1
git commit -am "Rehearse 0.1.0"
git tag v0.1.0-rc.1
git push origin v0.1.0-rc.1
gh run watch        # choose the one called Release. It takes a while
```

A `-` in the version is what makes it a rehearsal: the image called `latest` isn't touched, and the release is marked as a pre-release.

When it's done, check each part:

1. **The draft** is on the [releases page](https://github.com/SatelliteDish/srv-video/releases), which only you can see. It has 5 archives starting with `srv-0.1.0-rc.1`, 16 files ending in `.tgz`, `SHA256SUMS` and `package-manifests.tar.gz`. It should have `srv-desktop-…` too, but is made without it if that didn't build.
2. **A download works.** On Linux, with nothing of yours touched:
   ```bash
   gh release download v0.1.0-rc.1 --dir /tmp/rc
   tar xzf /tmp/rc/srv-0.1.0-rc.1-x86_64-unknown-linux-musl.tar.gz -C /tmp/rc
   packaging/smoke-test.sh /tmp/rc/srv-0.1.0-rc.1-x86_64-unknown-linux-musl
   ```
   On Mac and Windows, programs from the internet that aren't signed get a warning. srv's aren't, so see what people will see.
3. **The npm packages work**, and publishing them would:
   ```bash
   packaging/test-npm.sh /tmp/rc
   packaging/publish.sh npm /tmp/rc
   ```
   The last one only says what it would do. It should list 16.
4. **The images are public.** GitHub can make new ones private. Open [your packages](https://github.com/SatelliteDish?tab=packages), and for both `srv` and `srv-aws`: Package settings, then Change visibility, then Public. That can't be reversed. Then check, without being logged in:
   ```bash
   docker logout ghcr.io
   docker pull ghcr.io/satellitedish/srv:0.1.0-rc.1
   docker pull ghcr.io/satellitedish/srv-aws:0.1.0-rc.1
   ```
5. **The crates would publish:** `packaging/publish.sh crates` compiles each from exactly what would be uploaded.

Then clear it away:

```bash
gh release delete v0.1.0-rc.1 --cleanup-tag --yes
git tag -d v0.1.0-rc.1
git switch main && git branch -D rehearsal
```

The images can stay, or be deleted from their package pages. If something needed fixing, fix it on `main` and rehearse again as `rc.2`.

## 4. Get ready
On `main`, in one commit:

1. `packaging/version.py 0.1.0`, if it isn't that already.
2. In [CHANGELOG.md](CHANGELOG.md), change the heading `Unreleased: 0.1.0` to `0.1.0 (the date)`. That section is the release's notes, and the release stops if it still says unreleased.
3. Change everything that says srv isn't on npm or crates.io yet. This has to be now, as some of it's in the packages. This finds it all:
   ```bash
   git grep -nE "on npm( or crates.io)? yet|first release (is|,)|srv's first release"
   ```
4. Push, and wait for CI to pass.

## 5. Put the website up
Before the release, as the programs in it depend on this. Until `transfer.srv-video.org` is there, **Other devices** in the desktop app, `srv-watch transfer` and the phone app's scanner can't connect to anything. The docs link to the site as well.

[The website's README](website/README.md#putting-it-on-aws) has the steps. It needs an AWS account, and the domain in Route 53. It also deploys `@srv-video/cdk` for the first time, so allow time for [what that could turn up](packages/cdk/README.md#whats-only-been-tested-locally). Then, in `website/`:

```bash
pnpm check-live
```

That includes sending something from one device to another. To finish, do it for real: send your feeds from the desktop app to a phone.

Links to GitHub on the site only work once this repository is public.

## 6. Tag it

```bash
git switch main && git pull
git tag v0.1.0
git push origin v0.1.0
gh run watch
```

Check the draft as you did when rehearsing. The images are already public at this point, so the Docker instructions work from now on.

**Something wrong?** Nothing's permanent yet. Delete the draft and the tag as above, fix it, and tag again.

## 7. Publish the release
On the draft's page, edit it and choose **Publish release**. Do this before the packages, as `cargo binstall` downloads from it.

## 8. Publish the crates
This is the first step that can't be undone.

```bash
git switch --detach v0.1.0
packaging/publish.sh crates               # only checks
```

[Make a token](https://crates.io/settings/tokens/new) with the `publish-new` and `publish-update` scopes, and a day until it expires. Then:

```bash
cargo login                               # paste the token
packaging/publish.sh crates --for-real
```

**It'll stop after 5 of the 7.** crates.io lets someone add 5 new crates at once, then one every 10 minutes. The error says when to try again. Run the same command then, and it carries on from where it got to. That's only for new crates, so it won't happen next time.

When it's finished, run `cargo logout` and delete the token.

## 9. Publish the npm packages

```bash
mkdir /tmp/release
gh release download v0.1.0 --repo SatelliteDish/srv-video --pattern 'srv-video-*.tgz' --dir /tmp/release
packaging/publish.sh npm /tmp/release     # only checks
npm login
npm whoami                                # make sure it's who you expect
packaging/publish.sh npm /tmp/release --for-real
```

npm asks you to confirm in the browser. Choose not to be asked again for 5 minutes, or it asks for all 16. If it stops partway, run it again.

## 10. Check it as a stranger would
Somewhere that isn't this repo, and ideally on a computer that's never had srv:

```bash
npm install --global @srv-video/cli && srv-host --version
cargo install srv-host srv-daemon srv-watch
cargo binstall srv-watch
npm install @srv-video/react @srv-video/node @srv-video/cdk
docker run --rm --entrypoint srv-host ghcr.io/satellitedish/srv:latest --version
```

Look at each package's page on npm and crates.io, and follow a link from its README.

Then go back to `main` with `git switch main`.

# Optional extras

- **Homebrew:** make a repository called `homebrew-srv`. From the release's `package-manifests.tar.gz`, put `srv.rb` in its `Formula` folder. Then people can run `brew install satellitedish/srv/srv`.
- **winget:** copy the manifests from the same file into `manifests/s/SatelliteDish/srv/0.1.0/` in a fork of [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs), and open a pull request. Microsoft reviews each version.
- **The phone app, for Android:** with an [Expo](https://expo.dev) account, run `pnpm dlx eas-cli build --platform android --profile preview` in `apps/mobile`. That gives an APK people can install themselves, so you could attach it to the release. Keep the signing key Expo makes: updates have to be signed with the same one. Opening `srv://` links needs nothing else set up: see [its README](apps/mobile/README.md#links-to-the-app).
- **App stores:** use the `production` profile. Google Play and Apple both charge for a developer account, and both review the app. They ask what it uses the camera for: only to scan a code from your other device, and nothing is recorded or sent. They also want a privacy policy, which there isn't one of yet. It's never been built for iOS, and `apps/mobile/README.md` says what to check first.

# Every release after that

1. Set the version with `packaging/version.py`, and finish that version's section of `CHANGELOG.md`.
2. Push, and wait for CI.
3. `git tag vVERSION && git push origin vVERSION`, and check the draft.
4. Publish the draft.
5. Publish the crates and npm packages as in steps 8 and 9, or [have it done for you](#having-packages-publish-themselves).
6. Update Homebrew and winget if you use them.
7. Deploy [the website](website/README.md#putting-it-on-aws) again, so its docs are for this version.

While the version starts with `0.`, a change that breaks something goes up by 0.1, such as from 0.1.3 to 0.2.0. Cargo and npm both treat it that way. Rehearse again when the release workflow has changed.

## Having packages publish themselves
After this, publishing a release on GitHub publishes its packages too. npm and crates.io trust `.github/workflows/publish.yml` by name, so there are no tokens to keep. npm is removing the other way of automating it in January 2027.

It only works for packages that already exist, so it's for the second release on. **Set it up just before that release:** npm forgets about it if it isn't used within 2 days.

1. **crates.io:** for each of the 7 crates, open its page, then Settings, Trusted Publishing and Add. The owner is `SatelliteDish`, the repository is `srv-video` and the workflow is `publish.yml`. Leave the environment empty.
2. **npm:** this does all 16, and needs npm 11.15 or newer. Confirm the first in the browser, and choose not to be asked again for 5 minutes:
   ```bash
   for package in cdk cli node react \
     cli-{linux-x64,linux-arm64,darwin-x64,darwin-arm64,win32-x64} \
     node-{linux-x64-gnu,linux-arm64-gnu,linux-x64-musl,linux-arm64-musl,darwin-x64,darwin-arm64,win32-x64-msvc}; do
     npm trust github "@srv-video/$package" --repo SatelliteDish/srv-video --file publish.yml --allow-publish --yes
     sleep 2
   done
   ```
3. **GitHub:** turn it on with `gh variable set PUBLISH_PACKAGES --body true`.

This hasn't been tried, as it can't be before the packages exist. Watch it the first time with `gh run watch`. If it fails, steps 8 and 9 still work, and skip whatever did get published.

# When something goes wrong

| | What to do |
|---|---|
| **A broken version on crates.io** | `cargo yank srv-host@0.1.0` stops anything new from using it. Then release a fixed version |
| **A broken version on npm** | `npm deprecate @srv-video/cli@0.1.0 "Use 0.1.1"` warns whoever installs it. Then release a fixed version |
| **A broken download or image** | Release a fixed version. Don't replace the files, as `cargo binstall`, Homebrew and winget check or remember them |
| **Publishing stopped partway** | Run the same command again |
| **A secret got published** | Replace the secret first. Deleting what was published doesn't help, as it's been copied by then |

# Before telling people about it
Things nobody has tried yet, which the [changelog](CHANGELOG.md) and docs also say:

- **AWS.** `@srv-video/cdk` has never been deployed to a real account. [Its README](packages/cdk/README.md#whats-only-been-tested-locally) lists what to check, in order. Do it once with an account of your own before recommending it.
- **iOS.** The phone app has only been built for Android.
- **The website and its transfer server.** Neither has been deployed. Transfers have been tested through the same server running locally.
- **Scanning a code with a real phone.** It works on an Android emulator with a picture of one for its camera.
- **The desktop app on macOS and Windows.** There's no download for either.
- **Safari**, with `@srv-video/react`.
- **Security.** There's been no outside audit, and the README says so at the top.
