//! The host's database, whichever one it is. Queries are written once, in the SQL SQLite and
//! Postgres share, with `?1`-style parameters, through an API shaped like rusqlite's.
//!
//! Rows are read in full and values converted to a few plain types, as nothing here reads enough
//! at once for that to matter, and it keeps the two databases from leaking into the code using them.
use rusqlite::{Connection, types::{ToSqlOutput, ValueRef}};
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A query for one row found none. See [`Optional`].
    #[error("no rows found")]
    NoRows,
    #[error("a stored value isn't what was expected: {0}")]
    Decode(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[cfg(feature = "postgres")]
    #[error(transparent)]
    Postgres(#[from] postgres::Error),
}

impl Error {
    /// Whether this is two transactions colliding, so that trying again should work.
    pub(crate) fn is_collision(&self) -> bool {
        #[cfg(feature = "postgres")]
        if let Self::Postgres(e) = self {
            return e.code() == Some(&postgres::error::SqlState::T_R_SERIALIZATION_FAILURE);
        }
        false
    }
}

/// An error that might be a [collision](Error::is_collision), which a transaction can try again after.
pub trait MaybeCollision {
    fn is_collision(&self) -> bool;
}

impl MaybeCollision for Error {
    fn is_collision(&self) -> bool {
        Error::is_collision(self)
    }
}

impl MaybeCollision for crate::Error {
    fn is_collision(&self) -> bool {
        matches!(self, Self::Sql(e) if e.is_collision())
    }
}

/// A value going into or coming out of the database.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Int(i64),
    Bool(bool),
    Text(String),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("NULL"),
            Self::Int(n) => write!(f, "{n}"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Text(_) => f.write_str("text"),
        }
    }
}

/// What can be a parameter. Values above `i64::MAX` wrap, which sizes and timestamps never reach.
pub trait ToValue {
    fn to_value(&self) -> Value;
}

impl ToValue for str {
    fn to_value(&self) -> Value {
        Value::Text(self.to_string())
    }
}

impl ToValue for String {
    fn to_value(&self) -> Value {
        Value::Text(self.clone())
    }
}

impl ToValue for bool {
    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }
}

macro_rules! int_values {
    ($($int:ty),+) => {$(
        impl ToValue for $int {
            fn to_value(&self) -> Value {
                Value::Int(*self as i64)
            }
        }

        impl FromValue for $int {
            fn from_value(value: Value) -> Result<Self> {
                match value {
                    Value::Int(n) => Ok(n as $int),
                    other => Err(Error::Decode(format!("expected a number, found {other}"))),
                }
            }
        }
    )+};
}
int_values!(i64, u64, usize, u32);

impl<T: ToValue + ?Sized> ToValue for &T {
    fn to_value(&self) -> Value {
        (**self).to_value()
    }
}

impl<T: ToValue> ToValue for Option<T> {
    fn to_value(&self) -> Value {
        self.as_ref().map_or(Value::Null, ToValue::to_value)
    }
}

/// What can be read from a column.
pub trait FromValue: Sized {
    fn from_value(value: Value) -> Result<Self>;
}

impl FromValue for String {
    fn from_value(value: Value) -> Result<Self> {
        match value {
            Value::Text(text) => Ok(text),
            other => Err(Error::Decode(format!("expected text, found {other}"))),
        }
    }
}

impl FromValue for bool {
    fn from_value(value: Value) -> Result<Self> {
        match value {
            Value::Bool(b) => Ok(b),
            Value::Int(n) => Ok(n != 0), // SQLite has no booleans
            other => Err(Error::Decode(format!("expected a boolean, found {other}"))),
        }
    }
}

impl<T: FromValue> FromValue for Option<T> {
    fn from_value(value: Value) -> Result<Self> {
        match value {
            Value::Null => Ok(None),
            value => T::from_value(value).map(Some),
        }
    }
}

/// `params![a, b]`: parameters of different types.
macro_rules! params {
    ($($value:expr),* $(,)?) => {
        vec![$($crate::host::sql::ToValue::to_value(&$value)),*]
    };
}
pub(crate) use params;

/// What can be passed as parameters: [`params!`], or an array of one type.
pub trait Params {
    fn into_values(self) -> Vec<Value>;
}

impl Params for Vec<Value> {
    fn into_values(self) -> Vec<Value> {
        self
    }
}

impl<T: ToValue, const N: usize> Params for [T; N] {
    fn into_values(self) -> Vec<Value> {
        self.iter().map(ToValue::to_value).collect()
    }
}

/// So literals can index a [`Row`] without saying what type they are.
pub trait RowIndex {
    fn index(self) -> usize;
}

impl RowIndex for usize {
    fn index(self) -> usize {
        self
    }
}

/// A row of a result.
#[derive(Debug)]
pub struct Row(Vec<Value>);

impl Row {
    pub fn get<I: RowIndex, T: FromValue>(&self, index: I) -> Result<T> {
        let index = index.index();
        let value = self.0.get(index).cloned().ok_or_else(|| Error::Decode(format!("no column {index}")))?;
        T::from_value(value).map_err(|e| Error::Decode(format!("column {index}: {e}")))
    }
}

/// `.optional()`, turning "no rows" into `None`.
pub trait Optional<T> {
    fn optional(self) -> Result<Option<T>>;
}

impl<T> Optional<T> for Result<T> {
    fn optional(self) -> Result<Option<T>> {
        match self {
            Ok(value) => Ok(Some(value)),
            Err(Error::NoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

impl rusqlite::ToSql for Value {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(match self {
            Self::Null => ToSqlOutput::Owned(rusqlite::types::Value::Null),
            Self::Int(n) => ToSqlOutput::Owned(rusqlite::types::Value::Integer(*n)),
            Self::Bool(b) => ToSqlOutput::Owned(rusqlite::types::Value::Integer(*b as i64)),
            Self::Text(text) => ToSqlOutput::Borrowed(ValueRef::Text(text.as_bytes())),
        })
    }
}

fn sqlite_value(value: ValueRef<'_>) -> Result<Value> {
    match value {
        ValueRef::Null => Ok(Value::Null),
        ValueRef::Integer(n) => Ok(Value::Int(n)),
        ValueRef::Text(text) => {
            Ok(Value::Text(String::from_utf8(text.to_vec()).map_err(|e| Error::Decode(e.to_string()))?))
        }
        other => Err(Error::Decode(format!("unexpected {:?}", other.data_type()))),
    }
}

/// How many times to try something that collides with another transaction.
#[cfg(feature = "postgres")]
const MAX_ATTEMPTS: u32 = 6;

/// A connection to the database, on one thread at a time.
pub struct Database {
    backend: Backend,
}

enum Backend {
    Sqlite(Connection),
    #[cfg(feature = "postgres")]
    Postgres(std::cell::RefCell<pg::Connection>),
}

impl Database {
    pub(crate) fn sqlite(connection: Connection) -> Self {
        Self { backend: Backend::Sqlite(connection) }
    }

    /// Runs a statement, returning how many rows it changed.
    pub fn execute(&self, sql: &str, params: impl Params) -> Result<usize> {
        let params = params.into_values();
        match &self.backend {
            Backend::Sqlite(connection) => Ok(connection.execute(sql, rusqlite::params_from_iter(params))?),
            #[cfg(feature = "postgres")]
            Backend::Postgres(connection) => connection.borrow_mut().execute(sql, &params),
        }
    }

    fn rows(&self, sql: &str, params: Vec<Value>) -> Result<Vec<Row>> {
        match &self.backend {
            Backend::Sqlite(connection) => {
                let mut statement = connection.prepare(sql)?;
                let columns = statement.column_count();
                let mut rows = statement.query(rusqlite::params_from_iter(params))?;
                let mut out = Vec::new();
                while let Some(row) = rows.next()? {
                    out.push(Row((0..columns).map(|i| sqlite_value(row.get_ref(i)?)).collect::<Result<_>>()?));
                }
                Ok(out)
            }
            #[cfg(feature = "postgres")]
            Backend::Postgres(connection) => connection.borrow_mut().rows(sql, &params),
        }
    }

    /// The first row of a query, or [`Error::NoRows`].
    pub fn query_row<T>(&self, sql: &str, params: impl Params, read: impl FnOnce(&Row) -> Result<T>) -> Result<T> {
        read(self.rows(sql, params.into_values())?.first().ok_or(Error::NoRows)?)
    }

    /// A statement to run, possibly several times.
    pub fn prepare(&self, sql: &str) -> Result<Statement<'_>> {
        Ok(Statement { database: self, sql: sql.to_string() })
    }

    /// Runs `body` in a transaction, committing if it succeeds. It can run more than once, as some
    /// databases ask for that when two transactions collide, so it should only touch the database.
    pub fn transaction<T, E: From<Error> + MaybeCollision>(&self, body: impl Fn(&Self) -> std::result::Result<T, E>) -> std::result::Result<T, E> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let result = self.attempt_transaction(&body);
            match result {
                #[cfg(feature = "postgres")]
                Err(e) if e.is_collision() && attempt < MAX_ATTEMPTS => pg::back_off(attempt),
                result => {
                    let _ = attempt;
                    return result;
                }
            }
        }
    }

    fn attempt_transaction<T, E: From<Error>>(&self, body: &impl Fn(&Self) -> std::result::Result<T, E>) -> std::result::Result<T, E> {
        self.batch("BEGIN")?;
        match body(self) {
            Ok(value) => {
                self.batch("COMMIT")?;
                Ok(value)
            }
            Err(e) => {
                let _ = self.batch("ROLLBACK");
                Err(e)
            }
        }
    }

    fn batch(&self, sql: &str) -> Result<()> {
        match &self.backend {
            Backend::Sqlite(connection) => Ok(connection.execute_batch(sql)?),
            #[cfg(feature = "postgres")]
            Backend::Postgres(connection) => connection.borrow_mut().batch(sql),
        }
    }
}

/// See [`Database::prepare`].
pub struct Statement<'a> {
    database: &'a Database,
    sql: String,
}

impl Statement<'_> {
    pub fn execute(&mut self, params: impl Params) -> Result<usize> {
        self.database.execute(&self.sql, params)
    }

    pub fn query_map<T>(&mut self, params: impl Params, mut read: impl FnMut(&Row) -> Result<T>) -> Result<std::vec::IntoIter<Result<T>>> {
        let rows = self.database.rows(&self.sql, params.into_values())?;
        Ok(rows.iter().map(&mut read).collect::<Vec<_>>().into_iter())
    }
}

/// Runs a statement again and again until it changes nothing, for deleting more rows than fit in
/// one transaction on some databases. `sql` should limit itself, to at most [`BATCH_ROWS`] rows.
pub(crate) fn repeat_until_done(database: &Database, sql: &str, params: Vec<Value>) -> Result<()> {
    while database.execute(sql, params.clone())? > 0 {}
    Ok(())
}

/// How many rows to change at once. Well within the 3,000 that Aurora DSQL allows per transaction.
pub(crate) const BATCH_ROWS: usize = 1000;

#[cfg(feature = "postgres")]
pub use pg::{PasswordSource, Pool, PoolOptions};

#[cfg(feature = "postgres")]
mod pg {
    use super::{Backend, Database, Error, MAX_ATTEMPTS, Result, Row, Value};
    use postgres::{
        Client, Config,
        types::{IsNull, ToSql, Type, to_sql_checked},
    };
    use std::{
        cell::RefCell,
        collections::HashMap,
        error::Error as StdError,
        str::FromStr as _,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    use tokio_postgres_rustls::MakeRustlsConnect;

    /// Connections are replaced before this, as Aurora DSQL ends them at an hour.
    const MAX_CONNECTION_AGE: Duration = Duration::from_secs(50 * 60);
    /// How many idle connections to keep.
    const MAX_IDLE: usize = 8;
    /// How many prepared statements to keep per connection.
    const MAX_STATEMENTS: usize = 128;

    pub(super) fn back_off(attempt: u32) {
        std::thread::sleep(Duration::from_millis(20 << attempt));
    }

    impl ToSql for Value {
        fn to_sql(&self, ty: &Type, out: &mut postgres::types::private::BytesMut) -> std::result::Result<IsNull, Box<dyn StdError + Sync + Send>> {
            match self {
                Self::Null => Ok(IsNull::Yes),
                Self::Bool(b) => b.to_sql(ty, out),
                Self::Text(text) => text.to_sql(ty, out),
                Self::Int(n) => match *ty {
                    Type::INT2 => i16::try_from(*n)?.to_sql(ty, out),
                    Type::INT4 => i32::try_from(*n)?.to_sql(ty, out),
                    _ => n.to_sql(ty, out),
                },
            }
        }

        fn accepts(_: &Type) -> bool {
            true
        }

        to_sql_checked!();
    }

    fn value_of(row: &postgres::Row, index: usize) -> Result<Value> {
        let column = &row.columns()[index];
        Ok(match *column.type_() {
            Type::BOOL => row.try_get::<_, Option<bool>>(index)?.map_or(Value::Null, Value::Bool),
            Type::INT2 => row.try_get::<_, Option<i16>>(index)?.map_or(Value::Null, |n| Value::Int(n.into())),
            Type::INT4 => row.try_get::<_, Option<i32>>(index)?.map_or(Value::Null, |n| Value::Int(n.into())),
            Type::INT8 => row.try_get::<_, Option<i64>>(index)?.map_or(Value::Null, Value::Int),
            Type::TEXT | Type::VARCHAR | Type::NAME => row.try_get::<_, Option<String>>(index)?.map_or(Value::Null, Value::Text),
            ref other => return Err(Error::Decode(format!("column \"{}\" has the unexpected type {other}", column.name()))),
        })
    }

    fn is_migration_collision(error: &postgres::Error) -> bool {
        use postgres::error::SqlState;
        // The last is how Postgres words two processes changing the same catalog row.
        error.code().is_some_and(|code| {
            [SqlState::UNIQUE_VIOLATION, SqlState::DUPLICATE_TABLE, SqlState::DUPLICATE_OBJECT, SqlState::T_R_SERIALIZATION_FAILURE, SqlState::T_R_DEADLOCK_DETECTED, SqlState::INTERNAL_ERROR]
                .contains(code)
        })
    }

    /// `?1` becomes `$1`, which is all that differs in how the two write parameters.
    fn translate(sql: &str) -> String {
        sql.replace('?', "$")
    }

    /// Where the password comes from, as some databases have ones that expire.
    pub type PasswordSource = Arc<dyn Fn() -> std::result::Result<String, String> + Send + Sync>;

    #[derive(Clone, Default)]
    pub struct PoolOptions {
        /// Called for each new connection, instead of any password in the URL.
        pub password: Option<PasswordSource>,
        /// Connect to Aurora DSQL, which is particular about how a schema gets changed.
        pub dsql: bool,
    }

    /// Connections to one database, kept for reuse, as they're slow to make.
    pub struct Pool {
        url: String,
        options: PoolOptions,
        idle: Mutex<Vec<Idle>>,
    }

    struct Idle {
        client: Client,
        opened: Instant,
    }

    impl Pool {
        /// Connects, bringing the database's schema up to date.
        pub fn connect(url: &str, options: PoolOptions) -> Result<Arc<Self>> {
            let pool = Arc::new(Self { url: url.to_string(), options, idle: Mutex::default() });
            // A client has a runtime of its own, which can't start inside another.
            let migrating = pool.clone();
            std::thread::spawn(move || {
                let result = migrating.migrate();
                // Aurora DSQL asks for new connections after a schema changes.
                drop(std::mem::take(&mut *migrating.idle.lock().expect("never held across a panic")));
                result
            })
            .join()
            .map_err(|_| Error::Decode("connecting panicked".into()))??;
            Ok(pool)
        }

        fn open(&self) -> Result<Client> {
            let mut config = Config::from_str(&self.url)?;
            if let Some(password) = &self.options.password {
                config.password(password().map_err(Error::Decode)?);
            }
            let mut roots = rustls::RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let tls = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| Error::Decode(e.to_string()))?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Ok(config.connect(MakeRustlsConnect::new(tls))?)
        }

        fn take(self: &Arc<Self>) -> Result<Connection> {
            let mut idle = self.idle.lock().expect("never held across a panic");
            let reusable = std::iter::from_fn(|| idle.pop()).find(|c| !c.client.is_closed() && c.opened.elapsed() < MAX_CONNECTION_AGE);
            drop(idle);
            let (client, opened) = match reusable {
                Some(Idle { client, opened }) => (client, opened),
                None => (self.open()?, Instant::now()),
            };
            Ok(Connection { client: Some(client), opened, statements: HashMap::new(), pool: self.clone() })
        }

        /// A connection, as a [`Database`]. It goes back to the pool when dropped.
        pub fn database(self: &Arc<Self>) -> Result<Database> {
            Ok(Database { backend: Backend::Postgres(RefCell::new(self.take()?)) })
        }

        /// Runs what's new. Each step stands alone and can safely run twice, as some databases only
        /// allow one change per transaction and there's no lock to take, so two programs starting
        /// at once just do some of the same work.
        fn migrate(self: &Arc<Self>) -> Result<()> {
            let mut connection = self.take()?;
            connection.migration_step("CREATE TABLE IF NOT EXISTS srv_schema (step BIGINT PRIMARY KEY)")?;
            let done = connection.rows("SELECT COALESCE(MAX(step), 0) FROM srv_schema", &[])?;
            let done: i64 = done[0].get(0usize)?;
            for (index, step) in super::super::POSTGRES_SCHEMA.iter().enumerate().skip(done as usize) {
                let step = if self.options.dsql { step.replace("CREATE INDEX IF NOT EXISTS", "CREATE INDEX ASYNC IF NOT EXISTS") } else { step.to_string() };
                connection.migration_step(&step)?;
                connection.execute("INSERT INTO srv_schema (step) VALUES (?1) ON CONFLICT (step) DO NOTHING", &[Value::Int(index as i64 + 1)])?;
            }
            Ok(())
        }
    }

    impl Drop for Pool {
        fn drop(&mut self) {
            // A client can't be dropped inside a runtime, which this might be.
            let idle = std::mem::take(&mut *self.idle.lock().expect("never held across a panic"));
            if !idle.is_empty() {
                std::thread::spawn(move || drop(idle));
            }
        }
    }

    /// One connection, from a [`Pool`].
    pub(super) struct Connection {
        client: Option<Client>,
        opened: Instant,
        statements: HashMap<String, postgres::Statement>,
        pool: Arc<Pool>,
    }

    impl Connection {
        fn client(&mut self) -> &mut Client {
            self.client.as_mut().expect("only taken when dropped")
        }

        fn statement(&mut self, sql: &str) -> Result<postgres::Statement> {
            if let Some(statement) = self.statements.get(sql) {
                return Ok(statement.clone());
            }
            let statement = self.client().prepare(&translate(sql))?;
            if self.statements.len() >= MAX_STATEMENTS {
                self.statements.clear();
            }
            self.statements.insert(sql.to_string(), statement.clone());
            Ok(statement)
        }

        fn with_retries<T>(&mut self, mut run: impl FnMut(&mut Self) -> Result<T>) -> Result<T> {
            let mut attempt = 0;
            loop {
                attempt += 1;
                match run(self) {
                    Err(e) if e.is_collision() && attempt < MAX_ATTEMPTS => back_off(attempt),
                    result => return result,
                }
            }
        }

        pub(super) fn execute(&mut self, sql: &str, params: &[Value]) -> Result<usize> {
            let params: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
            self.with_retries(|this| {
                let statement = this.statement(sql)?;
                Ok(this.client().execute(&statement, &params)? as usize)
            })
        }

        pub(super) fn rows(&mut self, sql: &str, params: &[Value]) -> Result<Vec<Row>> {
            let params: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
            self.with_retries(|this| {
                let statement = this.statement(sql)?;
                let rows = this.client().query(&statement, &params)?;
                rows.iter().map(|row| Ok(Row((0..row.len()).map(|i| value_of(row, i)).collect::<Result<_>>()?))).collect()
            })
        }

        /// Runs a step of changing the schema, which can run into another process doing the same.
        /// `IF NOT EXISTS` doesn't stop Postgres objecting if they happen at the same moment, but
        /// trying again sees what the other one did.
        fn migration_step(&mut self, sql: &str) -> Result<()> {
            let mut attempt = 0;
            loop {
                attempt += 1;
                match self.batch(sql) {
                    Err(Error::Postgres(e)) if attempt < MAX_ATTEMPTS && is_migration_collision(&e) => back_off(attempt),
                    result => return result,
                }
            }
        }

        pub(super) fn batch(&mut self, sql: &str) -> Result<()> {
            self.with_retries(|this| Ok(this.client().batch_execute(sql)?))
        }
    }

    impl Drop for Connection {
        fn drop(&mut self) {
            let Some(client) = self.client.take() else { return };
            let mut idle = self.pool.idle.lock().expect("never held across a panic");
            if !client.is_closed() && idle.len() < MAX_IDLE && self.opened.elapsed() < MAX_CONNECTION_AGE {
                idle.push(Idle { client, opened: self.opened });
            } else {
                drop(idle);
                std::thread::spawn(move || drop(client));
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// As when several serverless instances start at once on a new database.
        #[test]
        fn many_processes_can_set_up_a_database_at_once() {
            let Ok(url) = std::env::var("SRV_TEST_DATABASE_URL") else { return };
            let schema = format!("race_{}", std::process::id());
            let mut admin = postgres::Client::connect(&url, postgres::NoTls).unwrap();
            admin.batch_execute(&format!("DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}")).unwrap();
            let separator = if url.contains('?') { '&' } else { '?' };
            let url = format!("{url}{separator}options=-csearch_path%3D{schema}");
            let starting = std::sync::Arc::new(std::sync::Barrier::new(16));
            let tries: Vec<_> = (0..16)
                .map(|_| {
                    let (url, starting) = (url.clone(), starting.clone());
                    std::thread::spawn(move || {
                        starting.wait();
                        Pool::connect(&url, Default::default()).map(|_| ())
                    })
                })
                .collect();
            for attempt in tries {
                attempt.join().unwrap().unwrap();
            }
            let steps: i64 = admin.query_one(&format!("SELECT COUNT(*) FROM {schema}.srv_schema"), &[]).unwrap().get(0);
            assert_eq!(steps as usize, crate::host::POSTGRES_SCHEMA.len());
            admin.batch_execute(&format!("DROP SCHEMA {schema} CASCADE")).unwrap();
        }
    }
}
