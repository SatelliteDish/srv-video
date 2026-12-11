//! Making sure a login's nonce is only used once, whichever process answers it. The nonce itself
//! needs no storing, as it's signed: only those already used are kept, until they've expired anyway.
use super::{Host, sql::params};
use crate::{Result, unix_now};

pub(super) const SCHEMA_V1: &str = "
    CREATE TABLE used_nonces (
        id         TEXT PRIMARY KEY,
        expires_at INTEGER NOT NULL
    );
";

/// One use in this many also clears out those that have expired, so nothing has to run on a timer.
const SWEEP_ONE_IN: u32 = 64;

/// Records the use of a nonce, returning whether this was the first.
pub fn spend(host: &Host, id: &str, expires_at: u64) -> Result<bool> {
    let first = host.db.execute(
        "INSERT INTO used_nonces (id, expires_at) VALUES (?1, ?2) ON CONFLICT (id) DO NOTHING",
        params![id, expires_at],
    )? > 0;
    if rand::random::<u32>() % SWEEP_ONE_IN == 0 {
        host.db.execute("DELETE FROM used_nonces WHERE expires_at <= ?1", [unix_now()])?;
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_once() {
        let (host, _dir) = Host::for_test();
        assert!(spend(&host, "a", unix_now() + 60).unwrap());
        assert!(!spend(&host, "a", unix_now() + 60).unwrap());
        assert!(spend(&host, "b", unix_now() + 60).unwrap());
    }
}
