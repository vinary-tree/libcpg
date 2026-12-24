pub struct Pair {
    pub left: String,
    pub right: String,
}

pub fn lexical(mut text: String) -> usize {
    let view = &text;
    let length = view.len();
    text.push('x');
    length
}

pub fn reborrow(values: &mut Vec<u32>) -> u32 {
    let first = &mut *values;
    first.push(1);
    values.push(2);
    values.len() as u32
}

pub fn two_phase(mut values: Vec<usize>) -> usize {
    values.push(values.len());
    values.len()
}

pub fn fields(mut pair: Pair) -> usize {
    let left = &mut pair.left;
    let right = &pair.right;
    left.push_str(right);
    pair.left.len()
}

pub fn looped(mut values: Vec<u32>) -> u32 {
    let mut total = 0;
    for index in 0..3 {
        let last = &values;
        total += last.len() as u32 + index;
        values.push(index);
    }
    total
}

pub fn alternating(mut values: Vec<u32>) -> u32 {
    let mut total = 0;
    for index in 0..3 {
        let last = &values;
        total += last.len() as u32;
        let edit = &mut values;
        edit.push(index);
    }
    total
}

pub fn reassigned(mut left: String, mut right: String) -> usize {
    let mut view = &mut left;
    view.push('a');
    let other = &mut left;
    other.push('b');
    view = &mut right;
    view.push('c');
    right.len()
}

pub fn escapes(pair: &mut Pair) -> &mut String {
    &mut pair.left
}

pub fn captured(mut count: u32) -> u32 {
    let mut bump = || count += 1;
    bump();
    count
}

pub fn branches(flag: bool, mut text: String) -> usize {
    let view = &text;
    if flag {
        return view.len();
    }
    text.push('y');
    text.len()
}

async fn leaf() {}

pub async fn across(text: String) -> usize {
    let view = &text;
    leaf().await;
    view.len()
}

pub async fn moved_before(text: String) -> usize {
    let length = text.len();
    drop(text);
    leaf().await;
    length
}
