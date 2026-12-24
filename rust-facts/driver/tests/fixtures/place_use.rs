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
