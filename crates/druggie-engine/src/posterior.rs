//! The posterior: joint draws of every model coordinate, forged offline from
//! the ledger's evidence and bound to the ledger by its seal.

use std::fmt::{self, Display, Formatter};

use crate::{ensemble::normal, ledger::Seal, model::Model};

const EMBEDDED: Option<&[u8]> = include!(concat!(env!("OUT_DIR"), "/posterior.rs"));
const MAGIC: &[u8; 8] = b"DRUGPOST";
const HEADER: usize = MAGIC.len() + 32 + 4 + 4;

/// Why no posterior can serve a ledger.
#[derive(Debug, Eq, PartialEq)]
pub enum Fault {
    /// This build carries no posterior.
    Absent,
    /// The bytes are not a posterior.
    Corrupt,
    /// The posterior was forged from another ledger or another model.
    Stale { forged: Seal, ledger: Seal },
}

impl Display for Fault {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => formatter.write_str("no posterior has been forged for this build"),
            Self::Corrupt => formatter.write_str("the posterior artifact is corrupt"),
            Self::Stale { forged, ledger } => write!(
                formatter,
                "the posterior was forged under seal {forged}, but the ledger's seal is {ledger}"
            ),
        }
    }
}

impl std::error::Error for Fault {}

/// Joint posterior draws, one row per draw and one column per coordinate.
#[derive(Clone, Debug, PartialEq)]
pub struct Posterior {
    seal: Seal,
    coordinates: usize,
    draws: Vec<f32>,
}

impl Posterior {
    /// # Panics
    ///
    /// Panics when `draws` is not a whole number of rows.
    pub fn new(seal: Seal, coordinates: usize, draws: Vec<f32>) -> Self {
        assert!(
            coordinates > 0 && draws.len().is_multiple_of(coordinates),
            "a posterior is whole rows of coordinates"
        );
        Self {
            seal,
            coordinates,
            draws,
        }
    }

    /// Draws from the prior alone: what the model holds before any study is
    /// weighed.
    pub fn prior(seal: Seal, model: &Model, draws: usize, seed: u64) -> Self {
        let values = (0..draws)
            .flat_map(|draw| {
                model.laws().iter().enumerate().map(move |(index, law)| {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "the posterior is stored at single precision by design"
                    )]
                    let coordinate = law.draw(normal([seed, draw as u64, index as u64])) as f32;
                    coordinate
                })
            })
            .collect();
        Self::new(seal, model.keys().len(), values)
    }

    /// The posterior this build carries, proven to belong to `seal` and `model`.
    pub fn embedded(seal: Seal, model: &Model) -> Result<Self, Fault> {
        let posterior = Self::decode(EMBEDDED.ok_or(Fault::Absent)?)?;
        if posterior.seal == seal && posterior.coordinates == model.keys().len() {
            Ok(posterior)
        } else {
            Err(Fault::Stale {
                forged: posterior.seal,
                ledger: seal,
            })
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER + 4 * self.draws.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(self.seal.bytes());
        for count in [self.coordinates, self.len()] {
            let Ok(count) = u32::try_from(count) else {
                unreachable!("a posterior holds far fewer than 2^32 rows or columns")
            };
            bytes.extend_from_slice(&count.to_le_bytes());
        }
        for value in &self.draws {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Fault> {
        let (header, body) = bytes.split_at_checked(HEADER).ok_or(Fault::Corrupt)?;
        let (magic, header) = header.split_at(MAGIC.len());
        let (seal, counts) = header.split_at(32);
        let count = |at: usize| {
            <[u8; 4]>::try_from(&counts[at..at + 4])
                .map(|bytes| u32::from_le_bytes(bytes) as usize)
                .map_err(|_| Fault::Corrupt)
        };
        let (coordinates, rows) = (count(0)?, count(4)?);
        if magic != MAGIC || coordinates == 0 || body.len() != 4 * coordinates * rows {
            return Err(Fault::Corrupt);
        }
        let seal = <[u8; 32]>::try_from(seal).map_err(|_| Fault::Corrupt)?;
        let draws = body
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_le_bytes(*chunk))
            .collect();
        Ok(Self {
            seal: Seal::from_bytes(seal),
            coordinates,
            draws,
        })
    }

    pub const fn seal(&self) -> Seal {
        self.seal
    }

    /// Number of draws.
    pub fn len(&self) -> usize {
        self.draws.len() / self.coordinates
    }

    pub fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }

    /// The coordinates of one draw.
    pub fn draw(&self, index: usize) -> &[f32] {
        &self.draws[index * self.coordinates..][..self.coordinates]
    }
}

#[cfg(test)]
mod tests;
