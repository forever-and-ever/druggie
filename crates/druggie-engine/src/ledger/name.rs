//! Typed identifiers and the tables they key.

use serde::{Deserialize, Deserializer};
use std::{
    cmp::Ordering,
    collections::HashMap,
    fmt::{self, Debug, Display, Formatter},
    hash::{Hash, Hasher},
    marker::PhantomData,
    ops::Index,
};

use super::Fault;

/// The identifier of one `T` in the ledger. A name of one kind cannot stand
/// where another kind is expected.
pub struct Name<T> {
    text: Box<str>,
    kind: PhantomData<fn() -> T>,
}

impl<T> Name<T> {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            kind: PhantomData,
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl<T> Clone for Name<T> {
    fn clone(&self) -> Self {
        Self {
            text: self.text.clone(),
            kind: PhantomData,
        }
    }
}

impl<T> PartialEq for Name<T> {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl<T> Eq for Name<T> {}

impl<T> PartialOrd for Name<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<T> Ord for Name<T> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.text.cmp(&other.text)
    }
}

impl<T> Hash for Name<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

impl<T> Debug for Name<T> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        Debug::fmt(&self.text, formatter)
    }
}

impl<T> Display for Name<T> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

impl<'de, T> Deserialize<'de> for Name<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(Self {
            text: text.into_boxed_str(),
            kind: PhantomData,
        })
    }
}

/// A ledger record that other records cite by name.
pub trait Entry: Sized {
    /// The noun faults use for this kind of record.
    const KIND: &'static str;

    fn name(&self) -> &Name<Self>;
}

/// Every record of one kind, in ledger order, addressable by name or position.
#[derive(Debug)]
pub struct Table<T> {
    rows: Vec<T>,
    positions: HashMap<Name<T>, usize>,
}

impl<T: Entry> Table<T> {
    /// # Errors
    ///
    /// Returns a fault when two records share a name.
    pub fn gather(rows: Vec<T>) -> Result<Self, Fault> {
        let mut positions = HashMap::with_capacity(rows.len());
        for (position, row) in rows.iter().enumerate() {
            if positions.insert(row.name().clone(), position).is_some() {
                return Err(Fault::Duplicate {
                    kind: T::KIND,
                    name: row.name().to_string(),
                });
            }
        }
        Ok(Self { rows, positions })
    }

    pub fn position(&self, name: &Name<T>) -> Option<usize> {
        self.positions.get(name).copied()
    }

    pub fn get(&self, name: &Name<T>) -> Option<&T> {
        self.position(name).map(|position| &self.rows[position])
    }

    /// The position of a record the audit has proven present.
    ///
    /// # Panics
    ///
    /// Panics when the record is absent, which an audited ledger cannot cause.
    pub fn place(&self, name: &Name<T>) -> usize {
        let Some(position) = self.position(name) else {
            unreachable!(
                "an audited ledger cites only what it holds: {} {name}",
                T::KIND
            )
        };
        position
    }

    /// The position of a record that `referrer` requires to exist.
    ///
    /// # Errors
    ///
    /// Returns a fault naming the absent record and what cited it.
    pub fn require(&self, name: &Name<T>, referrer: impl Display) -> Result<usize, Fault> {
        self.position(name).ok_or_else(|| Fault::Missing {
            kind: T::KIND,
            name: name.to_string(),
            referrer: referrer.to_string(),
        })
    }
}

impl<T> Table<T> {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.rows.iter()
    }
}

impl<T> Index<usize> for Table<T> {
    type Output = T;

    fn index(&self, position: usize) -> &T {
        &self.rows[position]
    }
}

impl<'a, T> IntoIterator for &'a Table<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}
