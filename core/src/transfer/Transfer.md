# Passing settings between devices

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

Gives one of someone's devices what's on another: the feeds they follow, the host they manage and their accounts. **It isn't part of [[spec/README|the spec]]**, and hosts have nothing to do with it.

Two devices meet through a transfer server, which passes encrypted messages between them. It's deployed along with [[website/README|the website]], and its protocol is written up at <https://srv-video.org/transfer>.

| File | What it does |
|---|---|
| `link.rs` | `srv://transfer?code=…`, which is what's in the QR code |
| `cipher.rs` | The encryption. The server never has the key |
| `relay.rs` | Talking to the server |
| `contents.rs` | What's sent, as JSON, and saving what arrives |
| `mod.rs` | `Offer` and `receive`, which are the two ends |

## Other copies
The phone app has the receiving end in TypeScript, in `apps/mobile/src/transfer`. [[website/README|The website]] has the server, and a reference client, in `website/relay`. All of them are tested against the same values, in `examples.json`. If those change, devices on different versions can't talk to each other, so it needs a new version in the link.

## Decisions

- **Both ends are asked.** The sender sees the other device's name before anything goes, as someone else could have seen the code. The receiver sees what arrived before it's saved, as a code can come from anyone: otherwise scanning one could quietly add feeds, or an account whose key someone else has.
- **Opening a link does nothing by itself** on the phone. Any web page or message can have one.
- **Private keys are only sent if they're asked for.** There's no such thing as sending an account without one.
- **Nothing that's already there changes**, apart from the host, which is off by default on a device that has one. Arriving accounts don't become the active one unless there's none.
- **What arrives is checked** like a feed is: only web addresses, and limits on how much.
- **The link is `srv://`, not a web page.** A page would have to see the key to pass it on. Not every Android camera opens links like this, which is why the phone app can scan codes itself.
- **A link can name another server**, as `SRV_TRANSFER_SERVER` does. It has to be `wss://`, or on the local network.
- **`sent` can come late.** The server says that a message was passed on after passing it on, so the other device's answer can get here first. So can word that it has left. Once everything has arrived, neither is a failure.

## Trying it
Run the transfer server with `pnpm relay` in `website/`, and point the sending end at it:

```bash
export SRV_TRANSFER_SERVER=ws://192.168.1.5:3002    # an address the other device can reach too
srv-watch transfer send
```
