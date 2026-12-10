//! The host's database, whichever one it is. Queries are written once, in the SQL SQLite and
//! Postgres share, with `?1`-style parameters, through an API shaped like rusqlite's.
//!
//! Rows are read in full and values converted to a few plain types, as nothing here reads enough
//! at once for that to matter, and it keeps the two databases from leaking into the code using them.
use rusqlite::{Connection, types::{ToSqlOutput, ValueRef}};
use std::{cell::Cell, fmt};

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

/// A connection to the database, on one thread at a time.
pub struct Database {
    backend: Backend,
    in_transaction: Cell<bool>,
}

enum Backend {
    Sqlite(Connection),
}

impl Database {
    pub(crate) fn sqlite(connection: Connection) -> Self {
        Self { backend: Backend::Sqlite(connection), in_transaction: Cell::new(false) }
    }

    /// The SQLite connection underneath, for tests that look past this API.
    #[cfg(test)]
    pub(crate) fn as_sqlite(&self) -> Option<&Connection> {
        match &self.backend {
            Backend::Sqlite(connection) => Some(connection),
        }
    }

    /// Runs a statement, returning how many rows it changed.
    pub fn execute(&self, sql: &str, params: impl Params) -> Result<usize> {
        match &self.backend {
            Backend::Sqlite(connection) => {
                Ok(connection.execute(sql, rusqlite::params_from_iter(params.into_values()))?)
            }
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
    pub fn transaction<T, E: From<Error>>(&self, body: impl Fn(&Self) -> std::result::Result<T, E>) -> std::result::Result<T, E> {
        self.batch("BEGIN")?;
        self.in_transaction.set(true);
        let result = body(self);
        self.in_transaction.set(false);
        match result {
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
