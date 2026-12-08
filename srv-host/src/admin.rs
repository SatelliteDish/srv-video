use anyhow::{Result, bail};
use clap::Subcommand;
use srv_core::{account::Account, host::HostConfig};

#[derive(Debug, Subcommand)]
pub enum AdminCommand {
    /// Make an account an admin. Defaults to your own.
    Add { fingerprint: Option<String> },
    /// Remove an admin
    Remove { fingerprint: String },
    /// List admins
    List,
}

pub fn run(cmd: AdminCommand) -> Result<()> {
    // Edit the saved file, not the env-layered view, so env overrides aren't written back.
    let mut config = HostConfig::load_saved()?;
    match cmd {
        AdminCommand::Add { fingerprint } => {
            let fingerprint = match fingerprint {
                Some(fp) => fp,
                None => Account::load_or_create()?.fingerprint(),
            };
            if config.is_admin(&fingerprint) {
                println!("{fingerprint} is already an admin");
                return Ok(());
            }
            config.admins.push(fingerprint.clone());
            config.save()?;
            println!("Added admin {fingerprint}");
        }
        AdminCommand::Remove { fingerprint } => {
            if !config.is_admin(&fingerprint) {
                bail!("{fingerprint} isn't an admin");
            }
            config.admins.retain(|a| a != &fingerprint);
            config.save()?;
            println!("Removed admin {fingerprint}");
        }
        AdminCommand::List => {
            for admin in &config.admins {
                println!("{admin}");
            }
        }
    }
    let overrides = HostConfig::env_overrides();
    if !overrides.is_empty() {
        eprintln!("note: these env vars override host.json: {}", overrides.join(", "));
    }
    Ok(())
}
