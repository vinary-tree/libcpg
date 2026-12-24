pub struct Pair {
    pub left: u32,
    pub right: String,
}

pub fn field_copy_then_reuse(pair: Pair) -> usize {
    let count = pair.left;
    let text = pair.right;
    count as usize + text.len()
}

pub fn field_move(pair: Pair) -> String {
    let text = pair.right;
    text
}

pub fn shared_borrow(text: String) -> usize {
    let view = &text;
    view.len()
}

pub fn mutable_borrow(mut text: String) -> usize {
    let slot = &mut text;
    slot.push('x');
    text.len()
}

pub fn receiver(mut items: Vec<u32>, text: String) -> usize {
    items.push(1);
    text.len() + items.len()
}

pub struct Names {
    pub first: String,
    pub last: String,
}

pub fn two_field_moves(names: Names) -> usize {
    let first = names.first;
    let last = names.last;
    first.len() + last.len()
}

pub enum Shape {
    Square(u32),
    Named(String),
}

pub fn variant_field(shape: Shape) -> usize {
    match shape {
        Shape::Square(side) => side as usize,
        Shape::Named(name) => name.len(),
    }
}

pub fn indexed(values: [u32; 3], position: usize) -> u32 {
    let chosen = values[position];
    chosen
}

pub fn slice_pattern(values: [String; 3]) -> usize {
    let [first, rest @ ..] = values;
    first.len() + rest.len()
}

pub struct Guard(pub String);

impl Drop for Guard {
    fn drop(&mut self) {}
}

pub fn scoped(flag: bool) -> usize {
    let guard = Guard(String::new());
    let length = {
        let inner = String::from("x");
        inner.len()
    };
    if flag {
        drop(guard);
        return length;
    }
    length + guard.0.len()
}

pub fn captures(mut count: u32, text: String, pair: Pair) -> usize {
    let read = || text.len();
    let mut bump = || count += 1;
    bump();
    let size = read();
    let taken = move || pair.right;
    size + taken().len() + count as usize
}

pub async fn leaf(value: u32) -> u32 {
    value + 1
}

pub async fn held(text: String) -> usize {
    let guard = text.clone();
    let got = leaf(1).await;
    guard.len() + got as usize
}

pub async fn nested(text: String) -> usize {
    let inner = async move { text.len() };
    let first = inner.await;
    let guard = String::new();
    drop(guard);
    first + leaf(2).await as usize
}
