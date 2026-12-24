pub struct Admin;

pub struct Store {
    rows: Vec<u32>,
}

pub struct Service {
    policy: Admin,
}

pub trait Policy {
    fn authorize(&self, user: u32) -> bool;
}

impl Policy for Admin {
    fn authorize(&self, user: u32) -> bool {
        user == 0
    }
}

impl Store {
    pub fn delete(&mut self, id: u32) {
        self.rows.push(id);
    }
}

pub fn first(policy: &Admin, db: &mut Store, user: u32, id: u32) {
    if policy.authorize(user) {
        db.delete(id);
    }
}

pub fn second(policy: &Admin, db: &mut Store, user: u32, id: u32) {
    if policy.authorize(user) {
        db.delete(id);
    }
}

pub fn third(policy: &Admin, db: &mut Store, user: u32, id: u32) {
    if policy.authorize(user) {
        db.delete(id);
    }
}

pub fn fourth(policy: &Admin, db: &mut Store, user: u32, id: u32) {
    if policy.authorize(user) {
        db.delete(id);
    }
}

impl Service {
    pub fn fifth(&self, db: &mut Store, user: u32, id: u32) {
        if self.policy.authorize(user) {
            db.delete(id);
        }
    }

    pub fn sixth(&self, db: &mut Store, id: u32) {
        db.delete(id);
    }

    pub fn seventh(&self, db: &mut Store, user: u32, id: u32) {
        if !self.policy.authorize(user) {
            db.delete(id);
        }
    }

    pub fn eighth(&self, db: &mut Store, user: u32, id: u32) {
        self.policy.authorize(user);
        db.delete(id);
    }

    pub fn ninth(&self, db: &mut Store, user: u32, id: u32) {
        if self.policy.authorize(user) || user == 7 {
            db.delete(id);
        }
    }
}
