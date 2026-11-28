//! [`SecretStore`] backed by the system keyring: Secret Service on Linux,
//! Credential Manager on Windows.
//!
//! A Credential Manager entry holds at most 2560 bytes, and `keyring` stores
//! text there as UTF-16, so at most 1280 UTF-16 units.  Microsoft's OAuth
//! tokens are longer than that, so a long value is split: its entry holds
//! only a marker with the number of parts, which live under `<key>#1`,
//! `<key>#2`, ...

use anyhow::{Context, Result};
use async_trait::async_trait;
use keyring::Entry;
use tokushi_core::secrets::SecretStore;

const SERVICE: &str = "tokushi-mail";

/// The most UTF-16 units one entry holds.
#[cfg(windows)]
const MAX_UNITS: usize = 1280;
#[cfg(not(windows))]
const MAX_UNITS: usize = usize::MAX;

/// Starts an entry that only says how many parts follow.  The control
/// character keeps it from looking like a real password.
const PARTS_MARKER: &str = "\u{1}tokushi-parts:";

pub struct KeyringStore;

#[async_trait]
impl SecretStore for KeyringStore {
    async fn get(&self, key: &str) -> Result<Option<String>> {
        let key = key.to_string();
        tokio::task::spawn_blocking(move || get(&Keyring, &key)).await?
    }

    async fn set(&self, key: &str, value: &str) -> Result<()> {
        let (key, value) = (key.to_string(), value.to_string());
        tokio::task::spawn_blocking(move || set(&Keyring, &key, &value, MAX_UNITS)).await?
    }

    async fn delete(&self, key: &str) -> Result<()> {
        let key = key.to_string();
        tokio::task::spawn_blocking(move || delete(&Keyring, &key)).await?
    }
}

/// Single entries, as stored.
trait Entries {
    fn get(&self, key: &str) -> Result<Option<String>>;
    fn set(&self, key: &str, value: &str) -> Result<()>;
    /// Succeeds if there's no such entry.
    fn delete(&self, key: &str) -> Result<()>;
}

struct Keyring;

impl Entries for Keyring {
    fn get(&self, key: &str) -> Result<Option<String>> {
        match Entry::new(SERVICE, key)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<()> {
        Ok(Entry::new(SERVICE, key)?.set_password(value)?)
    }

    fn delete(&self, key: &str) -> Result<()> {
        match Entry::new(SERVICE, key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

fn part_key(key: &str, n: usize) -> String {
    format!("{key}#{n}")
}

/// How many parts an entry's content points to, if it's a marker.
fn part_count(stored: &str) -> Option<usize> {
    stored.strip_prefix(PARTS_MARKER)?.parse().ok()
}

/// `value` in pieces of at most `max_units` UTF-16 units, never splitting a character.
fn split(value: &str, max_units: usize) -> Vec<&str> {
    let (mut parts, mut start, mut units) = (Vec::new(), 0, 0);
    for (i, c) in value.char_indices() {
        if units > 0 && units + c.len_utf16() > max_units {
            parts.push(&value[start..i]);
            (start, units) = (i, 0);
        }
        units += c.len_utf16();
    }
    parts.push(&value[start..]);
    parts
}

fn get(entries: &impl Entries, key: &str) -> Result<Option<String>> {
    let Some(stored) = entries.get(key)? else { return Ok(None) };
    let Some(n) = part_count(&stored) else { return Ok(Some(stored)) };
    let mut value = String::new();
    for i in 1..=n {
        let part = entries.get(&part_key(key, i))?.with_context(|| format!("part {i} of {n} of secret {key} is missing"))?;
        value.push_str(&part);
    }
    Ok(Some(value))
}

fn set(entries: &impl Entries, key: &str, value: &str, max_units: usize) -> Result<()> {
    let old_parts = entries.get(key)?.as_deref().and_then(part_count).unwrap_or(0);
    // A value that starts like a marker is stored as one part, so it isn't read as one.
    let new_parts = if value.encode_utf16().count() <= max_units && !value.starts_with(PARTS_MARKER) {
        entries.set(key, value)?;
        0
    } else {
        let parts = split(value, max_units);
        for (i, part) in parts.iter().enumerate() {
            entries.set(&part_key(key, i + 1), part)?;
        }
        entries.set(key, &format!("{PARTS_MARKER}{}", parts.len()))?;
        parts.len()
    };
    for i in new_parts + 1..=old_parts {
        entries.delete(&part_key(key, i))?;
    }
    Ok(())
}

fn delete(entries: &impl Entries, key: &str) -> Result<()> {
    if let Some(n) = entries.get(key)?.as_deref().and_then(part_count) {
        for i in 1..=n {
            entries.delete(&part_key(key, i))?;
        }
    }
    entries.delete(key)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    const MAX: usize = 8;

    /// Entries that, like Credential Manager, refuse values over `MAX` units.
    #[derive(Default)]
    struct Small(RefCell<BTreeMap<String, String>>);

    impl Entries for Small {
        fn get(&self, key: &str) -> Result<Option<String>> {
            Ok(self.0.borrow().get(key).cloned())
        }
        fn set(&self, key: &str, value: &str) -> Result<()> {
            anyhow::ensure!(value.starts_with(PARTS_MARKER) || value.encode_utf16().count() <= MAX, "too long");
            self.0.borrow_mut().insert(key.into(), value.into());
            Ok(())
        }
        fn delete(&self, key: &str) -> Result<()> {
            self.0.borrow_mut().remove(key);
            Ok(())
        }
    }

    impl Small {
        fn keys(&self) -> Vec<String> {
            self.0.borrow().keys().cloned().collect()
        }
    }

    #[test]
    fn short_values_take_one_entry() {
        let e = Small::default();
        set(&e, "a:password", "hunter2", MAX).unwrap();
        assert_eq!(e.keys(), ["a:password"]);
        assert_eq!(get(&e, "a:password").unwrap().as_deref(), Some("hunter2"));
        assert_eq!(get(&e, "missing").unwrap(), None);
    }

    #[test]
    fn long_values_are_split_and_joined() {
        let e = Small::default();
        let value = "abcdefghijklmnopqrstu";
        set(&e, "a:tokens", value, MAX).unwrap();
        assert_eq!(e.keys(), ["a:tokens", "a:tokens#1", "a:tokens#2", "a:tokens#3"]);
        assert_eq!(get(&e, "a:tokens").unwrap().as_deref(), Some(value));
    }

    #[test]
    fn characters_outside_the_bmp_arent_split() {
        // Each emoji is two UTF-16 units.
        let value = "a😀😀😀😀😀";
        let parts = split(value, MAX);
        assert_eq!(parts, ["a😀😀😀", "😀😀"]);
        let e = Small::default();
        set(&e, "k", value, MAX).unwrap();
        assert_eq!(get(&e, "k").unwrap().as_deref(), Some(value));
    }

    #[test]
    fn leftover_parts_are_removed() {
        let e = Small::default();
        set(&e, "k", &"x".repeat(30), MAX).unwrap();
        set(&e, "k", &"y".repeat(10), MAX).unwrap();
        assert_eq!(e.keys(), ["k", "k#1", "k#2"]);
        assert_eq!(get(&e, "k").unwrap().unwrap(), "y".repeat(10));
        set(&e, "k", "short", MAX).unwrap();
        assert_eq!(e.keys(), ["k"]);
        assert_eq!(get(&e, "k").unwrap().as_deref(), Some("short"));
    }

    #[test]
    fn delete_removes_every_part() {
        let e = Small::default();
        set(&e, "k", &"x".repeat(30), MAX).unwrap();
        set(&e, "other", "keep", MAX).unwrap();
        delete(&e, "k").unwrap();
        assert_eq!(e.keys(), ["other"]);
        delete(&e, "k").unwrap();
    }

    #[test]
    fn a_value_that_looks_like_a_marker_survives() {
        let e = Small::default();
        let value = format!("{PARTS_MARKER}2");
        set(&e, "k", &value, usize::MAX).unwrap();
        assert_eq!(get(&e, "k").unwrap(), Some(value));
    }

    #[test]
    fn a_missing_part_is_an_error() {
        let e = Small::default();
        set(&e, "k", &"x".repeat(30), MAX).unwrap();
        e.delete("k#2").unwrap();
        assert!(get(&e, "k").is_err());
    }
}
