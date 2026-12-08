use anyhow::Result;
use srv_core::account::{self, Account};

pub fn show() -> Result<()> {
    let account = Account::load_or_create()?;
    println!("Fingerprint: {}", account.fingerprint());
    if let Some(name) = &account.username {
        println!("Username:    {name}");
    }
    println!("\n{}", account::public_key_to_pem(&account.public_key()));
    Ok(())
}
