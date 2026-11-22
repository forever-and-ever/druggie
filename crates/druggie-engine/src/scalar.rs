//! The scalar in which the kinetics are written.
//!
//! One implementation of the model serves three callers: `f64` evaluates one
//! person, [`Dual`] carries the gradient the evidence synthesis needs, and
//! [`Lanes`] advances several Twins per instruction.

use std::{
    array,
    ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign},
};

/// A field of real-valued quantities closed under the operations the model uses.
pub trait Real:
    Copy
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Neg<Output = Self>
    + AddAssign
    + SubAssign
{
    const ZERO: Self;
    const ONE: Self;

    /// Embed an exact constant.
    fn lift(value: f64) -> Self;

    /// Multiply by an exact constant.
    #[must_use]
    fn scale(self, factor: f64) -> Self;

    #[must_use]
    fn exp(self) -> Self;

    #[must_use]
    fn ln(self) -> Self;

    #[must_use]
    fn sqrt(self) -> Self;

    /// Least and greatest primal value carried.
    fn span(self) -> (f64, f64);

    /// Greatest primal magnitude carried; the norm numerical error is judged in.
    fn magnitude(self) -> f64 {
        let (least, greatest) = self.span();
        least.abs().max(greatest.abs())
    }
}

impl Real for f64 {
    const ZERO: Self = 0.0;
    const ONE: Self = 1.0;

    fn lift(value: f64) -> Self {
        value
    }

    fn scale(self, factor: f64) -> Self {
        self * factor
    }

    fn exp(self) -> Self {
        Self::exp(self)
    }

    fn ln(self) -> Self {
        Self::ln(self)
    }

    fn sqrt(self) -> Self {
        Self::sqrt(self)
    }

    fn span(self) -> (f64, f64) {
        (self, self)
    }
}

/// A value with its partial derivatives in `K` seeded directions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dual<const K: usize> {
    pub value: f64,
    pub slope: [f64; K],
}

impl<const K: usize> Dual<K> {
    /// The independent variable occupying direction `slot`.
    ///
    /// # Panics
    ///
    /// Panics when `slot` is not below `K`.
    pub fn variable(value: f64, slot: usize) -> Self {
        let mut slope = [0.0; K];
        slope[slot] = 1.0;
        Self { value, slope }
    }

    fn chain(self, value: f64, derivative: f64) -> Self {
        Self {
            value,
            slope: self.slope.map(|slope| slope * derivative),
        }
    }
}

impl<const K: usize> Add for Dual<K> {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            value: self.value + other.value,
            slope: array::from_fn(|slot| self.slope[slot] + other.slope[slot]),
        }
    }
}

impl<const K: usize> Sub for Dual<K> {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self {
            value: self.value - other.value,
            slope: array::from_fn(|slot| self.slope[slot] - other.slope[slot]),
        }
    }
}

impl<const K: usize> Mul for Dual<K> {
    type Output = Self;

    #[expect(clippy::suspicious_arithmetic_impl, reason = "the product rule sums")]
    fn mul(self, other: Self) -> Self {
        Self {
            value: self.value * other.value,
            slope: array::from_fn(|slot| {
                self.slope[slot] * other.value + other.slope[slot] * self.value
            }),
        }
    }
}

impl<const K: usize> Div for Dual<K> {
    type Output = Self;

    #[expect(
        clippy::suspicious_arithmetic_impl,
        reason = "the quotient rule subtracts and multiplies"
    )]
    fn div(self, other: Self) -> Self {
        let value = self.value / other.value;
        Self {
            value,
            slope: array::from_fn(|slot| {
                (self.slope[slot] - other.slope[slot] * value) / other.value
            }),
        }
    }
}

impl<const K: usize> Neg for Dual<K> {
    type Output = Self;

    fn neg(self) -> Self {
        self.chain(-self.value, -1.0)
    }
}

impl<const K: usize> AddAssign for Dual<K> {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl<const K: usize> SubAssign for Dual<K> {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}

impl<const K: usize> Real for Dual<K> {
    const ZERO: Self = Self {
        value: 0.0,
        slope: [0.0; K],
    };
    const ONE: Self = Self {
        value: 1.0,
        slope: [0.0; K],
    };

    fn lift(value: f64) -> Self {
        Self {
            value,
            slope: [0.0; K],
        }
    }

    fn scale(self, factor: f64) -> Self {
        self.chain(self.value * factor, factor)
    }

    fn exp(self) -> Self {
        let value = self.value.exp();
        self.chain(value, value)
    }

    fn ln(self) -> Self {
        self.chain(self.value.ln(), self.value.recip())
    }

    fn sqrt(self) -> Self {
        let value = self.value.sqrt();
        self.chain(value, 0.5 / value)
    }

    fn span(self) -> (f64, f64) {
        (self.value, self.value)
    }
}

/// `L` independent values advanced together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lanes<const L: usize>(pub [f64; L]);

impl<const L: usize> Lanes<L> {
    fn zip(self, other: Self, operation: impl Fn(f64, f64) -> f64) -> Self {
        Self(array::from_fn(|lane| {
            operation(self.0[lane], other.0[lane])
        }))
    }
}

impl<const L: usize> Add for Lanes<L> {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        self.zip(other, |left, right| left + right)
    }
}

impl<const L: usize> Sub for Lanes<L> {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        self.zip(other, |left, right| left - right)
    }
}

impl<const L: usize> Mul for Lanes<L> {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        self.zip(other, |left, right| left * right)
    }
}

impl<const L: usize> Div for Lanes<L> {
    type Output = Self;

    fn div(self, other: Self) -> Self {
        self.zip(other, |left, right| left / right)
    }
}

impl<const L: usize> Neg for Lanes<L> {
    type Output = Self;

    fn neg(self) -> Self {
        Self(self.0.map(|value| -value))
    }
}

impl<const L: usize> AddAssign for Lanes<L> {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl<const L: usize> SubAssign for Lanes<L> {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}

impl<const L: usize> Real for Lanes<L> {
    const ZERO: Self = Self([0.0; L]);
    const ONE: Self = Self([1.0; L]);

    fn lift(value: f64) -> Self {
        Self([value; L])
    }

    fn scale(self, factor: f64) -> Self {
        Self(self.0.map(|value| value * factor))
    }

    fn exp(self) -> Self {
        Self(self.0.map(f64::exp))
    }

    fn ln(self) -> Self {
        Self(self.0.map(f64::ln))
    }

    fn sqrt(self) -> Self {
        Self(self.0.map(f64::sqrt))
    }

    fn span(self) -> (f64, f64) {
        self.0.iter().fold(
            (f64::INFINITY, f64::NEG_INFINITY),
            |(least, greatest), &value| (least.min(value), greatest.max(value)),
        )
    }
}
