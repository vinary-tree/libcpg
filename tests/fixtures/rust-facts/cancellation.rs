pub struct Guard(u32);

impl Drop for Guard {
    fn drop(&mut self) {}
}

async fn leaf() -> u32 {
    1
}

pub async fn checkpoint(text: String, count: u32) -> usize {
    let guard = Guard(count);
    let scratch = String::from("done");
    drop(scratch);
    let first = leaf().await;
    let size = text.len() + first as usize;
    drop(guard);
    let second = leaf().await;
    size + second as usize + text.len()
}

pub async fn generic<T: Clone>(value: T) -> T {
    let copy = value.clone();
    leaf().await;
    copy
}

pub async fn plain(count: u32) -> u32 {
    let doubled = count * 2;
    leaf().await + doubled
}
