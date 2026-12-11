// The app's own database. Migrations are append-only once shipped, like the desktop's.
import { openDatabaseSync, type SQLiteDatabase } from 'expo-sqlite';

const MIGRATIONS: string[] = [
  `CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
   CREATE TABLE accounts (
     fingerprint TEXT PRIMARY KEY, public_key TEXT NOT NULL, username TEXT, created_at INTEGER NOT NULL
   );
   CREATE TABLE follows (
     url TEXT PRIMARY KEY, title TEXT NOT NULL, description TEXT NOT NULL, link TEXT NOT NULL, image TEXT
   );
   CREATE TABLE downloads (
     id TEXT PRIMARY KEY, feed_url TEXT NOT NULL, guid TEXT, title TEXT NOT NULL, feed_title TEXT NOT NULL,
     file TEXT NOT NULL, thumbnail TEXT, size INTEGER NOT NULL, created_at INTEGER NOT NULL
   );
   CREATE TABLE feed_cache (url TEXT PRIMARY KEY, fetched_at INTEGER NOT NULL, feed TEXT NOT NULL);
   CREATE TABLE trusted_http (authority TEXT PRIMARY KEY);`,
];

let opened: SQLiteDatabase | null = null;

export function db(): SQLiteDatabase {
  if (opened) return opened;
  const database = openDatabaseSync('srv.db');
  database.execSync('PRAGMA journal_mode = WAL;');
  const version = database.getFirstSync<{ user_version: number }>('PRAGMA user_version')?.user_version ?? 0;
  for (let v = version; v < MIGRATIONS.length; v++) {
    database.withTransactionSync(() => {
      database.execSync(MIGRATIONS[v]);
      database.execSync(`PRAGMA user_version = ${v + 1}`);
    });
  }
  opened = database;
  return database;
}
