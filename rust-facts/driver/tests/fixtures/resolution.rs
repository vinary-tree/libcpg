//! Fixture for the resolution rows: one call of every kind the compiler
//! distinguishes, and variables of types with different marker traits.

use std::cell::Cell;
use std::rc::Rc;

pub trait Shape {
    fn area(&self) -> u32;

    fn describe(&self) -> u32 {
        self.area() + 1
    }
}

pub struct Square(pub u32);

pub struct Circle(pub u32);

impl Shape for Square {
    fn area(&self) -> u32 {
        self.0 * self.0
    }
}

impl Shape for Circle {
    fn area(&self) -> u32 {
        3 * self.0 * self.0
    }

    fn describe(&self) -> u32 {
        self.area()
    }
}

impl Square {
    fn side(&self) -> u32 {
        self.0
    }
}

fn double(value: u32) -> u32 {
    value * 2
}

pub fn exact(square: Square, circle: Circle) -> u32 {
    let free = double(1);
    let inherent = square.side();
    let implemented = square.area();
    let provided = square.describe();
    let overridden = circle.describe();
    free + inherent + implemented + provided + overridden
}

fn open(shape: &dyn Shape) -> u32 {
    shape.area() + shape.describe()
}

fn generic<T: Shape>(shape: &T) -> u32 {
    shape.area()
}

pub fn values(callback: fn(u32) -> u32, text: String) -> usize {
    let add = |value: u32| value + 1;
    let pointer = callback(1);
    let closure = add(pointer);
    let library = text.len();
    library + closure as usize
}

pub fn kinds<T>(count: u32, text: String, shared: Rc<u32>, cell: Cell<u32>, generic: T) -> u32 {
    let number = count;
    let owned = text;
    let counted = shared;
    let interior = cell;
    let unknown = generic;
    let _ = (owned, counted, interior, unknown);
    number
}

async fn leaf() -> u32 {
    1
}

pub async fn pending() -> u32 {
    let future = leaf();
    future.await
}

trait Named {
    fn name_length(&self) -> u32;
}

impl<T: Shape> Named for T {
    fn name_length(&self) -> u32 {
        self.area()
    }
}

pub trait Maker {
    type Made: Shape;

    fn make(&self) -> Self::Made;
}

pub struct Factory;

impl Maker for Factory {
    type Made = Square;

    fn make(&self) -> Square {
        Square(3)
    }
}

impl std::ops::Add for Square {
    type Output = Square;

    fn add(self, other: Square) -> Square {
        Square(self.0 + other.0)
    }
}

pub struct Guard(pub u32);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0 = 0;
    }
}

pub enum List {
    End,
    Link(u32, Box<List>),
}

fn hidden() -> impl Shape {
    Square(4)
}

pub fn indirect(boxed: Box<dyn Shape>, factory: Factory, list: List, guard: Guard) -> u32 {
    let blanket = Square(1).name_length();
    let dereferenced = boxed.area();
    let projected = factory.make().area();
    let summed = (Square(1) + Square(2)).side();
    let opaque = hidden();
    let through_opaque = opaque.area();
    let _ = (list, guard);
    blanket + dereferenced + projected + summed + through_opaque
}

fn made_by<M: Maker>(maker: &M) -> u32 {
    maker.make().area()
}

fn applied<F: Fn(u32) -> u32>(function: F, argument: impl Shape) -> u32 {
    function(argument.area())
}

fn cloned<T: Clone>(value: &T) -> T {
    value.clone()
}

fn formatted(value: u32) -> String {
    format!("{value}")
}

pub fn entry() -> u32 {
    let total = open(&Square(2)) + generic(&Circle(1)) + made_by(&Factory);
    let length = formatted(total).len() as u32;
    applied(double, Square(5)) + cloned(&length)
}

pub async fn holds_shared(shared: Rc<u32>) -> u32 {
    let kept = Rc::clone(&shared);
    let value = leaf().await;
    value + *kept
}
