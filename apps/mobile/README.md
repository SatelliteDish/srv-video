# srv-mobile

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

The Android and iOS app, built with Expo and TypeScript. It's a **client only**: it watches feeds and manages remote hosts, and never serves video itself. It isn't part of the Cargo workspace, and it talks to hosts over the same HTTP API and feed format as every other client.

## Running it

You need Node and [pnpm](https://pnpm.io). There are two ways to run it:

```bash
cd apps/mobile
pnpm install

pnpm go                       # Expo Go: nothing to build, just scan the QR code
pnpm exec expo run:android    # or a development build, which needs the Android SDK or (on a Mac) Xcode
pnpm exec expo start --dev-client
```

Use a development build for anything to do with native behaviour. In Expo Go, `app.json`'s permissions and plugin settings don't apply, and it uses the slower JavaScript crypto below. `android/` and `ios/` are generated from `app.json`, so don't edit them by hand.

To reach a host from the Android emulator, set its `public_url` to `http://10.0.2.2:8080`, since logins are bound to that address. On a real phone, use the address the phone reaches it at.

## Testing

```bash
pnpm test                 # offline tests
pnpm typecheck
```

To also run `test/integration.test.ts`, which drives a real `srv-daemon`, point it at a daemon whose `public_url` is the same address and which has the key as an admin:

```bash
SRV_TEST_HOST=http://127.0.0.1:8090 SRV_TEST_ADMIN_PEM=admin.pem SRV_TEST_CLIP=clip.mp4 pnpm test
```

It's skipped without those. `SRV_TEST_CLIP` must be a real video of at least 720p, since it checks the qualities offered. Tests only cover code without React Native imports, so screens need driving on a device or emulator. The HTTP policy only applies outside dev builds, so check that in a release build.

## Layout

| Path | What's there |
|---|---|
| `app/` | Screens, as `expo-router` routes: Watch at the top level, `host/` for Host mode |
| `src/protocol/` | Feed XML, wire types, `feed#id` links and signed messages. No React Native, so tests can run it |
| `src/api/` | `ApiClient`: sessions, token refresh and the same-host rule |
| `src/crypto/` | The `Account` interface, and signing: native, or JavaScript in Expo Go |
| `src/watch/`, `src/host/` | Logic and components for each mode |
| `src/transfer/` | Getting settings from another device, see [[Transfer]]. Opened by `srv://transfer` links |
| `src/theme/` | Colour schemes and tokens |
| `src/ui/` | Shared widgets, the drawer and the top bar |

The logic in `src/protocol`, `src/api` and `src/watch` is ported from `srv-core`, so **changing the spec means changing both**. Sharing the Rust through FFI isn't worth it, as `srv-core`'s `client` feature pulls in `host`. The signing parameters in `src/crypto/account.ts` and the messages in `src/protocol/messages.ts` must match the spec exactly: [[spec/AccountsAndAccess|Accounts]] and [[spec/Interaction|Interaction]]. The integration test is what catches drift.

## Links to the app

The app opens `srv://` links, which is how a QR code on a computer sets up a phone (see [[Transfer]]). `"scheme": "srv"` in `app.json` is all this needs: nothing on a website, and no signing keys. `expo-router` takes `srv://transfer?code=…` to `app/(stack)/transfer.tsx`.

To open one on an emulator, with whatever `srv-watch transfer send` shows:

```bash
adb shell "am start -a android.intent.action.VIEW -d 'srv://transfer?code=…'"
```

To test scanning, start the emulator with `-camera-back imagefile:/path/to/code.png`. It crops the picture, so repeat the code across it.

**Links starting with `https://` would be different.** They need files on that site naming the app: `/.well-known/assetlinks.json` with the fingerprint of the key Android builds are signed with, and `/.well-known/apple-app-site-association` with the Apple team's id. They also need `intentFilters` and `associatedDomains` in `app.json`. Their advantage is opening a page when the app isn't installed. Don't use them for transfers, as that page would get the key.

## Two crypto implementations

Expo Go only includes the Expo SDK's native code, so it can't load `react-native-quick-crypto`. `src/crypto/index.ts` checks whether that native code exists, and otherwise uses `node-forge` (`jsCrypto.ts`). Only require the native one through there: importing it directly crashes Expo Go on launch.

The two must be indistinguishable to a host. `test/crypto.test.ts` checks the JavaScript one against Node's crypto, and the integration test signs with it against a real daemon.

| | Native | JavaScript, in Expo Go |
|---|---|---|
| New account | About 0.2 seconds | Anywhere from 25 seconds to over 3 minutes on an emulator. The app stays usable |
| Signature | About 6 ms | About 1 second |

These are from Expo Go's development JavaScript on an Android emulator. Random bytes come from `expo-crypto`, never forge's own generator, which has no good entropy source in React Native.

## Uploading from a phone

Tested on an Android emulator with a release build, on a 192 MB Java heap limit. Sending parts with `expo/fetch` ran out of heap and crashed the app: its buffers piled up when parts had to be retried. Parts now go through a small file on disk and Expo's uploader, which streams from there.

- A 1 GB video in 61 parts took about 90 seconds, with the Java heap staying under 100 MB, however long it ran.
- Killing the host partway, letting the retries run out, restarting it and choosing **Carry on uploading** sent only the missing parts. The stored video's stream hash matched the source.
- `File.write` is asynchronous, so anything that uses a file right after writing it has to await it.
- iOS hasn't been tried, and none of this ran on a physical device.

## Decisions

- **Uploads are read from disk a part at a time, not through `FormData`.** React Native's `FormData` breaks at 2 GiB on Android, and on iOS holds the whole body in memory. A part is small enough to hold while it's sent, so a video of any size works.
- **Uploads can carry on, but don't run in the background.** Parts are retried by themselves, and after that the person can choose to carry on, so an interruption doesn't lose what was sent. They run in the foreground with the screen kept awake.
- **Private keys live in the Keychain or Keystore,** and aren't included in device backups. Moving an account is an explicit export.
- **Anything fetched signed in stays in memory.** It holds access tokens, so only anonymous copies of feeds reach the cache.
- **Feed pictures are downloaded through a size cap** into files named by hash, rather than handing feed URLs to the image library.
- **The player only opens web URLs from feeds.** A local file can only come from the Downloads screen, by id.
- **There's no default host.** The desktop's default of "this computer" would mean the phone, which can't host.

## Plain HTTP

`src/protocol/url.ts` decides whether an account may sign in to an address (`signInPolicy`):

| Address | Release build | Dev build |
|---|---|---|
| `https://` | Allowed | Allowed |
| `http://`, private network (RFC 1918, link-local, unique-local, `.local`) | Asks once per host | Allowed |
| `http://`, anything else | Refused | Allowed |

This is looser than the desktop, which only allows plain HTTP to loopback, because loopback on a phone is the phone. Anonymous reads may use `http://`, as on desktop. That's why cleartext traffic is on in `app.json`, and the broad iOS exception may need justifying at App Store review.

## Theming

Everything takes colours from `useTheme()`, and a test fails on any literal colour outside `src/theme/`. To add a scheme, add it to `SCHEMES` and `SCHEME_CHOICES` in `src/theme/schemes.ts`. Another test checks each scheme's contrast.

## iOS

The code targets iOS, but so far it has only been built and run on Android. Check playback of the extensionless HLS URLs, uploads and the file pickers first.
