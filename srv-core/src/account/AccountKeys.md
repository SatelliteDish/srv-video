# Account keys

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

An account is an RSA keypair plus an optional username. The key is the identity.

- **Fingerprint:** the SHA-256 of the public key's DER encoding, in hex. It identifies the account everywhere, and `short_fingerprint` gives a display form like `3f2a…c91d`.
- **Signatures:** RSASSA-PSS with SHA-256, base64-encoded. Proving you hold the key is how you log in, see [[Api#Logging in]].

## Storage (`profiles.rs`)

```text
~/.config/srv/
  accounts/<fingerprint>.json   one account each, private key included (0600 on unix)
  active                        the active account's fingerprint
```

Having no accounts is valid, since you can watch without one. `Account::load_or_create` is what the CLI uses, so it creates one on first need. These files are shared by all the tools, under the `User` role in `dirs.rs`.

`dirs::write_atomic` writes them, so readers see the old file or the new one, never half of it.

## On a host
A host stores no accounts, only fingerprints: feed owners, admins and access lists. A feed also publishes its owner's public key, so viewers can identify the creator. Losing a key loses control of its feeds, and there is deliberately no recovery path.
