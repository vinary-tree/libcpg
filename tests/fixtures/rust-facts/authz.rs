pub struct Admin;

pub const GUEST: u32 = 9;

pub struct Store {
    rows: Vec<u32>,
}

pub struct Service {
    policy: Admin,
    backup: Admin,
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

pub fn baseline(policy: &Admin, db: &mut Store, user: u32, id: u32) {
    if policy.authorize(user) {
        db.delete(id);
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

pub fn peer_six(policy: &Admin, db: &mut Store, user: u32, id: u32) {
    if policy.authorize(user) {
        db.delete(id);
    }
}

pub fn peer_seven(policy: &Admin, db: &mut Store, user: u32, id: u32) {
    if policy.authorize(user) {
        db.delete(id);
    }
}

pub fn peer_eight(policy: &Admin, db: &mut Store, user: u32, id: u32) {
    if policy.authorize(user) {
        db.delete(id);
    }
}

pub fn peer_nine(policy: &Admin, db: &mut Store, user: u32, id: u32) {
    if policy.authorize(user) {
        db.delete(id);
    }
}

pub fn peer_ten(policy: &Admin, db: &mut Store, user: u32, id: u32) {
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

    pub fn tenth(&self, db: &mut Store, user: u32, id: u32) {
        if self.policy.authorize(user) {
            db.rows.clear();
        } else {
            db.delete(id);
        }
    }

    pub fn eleventh(&self, db: &mut Store, id: u32) {
        if self.policy.authorize(GUEST) {
            db.delete(id);
        }
    }

    pub fn twelfth(&self, db: &mut Store, id: u32) {
        if self.policy.authorize(7u32) {
            db.delete(id);
        }
    }

    pub fn thirteenth(&self, db: &mut Store, user: u32, id: u32) {
        if self.other().authorize(user) {
            db.delete(id);
        }
    }

    pub fn fourteenth(&self, db: &mut Store, user: u32, id: u32) {
        if !self.policy.authorize(user) {
            return;
        }
        db.delete(id);
    }

    pub fn fifteenth(&self, db: &mut Store, user: u32, id: u32) {
        let user = GUEST + user;
        if self.policy.authorize(user) {
            db.delete(id);
        }
    }

    pub fn sixteenth(&self, db: &mut Store, mut user: u32, id: u32) {
        user = GUEST;
        if self.policy.authorize(user) {
            db.delete(id);
        }
    }

    pub fn seventeenth(&self, db: &mut Store, user: u32, id: u32) {
        if self.policy.authorize(id) {
            db.delete(user);
        }
    }

    pub fn eighteenth(&self, db: &mut Store, user: u32, id: u32) {
        let (user, _) = (GUEST, user);
        if self.backup.authorize(user) {
            db.delete(id);
        }
    }

    pub fn nineteenth(&self, db: &mut Store, user: u32, id: u32) {
        if let Some(user) = Some(GUEST + user) {
            if self.backup.authorize(user) {
                db.delete(id);
            }
        }
    }

    pub fn twentieth(&self, db: &mut Store, user: u32, id: u32) {
        let mut check = |user: u32| {
            if self.backup.authorize(user) {
                db.delete(id);
            }
        };
        check(GUEST + user);
    }

    fn other(&self) -> Admin {
        Admin
    }
}
