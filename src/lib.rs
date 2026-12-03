// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-apt-mint: apt mint component model.
//!
//! Real implementation: mints, events, validation, deterministic storage.
//! Replaces the placeholder stub.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mint {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub subject: String,
    pub detail: String,
    pub timestamp: u64,
}

#[derive(Debug)]
pub enum AptMintError {
    EmptyMintName,
    DuplicateMint(String),
    EmptyEventSubject,
    /// Filesystem failure during persistence.
    Io(std::io::Error),
    /// A malformed line in the store file (1-based line number).
    CorruptLine(usize),
}

impl fmt::Display for AptMintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyMintName => write!(f, "mint name must not be empty"),
            Self::DuplicateMint(id) => write!(f, "duplicate mint {:?}", id),
            Self::EmptyEventSubject => write!(f, "event subject must not be empty"),
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::CorruptLine(n) => write!(f, "corrupt store line {n}"),
        }
    }
}

impl std::error::Error for AptMintError {}

pub struct AptMint {
    pub name: String,
    mints: BTreeMap<String, Mint>,
    events: BTreeMap<String, Event>,
}

impl AptMint {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            mints: BTreeMap::new(),
            events: BTreeMap::new(),
        }
    }

    pub fn add_mint(&mut self, item: Mint) -> Result<(), AptMintError> {
        if item.name.trim().is_empty() {
            return Err(AptMintError::EmptyMintName);
        }
        let id = item.id.clone();
        if self.mints.contains_key(&id) {
            return Err(AptMintError::DuplicateMint(id.clone()));
        }
        self.mints.insert(id, item);
        Ok(())
    }

    pub fn mint_count(&self) -> usize {
        self.mints.len()
    }

    pub fn get_mint(&self, id: &str) -> Option<&Mint> {
        self.mints.get(id)
    }

    /// Iterate all mints in deterministic (id-sorted) order.
    pub fn mints(&self) -> impl Iterator<Item = &Mint> {
        self.mints.values()
    }

    pub fn add_event(&mut self, event: Event) -> Result<(), AptMintError> {
        if event.subject.trim().is_empty() {
            return Err(AptMintError::EmptyEventSubject);
        }
        self.events.insert(event.id.clone(), event);
        Ok(())
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    pub fn get_event(&self, id: &str) -> Option<&Event> {
        self.events.get(id)
    }

    /// Iterate all events in deterministic (id-sorted) order.
    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.events.values()
    }

    /// Persist mints and events to `path` in a tab-separated text format.
    /// Field tabs/newlines are flattened to spaces on write.
    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        let flat = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let mut out = String::new();
        for m in self.mints.values() {
            out.push_str(&format!(
                "M\t{}\t{}\t{}\t{}\n",
                flat(&m.id),
                flat(&m.name),
                flat(&m.kind),
                flat(&m.detail)
            ));
        }
        for e in self.events.values() {
            out.push_str(&format!(
                "E\t{}\t{}\t{}\t{}\n",
                flat(&e.id),
                flat(&e.subject),
                flat(&e.detail),
                e.timestamp
            ));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, out)
    }

    /// Load mints and events previously written by [`AptMint::save_to`].
    /// Missing files yield an empty store; malformed lines are rejected.
    pub fn load_from(path: &std::path::Path) -> Result<Self, AptMintError> {
        let mut store = Self::new("default");
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(store),
            Err(e) => {
                return Err(AptMintError::Io(e));
            }
        };
        for (lineno, line) in text.lines().enumerate() {
            let bad = || AptMintError::CorruptLine(lineno + 1);
            let fields: Vec<&str> = line.split('\t').collect();
            match fields.as_slice() {
                ["M", id, name, kind, detail] => {
                    store
                        .add_mint(Mint {
                            id: (*id).into(),
                            name: (*name).into(),
                            kind: (*kind).into(),
                            detail: (*detail).into(),
                        })
                        .map_err(|_| bad())?;
                }
                ["E", id, subject, detail, ts] => {
                    let timestamp = ts.parse::<u64>().map_err(|_| bad())?;
                    store
                        .add_event(Event {
                            id: (*id).into(),
                            subject: (*subject).into(),
                            detail: (*detail).into(),
                            timestamp,
                        })
                        .map_err(|_| bad())?;
                }
                _ => return Err(bad()),
            }
        }
        Ok(store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_mint(id: &str, name: &str) -> Mint {
        Mint {
            id: id.into(),
            name: name.into(),
            kind: "default".into(),
            detail: String::new(),
        }
    }

    #[test]
    fn test_create() {
        let m = AptMint::new("AptMint");
        assert_eq!(m.name, "AptMint");
        assert_eq!(m.mint_count(), 0);
        assert_eq!(m.event_count(), 0);
    }

    #[test]
    fn test_add_mint() {
        let mut m = AptMint::new("AptMint");
        m.add_mint(sample_mint("a1", "Alpha")).unwrap();
        assert_eq!(m.mint_count(), 1);
        assert!(m.get_mint("a1").is_some());
    }

    #[test]
    fn test_empty_name_rejected() {
        let mut m = AptMint::new("AptMint");
        assert!(m.add_mint(sample_mint("x", "   ")).is_err());
    }

    #[test]
    fn test_duplicate_rejected() {
        let mut m = AptMint::new("AptMint");
        m.add_mint(sample_mint("x", "One")).unwrap();
        assert!(m.add_mint(sample_mint("x", "Two")).is_err());
    }

    #[test]
    fn test_event_validation() {
        let mut m = AptMint::new("AptMint");
        let bad = Event {
            id: "e1".into(),
            subject: "".into(),
            detail: String::new(),
            timestamp: 0,
        };
        assert!(m.add_event(bad).is_err());
        let good = Event {
            id: "e1".into(),
            subject: "boot".into(),
            detail: String::new(),
            timestamp: 1,
        };
        m.add_event(good).unwrap();
        assert_eq!(m.event_count(), 1);
    }

    #[test]
    fn persistence_roundtrip() {
        // Arrange
        let dir = std::env::temp_dir().join(format!("aptmint-{}", std::process::id()));
        let path = dir.join("store.db");
        let mut m = AptMint::new("AptMint");
        m.add_mint(Mint {
            id: "m1".into(),
            name: "Repo".into(),
            kind: "deb".into(),
            detail: "main".into(),
        })
        .unwrap();
        m.add_event(Event {
            id: "e1".into(),
            subject: "sync".into(),
            detail: String::new(),
            timestamp: 42,
        })
        .unwrap();
        // Act
        m.save_to(&path).unwrap();
        let loaded = AptMint::load_from(&path).unwrap();
        // Assert
        assert_eq!(loaded.mint_count(), 1);
        assert_eq!(loaded.event_count(), 1);
        assert_eq!(loaded.get_mint("m1").unwrap().name, "Repo");
        assert_eq!(loaded.get_event("e1").unwrap().timestamp, 42);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_missing_file_is_empty() {
        let path = std::env::temp_dir().join("aptmint-nonexistent-xyz.db");
        let m = AptMint::load_from(&path).unwrap();
        assert_eq!(m.mint_count(), 0);
    }
}
