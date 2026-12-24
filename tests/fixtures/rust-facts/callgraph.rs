//! Calls whose target differs between a name-based reading of the source
//! and the compiler's resolution.
//!
//! Published with the place-use profile; see `README.md` in this directory.

pub struct Stack {
    items: Vec<u32>,
}

impl Stack {
    /// Only one function in this file is named `len`, so a name-based
    /// resolver takes the call below for a call of this method by itself.
    /// The compiler resolves it to `Vec::len`, outside the file.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Both readings agree: this calls `Stack::len`.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub enum Expr {
    Leaf(u32),
    Twice(Box<Expr>),
}

pub trait Eval {
    fn eval(&self) -> u32;
}

impl Eval for u32 {
    fn eval(&self) -> u32 {
        *self
    }
}

impl Eval for Expr {
    /// Calls `double`, which calls this method back.
    fn eval(&self) -> u32 {
        match self {
            Expr::Leaf(value) => value.eval(),
            Expr::Twice(inner) => double(inner),
        }
    }
}

/// Two functions in this file are named `eval`, so a name-based resolver
/// cannot say which one this calls. The compiler resolves it to the
/// implementation for `Expr`, which makes `double` and that method
/// mutually recursive.
pub fn double(expr: &Expr) -> u32 {
    expr.eval() + expr.eval()
}

/// Both readings agree: this function calls itself.
pub fn countdown(n: u32) -> u32 {
    if n == 0 { 0 } else { countdown(n - 1) }
}

/// A call through a trait object. The compiler lists the candidate
/// implementations and names no single one.
pub fn through_object(value: &dyn Eval) -> u32 {
    value.eval()
}

/// No call at all.
pub fn constant() -> u32 {
    7
}
