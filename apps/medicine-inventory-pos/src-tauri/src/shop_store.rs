//! Durable key/value store for the MY SHOP interface.
//!
//! The MY SHOP front end keeps its working data in the WebView (IndexedDB and
//! localStorage). That storage can disappear if WebView data is cleared, so the
//! front end also mirrors every save into this separate SQLite file. It lives
//! next to, but never inside, the pharmacy database, so no existing schema or
//! migration is touched.

use std::path::PathBuf;

use rusqlite::{params, Connection, OptionalExtension};
use tauri::{AppHandle, Manager};

const STORE_FILE: &str = "myshop-store.sqlite";
/// Keys are short names such as "D" or "ls:ff_fg-batch". Values are JSON text.
const MAX_KEY_LEN: usize = 200;
const MAX_VALUE_BYTES: usize = 256 * 1024 * 1024;

fn store_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("Could not access the MY SHOP data folder: {error}"))?;
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("Could not create the MY SHOP data folder: {error}"))?;
    Ok(dir.join(STORE_FILE))
}

fn init(connection: &Connection) -> Result<(), String> {
    connection
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             CREATE TABLE IF NOT EXISTS shop_kv (
                 key TEXT PRIMARY KEY NOT NULL,
                 value TEXT NOT NULL,
                 updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
             );",
        )
        .map_err(|error| format!("Could not prepare the MY SHOP store: {error}"))
}

fn open(app: &AppHandle) -> Result<Connection, String> {
    let connection = Connection::open(store_path(app)?)
        .map_err(|error| format!("Could not open the MY SHOP store: {error}"))?;
    init(&connection)?;
    Ok(connection)
}

fn check_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > MAX_KEY_LEN {
        return Err("Invalid store key.".to_owned());
    }
    Ok(())
}

fn put_value(connection: &Connection, key: &str, value: &str) -> Result<(), String> {
    check_key(key)?;
    if value.len() > MAX_VALUE_BYTES {
        return Err("Value is too large to store.".to_owned());
    }
    connection
        .execute(
            "INSERT INTO shop_kv (key, value, updated_at)
             VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ','now'))
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value],
        )
        .map(|_| ())
        .map_err(|error| format!("Could not save to the MY SHOP store: {error}"))
}

fn get_value(connection: &Connection, key: &str) -> Result<Option<String>, String> {
    check_key(key)?;
    connection
        .query_row("SELECT value FROM shop_kv WHERE key = ?1", params![key], |row| row.get(0))
        .optional()
        .map_err(|error| format!("Could not read the MY SHOP store: {error}"))
}

fn delete_value(connection: &Connection, key: &str) -> Result<(), String> {
    check_key(key)?;
    connection
        .execute("DELETE FROM shop_kv WHERE key = ?1", params![key])
        .map(|_| ())
        .map_err(|error| format!("Could not delete from the MY SHOP store: {error}"))
}

fn list_prefixed(connection: &Connection, prefix: &str) -> Result<Vec<(String, String)>, String> {
    let mut statement = connection
        .prepare("SELECT key, value FROM shop_kv WHERE substr(key, 1, ?2) = ?1 ORDER BY key")
        .map_err(|error| format!("Could not read the MY SHOP store: {error}"))?;
    let rows = statement
        .query_map(params![prefix, prefix.chars().count() as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| format!("Could not read the MY SHOP store: {error}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Could not read the MY SHOP store: {error}"))
}

#[tauri::command]
pub fn shop_store_put(app: AppHandle, key: String, value: String) -> Result<(), String> {
    put_value(&open(&app)?, &key, &value)
}

#[tauri::command]
pub fn shop_store_get(app: AppHandle, key: String) -> Result<Option<String>, String> {
    get_value(&open(&app)?, &key)
}

#[tauri::command]
pub fn shop_store_delete(app: AppHandle, key: String) -> Result<(), String> {
    delete_value(&open(&app)?, &key)
}

/// Returns every (key, value) whose key starts with `prefix`.
#[tauri::command]
pub fn shop_store_list(app: AppHandle, prefix: String) -> Result<Vec<(String, String)>, String> {
    list_prefixed(&open(&app)?, &prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Connection {
        let connection = Connection::open_in_memory().expect("open in-memory store");
        init(&connection).expect("init store");
        connection
    }

    #[test]
    fn put_get_overwrite_and_delete() {
        let connection = memory();
        assert_eq!(get_value(&connection, "D").unwrap(), None);
        put_value(&connection, "D", "{\"a\":1}").unwrap();
        assert_eq!(get_value(&connection, "D").unwrap().as_deref(), Some("{\"a\":1}"));
        put_value(&connection, "D", "{\"a\":2}").unwrap();
        assert_eq!(get_value(&connection, "D").unwrap().as_deref(), Some("{\"a\":2}"));
        delete_value(&connection, "D").unwrap();
        assert_eq!(get_value(&connection, "D").unwrap(), None);
    }

    #[test]
    fn lists_only_matching_prefix() {
        let connection = memory();
        put_value(&connection, "ls:a", "1").unwrap();
        put_value(&connection, "ls:b", "2").unwrap();
        put_value(&connection, "secret:k", "x").unwrap();
        put_value(&connection, "D", "{}").unwrap();
        let rows = list_prefixed(&connection, "ls:").unwrap();
        assert_eq!(rows, vec![("ls:a".to_owned(), "1".to_owned()), ("ls:b".to_owned(), "2".to_owned())]);
    }

    #[test]
    fn rejects_bad_keys() {
        let connection = memory();
        assert!(put_value(&connection, "", "x").is_err());
        assert!(put_value(&connection, &"k".repeat(MAX_KEY_LEN + 1), "x").is_err());
    }
}
