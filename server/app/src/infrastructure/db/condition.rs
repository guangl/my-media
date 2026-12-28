//! Boolean expressions over trusted column references and bind slots.
use std::ops::{BitAnd, BitOr, Not};

#[derive(Clone)]
pub(crate) struct Expr(pub(crate) String);
impl From<bool> for Expr {
    fn from(value: bool) -> Self {
        Self(value.to_string())
    }
}
impl BitAnd for Expr {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self(format!("({} AND {})", self.0, rhs.0))
    }
}
impl BitOr for Expr {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(format!("({} OR {})", self.0, rhs.0))
    }
}
impl Not for Expr {
    type Output = Self;
    fn not(self) -> Self {
        Self(format!("(NOT {})", self.0))
    }
}
pub(crate) fn expr(s: &str) -> Expr {
    Expr(format!("({s})"))
}
