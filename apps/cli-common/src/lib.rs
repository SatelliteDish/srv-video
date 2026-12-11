//! What `srv-host` and `srv-watch` share: their account commands, and how they start up.
use anyhow::{Context as _, Result, bail};
use clap::{Args, Subcommand};
use srv_core::{
    account::{self, Account, profiles::{Added, Profiles}},
    dirs,
};
use std::{fs, path::{Path, PathBuf}};

/// Call first in `main`. Rust ignores `SIGPIPE`, which makes `println!` panic when the reader
/// goes away, as in `srv-host account | head -1`. This restores the usual quiet exit.
pub fn init() {
    #[cfg(unix)]
    // SAFETY: called once at startup, before any threads exist.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

#[derive(Debug, Args)]
pub struct AccountArgs {
    #[command(subcommand)]
    command: Option<AccountCommand>,
}

#[derive(Debug, Subcommand)]
enum AccountCommand {
    /// List the accounts on this computer. The active one is marked with *
    List,
    /// Create an account and switch to it
    New {
        /// The name shown beside your comments
        #[arg(long)]
        name: Option<String>,
    },
    /// Switch to another account, by name or fingerprint (the start of one is enough)
    Use { account: String },
    /// Rename the active account. Empty text removes its name
    Rename { name: String },
    /// Save the active account's private key to a file. Anyone with the file can act as you
    Export {
        file: PathBuf,
        /// Replace the file if it already exists
        #[arg(long)]
        force: bool,
    },
    /// Add an account from a private key file and switch to it
    Import {
        file: PathBuf,
        /// The name shown beside your comments
        #[arg(long)]
        name: Option<String>,
    },
}

/// Runs an `account` command, printing what happened.
pub fn run_account(args: AccountArgs) -> Result<()> {
    let output = run(&Profiles::open()?, args.command)?;
    print!("{output}");
    Ok(())
}

fn name_or_none(name: &str) -> Option<String> {
    Some(name.trim().to_string()).filter(|n| !n.is_empty())
}

fn describe(account: &Account) -> String {
    let name = account.username.as_ref().map_or(String::new(), |name| format!("Username:    {name}\n"));
    format!("Fingerprint: {}\n{name}\n{}\n", account.fingerprint(), account::public_key_to_pem(&account.public_key()))
}

fn run(profiles: &Profiles, command: Option<AccountCommand>) -> Result<String> {
    let active = || profiles.active()?.context("there's no active account: create one with `account new`");
    Ok(match command {
        None => match profiles.active()? {
            Some(account) => describe(&account),
            None => {
                let account = Account::new()?;
                profiles.add(account.clone())?;
                describe(&account)
            }
        },
        Some(AccountCommand::List) => list(profiles)?,
        Some(AccountCommand::New { name }) => {
            let mut account = Account::new()?;
            account.username = name.as_deref().and_then(name_or_none);
            profiles.add(account.clone())?;
            format!("Created and switched to {}\n{}\nBack it up with `account export`: if its key is lost, so is the account.\n", label(&account), account.fingerprint())
        }
        Some(AccountCommand::Use { account }) => {
            let account = find(profiles, &account)?;
            profiles.set_active(&account.fingerprint())?;
            format!("Switched to {}\n", label(&account))
        }
        Some(AccountCommand::Rename { name }) => {
            let mut account = active()?;
            account.username = name_or_none(&name);
            profiles.save(&account)?;
            format!("Renamed to {}\n", label(&account))
        }
        Some(AccountCommand::Export { file, force }) => export(&active()?, &file, force)?,
        Some(AccountCommand::Import { file, name }) => import(profiles, &file, name.as_deref())?,
    })
}

fn label(account: &Account) -> String {
    match &account.username {
        Some(name) => format!("\"{name}\""),
        None => account::short_fingerprint(&account.fingerprint()),
    }
}

fn list(profiles: &Profiles) -> Result<String> {
    let accounts = profiles.list()?;
    if accounts.is_empty() {
        return Ok("No accounts yet: create one with `account new`\n".into());
    }
    let active = profiles.active()?.map(|account| account.fingerprint());
    Ok(accounts
        .iter()
        .map(|account| {
            let fingerprint = account.fingerprint();
            let mark = if active.as_ref() == Some(&fingerprint) { '*' } else { ' ' };
            format!("{mark} {fingerprint}  {}\n", account.username.as_deref().unwrap_or(""))
        })
        .collect())
}

/// The one account matching a name or the start of a fingerprint.
fn find(profiles: &Profiles, wanted: &str) -> Result<Account> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        bail!("name an account: its name, or the start of its fingerprint");
    }
    let matches: Vec<Account> = profiles
        .list()?
        .into_iter()
        .filter(|account| account.username.as_deref() == Some(wanted) || account.fingerprint().starts_with(wanted))
        .collect();
    match <[Account; 1]>::try_from(matches) {
        Ok([account]) => Ok(account),
        Err(matches) if matches.is_empty() => bail!("no account matches \"{wanted}\": see `account list`"),
        Err(matches) => bail!("\"{wanted}\" matches {} accounts: use more of the fingerprint", matches.len()),
    }
}

fn export(account: &Account, file: &Path, force: bool) -> Result<String> {
    if !force && file.try_exists()? {
        bail!("{} already exists: use --force to replace it", file.display());
    }
    dirs::write_atomic(file, account.export_private_key()?.as_bytes(), true)?;
    Ok(format!("Private key saved to {}. Keep it secret: anyone with this file can act as you.\n", file.display()))
}

fn import(profiles: &Profiles, file: &Path, name: Option<&str>) -> Result<String> {
    let pem = fs::read_to_string(file).with_context(|| format!("could not read {}", file.display()))?;
    let mut account = Account::import_private_key(&pem).context("that file isn't a usable private key")?;
    // Importing an account that's already here shouldn't lose its name.
    let existing = profiles.get(&account.fingerprint())?;
    account.username = name.and_then(name_or_none).or(existing.and_then(|account| account.username));
    Ok(match profiles.add(account.clone())? {
        Added::New => format!("Imported and switched to {}\n", label(&account)),
        Added::Existing => format!("That account was already here: switched to {}\n", label(&account)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profiles() -> (Profiles, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Profiles::at(dir.path().to_path_buf()).unwrap(), dir)
    }

    fn new(profiles: &Profiles, name: &str) -> String {
        run(profiles, Some(AccountCommand::New { name: Some(name.into()) })).unwrap();
        profiles.active().unwrap().unwrap().fingerprint()
    }

    #[test]
    fn accounts_can_be_created_listed_switched_and_renamed() {
        let (profiles, _dir) = profiles();
        assert!(run(&profiles, Some(AccountCommand::List)).unwrap().contains("No accounts"));
        let (first, second) = (new(&profiles, "first"), new(&profiles, "second"));

        let listed = run(&profiles, Some(AccountCommand::List)).unwrap();
        assert!(listed.contains(&format!("* {second}  second")), "{listed}");
        assert!(listed.contains(&format!("  {first}  first")), "{listed}");

        run(&profiles, Some(AccountCommand::Use { account: "first".into() })).unwrap();
        assert_eq!(profiles.active().unwrap().unwrap().fingerprint(), first);
        run(&profiles, Some(AccountCommand::Use { account: second[..12].into() })).unwrap();
        assert_eq!(profiles.active().unwrap().unwrap().fingerprint(), second);
        assert!(run(&profiles, Some(AccountCommand::Use { account: "nobody".into() })).is_err());
        assert!(run(&profiles, Some(AccountCommand::Use { account: "".into() })).is_err());

        run(&profiles, Some(AccountCommand::Rename { name: " renamed ".into() })).unwrap();
        assert_eq!(profiles.active().unwrap().unwrap().username.as_deref(), Some("renamed"));
        run(&profiles, Some(AccountCommand::Rename { name: "".into() })).unwrap();
        assert_eq!(profiles.active().unwrap().unwrap().username, None);
    }

    #[test]
    fn a_shared_name_doesnt_pick_an_account_at_random() {
        let (profiles, _dir) = profiles();
        new(&profiles, "same");
        new(&profiles, "same");
        let error = run(&profiles, Some(AccountCommand::Use { account: "same".into() })).unwrap_err();
        assert!(error.to_string().contains("matches 2"), "{error}");
    }

    #[test]
    fn keys_export_privately_and_import_back() {
        let (source, _dir) = profiles();
        let fingerprint = new(&source, "traveller");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("key.pem");

        run(&source, Some(AccountCommand::Export { file: file.clone(), force: false })).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let error = run(&source, Some(AccountCommand::Export { file: file.clone(), force: false })).unwrap_err();
        assert!(error.to_string().contains("--force"), "{error}");
        run(&source, Some(AccountCommand::Export { file: file.clone(), force: true })).unwrap();

        let (target, _dir) = profiles();
        run(&target, Some(AccountCommand::Import { file: file.clone(), name: Some("back".into()) })).unwrap();
        let imported = target.active().unwrap().unwrap();
        assert_eq!((imported.fingerprint(), imported.username.as_deref()), (fingerprint, Some("back")));

        let again = run(&target, Some(AccountCommand::Import { file: file.clone(), name: None })).unwrap();
        assert!(again.contains("already here"), "{again}");
        assert_eq!(target.active().unwrap().unwrap().username.as_deref(), Some("back"), "keeps its name");

        fs::write(&file, "not a key").unwrap();
        assert!(run(&target, Some(AccountCommand::Import { file, name: None })).is_err());
    }

    #[test]
    fn nothing_to_act_on_without_an_account() {
        let (profiles, dir) = profiles();
        assert!(run(&profiles, Some(AccountCommand::Rename { name: "x".into() })).is_err());
        assert!(run(&profiles, Some(AccountCommand::Export { file: dir.path().join("k"), force: false })).is_err());
    }

    #[test]
    fn showing_creates_an_account_only_if_there_are_none() {
        let (profiles, _dir) = profiles();
        let first = run(&profiles, None).unwrap();
        let fingerprint = profiles.active().unwrap().unwrap().fingerprint();
        assert!(first.contains(&fingerprint));
        assert!(run(&profiles, None).unwrap().contains(&fingerprint));
        assert_eq!(profiles.list().unwrap().len(), 1);
    }
}
