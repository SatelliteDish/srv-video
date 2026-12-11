# The transfer server

This passes messages between two of your own devices, so that one can give its settings to the other. It's for apps that want to offer "move to my phone" without asking you to set up anything.

> [!IMPORTANT]
> **This isn't part of [the srv format](/ns/1.0).** It's a convenience that the software here can use. Hosts and clients don't need it, and nothing else in srv depends on it. Other software is welcome to use it too.

It's at `wss://transfer.srv-video.org`. You can also run your own, from this site's source.

## What it can see
The two devices encrypt everything with a key that they share directly, such as in a QR code. The server never has it.

| It sees | It doesn't see |
|---|---|
| That two connections are talking, and when | What they say |
| How much they send | The key |
| Their IP addresses, as any server does | Who they belong to |

It keeps the ids of the two connections until they're done, and nothing else. Messages are never stored or written to a log.

## Talking to it
Messages are JSON, sent as text over a WebSocket. One device is the **sender**, which starts a session. The other is the **receiver**, which joins it.

| Send | To | The server answers |
|---|---|---|
| `{ "action": "create" }` | Start a session | `{ "type": "created", "session": "…", "expires_at": 1797010880 }` |
| `{ "action": "join", "session": "…" }` | Join one | `{ "type": "joined" }`, to both devices |
| `{ "action": "send", "data": "…" }` | Pass `data` to the other device | `{ "type": "data", "data": "…" }` to the other, then `{ "type": "sent" }` to you |

When a device disconnects, the other is told `{ "type": "left" }` and the session is over.

**Wait for `sent` before sending again.** Messages sent together can arrive in any order. The other device's answer can arrive before the `sent` for what it's answering, so wait for the two separately.

### Errors
Anything wrong is answered with `{ "type": "error", "code": "…", "message": "…" }`. Treat all of them as the end, and start again with a new session.

| Code | Meaning |
|---|---|
| `bad-message` | It wasn't one of the messages above |
| `too-large` | `data` was too long |
| `in-session` | This connection is already in a session. Each can only be in one |
| `not-found` | The session doesn't exist, is over, or already has both devices. It's the same for each, so that guessing gets nowhere |
| `not-joined` | There's nobody to send to yet |
| `limit` | The session has passed on as much as it can |
| `internal` | Something went wrong on the server |

### Limits

| | |
|---|---|
| A session lasts | 10 minutes |
| `data` in one message | 24,576 characters, as base64 |
| `data` in one session, both ways | 2,097,152 characters |

## Encryption

### The code
The sender makes a random 32-byte key for each session, and shows the receiver this:

```text
1.{session}.{key, as base64url without padding}
```

`1` is the version of everything in this section. Whoever has the code can take what's sent, so it should only be shown to the other device, and never go through the server.

### Keys
Each direction has its own key, so that a message can't be sent back to whoever wrote it. They're made with HKDF-SHA-256:

| | |
|---|---|
| Input | The 32-byte key from the code |
| Salt | The session id, as text |
| Info | `srv-transfer-1 sender` for what the sender says, or `srv-transfer-1 receiver` |
| Length | 32 bytes |

### Messages
Each message is encrypted with AES-256-GCM, with no additional data. The nonce is 12 bytes: the number of messages this device has already sent in the session, as a big-endian integer. `data` is the result, with its 16-byte tag at the end, in standard base64.

**If a message can't be decrypted, stop.** It means that the other device doesn't have the key, or that something was changed, repeated or left out on the way.

The first byte of what's encrypted says what it is:

| Byte | From | Meaning | The rest |
|---|---|---|---|
| `1` | Receiver | I have the key | What the device is called, as UTF-8 |
| `2` | Sender | Some of the contents | Those bytes |
| `3` | Sender | The rest of the contents | Those bytes, which can be none |
| `4` | Receiver | I have it all | Nothing |

### In order
1. The sender creates a session, and shows the code.
2. The receiver joins it, and says `1`.
3. The sender **asks the person whether that's the device they meant.** Its name isn't proof of anything, and someone else could have seen the code.
4. The sender sends the contents, in any number of `2`s and then one `3`. The reference client uses 16 KiB at a time, and up to 1 MiB in all.
5. The receiver says `4`, and both disconnect. The other device can leave as soon as it has the last message, before you're told that yours was `sent`. That's still a success: the sender has heard `4`, or the receiver has everything.

What the contents are is up to the apps.

## Example values
For checking an implementation. The session is `AAAAAAAAAAAAAAAAAAAAAA`, and the key is the bytes from 0 to 31.

```json
{
  "code": "1.AAAAAAAAAAAAAAAAAAAAAA.AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
  "sender_key": "7f2142825bef12d3a6ff2ca1940865884d6e8c5420bd48abedb9566454314ce5",
  "receiver_key": "6bc8cb644eb1803da05a89b193ba22683fd432aa1433607e7737e583078d9a5a",
  "hello": "NfdrKRzOUD7lxT8T5qA9WBz4bUzl1A==",
  "part": "2RlqbT/JLmO4KtyJqwVzeDp+MiSfI/Zf",
  "last": "sLqIxAFpZUziazPWCTYihfDwaVSKXQ==",
  "done": "7bpWG1YzCnIwKFXhWJjuH70="
}
```

`hello` is the receiver's first message, from a device called `Phone`. `part` and `last` are the sender's, with `Hello, ` and `world`. `done` is the receiver's second.
