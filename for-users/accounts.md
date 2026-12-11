# Accounts

An account is a pair of keys stored on your computer. There's no sign-up, email or password, and no company holding it for you.

## Do I need one?

| To… | Account needed? |
|---|---|
| Watch a public feed | No |
| Comment or rate | Yes |
| Watch a private or teaser feed | Yes, and the owner must add you to its list |
| Create feeds or run a host | Yes |

## In the desktop app
The account panel is at the bottom of the sidebar. Click it to open the menu:

- **New account…** creates one. Give it a name, which is what appears beside your comments.
- **Import account…** adds one from a private key file.
- **Other devices…** [[other-devices|moves your accounts and the feeds you follow]] to your phone or another computer.
- **Account settings** shows your fingerprint, lets you rename yourself and exports your key.

You can keep several accounts and switch between them.

## From the command line
`srv-watch` and `srv-host` have the same account commands, and share accounts with the app:

```bash
srv-watch account                       # show the active account, creating one if you have none
srv-watch account list                  # the active one is marked with *
srv-watch account new --name Alice
srv-watch account use Alice             # a name, or the start of a fingerprint
srv-watch account rename "Alice B"
srv-watch account export ./my-key.pem   # won't replace a file unless you add --force
srv-watch account import ./my-key.pem --name Alice
```

## Your fingerprint
A fingerprint is a long string of letters and numbers that identifies your account on every host. It's safe to share. To join a private feed, send your fingerprint to its owner. You'll find it under **Account settings**, or with `srv-watch account`.

## Back up your key

> [!WARNING]
> Your private key **is** your account. If you lose it, nobody can recover it for you, and you lose the account and any feeds it owns. If someone else gets it, they can act as you.

To back it up, open **Account settings** and choose **Export private key…**, or run `srv-watch account export`. Keep the file somewhere safe and private.

Renaming yourself also updates the name on your earlier comments.
