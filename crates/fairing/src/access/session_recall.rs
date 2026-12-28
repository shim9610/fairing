//! Recent token answers, all under one key. A slot is found by the address of the
//! name it was answered for; the caller confirms the name and the key's liveness.
//! Self-contained so the Kani session harness compiles this exact file. The code
//! is parametric in its size, so the harness checks a small record.

struct Answer {
    address: usize,
    index: usize,
    allowed: bool,
}

pub(crate) struct Answers<K, const SLOTS: usize> {
    key: Option<K>,
    len: usize,
    slots: [Answer; SLOTS],
}

impl<K: Copy + PartialEq, const SLOTS: usize> Answers<K, SLOTS> {
    pub(crate) const fn new() -> Self {
        Self {
            key: None,
            len: 0,
            slots: [const {
                Answer {
                    address: 0,
                    index: 0,
                    allowed: false,
                }
            }; SLOTS],
        }
    }

    /// The key every kept answer was read under.
    pub(crate) fn key(&self) -> Option<K> {
        self.key
    }

    /// The catalog index and answer last kept for `address`, only under `key`.
    pub(crate) fn find(&self, key: K, address: usize) -> Option<(usize, bool)> {
        if self.key != Some(key) {
            return None;
        }
        self.slots
            .get(..self.len)?
            .iter()
            .find(|slot| slot.address == address)
            .map(|slot| (slot.index, slot.allowed))
    }

    /// Keep an answer under `key`. Another key drops every earlier answer. A full
    /// record keeps nothing new, so that name is read afresh each time.
    pub(crate) fn keep(&mut self, key: K, address: usize, index: usize, allowed: bool) {
        if self.key != Some(key) {
            self.key = Some(key);
            self.len = 0;
        }
        let answer = Answer {
            address,
            index,
            allowed,
        };
        let len = self.len;
        if let Some(slot) = self
            .slots
            .get_mut(..len)
            .and_then(|kept| kept.iter_mut().find(|slot| slot.address == address))
        {
            *slot = answer;
        } else if let Some(slot) = self.slots.get_mut(len) {
            *slot = answer;
            self.len = self.len.saturating_add(1);
        }
    }
}
