pub struct Meters(u32);

impl Clone for Meters {
    fn clone(&self) -> Self {
        Meters(self.0)
    }
}

impl Copy for Meters {}

pub struct Token(u32);

pub fn copy_then_reuse(distance: Meters) -> u32 {
    let first = distance;
    let second = distance;
    first.0 + second.0
}

pub fn move_once(token: Token) -> u32 {
    let owned = token;
    owned.0
}
