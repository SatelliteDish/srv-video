# srv-cli

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [user guide](../../for-users/README.md).

What `srv-host` and `srv-watch` share. It's internal, and has no binary. It's only on crates.io because they are, and need it.

- **`init`:** call first in `main`. It restores the default `SIGPIPE`, because Rust ignores it, which makes `println!` panic when the reader goes away (`srv-host account | head -1`).
- **`AccountArgs` and `run_account`:** the `account` subcommands, written against `Profiles` so tests can use a temp directory. See [AccountKeys](../../core/src/account/AccountKeys.md).

`run` returns its output as a string rather than printing, which is what makes those tests simple. Commands that need an account fail with a pointer to `account new`, except bare `account`, which keeps its behaviour of creating one if there are none.

Add something here only when both CLIs need it. Logic the GUI needs as well belongs in `srv-core`.
