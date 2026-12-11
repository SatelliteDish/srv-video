# Moving to another device

Set up srv on your phone or another computer without following everything again. One device shows a code, and the other scans or pastes it.

| What | Sent unless you say otherwise |
|---|---|
| The feeds you follow | Yes |
| The address of the host you manage | Yes |
| Your [[accounts|accounts]], with their private keys | **No** |

Downloads aren't sent. Afterwards the two devices aren't linked: following something on one doesn't change the other.

## To your phone
1. On your computer, open the desktop app's account menu, at the bottom of the sidebar, and choose **Other devices…**
2. Choose what to send, then press **Show the code**.
3. On your phone, open srv, tap the account at the bottom of the menu, and choose **Get from another device**. Then press **Scan the code**. On many phones you can point the ordinary camera at it instead.
4. Your computer asks whether to send to that device. Check that the name is your phone's, and press **Send**.
5. Your phone shows what arrived. Choose what to keep, and press **Add**.

## To another computer
Start the same way, but press **Copy the code** and send it to the other computer, somewhere private. There, choose **Other devices…**, then **Get from another device**, and paste it.

## From the command line
`srv-watch` can do either end, with the desktop app, the phone app or another `srv-watch` at the other:

```bash
srv-watch transfer send                  # shows a code to scan, and one to copy
srv-watch transfer send --accounts       # with your accounts and their private keys
srv-watch transfer send --no-host        # without the host you manage
srv-watch transfer receive 'srv://transfer?code=…'
```

Both ask before going ahead. In a script, add `--yes`.

## Is it safe?
The devices meet through a server at `transfer.srv-video.org`. Everything is encrypted with a key that's only in the code, so the server can't read any of it, and it keeps nothing. It does see that two devices were talking, and their IP addresses, as any server does.

> [!WARNING]
> Whoever has the code can take what you're sending. Only show it to your own device, and look at the name before you press **Send**. Be most careful with accounts: someone with a private key can act as you for good, and you can't take it back.

- The code works once, for 10 minutes.
- What's already on the device that's receiving stays as it is. Only the host you manage can be replaced, and only if you choose to.
- If a link asks to set up your phone and you didn't just scan a code of your own, cancel it.

To use a [transfer server of your own](https://srv-video.org/transfer), set `SRV_TRANSFER_SERVER` to its address on the device that's sending.
