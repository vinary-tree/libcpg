pub struct Meters(u32);

fn helper(value: u32) -> u32 {
    value + 1
}

pub fn branchy(distance: Meters, flag: bool) -> u32 {
    let base = distance.0;
    if flag {
        helper(base)
    } else {
        let mut total = 0;
        let mut index = 0;
        while index < base {
            total += index;
            index += 1;
        }
        total
    }
}

pub fn calls_through(callback: fn(u32) -> u32, seed: u32) -> u32 {
    callback(seed)
}
