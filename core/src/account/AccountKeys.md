# Account keys

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

How accounts are kept on a computer. **What an account is, and how it signs things, is in the spec: [[spec/AccountsAndAccess|Accounts]].**

`Account` is an RSA keypair plus an optional username. `fingerprint` gives its id, and `short_fingerprint` a form for display, like `3f2a…c91d`.

## Storage (`profiles.rs`)

```text
~/.config/srv/
  accounts/<fingerprint>.json   one account each, private key included (0600 on unix)
  active                        the active account's fingerprint
```

Having no accounts is valid, since you can watch without one. `Account::load_or_create` is what the CLI uses, so it creates one on first need. These files are shared by all the tools, under the `User` role in `dirs.rs`.

`dirs::write_atomic` writes them, so readers see the old file or the new one, never half of it.

## On a host
A host stores the fingerprints of feed owners, admins and access lists, and the public keys of feed owners and anyone who has commented or rated. Losing a key loses control of its feeds, and there is deliberately no recovery path.
