pub struct Pair {
    pub left: String,
    pub right: String,
}

pub fn through_macro(pair: Pair) -> usize {
    let copied = pair.left.len();
    let items = vec![copied, pair.right.len()];
    assert!(items.len() == 2, "two items");
    items.len()
}

pub fn desugared(values: Vec<u32>) -> Option<u32> {
    let mut total = 0;
    for value in &values {
        total += *value;
    }
    let first = values.first()?;
    Some(total + *first)
}

pub fn captures(mut count: u32) -> u32 {
    let mut bump = || count += 1;
    bump();
    count
}

async fn leaf() -> u32 {
    1
}

pub async fn waits(text: String) -> usize {
    let view = &text;
    let extra = leaf().await;
    view.len() + extra as usize
}
